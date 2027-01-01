//! Plugins that come from elsewhere: from the public list, which can be
//! searched, or from a git repository. Fetching never holds up the service;
//! what comes of it is told to it.

use std::time::{Duration, Instant};

use engine::Due;
use protocol::{
    Answer, ErrorCode, Failure, ListedPlugin, PluginAccess, PluginAdded, PluginFound, PluginId,
    PluginRepository, PluginSource, PluginsFound,
};

use super::{Entry, Service, Told, refused, unsaved};
use crate::{
    access::{self, is_full},
    copies::{self, Copy},
    kept::Kept,
    list::{self, List},
};

/// How old the public list may be when it is searched, before floon looks
/// whether there is another one.
const LIST_AGE: Duration = Duration::from_secs(10 * 60);

/// The most plugins a search tells of.
const MOST_FOUND: usize = 100;

/// What is fetched from a repository.
pub(super) enum Fetching {
    /// A plugin from there, and what the user agreed to that it may do.
    New(PluginSource, Option<PluginAccess>),
    Update(PluginId),
}

/// What the public list is needed for.
pub(super) enum ForList {
    /// To find this text in it.
    Search(String),
    /// To add this plugin of it, with what the user agreed to.
    Add(PluginId, Option<PluginAccess>),
    /// To update this plugin to what it lists.
    Update(PluginId),
}

/// The public list, if it is another one by now.
pub(super) type Listing = Result<Option<List>, String>;

/// What is at a plugin's repository, if that is news: the commit and its
/// version.
pub(super) type Looked = Result<Option<(String, String)>, String>;

impl Service {
    /// Fetches what is at `from`, without holding up anything else.
    fn fetch(&self, what: Fetching, from: PluginRepository, due: Due) {
        let (folders, say) = (self.host.folders.clone(), self.say.clone());
        tokio::task::spawn_blocking(move || {
            let copy = Box::new(copies::fetch(&folders, &from));
            drop(say.send(Told::Fetched(what, copy, due)));
        });
    }

    /// Where the newest version of a plugin is.
    pub(super) fn repository_of(&self, id: &PluginId) -> Result<PluginRepository, Failure> {
        let entry = &self.plugins[self.find(id)?];
        if !entry.kept.source.is_fetched() {
            return Err(refused(format!(
                "{} is used from its folder, where its changes count at once",
                entry.about.name
            )));
        }
        self.repository_at(&entry.kept.source)
    }

    /// Where to fetch what is at `source` from.
    pub(super) fn repository_at(&self, source: &PluginSource) -> Result<PluginRepository, Failure> {
        let from = match source {
            PluginSource::Repository(from) => from.clone(),
            PluginSource::Listed(id) => {
                let listed = self.list.as_ref().and_then(|list| list.find(id));
                let listed = listed.ok_or_else(|| {
                    let why = format!("There is no plugin {id} in the plugin list");
                    Failure::new(ErrorCode::PluginRefused, why)
                })?;
                list::repository_of(listed)
            }
            PluginSource::Folder(_) => return Err(refused("It is not in a repository".into())),
        };
        copies::check(&from).map_err(refused)?;
        Ok(from)
    }

    /// Finds plugins in the public list. What is known is told at once, and
    /// whether there is another list by now looked for behind it; the first
    /// time, the answer waits for the list.
    pub(super) async fn search(&mut self, text: String, due: Due) {
        self.look_whether_limited().await;
        if let Some(list) = &self.list {
            self.server.answer(due, Ok(Answer::PluginsFound(self.found(list, &text))));
        } else {
            self.waiting.push((ForList::Search(text), due));
        }
        self.look_for_list();
    }

    /// Adds a plugin of the public list; one that is not in the list that is
    /// known may be in the one there is now.
    pub(super) fn add_listed(&mut self, id: PluginId, allow: Option<PluginAccess>, due: Due) {
        let source = PluginSource::Listed(id.clone());
        match self.repository_at(&source) {
            Ok(from) => self.fetch(Fetching::New(source, allow), from, due),
            Err(failure) if self.is_list_new() && self.list.is_some() => {
                self.server.answer(due, Err(failure));
            }
            Err(_) => {
                self.waiting.push((ForList::Add(id, allow), due));
                self.look_for_list();
            }
        }
    }

    /// Updates a plugin; a listed one to what is listed now.
    pub(super) fn update(&mut self, id: PluginId, due: Due) {
        let source = self.find(&id).map(|at| &self.plugins[at].kept.source);
        if matches!(source, Ok(PluginSource::Listed(_))) {
            self.waiting.push((ForList::Update(id), due));
            self.list_looked = None;
            self.look_for_list();
        } else {
            self.fetch_from(self.repository_of(&id), Fetching::Update(id), due);
        }
    }

    /// Fetches what is there, or answers why there is nothing.
    pub(super) fn fetch_from(
        &self,
        from: Result<PluginRepository, Failure>,
        what: Fetching,
        due: Due,
    ) {
        match from {
            Ok(from) => self.fetch(what, from, due),
            Err(failure) => self.server.answer(due, Err(failure)),
        }
    }

    fn is_list_new(&self) -> bool {
        self.list_looked.is_some_and(|looked| looked.elapsed() < LIST_AGE)
    }

    /// Looks whether there is another public list by now, unless it just
    /// did.
    pub(super) fn look_for_list(&mut self) {
        if self.is_list_new() {
            return;
        }
        self.list_looked = Some(Instant::now());
        let known = self.list.as_ref().map(|list| list.commit.clone());
        let (folders, from) = (self.host.folders.clone(), self.list_from.clone());
        let say = self.say.clone();
        tokio::task::spawn_blocking(move || {
            drop(say.send(Told::List(List::fetch(&folders, &from, known.as_deref()))));
        });
    }

    pub(super) fn found(&self, list: &List, text: &str) -> PluginsFound {
        let found = list.search(text);
        let (home, total) = (access::home(), found.len());
        let tell = |plugin: &ListedPlugin| {
            let access = self.on_this_computer(&plugin.access);
            PluginFound {
                id: plugin.id.clone(),
                repository: plugin.repository.clone(),
                about: plugin.about.clone(),
                full_access: is_full(&access, home.as_deref()),
                access,
            }
        };
        PluginsFound { plugins: found.into_iter().take(MOST_FOUND).map(tell).collect(), total }
    }

    /// Takes the public list as it is now, and answers who waited for it.
    pub(super) fn take_list(&mut self, listing: Listing) -> Result<(), String> {
        let outcome = match listing {
            Ok(another) => {
                if let Some(another) = another {
                    self.list = Some(another);
                    self.publish();
                }
                Ok(())
            }
            Err(why) => {
                // The next search tries again.
                self.list_looked = None;
                Err(why)
            }
        };
        for (what, due) in std::mem::take(&mut self.waiting) {
            let failed = outcome.as_ref().err().filter(|_| self.list.is_none());
            match what {
                _ if failed.is_some() => {
                    self.server.answer(due, Err(refused(failed.cloned().unwrap_or_default())));
                }
                ForList::Search(text) => {
                    let found = self.list.as_ref().map(|list| self.found(list, &text));
                    self.server.answer(due, Ok(Answer::PluginsFound(found.unwrap_or_default())));
                }
                ForList::Add(id, allow) => {
                    let source = PluginSource::Listed(id);
                    let from = self.repository_at(&source);
                    self.fetch_from(from, Fetching::New(source, allow), due);
                }
                ForList::Update(id) => {
                    self.fetch_from(self.repository_of(&id), Fetching::Update(id), due);
                }
            }
        }
        outcome
    }

    /// Has a plugin that was fetched run from now on, once it is allowed
    /// what it asks for.
    pub(super) async fn take_copy(
        &mut self,
        what: Fetching,
        copy: Copy,
    ) -> Result<Answer, Failure> {
        let id = copy.manifest.id.clone();
        let (new, answer) = match what {
            Fetching::Update(old) if id != old => {
                let why = format!("Its id is {id} now, not {old}: remove {old}, and add it again");
                return Err(refused(why));
            }
            Fetching::Update(_) => (None, Answer::Done),
            Fetching::New(PluginSource::Listed(listed), _) if id != listed => {
                return Err(refused(format!("The plugin list has {listed} wrong: it is {id}")));
            }
            Fetching::New(source, allow) => {
                let added = PluginAdded { plugin: id.clone() };
                (Some((source, allow)), Answer::PluginAdded(added))
            }
        };
        match (self.find(&id), new) {
            (Ok(at), new) => {
                if let Some((source, _)) = new {
                    self.is_same(at, &source)?;
                }
                // Its author may have taken the newer one back.
                self.plugins[at].newer = None;
                if self.plugins[at].kept.commit.as_ref() != Some(&copy.commit) {
                    self.stop(at);
                    self.put_copy(&copy, |service, commit| {
                        service.plugins[at].kept.commit = Some(commit);
                        service.read(at);
                        at
                    })?;
                }
            }
            (Err(_), Some((source, allow))) => {
                self.look_whether_limited().await;
                let listed = matches!(source, PluginSource::Listed(_)).then(|| id.clone());
                self.put_copy(&copy, |service, commit| {
                    let commit = Some(commit);
                    service.take_in(Kept { id, source, commit, enabled: true, allowed: None });
                    service.agreed(service.plugins.len() - 1, allow.as_ref())
                })?;
                if let Some(listed) = listed {
                    (self.on_listed_added.0)(&listed);
                }
            }
            // Removed while it was fetched.
            (Err(gone), None) => return Err(gone),
        }
        Ok(answer)
    }

    /// Puts `copy` in its place, has it `taken` in with its commit, and
    /// starts it.
    pub(super) fn put_copy(
        &mut self,
        copy: &Copy,
        taken: impl FnOnce(&mut Self, String) -> usize,
    ) -> Result<(), Failure> {
        let id = &copy.manifest.id;
        let put = copies::put(&self.host.folders, copy);
        let ended = self.leaving.remove(id);
        let old = match put {
            Ok(old) => old,
            Err(err) => {
                self.leaving.extend(ended.map(|ended| (id.clone(), ended)));
                if let Ok(at) = self.find(id) {
                    self.start(at);
                }
                return Err(unsaved(&err));
            }
        };
        let gone = tokio::spawn(async move {
            if let Some(ended) = ended {
                let _ = ended.await;
            }
            drop(old);
        });
        self.leaving.insert(id.clone(), gone);
        let at = taken(self, copy.commit.clone());
        self.start(at);
        self.save()
    }

    /// Finds out which plugins there are newer versions of.
    pub(super) fn look_for_updates(&self, due: Option<Due>) {
        let of = |entry: &Entry| {
            let PluginSource::Repository(from) = &entry.kept.source else { return None };
            let seen = entry.newer.iter().map(|(commit, _)| commit.clone());
            let known: Vec<String> = entry.kept.commit.iter().cloned().chain(seen).collect();
            Some((entry.kept.id.clone(), from.clone(), known))
        };
        let from: Vec<_> = self.plugins.iter().filter_map(of).collect();
        let is_listed = |entry: &Entry| matches!(entry.kept.source, PluginSource::Listed(_));
        let list =
            self.plugins.iter().any(is_listed).then(|| {
                (self.list_from.clone(), self.list.as_ref().map(|list| list.commit.clone()))
            });
        let (folders, say) = (self.host.folders.clone(), self.say.clone());
        tokio::task::spawn_blocking(move || {
            let look = |(id, from, known): (_, PluginRepository, Vec<String>)| {
                (id, copies::newer(&folders, &from, &known))
            };
            let found = from.into_iter().map(look).collect();
            let list = list.map(|(from, known)| List::fetch(&folders, &from, known.as_deref()));
            drop(say.send(Told::Looked { found, list, due }));
        });
    }
}
