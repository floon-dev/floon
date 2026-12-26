//! The part of floon that has the user's plugins: carries out what
//! interfaces ask about them, keeps them running, and tells how they are.

use std::{
    collections::{BTreeSet, HashMap},
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use engine::{Due, EngineHandle, ForPlugins, PluginServer, ScreenSource};
use notify::RecommendedWatcher;
use protocol::{
    Answer, ErrorCode, Failure, Plugin, PluginAbout, PluginAccess, PluginAdded, PluginCall,
    PluginContent, PluginId, PluginLog, PluginMark, PluginRepository, PluginRequest, PluginSource,
    PluginState, PluginValue, PluginView, PluginViewIn, ShownView, UiRequest,
};
use tokio::{
    sync::{
        Mutex,
        mpsc::{self, UnboundedReceiver, UnboundedSender},
        watch::Sender,
    },
    task::JoinHandle,
    time::MissedTickBehavior,
};

use crate::{
    Folders, Manifest,
    access::{self, covers, is_full},
    copies::{self, Copy},
    fit,
    kept::{self, Kept},
    log::{self, Log},
    runner::{Host, Run, Says},
    sandbox,
    settings::{self, Settings, Values},
    showing::{Notices, Showing},
    watch,
    work::{Giver, Job},
};

/// How much of a plugin's log is told: some hundred lines.
const LOG_BYTES: u64 = 32 * 1024;

/// How long between two looks for newer versions of plugins.
const LOOK_AGAIN: Duration = Duration::from_secs(24 * 60 * 60);

/// What plugins are run with.
#[derive(Debug)]
pub struct Options {
    pub folders: Folders,
    /// floon's own folders, hidden from plugins.
    pub hidden: Arc<[PathBuf]>,
    /// A program that calls [`run_helper`](crate::run_helper) first, such as
    /// floon itself.
    pub helper: PathBuf,
    /// Whether to look for newer versions of plugins by itself.
    pub look_for_updates: bool,
}

/// Runs the user's plugins until dropped.
#[derive(Debug)]
pub struct Plugins(JoinHandle<()>);

impl Drop for Plugins {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Starts the user's plugins. Called within a runtime.
pub fn start(
    options: Options,
    engine: &EngineHandle,
    screens: Arc<dyn ScreenSource>,
) -> io::Result<Plugins> {
    let kept = kept::load(&options.folders.list())?;
    let settings = Settings::load(options.folders.settings())?;
    copies::clear(&options.folders);
    let looks = options.look_for_updates;
    let (say, told) = mpsc::unbounded_channel();
    let host = Host {
        engine: engine.clone(),
        screens,
        folders: options.folders,
        hidden: options.hidden,
        helper: options.helper,
        fetching: Arc::new(Mutex::new(())),
    };
    let mut service = Service {
        host,
        server: engine.serve_plugins(),
        plugins: Vec::new(),
        settings,
        showing: Showing::default(),
        projects: None,
        leaving: HashMap::new(),
        limits: Limits::Unknown,
        runs: 0,
        say,
    };
    // Known to whoever asks from the start; they run a moment later.
    for kept in kept {
        service.take_in(kept);
    }
    service.publish();
    Ok(Plugins(tokio::spawn(service.serve(told, looks))))
}

/// What the plugins' own tasks tell.
enum Told {
    /// What the run with this number says of the plugin.
    Run(PluginId, u64, Says),
    /// Its files changed.
    Changed(PluginId),
    /// What was to be fetched is here, or why not.
    Fetched(Fetching, Box<Result<Copy, String>>, Due),
    /// Which newer plugins there are, and who asked, if someone did.
    Looked(Vec<(PluginId, Looked)>, Option<Due>),
}

/// What is fetched from a repository.
enum Fetching {
    New(PluginRepository),
    Update(PluginId),
}

/// What is at a plugin's repository, if that is news: the commit and its
/// version.
type Looked = Result<Option<(String, String)>, String>;

/// A plugin the user added.
struct Entry {
    kept: Kept,
    /// What it is; the last that could be read, while its manifest is wrong.
    about: PluginAbout,
    manifest: Result<Manifest, String>,
    state: PluginState,
    /// What its settings are, for the program that runs.
    settings: Sender<Values>,
    /// Which of its views show, for the same.
    shown: Sender<Vec<ShownView>>,
    marks: Vec<PluginMark>,
    notices: Notices,
    /// What was found at its repository last: the commit, and its version.
    newer: Option<(String, String)>,
    /// Its run, by its number.
    run: Option<(u64, Run)>,
    /// Watches for as long as it is kept.
    watcher: Option<RecommendedWatcher>,
}

/// Whether this computer can limit programs.
enum Limits {
    /// Found out before the first plugin starts.
    Unknown,
    Can,
    /// Not, and why.
    Cannot(String),
}

struct Service {
    host: Host,
    server: PluginServer,
    plugins: Vec<Entry>,
    settings: Settings,
    showing: Showing,
    /// The projects that plugins may read; none before they were told.
    projects: Option<BTreeSet<PathBuf>>,
    /// Runs that were stopped, and may not have ended yet.
    leaving: HashMap<PluginId, JoinHandle<()>>,
    limits: Limits,
    /// How many runs there were.
    runs: u64,
    say: UnboundedSender<Told>,
}

impl Service {
    async fn serve(mut self, mut told: UnboundedReceiver<Told>, looks: bool) {
        // At first right away.
        let mut daily = tokio::time::interval(LOOK_AGAIN);
        daily.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                request = self.server.next() => match request {
                    Some(ForPlugins::Asked(request, due)) => self.request(request, due).await,
                    Some(ForPlugins::Ui(plugin, request, due)) => {
                        self.ui(&plugin, request, due);
                    }
                    Some(ForPlugins::Shown(views)) => {
                        self.showing.set_views(views);
                        (0..self.plugins.len()).for_each(|at| self.tell_shown(at));
                    }
                    Some(ForPlugins::Projects(projects)) => self.take_projects(&projects).await,
                    // floon stops, and its plugins with it.
                    None => return,
                },
                Some(told) = told.recv() => self.hear(told).await,
                _ = daily.tick(), if looks => self.look_for_updates(None),
            }
        }
    }

    /// Takes which projects there are: the first time, the plugins start,
    /// and later those that read projects start again to have the others in
    /// reach, and what was removed no more.
    async fn take_projects(&mut self, projects: &[PathBuf]) {
        let readable = access::readable(projects, access::home().as_deref(), &self.host.hidden);
        let first = self.projects.is_none();
        if self.projects.as_ref() == Some(&readable) {
            return;
        }
        self.projects = Some(readable);
        if first && !self.plugins.is_empty() {
            self.look_whether_limited().await;
        }
        for at in 0..self.plugins.len() {
            let reads = |access: PluginAccess| access.read_projects && !access.unlimited;
            if first || self.plugins[at].run.is_some() && self.asks_for(at).is_some_and(reads) {
                self.start(at);
            }
        }
        self.publish();
    }

    async fn request(&mut self, request: PluginRequest, due: Due) {
        let outcome = match request {
            PluginRequest::Add { source: PluginSource::Folder(folder) } => self.add(&folder).await,
            // Answered once it is here.
            PluginRequest::Add { source: PluginSource::Repository(from) } => {
                match copies::check(&from) {
                    Ok(()) => return self.fetch(Fetching::New(from.clone()), from, due),
                    Err(why) => Err(refused(why)),
                }
            }
            PluginRequest::Update { plugin } => match self.repository_of(&plugin) {
                Ok(from) => return self.fetch(Fetching::Update(plugin), from, due),
                Err(failure) => Err(failure),
            },
            PluginRequest::LookForUpdates => return self.look_for_updates(Some(due)),
            PluginRequest::Allow { plugin, access } => self.allow(&plugin, access),
            PluginRequest::Enable { plugin, enabled } => self.enable(&plugin, enabled),
            PluginRequest::Restart { plugin } => self.restart(&plugin),
            PluginRequest::Remove { plugin } => self.remove(&plugin),
            PluginRequest::Set { plugin, setting, value } => self.set(&plugin, &setting, value),
            PluginRequest::ReadLog { plugin } => self.find(&plugin).map(|_| {
                let text = log::end_of(&self.host.folders.log(&plugin), LOG_BYTES);
                Answer::PluginLog(PluginLog { text })
            }),
            // Answered once the plugin did it.
            PluginRequest::Run { plugin, command, at } => {
                let known = |m: &Manifest| m.commands.iter().any(|known| known.id == command);
                let giver = self.giver(&plugin, known, &format!("command {command}"));
                return give(giver, PluginCall::RunCommand { command, at }, due);
            }
            PluginRequest::Act { at: PluginViewIn { view, project }, action } => {
                let PluginView { plugin, view } = view;
                let known = |m: &Manifest| m.views.iter().any(|known| known.id == view);
                let giver = self.giver(&plugin, known, &format!("view {view}"));
                return give(giver, PluginCall::Act { view, project, action }, due);
            }
            PluginRequest::Answer { question, values } => {
                self.showing.answer(question, values).map(|(asked, answer)| {
                    self.server.answer(asked, Ok(answer));
                    Answer::Done
                })
            }
        };
        // How things are is told before the answer.
        self.publish();
        self.server.answer(due, outcome);
    }

    async fn hear(&mut self, told: Told) {
        match told {
            Told::Fetched(what, copy, due) => {
                let outcome = match *copy {
                    Ok(copy) => self.take_copy(what, copy).await,
                    Err(why) => Err(refused(why)),
                };
                self.publish();
                self.server.answer(due, outcome);
            }
            Told::Looked(found, due) => {
                let mut outcome = Ok(Answer::Done);
                for (id, looked) in found {
                    // It may have been removed by now.
                    let Ok(at) = self.find(&id) else { continue };
                    match looked {
                        Ok(Some(newer)) => self.plugins[at].newer = Some(newer),
                        Ok(None) => {}
                        Err(why) => {
                            tracing::info!(plugin = %id, %why, "no look for a newer version");
                            outcome = Err(refused(why));
                        }
                    }
                }
                self.publish();
                if let Some(due) = due {
                    self.server.answer(due, outcome);
                }
            }
            Told::Run(id, run, says) => {
                let entry = self.plugins.iter_mut().find(|entry| entry.kept.id == id);
                // One that was stopped may have had something left to say.
                let Some(entry) = entry.filter(|e| e.run.as_ref().is_some_and(|(r, _)| *r == run))
                else {
                    return;
                };
                match says {
                    Says::Is(state) => {
                        // Who asked is gone, or does not run yet.
                        if state != PluginState::Running {
                            self.showing.drop_questions(&id);
                        }
                        if matches!(state, PluginState::Failed { .. }) {
                            entry.marks.clear();
                        }
                        entry.state = state;
                        self.publish();
                    }
                    Says::Ended(why) => {
                        for ShownView { view, project } in self.showing.views_of(&id) {
                            let view = PluginView { plugin: id.clone(), view };
                            let failed = PluginContent::Failed(why.clone());
                            self.server.show(PluginViewIn { view, project }, failed);
                        }
                    }
                }
            }
            Told::Changed(id) => {
                if let Ok(at) = self.find(&id) {
                    self.read_again(at);
                    self.publish();
                }
            }
        }
    }

    /// Fetches what is at `from`, without holding up anything else.
    fn fetch(&self, what: Fetching, from: PluginRepository, due: Due) {
        let (folders, say) = (self.host.folders.clone(), self.say.clone());
        tokio::task::spawn_blocking(move || {
            let copy = Box::new(copies::fetch(&folders, &from));
            drop(say.send(Told::Fetched(what, copy, due)));
        });
    }

    fn repository_of(&self, id: &PluginId) -> Result<PluginRepository, Failure> {
        let entry = &self.plugins[self.find(id)?];
        match &entry.kept.source {
            PluginSource::Repository(from) => Ok(from.clone()),
            PluginSource::Folder(_) => Err(refused(format!(
                "{} is used from its folder, where its changes count at once",
                entry.about.name
            ))),
        }
    }

    /// Has a plugin that was fetched run from now on, once it is allowed
    /// what it asks for.
    async fn take_copy(&mut self, what: Fetching, copy: Copy) -> Result<Answer, Failure> {
        let id = copy.manifest.id.clone();
        let (from, answer) = match what {
            Fetching::Update(old) if id != old => {
                let why = format!("Its id is {id} now, not {old}: remove {old}, and add it again");
                return Err(refused(why));
            }
            Fetching::Update(_) => (None, Answer::Done),
            Fetching::New(from) => {
                let added = PluginAdded { plugin: id.clone() };
                (Some(PluginSource::Repository(from)), Answer::PluginAdded(added))
            }
        };
        match (self.find(&id), from) {
            (Ok(at), from) => {
                if let Some(from) = from {
                    self.is_same(at, &from)?;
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
            (Err(_), Some(source)) => {
                self.look_whether_limited().await;
                self.put_copy(&copy, |service, commit| {
                    let commit = Some(commit);
                    service.take_in(Kept { id, source, commit, enabled: true, allowed: None });
                    service.plugins.len() - 1
                })?;
            }
            // Removed while it was fetched.
            (Err(gone), None) => return Err(gone),
        }
        Ok(answer)
    }

    /// Puts `copy` in its place, has it `taken` in with its commit, and
    /// starts it.
    fn put_copy(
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
    fn look_for_updates(&self, due: Option<Due>) {
        let of = |entry: &Entry| {
            let PluginSource::Repository(from) = &entry.kept.source else { return None };
            let seen = entry.newer.iter().map(|(commit, _)| commit.clone());
            let known: Vec<String> = entry.kept.commit.iter().cloned().chain(seen).collect();
            Some((entry.kept.id.clone(), from.clone(), known))
        };
        let from: Vec<_> = self.plugins.iter().filter_map(of).collect();
        let (folders, say) = (self.host.folders.clone(), self.say.clone());
        tokio::task::spawn_blocking(move || {
            let look = |(id, from, known): (_, PluginRepository, Vec<String>)| {
                (id, copies::newer(&folders, &from, &known))
            };
            let found = from.into_iter().map(look).collect();
            drop(say.send(Told::Looked(found, due)));
        });
    }

    /// Whether the plugin at `at` is the one from `source`, and not another
    /// of the same id.
    fn is_same(&self, at: usize, source: &PluginSource) -> Result<(), Failure> {
        let kept = &self.plugins[at].kept;
        if kept.source == *source {
            return Ok(());
        }
        let other = kept.source.for_people(|path| path.display().to_string());
        Err(refused(format!("There is a plugin {} already, from {other}", kept.id)))
    }

    async fn add(&mut self, folder: &Path) -> Result<Answer, Failure> {
        // Whole, as this has a current folder of its own.
        let whole = Some(engine::expand_home(folder)).filter(|folder| folder.is_absolute());
        let whole = whole.and_then(|folder| folder.canonicalize().ok());
        let folder = whole.filter(|folder| folder.is_dir()).ok_or_else(|| {
            let why = format!("{} is not a folder", folder.display());
            Failure::new(ErrorCode::NotAFolder, why)
        })?;
        let manifest = Manifest::read(&folder).map_err(refused)?;
        let id = manifest.id;
        let source = PluginSource::Folder(folder);
        if let Ok(at) = self.find(&id) {
            self.is_same(at, &source)?;
            self.read_again(at);
            return Ok(Answer::PluginAdded(PluginAdded { plugin: id }));
        }
        self.look_whether_limited().await;
        let commit = None;
        self.take_in(Kept { id: id.clone(), source, commit, enabled: true, allowed: None });
        self.start(self.plugins.len() - 1);
        self.save()?;
        Ok(Answer::PluginAdded(PluginAdded { plugin: id }))
    }

    fn allow(&mut self, id: &PluginId, access: PluginAccess) -> Result<Answer, Failure> {
        let at = self.find(id)?;
        // Read again: what the user saw is allowed, and nothing written
        // since.
        self.read_again(at);
        if self.asks_for(at).as_ref() != Some(&access) {
            let why = "It asks for something else by now";
            return Err(Failure::new(ErrorCode::PluginRefused, why));
        }
        self.plugins[at].kept.allowed = Some(access);
        self.save()?;
        if self.plugins[at].run.is_none() {
            self.start(at);
        }
        Ok(Answer::Done)
    }

    fn enable(&mut self, id: &PluginId, enabled: bool) -> Result<Answer, Failure> {
        let at = self.find(id)?;
        if self.plugins[at].kept.enabled != enabled {
            self.plugins[at].kept.enabled = enabled;
            self.save()?;
            self.start(at);
        }
        Ok(Answer::Done)
    }

    fn restart(&mut self, id: &PluginId) -> Result<Answer, Failure> {
        let at = self.find(id)?;
        self.read_again(at);
        Ok(Answer::Done)
    }

    /// Does what a plugin wants to show or ask.
    fn ui(&mut self, id: &PluginId, request: UiRequest, due: Due) {
        // One that was stopped may have had something left to say.
        let at = match self.find(id) {
            Ok(at) if self.plugins[at].run.is_some() => at,
            _ => return due.fail(ErrorCode::PluginRefused, "It does not run"),
        };
        let entry = &mut self.plugins[at];
        let outcome = match request {
            UiRequest::Show { view, project, content } => {
                let mut views = entry.manifest.iter().flat_map(|manifest| &manifest.views);
                if views.all(|known| known.id != view) {
                    let why = format!("There is no view {view} in plugin.toml");
                    Err(Failure::new(ErrorCode::NotFound, why))
                } else {
                    fit::content(content).map_err(refused).map(|content| {
                        let view = PluginView { plugin: id.clone(), view };
                        self.server.show(PluginViewIn { view, project }, content);
                    })
                }
            }
            UiRequest::SetMarks { marks } => {
                fit::marks(marks).map_err(refused).map(|marks| entry.marks = marks)
            }
            UiRequest::Notify { message, tone } => {
                if entry.notices.may() {
                    self.server.notify(id.clone(), fit::message(message), tone);
                    Ok(())
                } else {
                    Err(refused("Too many notices in a short time".to_owned()))
                }
            }
            UiRequest::Ask(question) => match fit::question(question) {
                Ok(question) => {
                    self.showing.ask(id, question, due);
                    return self.publish();
                }
                Err(why) => Err(refused(why)),
            },
        };
        self.publish();
        self.server.answer(due, outcome.map(|()| Answer::Done));
    }

    /// Where to have a plugin do something it has, `known` by its manifest,
    /// if that can be.
    fn giver(
        &self,
        id: &PluginId,
        known: impl Fn(&Manifest) -> bool,
        what: &str,
    ) -> Result<Giver, Failure> {
        let entry = &self.plugins[self.find(id)?];
        let name = &entry.about.name;
        let refused =
            |why: &str| Err(Failure::new(ErrorCode::PluginRefused, format!("{name} {why}")));
        match (&entry.state, &entry.run) {
            (PluginState::Off, _) => refused("is turned off"),
            (PluginState::Asks, _) => refused("waits for you to allow what it asks for"),
            (PluginState::Failed { message }, _) => refused(&format!("does not run: {message}")),
            (state, Some((_, run))) if state.is_usable() => {
                if !entry.manifest.as_ref().is_ok_and(known) {
                    let why = format!("{name} has no {what}");
                    return Err(Failure::new(ErrorCode::NotFound, why));
                }
                Ok(run.giver.clone())
            }
            _ => refused("does not run"),
        }
    }

    /// Sets one of a plugin's settings, and tells its program.
    fn set(
        &mut self,
        id: &PluginId,
        setting: &str,
        value: Option<PluginValue>,
    ) -> Result<Answer, Failure> {
        let at = self.find(id)?;
        let mut settings = self.plugins[at].manifest.iter().flat_map(|manifest| &manifest.settings);
        let known = settings.find(|known| known.id == setting).ok_or_else(|| {
            let why = format!("{} has no setting {setting}", self.plugins[at].about.name);
            Failure::new(ErrorCode::NotFound, why)
        })?;
        if let Some(Err(why)) =
            value.as_ref().map(|value| settings::fits(known.kind, &known.options, value))
        {
            let why = format!("{} is set to {why}", known.title);
            return Err(Failure::new(ErrorCode::PluginRefused, why));
        }
        self.settings.set(id, setting, value).map_err(|err| unsaved(&err))?;
        self.tell_settings(at);
        Ok(Answer::Done)
    }

    /// Has a plugin's program told its settings, if they are others now.
    fn tell_settings(&self, at: usize) {
        let entry = &self.plugins[at];
        let Ok(manifest) = &entry.manifest else { return };
        let values = self.settings.values(&entry.kept.id, &manifest.settings);
        entry.settings.send_if_modified(|told| {
            let changed = *told != values;
            *told = values;
            changed
        });
    }

    /// Has a plugin's program told which of its views show, if that changed.
    fn tell_shown(&self, at: usize) {
        let entry = &self.plugins[at];
        let views = self.showing.views_of(&entry.kept.id);
        entry.shown.send_if_modified(|told| {
            let changed = *told != views;
            *told = views;
            changed
        });
    }

    fn remove(&mut self, id: &PluginId) -> Result<Answer, Failure> {
        let at = self.find(id)?;
        self.stop(at);
        self.plugins.remove(at);
        self.save()?;
        self.settings.forget(id).map_err(|err| unsaved(&err))?;
        let copy = copies::take_away(&self.host.folders, id).map_err(|err| unsaved(&err))?;
        let (data, log) = (self.host.folders.data_of(id), self.host.folders.log(id));
        let ended = self.leaving.remove(id);
        // One of the same name added soon starts after this.
        let gone = tokio::spawn(async move {
            if let Some(ended) = ended {
                let _ = ended.await;
            }
            for removed in [std::fs::remove_dir_all(&data), std::fs::remove_file(&log)] {
                if let Err(err) = removed.or_else(ignore_missing) {
                    tracing::warn!(%err, "something of a removed plugin stays");
                }
            }
            let _ = std::fs::remove_file(log::older(&log));
            drop(copy);
        });
        self.leaving.insert(id.clone(), gone);
        Ok(Answer::Done)
    }

    fn find(&self, id: &PluginId) -> Result<usize, Failure> {
        let at = self.plugins.iter().position(|entry| entry.kept.id == *id);
        at.ok_or_else(|| Failure::new(ErrorCode::NotFound, format!("There is no plugin {id}")))
    }

    /// Finds out whether this computer can limit programs, once.
    async fn look_whether_limited(&mut self) {
        if matches!(self.limits, Limits::Unknown) {
            let cannot = tokio::task::spawn_blocking(sandbox::cannot_limit).await;
            self.limits = match cannot.unwrap_or_else(|err| Some(err.to_string())) {
                Some(why) => Limits::Cannot(why),
                None => Limits::Can,
            };
        }
    }

    /// Has a plugin the user added from now on, not started yet.
    fn take_in(&mut self, kept: Kept) {
        let about = PluginAbout { name: kept.id.to_string(), ..PluginAbout::default() };
        let entry = Entry {
            kept,
            about,
            manifest: Err(String::new()),
            state: PluginState::Starting,
            settings: Sender::default(),
            shown: Sender::default(),
            marks: Vec::new(),
            notices: Notices::default(),
            newer: None,
            run: None,
            watcher: None,
        };
        self.plugins.push(entry);
        self.read(self.plugins.len() - 1);
    }

    /// Reads what a plugin is, and starts it anew.
    fn read_again(&mut self, at: usize) {
        self.read(at);
        self.start(at);
    }

    /// Reads what a plugin is, and hears of its changes from now on.
    fn read(&mut self, at: usize) {
        let folder = &self.folder_of(at);
        let entry = &mut self.plugins[at];
        entry.manifest = Manifest::read(folder).and_then(|manifest| {
            if manifest.id == entry.kept.id {
                return Ok(manifest);
            }
            let (new, id) = (manifest.id, &entry.kept.id);
            Err(format!("Its id is {new} now, not {id}: remove {id}, and add it again"))
        });
        if let Ok(manifest) = &entry.manifest {
            entry.about = manifest.about.clone();
        }
        // Nobody works on a copy.
        if matches!(entry.kept.source, PluginSource::Repository(_)) {
            return;
        }
        // Anew too: its folders may be others.
        let (say, id) = (self.say.clone(), entry.kept.id.clone());
        let changed = move || drop(say.send(Told::Changed(id.clone())));
        // First without: the system allows a user only so many.
        entry.watcher = None;
        match watch::watch(folder, changed) {
            Ok(watcher) => entry.watcher = Some(watcher),
            Err(err) => {
                let (app, id) = (meta::APP_NAME, &entry.kept.id);
                Log::at(&self.host.folders.log(id)).note(&format!(
                    "Changes of its files go unseen: {err}. After one, run `{app} plugin restart {id}`"
                ));
            }
        }
    }

    /// The folder a plugin runs from.
    fn folder_of(&self, at: usize) -> PathBuf {
        let kept = &self.plugins[at].kept;
        match &kept.source {
            PluginSource::Folder(folder) => folder.clone(),
            PluginSource::Repository(_) => self.host.folders.copy_of(&kept.id),
        }
    }

    /// What a plugin asks for, on this computer.
    fn asks_for(&self, at: usize) -> Option<PluginAccess> {
        let asked = &self.plugins[at].manifest.as_ref().ok()?.access;
        let unlimited = asked.unlimited || matches!(self.limits, Limits::Cannot(_));
        Some(PluginAccess { unlimited, ..asked.clone() })
    }

    /// Stops a plugin, and starts it if it is on and may run.
    fn start(&mut self, at: usize) {
        self.stop(at);
        self.tell_settings(at);
        self.tell_shown(at);
        let access = self.asks_for(at);
        let folder = self.folder_of(at);
        let entry = &mut self.plugins[at];
        entry.state = match (&entry.manifest, access) {
            _ if !entry.kept.enabled => PluginState::Off,
            (Ok(manifest), Some(access)) => {
                if entry.kept.allowed.as_ref().is_some_and(|allowed| covers(allowed, &access)) {
                    let projects = self.projects.as_ref().filter(|_| access.read_projects);
                    let plugin = crate::runner::Plugin {
                        manifest: manifest.clone(),
                        folder,
                        is_copy: matches!(entry.kept.source, PluginSource::Repository(_)),
                        access,
                        projects: projects.cloned().unwrap_or_default(),
                        settings: entry.settings.subscribe(),
                        shown: entry.shown.subscribe(),
                    };
                    self.runs += 1;
                    let (say, id, number) = (self.say.clone(), entry.kept.id.clone(), self.runs);
                    let after = self.leaving.remove(&id);
                    let tell = move |says| drop(say.send(Told::Run(id.clone(), number, says)));
                    entry.run = Some((number, Run::start(self.host.clone(), plugin, after, tell)));
                    PluginState::Starting
                } else {
                    PluginState::Asks
                }
            }
            (Err(wrong), _) => PluginState::Failed { message: wrong.clone() },
            (Ok(_), None) => unreachable!("one that can be read asks for something"),
        };
    }

    fn stop(&mut self, at: usize) {
        let entry = &mut self.plugins[at];
        self.showing.drop_questions(&entry.kept.id);
        entry.marks.clear();
        if let Some((_, run)) = entry.run.take() {
            self.leaving.insert(entry.kept.id.clone(), run.stop());
        }
    }

    fn save(&self) -> Result<(), Failure> {
        let kept = self.plugins.iter().map(|entry| entry.kept.clone()).collect();
        kept::save(&self.host.folders.list(), kept).map_err(|err| unsaved(&err))
    }

    fn publish(&mut self) {
        let home = access::home();
        let mut plugins: Vec<Plugin> =
            (0..self.plugins.len()).map(|at| self.told(at, home.as_deref())).collect();
        plugins.sort_by_cached_key(|plugin| plugin.about.name.to_lowercase());
        self.server.publish(protocol::Plugins {
            served: true,
            cannot_limit: match &self.limits {
                Limits::Cannot(why) => Some(why.clone()),
                Limits::Unknown | Limits::Can => None,
            },
            plugins,
            questions: self.showing.questions(),
        });
    }

    fn told(&self, at: usize, home: Option<&Path>) -> Plugin {
        let entry = &self.plugins[at];
        let access = self.asks_for(at).unwrap_or_default();
        let manifest = entry.manifest.as_ref().ok();
        Plugin {
            id: entry.kept.id.clone(),
            about: entry.about.clone(),
            source: entry.kept.source.clone(),
            // A change without a new version is not for users.
            update: entry
                .newer
                .as_ref()
                .map(|(_, version)| version.clone())
                .filter(|version| *version != entry.about.version),
            full_access: is_full(&access, home),
            access,
            enabled: entry.kept.enabled,
            state: entry.state.clone(),
            commands: manifest.map(|manifest| manifest.commands.clone()).unwrap_or_default(),
            settings: manifest
                .map(|manifest| self.settings.told(&entry.kept.id, &manifest.settings))
                .unwrap_or_default(),
            views: manifest.map(|manifest| manifest.views.clone()).unwrap_or_default(),
            marks: entry.marks.clone(),
        }
    }
}

/// Has a plugin do `call` where it can, else says why not.
fn give(giver: Result<Giver, Failure>, call: PluginCall, due: Due) {
    match giver {
        Ok(giver) => giver.give(Job { call, due }),
        Err(failure) => due.settle(Err(failure)),
    }
}

fn refused(why: String) -> Failure {
    Failure::new(ErrorCode::PluginRefused, why)
}

fn unsaved(err: &io::Error) -> Failure {
    Failure::new(ErrorCode::Internal, format!("Your plugins could not be saved: {err}"))
}

fn ignore_missing(err: io::Error) -> io::Result<()> {
    if err.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(err) }
}
