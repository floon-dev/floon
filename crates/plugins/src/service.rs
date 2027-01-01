//! The part of floon that has the user's plugins: carries out what
//! interfaces ask about them, keeps them running, and tells how they are.

mod fetched;

use std::{
    collections::{BTreeSet, HashMap},
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use engine::{Due, EngineHandle, ForPlugins, PluginServer, ScreenSource};
use notify::RecommendedWatcher;
use protocol::{
    AccountFetch, AccountRequest, Answer, ErrorCode, Failure, Plugin, PluginAbout, PluginAccess,
    PluginAdded, PluginCall, PluginCommand, PluginContent, PluginId, PluginLog, PluginMark,
    PluginRequest, PluginSource, PluginState, PluginValue, PluginView, PluginViewIn, ShownView,
    UiRequest,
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

use fetched::{Fetching, ForList, Listing, Looked};

use crate::{
    Folders, Manifest,
    access::{self, covers, is_full},
    accounts::{Accounts, Request},
    copies::{self, Copy},
    fit,
    kept::{self, Kept},
    list::List,
    log::{self, Log},
    runner::{Host, Run, Says},
    sandbox,
    settings::{self, Settings, Values},
    showing::{Notices, Showing, Waits},
    skill::Skill,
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
    /// The address of the public list of plugins.
    pub list: String,
    /// Hears of each plugin of that list the user adds.
    pub on_listed_added: OnAdded,
}

/// What is told of a plugin that was added.
pub struct OnAdded(Box<dyn Fn(&PluginId) + Send + Sync>);

impl OnAdded {
    pub fn new(hear: impl Fn(&PluginId) + Send + Sync + 'static) -> Self {
        Self(Box::new(hear))
    }
}

impl std::fmt::Debug for OnAdded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OnAdded")
    }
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
    let list = List::load(&host.folders, &options.list);
    let mut service = Service {
        host,
        list,
        list_from: options.list,
        on_listed_added: options.on_listed_added,
        list_looked: None,
        waiting: Vec::new(),
        server: engine.serve_plugins(),
        plugins: Vec::new(),
        agents: kept.agents,
        skill: Skill::new(engine::skill_folders),
        settings,
        showing: Showing::default(),
        accounts: Accounts::new(),
        projects: None,
        leaving: HashMap::new(),
        limits: Limits::Unknown,
        runs: 0,
        say,
    };
    // Known to whoever asks from the start; they run a moment later.
    for kept in kept.plugins {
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
    Looked { found: Vec<(PluginId, Looked)>, list: Option<Listing>, due: Option<Due> },
    /// What the public list is now.
    List(Listing),
}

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
    /// Whether the user's agents are told of them, where the user chose it:
    /// they are without.
    agents: Option<bool>,
    skill: Skill,
    settings: Settings,
    showing: Showing,
    accounts: Accounts,
    /// The public list, once it was fetched, and where it is.
    list: Option<List>,
    list_from: String,
    on_listed_added: OnAdded,
    /// When floon last began to look whether it is another one.
    list_looked: Option<Instant>,
    /// What waits for the list as it is now.
    waiting: Vec<(ForList, Due)>,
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
                    Some(ForPlugins::Account(plugin, AccountRequest::Fetch(fetch), due)) => {
                        self.fetch_as_the_user(&plugin, fetch, due);
                    }
                    Some(ForPlugins::Shown(views)) => {
                        for (at, content) in self.showing.set_views(views) {
                            self.server.show(at, content);
                        }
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
            PluginRequest::Search { text } => return self.search(text, due).await,
            PluginRequest::Add { source: PluginSource::Folder(folder), allow } => {
                self.add(&folder, allow.as_ref()).await
            }
            PluginRequest::Add { source: PluginSource::Listed(id), allow } => {
                return self.add_listed(id, allow, due);
            }
            // Answered once it is here.
            PluginRequest::Add { source, allow } => {
                let from = self.repository_at(&source);
                return self.fetch_from(from, Fetching::New(source, allow), due);
            }
            PluginRequest::Update { plugin } => return self.update(plugin, due),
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
            PluginRequest::Run { plugin, command, at, texts } => {
                let known = |m: &Manifest| m.commands.iter().any(|known| known.id == command);
                let giver = self.giver(&plugin, known, &format!("command {command}"));
                let texts = fit::texts(texts, self.takes(&plugin, &command));
                let call = texts.map(|texts| PluginCall::RunCommand { command, at, texts });
                return give(giver, call, due);
            }
            PluginRequest::Act { at, action, text, before } => {
                let PluginViewIn { view, project, apart } = at;
                let PluginView { plugin, view } = view;
                let known = |m: &Manifest| m.views.iter().any(|known| known.id == view);
                let giver = self.giver(&plugin, known, &format!("view {view}"));
                let apart = apart.filter(|_| self.tells_apart(&plugin));
                let typed = |text: Option<String>| text.map(fit::typed).transpose();
                let call = typed(text).and_then(|text| {
                    let before = typed(before)?;
                    Ok(PluginCall::Act { view, project, apart, action, text, before })
                });
                return give(giver, call, due);
            }
            PluginRequest::Answer { question, values } => {
                self.showing.answer(question, values).map(|(waits, answered)| {
                    match waits {
                        Waits::Asked(due) => {
                            self.server.answer(due, Ok(Answer::PluginAnswered(answered)));
                        }
                        Waits::Change(change, due) if answered.confirmed => {
                            self.accounts.fetch(*change, |outcome| due.settle(outcome));
                        }
                        Waits::Change(_, due) => due.fail(ErrorCode::Declined, "You said no"),
                    }
                    Answer::Done
                })
            }
            PluginRequest::TellAgents { tell } => {
                self.agents = Some(tell);
                if !tell {
                    self.skill.turn_off();
                }
                self.save().map(|()| Answer::Done)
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
            Told::List(listing) => {
                if let Err(why) = self.take_list(listing) {
                    tracing::info!(%why, "no look for another list");
                }
            }
            Told::Looked { found, list, due } => {
                let mut outcome = list.map_or(Ok(()), |list| self.take_list(list));
                for (id, looked) in found {
                    // It may have been removed by now.
                    let Ok(at) = self.find(&id) else { continue };
                    match looked {
                        Ok(Some(newer)) => self.plugins[at].newer = Some(newer),
                        Ok(None) => {}
                        Err(why) => {
                            tracing::info!(plugin = %id, %why, "no look for a newer version");
                            outcome = Err(why);
                        }
                    }
                }
                self.publish();
                if let Some(due) = due {
                    self.server.answer(due, outcome.map(|()| Answer::Done).map_err(refused));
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
                        self.showing.forget(&id);
                        for ShownView { view, project, apart } in self.showing.views_of(&id) {
                            let view = PluginView { plugin: id.clone(), view };
                            let failed = PluginContent::Failed(why.clone());
                            self.server.show(PluginViewIn { view, project, apart }, failed);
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

    /// Allows the plugin at `at`, which was just taken in, what it asks for
    /// if the user agreed to that; returns `at`.
    fn agreed(&mut self, at: usize, to: Option<&PluginAccess>) -> usize {
        let asked = self.asks_for(at);
        self.plugins[at].kept.allowed =
            asked.filter(|asked| to.is_some_and(|agreed| covers(agreed, asked)));
        at
    }

    async fn add(
        &mut self,
        folder: &Path,
        allow: Option<&PluginAccess>,
    ) -> Result<Answer, Failure> {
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
        let at = self.agreed(self.plugins.len() - 1, allow);
        self.start(at);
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

    /// Where a plugin that runs is, among all. One that was stopped may have
    /// had something left to say.
    fn running(&self, id: &PluginId) -> Option<usize> {
        self.find(id).ok().filter(|at| self.plugins[*at].run.is_some())
    }

    /// Makes a plugin's request with the user's sign-in; asks them first
    /// where it changes something.
    fn fetch_as_the_user(&mut self, id: &PluginId, fetch: AccountFetch, due: Due) {
        let manifest = self.running(id).and_then(|at| self.plugins[at].manifest.as_ref().ok());
        let accounts = manifest.map_or(&[][..], |manifest| &manifest.access.accounts);
        let request = match Request::of(fetch, accounts) {
            Ok(request) => request,
            Err(why) => return due.fail(ErrorCode::PluginRefused, why),
        };
        if request.fetch.only_reads() {
            return self.accounts.fetch(request, |outcome| due.settle(outcome));
        }
        match fit::question(request.question()) {
            Ok(question) => {
                self.showing.ask(id, question, Waits::Change(Box::new(request), due));
                self.publish();
            }
            Err(why) => due.fail(ErrorCode::PluginRefused, why),
        }
    }

    /// Does what a plugin wants to show or ask.
    fn ui(&mut self, id: &PluginId, request: UiRequest, due: Due) {
        let Some(at) = self.running(id) else {
            return due.fail(ErrorCode::PluginRefused, "It does not run");
        };
        let tells_apart = self.tells_apart(id);
        let entry = &mut self.plugins[at];
        let outcome = match request {
            UiRequest::Show { view, project, apart, content } => {
                let mut views = entry.manifest.iter().flat_map(|manifest| &manifest.views);
                if views.all(|known| known.id != view) {
                    let why = format!("There is no view {view} in plugin.toml");
                    Err(Failure::new(ErrorCode::NotFound, why))
                } else {
                    fit::content(content).map_err(refused).map(|content| {
                        let view = PluginView { plugin: id.clone(), view };
                        let at = PluginViewIn { view, project, apart };
                        if tells_apart {
                            return self.server.show(at, content);
                        }
                        for at in self.showing.share(&at, content.clone()) {
                            self.server.show(at, content.clone());
                        }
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
                    self.showing.ask(id, question, Waits::Asked(due));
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

    /// Whether a plugin can show a view to one who looks at it on their own.
    /// `floon`, which is imported, can; a program of another kind is not
    /// asked to know about it.
    fn tells_apart(&self, id: &PluginId) -> bool {
        let entry = self.plugins.iter().find(|entry| entry.kept.id == *id);
        entry.and_then(|entry| entry.manifest.as_ref().ok()).is_some_and(Manifest::is_script)
    }

    /// Has a plugin's program told which of its views show, if that changed.
    fn tell_shown(&self, at: usize) {
        let entry = &self.plugins[at];
        let mut views = self.showing.views_of(&entry.kept.id);
        if !self.tells_apart(&entry.kept.id) {
            for view in &mut views {
                view.apart = None;
            }
            views.dedup();
        }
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

    /// How many texts a command takes; none that is not known, which is said
    /// elsewhere.
    fn takes(&self, plugin: &PluginId, command: &str) -> (usize, usize) {
        let entry = self.plugins.iter().find(|entry| entry.kept.id == *plugin);
        let manifest = entry.and_then(|entry| entry.manifest.as_ref().ok());
        let known = manifest.and_then(|m| m.commands.iter().find(|known| known.id == command));
        known.map_or((0, usize::MAX), PluginCommand::takes_from_to)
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
        if entry.kept.source.is_fetched() {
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
            PluginSource::Repository(_) | PluginSource::Listed(_) => {
                self.host.folders.copy_of(&kept.id)
            }
        }
    }

    /// What a plugin asks for, on this computer.
    fn asks_for(&self, at: usize) -> Option<PluginAccess> {
        let asked = &self.plugins[at].manifest.as_ref().ok()?.access;
        Some(self.on_this_computer(asked))
    }

    fn on_this_computer(&self, asked: &PluginAccess) -> PluginAccess {
        let unlimited = asked.unlimited || matches!(self.limits, Limits::Cannot(_));
        PluginAccess { unlimited, ..asked.clone() }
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
                        is_copy: entry.kept.source.is_fetched(),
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
        let plugins = self.plugins.iter().map(|entry| entry.kept.clone()).collect();
        let list = kept::List { plugins, agents: self.agents };
        kept::save(&self.host.folders.list(), &list).map_err(|err| unsaved(&err))
    }

    fn publish(&mut self) {
        let home = access::home();
        let mut plugins: Vec<Plugin> =
            (0..self.plugins.len()).map(|at| self.told(at, home.as_deref())).collect();
        plugins.sort_by_cached_key(|plugin| plugin.about.name.to_lowercase());
        self.skill.follow(self.agents, &plugins);
        self.server.publish(protocol::Plugins {
            served: true,
            cannot_limit: match &self.limits {
                Limits::Cannot(why) => Some(why.clone()),
                Limits::Unknown | Limits::Can => None,
            },
            plugins,
            list: self.list.as_ref().map(|list| list.commit.clone()),
            questions: self.showing.questions(),
            agents: self.agents.unwrap_or(true),
        });
    }

    fn told(&self, at: usize, home: Option<&Path>) -> Plugin {
        let entry = &self.plugins[at];
        let access = self.asks_for(at).unwrap_or_default();
        let manifest = entry.manifest.as_ref().ok();
        // Of one that is listed, the version that is.
        let listed = match &entry.kept.source {
            PluginSource::Listed(id) => self.list.as_ref().and_then(|list| list.find(id)),
            _ => None,
        };
        let listed = listed.filter(|listed| entry.kept.commit.as_ref() != Some(&listed.commit));
        let newer = entry.newer.as_ref().map(|(_, version)| version);
        let newer = newer.or(listed.map(|listed| &listed.about.version));
        Plugin {
            id: entry.kept.id.clone(),
            about: entry.about.clone(),
            source: entry.kept.source.clone(),
            // A change without a new version is not for users.
            update: newer.filter(|version| **version != entry.about.version).cloned(),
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
fn give(giver: Result<Giver, Failure>, call: Result<PluginCall, String>, due: Due) {
    match giver.and_then(|giver| Ok((giver, call.map_err(refused)?))) {
        Ok((giver, call)) => giver.give(Job { call, due }),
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
