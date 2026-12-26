//! The part of floon that has the user's plugins: carries out what
//! interfaces ask about them, keeps them running, and tells how they are.

use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use engine::{Due, EngineHandle, PluginServer, ScreenSource};
use notify::RecommendedWatcher;
use protocol::{
    Answer, ErrorCode, Failure, Plugin, PluginAbout, PluginAccess, PluginAdded, PluginCall,
    PluginId, PluginRequest, PluginSource, PluginState, PluginValue,
};
use tokio::{
    sync::{
        Mutex,
        mpsc::{self, UnboundedReceiver, UnboundedSender},
        watch::Sender,
    },
    task::JoinHandle,
};

use crate::{
    Folders, Manifest,
    access::{self, covers, is_full},
    kept::{self, Kept},
    runner::{Host, Run},
    sandbox,
    settings::{self, Settings, Values},
    watch,
    work::{Giver, Job},
};

/// What plugins are run with.
#[derive(Debug)]
pub struct Options {
    pub folders: Folders,
    /// floon's own folders, hidden from plugins.
    pub hidden: Arc<[PathBuf]>,
    /// A program that calls [`run_helper`](crate::run_helper) first, such as
    /// floon itself.
    pub helper: PathBuf,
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
    Ok(Plugins(tokio::spawn(service.serve(told))))
}

/// What the plugins' own tasks tell.
enum Told {
    /// How the plugin of this run is.
    State(PluginId, u64, PluginState),
    /// Its files changed.
    Changed(PluginId),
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
    /// Runs that were stopped, and may not have ended yet.
    leaving: HashMap<PluginId, JoinHandle<()>>,
    limits: Limits,
    /// How many runs there were.
    runs: u64,
    say: UnboundedSender<Told>,
}

impl Service {
    async fn serve(mut self, mut told: UnboundedReceiver<Told>) {
        if !self.plugins.is_empty() {
            self.look_whether_limited().await;
            for at in 0..self.plugins.len() {
                self.start(at);
            }
            self.publish();
        }
        loop {
            tokio::select! {
                request = self.server.next() => match request {
                    Some((request, due)) => self.request(request, due).await,
                    // floon stops, and its plugins with it.
                    None => return,
                },
                Some(told) = told.recv() => self.hear(told),
            }
        }
    }

    async fn request(&mut self, request: PluginRequest, due: Due) {
        let outcome = match request {
            PluginRequest::Add { source } => self.add(source).await,
            PluginRequest::Allow { plugin, access } => self.allow(&plugin, access),
            PluginRequest::Enable { plugin, enabled } => self.enable(&plugin, enabled),
            PluginRequest::Restart { plugin } => self.restart(&plugin),
            PluginRequest::Remove { plugin } => self.remove(&plugin),
            PluginRequest::Set { plugin, setting, value } => self.set(&plugin, &setting, value),
            // Answered once the plugin did it.
            PluginRequest::Run { plugin, command, at } => {
                match self.runs_command(&plugin, &command) {
                    Ok(giver) => {
                        giver.give(Job { call: PluginCall::RunCommand { command, at }, due });
                    }
                    Err(failure) => due.settle(Err(failure)),
                }
                return;
            }
        };
        // How things are is told before the answer.
        self.publish();
        self.server.answer(due, outcome);
    }

    fn hear(&mut self, told: Told) {
        match told {
            Told::State(id, run, state) => {
                let entry = self.plugins.iter_mut().find(|entry| entry.kept.id == id);
                // One that was stopped may have had something left to say.
                if let Some(entry) =
                    entry.filter(|e| e.run.as_ref().is_some_and(|(r, _)| *r == run))
                {
                    entry.state = state;
                    self.publish();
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

    async fn add(&mut self, source: PluginSource) -> Result<Answer, Failure> {
        let PluginSource::Folder(folder) = source;
        let refused = |why: String| Failure::new(ErrorCode::PluginRefused, why);
        let folder =
            folder.canonicalize().ok().filter(|folder| folder.is_dir()).ok_or_else(|| {
                let why = format!("{} is not a folder", folder.display());
                Failure::new(ErrorCode::NotAFolder, why)
            })?;
        let manifest = Manifest::read(&folder).map_err(refused)?;
        let id = manifest.id;
        let source = PluginSource::Folder(folder);
        if let Ok(at) = self.find(&id) {
            if self.plugins[at].kept.source != source {
                let PluginSource::Folder(other) = &self.plugins[at].kept.source;
                let why = format!("There is a plugin {id} already, in {}", other.display());
                return Err(refused(why));
            }
            self.read_again(at);
            return Ok(Answer::PluginAdded(PluginAdded { plugin: id }));
        }
        self.look_whether_limited().await;
        self.take_in(Kept { id: id.clone(), source, enabled: true, allowed: None });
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

    /// Where to have `plugin` do its `command`, if that can be.
    fn runs_command(&self, id: &PluginId, command: &str) -> Result<Giver, Failure> {
        let entry = &self.plugins[self.find(id)?];
        let name = &entry.about.name;
        let refused =
            |why: &str| Err(Failure::new(ErrorCode::PluginRefused, format!("{name} {why}")));
        match (&entry.state, &entry.run) {
            (PluginState::Off, _) => refused("is turned off"),
            (PluginState::Asks, _) => refused("waits for you to allow what it asks for"),
            (PluginState::Failed { message }, _) => refused(&format!("does not run: {message}")),
            (state, Some((_, run))) if state.is_usable() => {
                let commands = entry.manifest.iter().flat_map(|manifest| &manifest.commands);
                if commands.into_iter().all(|known| known.id != command) {
                    let why = format!("{name} has no command {command}");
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
        if let Some(Err(why)) = value.as_ref().map(|value| settings::fits(known, value)) {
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

    fn remove(&mut self, id: &PluginId) -> Result<Answer, Failure> {
        let at = self.find(id)?;
        self.stop(at);
        self.plugins.remove(at);
        self.save()?;
        self.settings.forget(id).map_err(|err| unsaved(&err))?;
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
            let _ = std::fs::remove_file(log.with_extension("old.log"));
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
        let entry = &mut self.plugins[at];
        let PluginSource::Folder(folder) = &entry.kept.source;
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
        // Anew too: its folders may be others.
        let (say, id) = (self.say.clone(), entry.kept.id.clone());
        let changed = move || drop(say.send(Told::Changed(id.clone())));
        entry.watcher = watch::watch(folder, changed)
            .inspect_err(|err| tracing::warn!(%err, "changes of a plugin go unseen"))
            .ok();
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
        let access = self.asks_for(at);
        let entry = &mut self.plugins[at];
        entry.state = match (&entry.manifest, access) {
            _ if !entry.kept.enabled => PluginState::Off,
            (Ok(manifest), Some(access)) => {
                if entry.kept.allowed.as_ref().is_some_and(|allowed| covers(allowed, &access)) {
                    let PluginSource::Folder(folder) = &entry.kept.source;
                    let plugin = crate::runner::Plugin {
                        manifest: manifest.clone(),
                        folder: folder.clone(),
                        access,
                        settings: entry.settings.subscribe(),
                    };
                    self.runs += 1;
                    let (say, id, number) = (self.say.clone(), entry.kept.id.clone(), self.runs);
                    let after = self.leaving.remove(&id);
                    let tell = move |state| drop(say.send(Told::State(id.clone(), number, state)));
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
            full_access: is_full(&access, home),
            access,
            enabled: entry.kept.enabled,
            state: entry.state.clone(),
            commands: manifest.map(|manifest| manifest.commands.clone()).unwrap_or_default(),
            settings: manifest
                .map(|manifest| self.settings.told(&entry.kept.id, &manifest.settings))
                .unwrap_or_default(),
        }
    }
}

fn unsaved(err: &io::Error) -> Failure {
    Failure::new(ErrorCode::Internal, format!("Your plugins could not be saved: {err}"))
}

fn ignore_missing(err: io::Error) -> io::Result<()> {
    if err.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(err) }
}
