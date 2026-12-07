//! The session engine.
//!
//! The engine owns the [`Workspace`], the user interface's [`View`] of it
//! and one terminal per pane. User interfaces send [`Command`]s and receive
//! [`Event`]s; they read screens through the shared [`ScreenSource`]. The engine runs as a single task, so
//! all state changes are serialized without locks; anything that blocks
//! (reading `/proc`, `.git` and session files, saving) runs on
//! [`background`] workers, so input is never held up.
//!
//! The workspace is the source of truth: after every change the running
//! terminals are reconciled with the panes in it. This also restores all
//! terminals of a saved workspace on start.

mod agents;
mod background;
mod commands;
mod file_ops;
mod folders;
mod git;
mod git_requests;
mod history;
mod launch;
mod monitor;
mod processes;
mod screenshots;
mod search;
mod terminals;

use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use model::{PaneId, ProjectId, View, Workspace};
use protocol::{Activity, AgentSessions, Command, Event, PaneInput, ScreenSource};
use store::{Saved, StateError, StateStore};
use term::{GhosttyEmulator, GridSize, SpawnSpec, TerminalEvent, TerminalSession};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use crate::{
    background::{Done, Worker},
    folders::{FolderChannels, Folders},
    git_requests::{Finished, GitWork},
    history::History,
    monitor::{Monitor, Observation, Targets},
    processes::Processes,
    screenshots::Screenshots,
    search::Search,
    terminals::Terminals,
};

pub use file_ops::is_text;

/// How often agent states are updated.
const TICK: Duration = Duration::from_millis(250);

/// Every how many ticks programs, folders and branches are observed and
/// pending saves are written.
const OBSERVE_EVERY: u32 = 4;

/// Every how many observations the saved agent sessions are scanned again.
const SCAN_EVERY: u32 = 5;

/// Every how many ticks git is asked again about the repositories shown,
/// for changes in folders that are not watched.
const STATUS_EVERY: u32 = 20;

/// Size of a terminal until the user interface reports the real one.
const INITIAL_SIZE: GridSize = GridSize::new(80, 24);

/// Sends commands to a running engine.
#[derive(Debug, Clone)]
pub struct EngineHandle {
    commands: UnboundedSender<Command>,
}

impl EngineHandle {
    /// Sends a command. After the engine stopped, commands are dropped.
    pub fn send(&self, command: Command) {
        if self.commands.send(command).is_err() {
            tracing::debug!("command dropped: engine stopped");
        }
    }
}

/// A started engine and the channels to talk to it.
pub struct Started {
    pub handle: EngineHandle,
    pub events: UnboundedReceiver<Event>,
    pub screens: Arc<dyn ScreenSource>,
    /// The workspace at start, before the first [`Event::Model`].
    pub workspace: Arc<Workspace>,
    /// The view at start, before the first [`Event::Model`].
    pub view: Arc<View>,
}

impl std::fmt::Debug for Started {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Started").field("handle", &self.handle).finish_non_exhaustive()
    }
}

/// Starts the engine on the current Tokio runtime.
///
/// `saved` is the restored state (or a fresh one); `store` persists
/// changes. A workspace without projects gets one for `cwd`.
#[must_use]
pub fn start(saved: Saved, store: Option<StateStore>, cwd: &Path) -> Started {
    let Saved { mut workspace, mut view } = saved;
    if workspace.projects.is_empty() {
        let project = workspace.add_project(None, cwd.to_owned());
        let _ = view.select_project(&workspace, project);
    }
    let (commands_tx, commands) = mpsc::unbounded_channel();
    let (events_tx, events) = mpsc::unbounded_channel();
    let (terminal_tx, terminal_events) = mpsc::unbounded_channel();
    let (observer, observations) = Worker::new("observe", Processes::default());
    let (scanner, scans) = Worker::new("scan sessions", History::default());
    let (writer, written) = Worker::new("save", ());
    let terminals = Arc::new(Terminals::default());
    let (folders, folder_channels) = Folders::new();
    let (search, indexed) = Search::new();
    let (git_work, git_finished) = GitWork::new();
    let (screenshots, screenshot_changes) = Screenshots::new();

    let mut engine = Engine {
        workspace: Arc::new(workspace),
        view: Arc::new(view),
        terminals: Arc::clone(&terminals),
        events: events_tx,
        terminal_events: terminal_tx,
        store,
        monitor: Monitor::default(),
        observer,
        scanner,
        writer,
        folders,
        search,
        git_work,
        screenshots,
        activity: Arc::default(),
        agent_sessions: Arc::default(),
        launches: HashMap::new(),
        failed: HashSet::new(),
        hidden: HashSet::new(),
        unstarted: VecDeque::new(),
        ticks: 0,
        // Written back once, so that a migrated or repaired state is
        // saved in the current format.
        unsaved: true,
        save_failing: false,
        shutting_down: false,
    };
    engine.reconcile();
    engine.show_terminals();
    let (workspace, view) = (Arc::clone(&engine.workspace), Arc::clone(&engine.view));
    let channels = Channels {
        commands,
        terminal_events,
        observations,
        scans,
        written,
        folders: folder_channels,
        indexed,
        git_finished,
        screenshot_changes,
    };
    tokio::spawn(engine.run(channels));

    Started {
        handle: EngineHandle { commands: commands_tx },
        events,
        screens: terminals,
        workspace,
        view,
    }
}

/// Everything the engine listens to.
struct Channels {
    commands: UnboundedReceiver<Command>,
    terminal_events: UnboundedReceiver<(PaneId, TerminalEvent)>,
    observations: UnboundedReceiver<Done<Processes, Observation>>,
    scans: UnboundedReceiver<Done<History, AgentSessions>>,
    written: UnboundedReceiver<Done<(), Result<(), StateError>>>,
    folders: FolderChannels,
    indexed: UnboundedReceiver<Arc<search::Index>>,
    git_finished: UnboundedReceiver<Finished>,
    screenshot_changes: UnboundedReceiver<PathBuf>,
}

struct Engine {
    workspace: Arc<Workspace>,
    view: Arc<View>,
    terminals: Arc<Terminals>,
    events: UnboundedSender<Event>,
    terminal_events: UnboundedSender<(PaneId, TerminalEvent)>,
    store: Option<StateStore>,
    monitor: Monitor,
    observer: Worker<Processes, Observation>,
    scanner: Worker<History, AgentSessions>,
    writer: Worker<(), Result<(), StateError>>,
    /// Folders shown in file browsers.
    folders: Folders,
    /// Finds files in them by name.
    search: Search,
    /// Git operations running, and fetches.
    git_work: GitWork,
    /// Screenshots taken lately, once a user interface asks for them.
    screenshots: Screenshots,
    activity: Arc<Activity>,
    agent_sessions: Arc<AgentSessions>,
    /// Commands to type into new shells once they show their prompt.
    launches: HashMap<PaneId, String>,
    /// Panes whose terminal could not start; not tried again.
    failed: HashSet<PaneId>,
    /// Terminals told that no one sees them: they take snapshots of
    /// their screen less often.
    hidden: HashSet<PaneId>,
    /// Panes of tabs not shown whose terminal starts soon, one at a time
    /// between other work: the window shows without waiting for them.
    unstarted: VecDeque<PaneId>,
    ticks: u32,
    /// The workspace or view changed since the last save started.
    unsaved: bool,
    /// The last save failed; told once.
    save_failing: bool,
    shutting_down: bool,
}

impl Engine {
    async fn run(mut self, mut channels: Channels) {
        let mut tick = tokio::time::interval(TICK);
        self.scan();
        loop {
            tokio::select! {
                command = channels.commands.recv() => match command {
                    Some(Command::Shutdown) | None => break,
                    Some(command) => self.execute(command),
                },
                Some((pane, event)) = channels.terminal_events.recv() => {
                    self.on_terminal_event(pane, event);
                }
                Some(done) = channels.observations.recv() => {
                    if let Some(observation) = self.observer.finish(done) {
                        self.on_observation(observation);
                    }
                }
                Some(done) = channels.scans.recv() => {
                    if let Some(sessions) = self.scanner.finish(done) {
                        self.on_scan(sessions);
                    }
                }
                Some(done) = channels.written.recv() => {
                    let written = self.writer.finish(done);
                    self.on_written(written);
                }
                Some(listed) = channels.folders.listed.recv() => {
                    let path = listed.0.clone();
                    if let Some(folder) = self.folders.listed(listed) {
                        self.emit(Event::Folder { path, folder });
                    }
                }
                Some(statused) = channels.folders.statused.recv() => {
                    let path = statused.0.clone();
                    if let Some(status) = self.folders.statused(statused) {
                        self.emit(Event::GitStatus { path, status });
                    }
                }
                Some(path) = channels.folders.changed.recv() => {
                    self.search.changed(&path);
                    self.folders.changed(&path);
                }
                Some(index) = channels.indexed.recv() => self.search.indexed(index, &self.events),
                Some(finished) = channels.git_finished.recv() => self.on_git_finished(finished),
                Some(path) = channels.screenshot_changes.recv() => {
                    let list = self.screenshots.changed(path, Instant::now());
                    self.publish_screenshots(list);
                }
                _ = tick.tick() => self.on_tick(),
                () = std::future::ready(()), if !self.unstarted.is_empty() => self.start_next(),
            }
        }
        // Jobs still running are waited for, so the last state is written.
        if let Some(observation) = self.observer.settle(&mut channels.observations).await {
            self.on_observation(observation);
        }
        let written = self.writer.settle(&mut channels.written).await;
        self.on_written(written);
        self.shutdown();
    }

    fn publish_screenshots(&self, list: Option<Arc<Vec<protocol::Screenshot>>>) {
        if let Some(screenshots) = list {
            self.emit(Event::Screenshots { screenshots });
        }
    }

    /// Takes the end of a save. A failure is told once, not at every
    /// retry, until a save works again.
    fn on_written(&mut self, written: Option<Result<(), StateError>>) {
        match written {
            Some(Err(err)) => {
                self.unsaved = true;
                if !self.save_failing {
                    self.save_failing = true;
                    tracing::error!(%err, "could not save the workspace");
                    let message = format!("Could not save the workspace: {err}");
                    self.emit(Event::Error { message });
                }
            }
            Some(Ok(())) => self.save_failing = false,
            None => {}
        }
    }

    fn on_tick(&mut self) {
        self.ticks = self.ticks.wrapping_add(1);
        if self.ticks.is_multiple_of(STATUS_EVERY) {
            self.folders.refresh_statuses();
        }
        self.folders.flush();
        let screenshots = self.screenshots.settle(Instant::now());
        self.publish_screenshots(screenshots);
        if self.ticks.is_multiple_of(OBSERVE_EVERY) {
            self.observe();
            self.save();
            self.fetch_in_background();
        }
        if self.ticks.is_multiple_of(OBSERVE_EVERY * SCAN_EVERY) {
            self.scan();
        }
        self.publish_activity();
    }

    fn execute(&mut self, command: Command) {
        let new_folder =
            matches!(command, Command::CreateProject { .. } | Command::SetProjectRoot { .. });
        match command {
            Command::SetProjectRoot { root, .. } if !root.is_dir() => {
                let message = format!("{} is not a folder", root.display());
                self.emit(Event::Error { message });
                return;
            }
            Command::Pane { pane, input } => self.send_to_pane(pane, input),
            Command::CreateTab { project, launch: Some(launch), cwd } => {
                self.launch(project, &launch, cwd);
            }
            Command::SplitPane { pane, axis, launch: Some(launch) } => {
                self.launch_split(pane, axis, &launch);
            }
            Command::WatchFolders { folders } => self.folders.watch(folders),
            Command::File(op) => self.file_op(op),
            Command::FindFiles { roots, query } => self.search.find(roots, query, &self.events),
            Command::Git(request) => self.git(request),
            Command::WatchScreenshots { folder } => self.screenshots.watch(folder),
            Command::DismissScreenshot { path } => {
                let list = self.screenshots.dismiss(&path);
                self.publish_screenshots(list);
            }
            Command::ClearScreenshots => {
                let list = self.screenshots.clear();
                self.publish_screenshots(list);
            }
            command => {
                let (mut workspace, mut view) = self.model();
                match commands::apply(&mut workspace, &mut view, command) {
                    Ok(()) => self.replace(workspace, view),
                    Err(err) => self.emit(Event::Error { message: err.to_string() }),
                }
            }
        }
        if new_folder {
            self.scan();
            // Its branch, and whether the folder exists, show at once.
            self.observe();
        }
    }

    fn send_to_pane(&mut self, pane: PaneId, input: PaneInput) {
        let Some(terminal) = self.terminals.get(pane) else { return };
        // Whatever the user does makes the program react: echo typing,
        // redraw after a resize or a click. That is not the agent working.
        self.monitor.turns.input(pane, Instant::now());
        let result = match input {
            PaneInput::Key(key) => terminal.send_key(key),
            PaneInput::Mouse(mouse) => terminal.send_mouse(mouse),
            PaneInput::Paste(text) => terminal.paste(text),
            PaneInput::Resize(size) => terminal.resize(size),
            PaneInput::Scroll(scroll) => terminal.scroll(scroll),
        };
        if let Err(err) = result {
            tracing::debug!(%pane, %err, "pane input dropped");
        }
    }

    fn on_terminal_event(&mut self, pane: PaneId, event: TerminalEvent) {
        match event {
            TerminalEvent::ScreenChanged { output } => {
                // Only the program draws its prompt; a resize or a key
                // changes the screen too.
                if output {
                    self.type_launch(pane);
                    self.monitor.turns.output(pane, Instant::now());
                }
                // No one sees a hidden terminal's screen; the user
                // interface would only wake up for nothing.
                if !self.hidden.contains(&pane) {
                    self.emit(Event::Screen { pane });
                }
            }
            TerminalEvent::Status(status) => {
                // The agent's own word: shown at once, not at the next tick.
                self.monitor.turns.report(pane, status);
                self.publish_activity();
            }
            TerminalEvent::Exited { code } => {
                tracing::info!(%pane, code, "terminal exited");
                self.terminals.remove(pane);
                self.monitor.forget(pane);
                self.launches.remove(&pane);
                // A pane whose program ended is closed, like in other multiplexers.
                if !self.shutting_down && self.workspace.find_pane(pane).is_some() {
                    let (mut workspace, view) = self.model();
                    if workspace.remove_pane(pane).is_ok() {
                        self.replace(workspace, view);
                    }
                }
            }
        }
    }

    /// Copies of the workspace and view, to change.
    fn model(&self) -> (Workspace, View) {
        ((*self.workspace).clone(), (*self.view).clone())
    }

    /// Takes a changed workspace and view: the view follows what went
    /// away, terminals start and stop to match, and the user interface
    /// learns what changed. Every change of the model goes through here.
    fn replace(&mut self, workspace: Workspace, mut view: View) {
        view.follow(&self.workspace, &workspace);
        let workspace_changed = workspace != *self.workspace;
        if !workspace_changed && view == *self.view {
            return;
        }
        if workspace_changed {
            self.workspace = Arc::new(workspace);
            self.reconcile();
        }
        self.view = Arc::new(view);
        self.show_terminals();
        self.unsaved = true;
        self.emit(Event::Model {
            workspace: Arc::clone(&self.workspace),
            view: Arc::clone(&self.view),
        });
        if workspace_changed {
            // Closed panes leave the activity right away.
            self.publish_activity();
        }
    }

    /// Starts terminals for new panes and stops those of removed panes.
    fn reconcile(&mut self) {
        let wanted: Vec<_> =
            self.workspace.panes().map(|pane| (pane.id, pane.cwd.clone())).collect();
        self.failed.retain(|pane| wanted.iter().any(|(id, _)| id == pane));
        // A command waits only for a terminal that exists or will.
        self.launches.retain(|pane, _| wanted.iter().any(|(id, _)| id == pane));
        for pane in self.terminals.ids() {
            if !wanted.iter().any(|(id, _)| *id == pane) {
                self.stop(pane);
            }
        }
        if self.shutting_down {
            return;
        }
        let shown = self.shown_panes();
        self.unstarted.retain(|pane| wanted.iter().any(|(id, _)| id == pane));
        for (pane, cwd) in wanted {
            if self.terminals.get(pane).is_some() || self.failed.contains(&pane) {
                continue;
            }
            if shown.contains(&pane) {
                self.unstarted.retain(|unstarted| *unstarted != pane);
                self.spawn(pane, &cwd);
            } else if !self.unstarted.contains(&pane) {
                self.unstarted.push_back(pane);
            }
        }
    }

    fn spawn(&mut self, pane: PaneId, cwd: &Path) {
        let spec = SpawnSpec { cwd: existing_dir(cwd), ..SpawnSpec::shell() };
        let events = self.terminal_events.clone();
        let sink = Box::new(move |event| {
            let _ = events.send((pane, event));
        });
        match TerminalSession::spawn(&spec, INITIAL_SIZE, GhosttyEmulator::factory(), sink) {
            Ok(handle) => self.terminals.insert(pane, handle),
            Err(err) => {
                tracing::error!(%pane, %err, "could not start terminal");
                self.failed.insert(pane);
                self.launches.remove(&pane);
                self.emit(Event::Error { message: format!("Could not start a terminal: {err}") });
            }
        }
    }

    /// The panes on display: those of the tab shown.
    fn shown_panes(&self) -> HashSet<PaneId> {
        self.view
            .active_tab(&self.workspace)
            .map(|tab| tab.panes.iter().map(|pane| pane.id).collect())
            .unwrap_or_default()
    }

    /// Starts the next terminal waiting to.
    fn start_next(&mut self) {
        let Some(pane) = self.unstarted.pop_front() else { return };
        if self.shutting_down || self.terminals.get(pane).is_some() {
            return;
        }
        if let Some(cwd) = self.workspace.find_pane(pane).map(|(_, _, pane)| pane.cwd.clone()) {
            self.spawn(pane, &cwd);
            self.show_terminals();
        }
    }

    /// Tells the terminals whether they are on display: those of the tab
    /// shown. New ones start shown. A shown pane whose terminal waits to
    /// start starts now.
    fn show_terminals(&mut self) {
        let shown = self.shown_panes();
        let waiting: Vec<PaneId> =
            self.unstarted.iter().copied().filter(|pane| shown.contains(pane)).collect();
        for pane in waiting {
            self.unstarted.retain(|unstarted| *unstarted != pane);
            if let Some(cwd) = self.workspace.find_pane(pane).map(|(_, _, pane)| pane.cwd.clone()) {
                self.spawn(pane, &cwd);
            }
        }
        let handles = self.terminals.handles();
        self.hidden.retain(|pane| handles.iter().any(|(id, _)| id == pane));
        for (pane, terminal) in handles {
            let hide = !shown.contains(&pane);
            if hide != self.hidden.contains(&pane) {
                if let Err(err) = terminal.set_shown(!hide) {
                    tracing::debug!(%pane, %err, "terminal gone");
                }
                if hide {
                    self.hidden.insert(pane);
                } else {
                    self.hidden.remove(&pane);
                }
            }
        }
    }

    fn stop(&self, pane: PaneId) {
        if let Some(terminal) = self.terminals.remove(pane)
            && let Err(err) = terminal.kill()
        {
            tracing::debug!(%pane, %err, "could not stop terminal");
        }
    }

    /// Observes programs, folders and branches in the background.
    fn observe(&mut self) {
        let targets = Targets::of(&self.workspace, &self.terminals);
        self.observer.start(move |processes| monitor::observe(processes, &targets));
    }

    fn on_observation(&mut self, observation: Observation) {
        let cwds = self.monitor.update(observation);
        let (mut workspace, view) = self.model();
        let mut moved = false;
        for (pane, cwd) in &cwds {
            moved |= workspace.set_pane_cwd(*pane, cwd).unwrap_or(false);
        }
        if moved {
            self.replace(workspace, view);
        }
    }

    /// Combines the last observation with current agent states; emits it
    /// if it changed.
    fn publish_activity(&mut self) {
        let activity = self.monitor.activity(
            &self.workspace,
            &self.agent_sessions,
            &self.terminals,
            Instant::now(),
        );
        if activity != *self.activity {
            self.activity = Arc::new(activity);
            self.emit(Event::Activity { activity: Arc::clone(&self.activity) });
        }
    }

    /// Scans the saved agent sessions in the background: those of each
    /// project's root, and of the folders its terminals are in.
    fn scan(&mut self) {
        let projects: Vec<(ProjectId, Vec<PathBuf>)> = self
            .workspace
            .projects
            .iter()
            .map(|project| {
                let mut folders = vec![project.root.clone()];
                for pane in project.tabs.iter().flat_map(|tab| &tab.panes) {
                    if !folders.contains(&pane.cwd) {
                        folders.push(pane.cwd.clone());
                    }
                }
                (project.id, folders)
            })
            .collect();
        self.scanner.start(move |history| AgentSessions {
            installed: agents::installed(),
            projects: history.scan(&projects),
        });
    }

    fn on_scan(&mut self, sessions: AgentSessions) {
        if sessions != *self.agent_sessions {
            self.agent_sessions = Arc::new(sessions);
            self.emit(Event::Sessions { sessions: Arc::clone(&self.agent_sessions) });
        }
    }

    /// Saves the workspace and view in the background, if they changed.
    fn save(&mut self) {
        let Some(store) = self.store.clone().filter(|_| self.unsaved) else { return };
        let (workspace, view) = (Arc::clone(&self.workspace), Arc::clone(&self.view));
        if self.writer.start(move |()| store.save(&workspace, &view)) {
            self.unsaved = false;
        }
    }

    fn shutdown(&mut self) {
        self.shutting_down = true;
        // Record the latest folders before the shells go away.
        let targets = Targets::of(&self.workspace, &self.terminals);
        if let Some(observation) =
            self.observer.run_here(|processes| monitor::observe(processes, &targets))
        {
            self.on_observation(observation);
        }
        if self.unsaved
            && let Some(store) = &self.store
            && let Err(err) = store.save(&self.workspace, &self.view)
        {
            tracing::error!(%err, "could not save the workspace");
        }
        for pane in self.terminals.ids() {
            self.stop(pane);
        }
        self.emit(Event::ShutdownComplete);
    }

    fn emit(&self, event: Event) {
        let _ = self.events.send(event);
    }
}

/// `dir` if it still exists, otherwise the home directory.
fn existing_dir(dir: &Path) -> Option<PathBuf> {
    if dir.is_dir() { Some(dir.to_owned()) } else { std::env::home_dir() }
}
