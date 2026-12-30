//! The session engine.
//!
//! The engine owns the [`Workspace`], each connected user interface's
//! [`View`] of it and one terminal per pane. User interfaces connect as
//! [`Client`]s, send [`Command`]s and receive [`Event`]s; the answers to a
//! request reach the client that asked. floon's own interface reads screens
//! through the shared [`ScreenSource`]. The engine runs as a single task, so
//! all state changes are serialized without locks; anything that blocks
//! (reading `/proc`, `.git` and session files, saving) runs on
//! [`background`] workers, so input is never held up.
//!
//! The workspace is the source of truth: after every change the running
//! terminals are reconciled with the panes in it. This also restores all
//! terminals of a saved workspace on start.

mod agent_input;
mod agents;
mod attachments;

/// The files a paired device's prompt brings at most.
pub use attachments::LIMITS as ATTACHMENT_LIMITS;
mod attention;
mod background;
mod calls;
mod child;
mod clients;
mod commands;
mod conversations;
mod databases;
mod disk;
mod due;
mod file_lock;
mod file_ops;
mod folders;
mod git;
mod git_requests;
mod history;
mod launch;
mod models;
mod monitor;
mod parts;
mod plugin_views;
mod presence;
mod processes;
mod project_folders;
mod prompts;
mod screenshots;
mod search;
mod sharing;
mod syncing;
mod table_edits;
mod terminals;
#[cfg(feature = "testing")]
pub mod testing;
mod waiting;
mod wire;
mod work;

use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use model::{PaneId, PluginView, ProjectId, SessionRef, Tab, View, Workspace};
use protocol::{
    Activity, AgentActivity, AgentSessions, Answer, Command, DeviceRequest, Devices, ErrorCode,
    Event, Failure, Opened, PaneInput, Plugins, RequestId, SyncState, UpdateRequest, Updates,
    VisitRequest, Visits,
};
use store::{Saved, StateError, StateStore};
use term::{GhosttyEmulator, GridSize, SpawnSpec, TerminalEvent, TerminalSession};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

pub use crate::clients::{ClientId, ClientOptions, EngineHandle, OfPlugin};
use crate::{
    attention::Tracker,
    background::{Done, Worker},
    clients::{Clients, Incoming},
    commands::Made,
    conversations::{Conversations, Readers, Reading, Wants},
    folders::{FolderChannels, Folders},
    git_requests::{Finished, GitWork},
    history::History,
    monitor::{Monitor, Observation, Targets},
    parts::Desk,
    plugin_views::PluginViews,
    presence::Presence,
    processes::Processes,
    project_folders::ProjectFolders,
    screenshots::Screenshots,
    search::Search,
    sharing::Sharing,
    syncing::Syncer,
    table_edits::{Submitted, TableEdits},
    terminals::Terminals,
};
pub use client::{Client, Connection, ScreenSource};

pub use agents::{SkillFolders, skill_folders};
pub use due::Due;
pub use folders::expand_home;
pub use git::{copy_repository, newest_commit, pushed, sign_in};
pub use parts::{
    DeviceServer, ForPlugins, PartServer, PluginServer, ScreensInto, UpdateServer, VisitServer,
};
pub use syncing::SyncOptions;
pub use wire::{OutgoingLine, WindowPlace, WireClient};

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

/// A started engine: floon's own interface connected to it, and how to
/// connect others.
pub struct Started {
    pub handle: EngineHandle,
    /// floon's own interface, whose view is saved. Its first event is its
    /// [`Event::Model`].
    pub client: Client,
    pub screens: Arc<dyn ScreenSource>,
    /// The screens of others' sessions joined, those watched.
    pub visited: Arc<dyn ScreenSource>,
}

impl std::fmt::Debug for Started {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Started").field("client", &self.client).finish_non_exhaustive()
    }
}

/// What the engine does beyond its workspace.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Where and as whom agent sessions sync; without, none does.
    pub sync: Option<SyncOptions>,
    /// The file that keeps the database connections saved for projects;
    /// without, they are kept until floon quits.
    pub databases: Option<PathBuf>,
    /// What tokens cost, for `agent.read_work`; without, none is priced.
    pub prices: Option<prices::Prices>,
}

/// Starts the engine on the current Tokio runtime, with nothing beyond
/// its workspace; see [`start_with`].
#[must_use]
pub fn start(saved: Saved, store: Option<StateStore>, cwd: &Path) -> Started {
    start_with(saved, store, cwd, Options::default())
}

/// Starts the engine on the current Tokio runtime.
///
/// `saved` is the restored state (or a fresh one); `store` persists
/// changes. A workspace without projects gets one for `cwd`.
#[must_use]
pub fn start_with(
    saved: Saved,
    store: Option<StateStore>,
    cwd: &Path,
    options: Options,
) -> Started {
    let Saved { mut workspace, mut view } = saved;
    view.fold_empty_sidebars();
    let before = workspace.clone();
    workspace.remove_fleeting();
    view.follow(&before, &workspace);
    workspace.narrow_panes();
    if workspace.projects.is_empty() {
        let project = workspace.add_project(None, cwd.to_owned());
        let _ = view.select_project(&workspace, project);
    }
    let (incoming_tx, incoming) = mpsc::unbounded_channel();
    let (terminal_tx, terminal_events) = mpsc::unbounded_channel();
    let (observer, observations) = Worker::new("observe", Processes::default());
    let (scanner, scans) = Worker::new("scan sessions", History::default());
    let (writer, written) = Worker::new("save", ());
    let terminals = Arc::new(Terminals::default());
    let (folders, folder_channels) = Folders::new();
    let (search, indexed) = Search::new();
    let (git_work, git_finished) = GitWork::new();
    let (screenshots, screenshot_changes) = Screenshots::new();
    let (conversations, conversations_read) = Conversations::new();
    let (syncer, sync_jobs) = Syncer::new(options.sync);
    let databases = Arc::new(database::Databases::new(options.databases));
    let (table_edits, edits_submitted) = TableEdits::new();
    let presence = Presence::default();

    let launches = resumes(&workspace);
    let mut engine = Engine {
        workspace: Arc::new(workspace),
        saved_view: Arc::new(view),
        focus: Arc::default(),
        clients: Clients::default(),
        attention: Tracker::default(),
        terminals: Arc::clone(&terminals),
        terminal_events: terminal_tx,
        store,
        monitor: Monitor::default(),
        observer,
        scanner,
        work_books: work::WorkBooks::new(options.prices),
        models: models::Models::default(),
        writer,
        folders,
        search,
        project_folders: ProjectFolders::new(),
        git_work,
        screenshots,
        conversations,
        databases,
        table_edits,
        sharing: Sharing::default(),
        syncer,
        sync_state: Arc::default(),
        continuing: HashMap::new(),
        activity: Arc::default(),
        agent_sessions: Arc::default(),
        launches,
        agents_seen: HashSet::new(),
        guided: HashMap::new(),
        asked_for: HashSet::new(),
        failed: HashMap::new(),
        hidden: HashSet::new(),
        unfocused: HashSet::new(),
        unstarted: VecDeque::new(),
        ticks: 0,
        // Written back once, so that a migrated or repaired state is
        // saved in the current format.
        unsaved: true,
        problems: Vec::new(),
        save_failing: false,
        shutting_down: false,
        devices: Desk::default(),
        visits: Desk::default(),
        updates: Desk::default(),
        plugins: Desk::default(),
        plugin_views: PluginViews::default(),
        presence: presence.clone(),
    };
    let handle = EngineHandle::new(incoming_tx, presence);
    // floon's own interface connects first, so that its view is the one
    // the terminals start for.
    let (client, connect) = handle.client(ClientOptions::INTERFACE);
    engine.publish_focus();
    engine.connect(connect);
    engine.reconcile();
    engine.show_terminals();
    let channels = Channels {
        incoming,
        terminal_events,
        observations,
        scans,
        written,
        folders: folder_channels,
        indexed,
        git_finished,
        screenshot_changes,
        conversations_read,
        sync_jobs,
        edits_submitted,
    };
    tokio::spawn(engine.run(channels));

    let visited = handle.visited();
    Started { handle, client, screens: terminals, visited }
}

/// Everything the engine listens to.
struct Channels {
    incoming: UnboundedReceiver<Incoming>,
    terminal_events: UnboundedReceiver<(PaneId, TerminalEvent)>,
    observations: UnboundedReceiver<Done<Processes, Observation>>,
    scans: UnboundedReceiver<Done<History, AgentSessions>>,
    written: UnboundedReceiver<Done<(), Result<(), StateError>>>,
    folders: FolderChannels,
    indexed: UnboundedReceiver<Arc<search::Index>>,
    git_finished: UnboundedReceiver<Finished>,
    screenshot_changes: UnboundedReceiver<PathBuf>,
    conversations_read: UnboundedReceiver<Done<Readers, Reading>>,
    sync_jobs: UnboundedReceiver<Done<syncing::Kept, syncing::Finished>>,
    edits_submitted: UnboundedReceiver<Submitted>,
}

struct Engine {
    workspace: Arc<Workspace>,
    /// The view saved: floon's own interface's, the last it had.
    saved_view: Arc<View>,
    /// The terminal the user looks at in each project, as told.
    focus: Arc<BTreeMap<ProjectId, PaneId>>,
    /// The connected interfaces, each with its own view.
    clients: Clients,
    /// Agents' turns, for telling when one finished.
    attention: Tracker,
    terminals: Arc<Terminals>,
    terminal_events: UnboundedSender<(PaneId, TerminalEvent)>,
    store: Option<StateStore>,
    monitor: Monitor,
    observer: Worker<Processes, Observation>,
    scanner: Worker<History, AgentSessions>,
    /// Reads what agents did in saved sessions, for who asks.
    work_books: work::WorkBooks,
    /// What agents offer of models, and what floon switched them to.
    models: models::Models,
    writer: Worker<(), Result<(), StateError>>,
    /// Folders shown in file browsers.
    folders: Folders,
    /// Finds files in them by name.
    search: Search,
    /// Finds folders for projects to be in.
    project_folders: ProjectFolders,
    /// Git operations running, and fetches.
    git_work: GitWork,
    /// Screenshots taken lately, once told where to watch for them.
    screenshots: Screenshots,
    /// The agents' conversations that clients watch.
    conversations: Conversations,
    /// Projects' databases, browsed.
    databases: Arc<database::Databases>,
    /// Changes to their tables' rows, not submitted yet.
    table_edits: TableEdits,
    /// Invites, and what waits for the owner.
    sharing: Sharing,
    /// The user's devices, which another part of floon serves.
    devices: Desk<DeviceRequest, Devices>,
    /// Others' sessions joined, also another part's.
    visits: Desk<VisitRequest, Visits>,
    updates: Desk<UpdateRequest, Updates>,
    /// The user's plugins, also another part's.
    plugins: Desk<ForPlugins, Plugins>,
    plugin_views: PluginViews,
    /// Whether the user is at the window of an interface.
    presence: Presence,
    /// Agent sessions synced to the projects' remotes.
    syncer: Syncer,
    /// What floon's own interfaces were told of syncing.
    sync_state: Arc<SyncState>,
    /// The continues under way, by the ticket their syncer gave.
    continuing: HashMap<syncing::Ticket, syncing::Continuing>,
    activity: Arc<Activity>,
    agent_sessions: Arc<AgentSessions>,
    /// Commands to type into new shells once they show their prompt.
    launches: HashMap<PaneId, String>,
    /// Panes in which an agent's session was seen running since floon
    /// started: once it ends there, the pane forgets it.
    agents_seen: HashSet<PaneId>,
    /// The agent each terminal was told that it runs, by whose prompts it
    /// finds them.
    guided: HashMap<PaneId, protocol::AgentKind>,
    /// The panes a client's request being done made: if a terminal of one
    /// cannot start, its answer says so.
    asked_for: HashSet<PaneId>,
    /// Panes whose terminal could not start, and why; not tried again.
    failed: HashMap<PaneId, String>,
    /// Terminals told that no one sees them: they take snapshots of
    /// their screen less often.
    hidden: HashSet<PaneId>,
    /// The panes whose terminals were told that they lost the focus.
    unfocused: HashSet<PaneId>,
    /// Panes of tabs not shown whose terminal starts soon, one at a time
    /// between other work: the window shows without waiting for them.
    unstarted: VecDeque<PaneId>,
    ticks: u32,
    /// The workspace or view changed since the last save started.
    unsaved: bool,
    /// What went wrong as floon started.
    problems: Vec<String>,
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
                incoming = channels.incoming.recv() => match incoming {
                    None | Some(Incoming::Shutdown) => break,
                    Some(Incoming::Connect(connect)) => self.connect(connect),
                    Some(Incoming::Disconnect(client)) => self.disconnect(client),
                    Some(Incoming::Devices(told)) => self.on_devices(told),
                    Some(Incoming::Visits(told)) => self.on_visits(told),
                    Some(Incoming::Updates(told)) => self.on_updates(told),
                    Some(Incoming::Plugins(told)) => self.on_plugins(told),
                    Some(Incoming::PluginContent(at, content)) => {
                        self.on_plugin_content(&at, &content);
                    }
                    Some(Incoming::PluginNotice(plugin, message, tone)) => {
                        self.emit(&Event::PluginNotice { plugin, message, tone });
                    }
                    Some(Incoming::Settled(due, outcome)) => due.settle(outcome),
                    Some(Incoming::WatchScreenshots(folder)) => self.screenshots.watch(folder),
                    Some(Incoming::Problem(message)) => self.on_problem(message),
                    Some(Incoming::VisitedScreen(pane)) => self.on_visited_screen(pane),
                    Some(Incoming::Request { client, request, command }) => {
                        if self.request(client, request, command) {
                            break;
                        }
                    }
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
                        self.publish_folder(&path, &folder);
                    }
                }
                Some(statused) = channels.folders.statused.recv() => {
                    let path = statused.0.clone();
                    if let Some(status) = self.folders.statused(statused) {
                        self.publish_status(&path, &status);
                    }
                }
                Some(path) = channels.folders.changed.recv() => {
                    self.search.changed(&path);
                    self.folders.changed(&path);
                }
                Some(index) = channels.indexed.recv() => self.search.indexed(index, self.clients.outbox()),
                Some(finished) = channels.git_finished.recv() => self.on_git_finished(finished),
                Some(done) = channels.conversations_read.recv() => self.on_conversations_read(done),
                Some(done) = channels.sync_jobs.recv() => {
                    if let Some(continued) = self.syncer.finished(done, Instant::now()) {
                        self.on_continued(continued);
                    }
                    self.publish_sync();
                }
                Some(submitted) = channels.edits_submitted.recv() => self.on_edits_submitted(submitted),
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
        self.syncer.quit(&mut channels.sync_jobs).await;
        self.shutdown();
    }

    fn on_problem(&mut self, message: String) {
        self.emit(&Event::Problem { message: message.clone() });
        self.problems.push(message);
    }

    /// Tells `client`, new to them, of the screenshots listed.
    fn tell_screenshots(&self, client: ClientId) {
        let screenshots = self.screenshots.published();
        if !screenshots.is_empty() {
            self.clients.to(client, Event::Screenshots { screenshots });
        }
    }

    fn publish_screenshots(&self, list: Option<Arc<Vec<protocol::Screenshot>>>) {
        if let Some(screenshots) = list {
            self.emit(&Event::Screenshots { screenshots });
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
                    self.emit(&Event::Failed { code: ErrorCode::CannotSave, message });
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
            self.sync_tick();
        }
        if self.ticks.is_multiple_of(OBSERVE_EVERY * SCAN_EVERY) {
            self.scan();
        }
        self.publish_activity();
        self.read_conversations();
        self.settle_waiting();
        self.expire_invites();
    }

    /// Takes a client's request; returns whether the engine is to stop.
    fn request(
        &mut self,
        client: ClientId,
        request: Option<RequestId>,
        mut command: Command,
    ) -> bool {
        let due = Due::new(client, request, self.clients.outbox().clone());
        if let Err(refusal) = self.check(client, &mut command) {
            due.answer(refusal);
            return false;
        }
        if command == Command::Shutdown {
            due.answer(Answer::Done);
            return true;
        }
        self.execute(due, command);
        false
    }

    /// Whether all `command` names on the disk is in a project, and not in
    /// one of `floons`. In a repository of its own making, a plugin could
    /// have git run what it likes, outside its sandbox.
    fn check_in_projects(&self, command: &Command, floons: &[PathBuf]) -> Result<(), Failure> {
        let projects = || self.workspace.projects.iter().map(|project| project.root.as_path());
        let refuse = |path: &Path| {
            let why = format!("{} is in no project", path.display());
            Err(Failure::new(ErrorCode::NotAllowed, why))
        };
        if let Some(path) =
            command.paths().iter().find(|path| !folders::is_in(path, projects(), floons))
        {
            return refuse(path);
        }
        // A repository may also begin above a project.
        match command {
            Command::Git(request) => {
                let repository = request.repository();
                let around = projects().any(|project| folders::is_in(project, [repository], &[]));
                if around || folders::is_in(repository, projects(), floons) {
                    Ok(())
                } else {
                    refuse(repository)
                }
            }
            _ => Ok(()),
        }
    }

    /// Whether `client` may do `command`. What it names in its own terms
    /// is made the engine's: where it moves a tab among those it sees.
    fn check(&self, client: ClientId, command: &mut Command) -> Result<(), Failure> {
        let refuse = |code, why: &str| Err(Failure::new(code, why));
        let Some(viewer) = self.clients.get(client) else {
            return refuse(ErrorCode::NotAllowed, "Not connected");
        };
        let permit = viewer.permit();
        if let Some(refusal) = permit.refusal(command, &self.workspace) {
            return match command.right().filter(|right| !permit.has(*right)) {
                Some(right) if permit.guest().is_none() => Err(permit.lacks(right)),
                _ => refuse(ErrorCode::NotAllowed, refusal),
            };
        }
        // A client reaches no tab it does not see, and counts without them.
        if let Some(model::Target::Tab(tab)) = command.target()
            && self.workspace.find_tab(tab).is_some_and(|(_, tab)| !permit.sees(tab.kind()))
        {
            return refuse(ErrorCode::NotAllowed, "That tab is not here");
        }
        if let Command::MoveTab { tab, index } = command {
            *index = self.workspace.index_among_all(*tab, *index, |kind| permit.sees(kind));
        }
        // A guest reaches an agent only, never the owner's shell.
        if permit.guest().is_some()
            && !command
                .reaches_agent()
                .iter()
                .all(|pane| sharing::runs_agent(&self.activity, *pane))
        {
            return refuse(ErrorCode::NoAgent, "No agent runs there");
        }
        command.check_named()?;
        if let Some(floons) = viewer.projects_but() {
            self.check_in_projects(command, floons)?;
        }
        // A project's folder is checked here, where it is, for every
        // interface; `~` is the home folder.
        if let Some(root) = command.project_root_mut() {
            *root = folders::project_folder(root)
                .map_err(|why| Failure::new(ErrorCode::NotAFolder, why))?;
        }
        Ok(())
    }

    /// Does `command`: what takes long goes to the background with the
    /// answer due, the rest is done and answered at once.
    fn execute(&mut self, due: Due, command: Command) {
        match command {
            Command::ReadEarlier { pane, session, before } => {
                self.read_more(due, pane, session, Wants::Earlier(before));
            }
            Command::ReadImage { pane, session, tool, index } => {
                let index = usize::try_from(index).unwrap_or(usize::MAX);
                self.read_more(due, pane, session, Wants::Image(tool, index));
            }
            Command::ReadWork { project, agent, session } => {
                self.read_work(due, project, agent, &session);
            }
            Command::PriceTokens { agent, tokens } => self.price_tokens(due, agent, &tokens),
            Command::Models { pane } => self.models(due, pane),
            Command::SetModel { pane, model, effort, confirmed } => {
                self.set_model(due, pane, model, effort, confirmed);
            }
            Command::ShowPrompt { pane, prompt } => self.show_prompt(due, pane, prompt),
            Command::StopSeeking { pane } => self.stop_seeking(due, pane),
            Command::File(op) => file_ops::file_op(due, op),
            Command::FindFiles { roots, query } => {
                self.search.find(due, roots, query, self.clients.outbox());
            }
            Command::Git(request) => self.git(due, request),
            Command::Database(request) => self.database(due, request),
            Command::Disk(request) => self.disk_request(due, request),
            Command::Plugin(request) => self.plugin_request(due, request),
            Command::Ui(request) => {
                self.of_a_plugin(due, |plugin, due| ForPlugins::Ui(plugin, request, due));
            }
            Command::Account(request) => {
                self.of_a_plugin(due, |plugin, due| ForPlugins::Account(plugin, request, due));
            }
            command if command.is_sync() => self.sync_command(due, command),
            command => {
                let outcome = self.carry_out(due.client(), command);
                due.settle(outcome);
            }
        }
    }

    fn carry_out(&mut self, client: ClientId, command: Command) -> Result<Answer, Failure> {
        match command {
            Command::Subscribe { events } => return Ok(self.subscribe(client, &events)),
            Command::Pane { pane, input } => self.send_to_pane(pane, input),
            Command::Prompt { pane, text, attachments } if attachments.is_empty() => {
                return self.prompt(pane, text);
            }
            // The client's connection does these, where it can.
            Command::Prompt { .. }
            | Command::ReadAttachment { .. }
            | Command::WatchScreens { .. }
            | Command::SetNotifications { .. } => {
                return Err(Failure::new(ErrorCode::NotAllowed, "Not on this connection"));
            }
            Command::Answer { pane, question, chosen, own_answer } => {
                let reply = agents::Reply { chosen: &chosen, written: own_answer.as_deref() };
                return self.answer(pane, &question, reply);
            }
            Command::Interrupt { pane } => return self.interrupt(pane),
            Command::CreateTab { project, launch: Some(launch), cwd } => {
                return self.launch(client, project, &launch, cwd);
            }
            Command::SplitPane { pane, axis, launch: Some(launch) } => {
                return self.launch_split(client, pane, axis, &launch);
            }
            Command::WatchFolders { folders } => self.show_folders(client, folders),
            Command::WatchConversations { panes } => self.watch_conversations(client, panes),
            Command::WatchPlugins { views } => self.watch_plugins(client, views),
            Command::OpenPage { project, view } => return self.open_page(client, project, view),
            Command::DismissScreenshot { path } => {
                let list = self.screenshots.dismiss(&path);
                self.publish_screenshots(list);
            }
            Command::ClearScreenshots => {
                let list = self.screenshots.clear();
                self.publish_screenshots(list);
            }
            Command::Device(request) => return self.device_request(request),
            Command::Visit(request) => return self.visit_request(request),
            Command::Update(request) => return self.update_request(request),
            Command::WindowUse { change } => {
                if self.presence.note(client, change, Instant::now()) {
                    self.focus_terminals();
                }
            }
            command if command.is_sharing() => return self.share_command(client, command),
            command => return self.change_model(client, command),
        }
        Ok(Answer::Done)
    }

    /// Shows a plugin's page in a tab: the one that does already, or a new
    /// one.
    fn open_page(
        &mut self,
        client: ClientId,
        project: ProjectId,
        view: PluginView,
    ) -> Result<Answer, Failure> {
        let page = self.plugin_page(view)?;
        let (mut workspace, mut looks) = self.model(client);
        let tab = match workspace.page_tab(project, &page.view) {
            Some(tab) => Ok(tab),
            None => workspace.add_page(project, page),
        };
        let tab = tab.map_err(|err| Failure::from(&err))?;
        looks.reveal_tab(&workspace, tab).map_err(|err| Failure::from(&err))?;
        self.replace(client, workspace, looks);
        self.opened(Made::Tab(tab))
    }

    /// Changes the workspace, or the client's view of it.
    fn change_model(&mut self, client: ClientId, mut command: Command) -> Result<Answer, Failure> {
        let new_folder = command.project_root_mut().is_some();
        let (mut workspace, mut view) = self.model(client);
        let made = commands::apply(&mut workspace, &mut view, command)
            .map_err(|err| Failure::from(&err))?;
        self.replace(client, workspace, view);
        if new_folder {
            self.scan();
            // Its branch, and whether the folder exists, show at once.
            self.observe();
        }
        self.opened(made)
    }

    /// Answers with what was `made`; fails where its terminal did not
    /// start.
    fn opened(&self, made: Made) -> Result<Answer, Failure> {
        let (project, tab, pane) = match made {
            Made::Nothing => return Ok(Answer::Done),
            Made::Project(id) => {
                let tab = self.workspace.project(id).and_then(|project| project.tabs.first());
                (id, tab.map(|tab| tab.id), tab.and_then(Tab::first_pane))
            }
            Made::Tab(id) => {
                let Some((project, tab)) = self.workspace.find_tab(id) else {
                    return Ok(Answer::Done);
                };
                (project.id, Some(id), tab.first_pane())
            }
            Made::Pane(id) => {
                let Some((project, tab, _)) = self.workspace.find_pane(id) else {
                    return Ok(Answer::Done);
                };
                (project.id, Some(tab.id), Some(id))
            }
        };
        if let Some(why) = pane.and_then(|pane| self.failed.get(&pane)) {
            return Err(Failure::new(ErrorCode::CannotStart, why.clone()));
        }
        Ok(Answer::Opened(Opened { project, tab, pane }))
    }

    fn send_to_pane(&mut self, pane: PaneId, input: PaneInput) {
        let Some(terminal) = self.terminals.get(pane) else { return };
        // Whatever the user does makes the program react: echo typing,
        // redraw after a resize or a click. That is not the agent working.
        self.monitor.turns.input(pane, Instant::now());
        if matches!(input, PaneInput::Key(_) | PaneInput::Paste(_)) {
            self.monitor.turns.typed(pane, monitor::unix_now());
        }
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
                    self.emit(&Event::Screen { pane });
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
                    let mut workspace = (*self.workspace).clone();
                    if workspace.remove_pane(pane).is_ok() {
                        self.replace_workspace(workspace);
                    }
                }
            }
        }
    }

    /// Takes a changed workspace and the changed view of the client that
    /// asked.
    fn replace(&mut self, client: ClientId, workspace: Workspace, view: View) {
        self.change(workspace, Some((client, view)));
        self.asked_for.clear();
    }

    /// Takes a workspace that changed without a client's asking, e.g. a
    /// pane whose program ended.
    fn replace_workspace(&mut self, workspace: Workspace) {
        self.change(workspace, None);
    }

    /// Every change of the model goes through here: each view follows what
    /// went away, terminals start and stop to match, and each client
    /// learns what changed for it.
    fn change(&mut self, mut workspace: Workspace, mut asked: Option<(ClientId, View)>) {
        // Who is in no session any more, removed or with its pane closed.
        workspace.forget_people();
        let before = Arc::clone(&self.workspace);
        let workspace_changed = workspace != *before;
        // A terminal that cannot start is told to the client that asked for
        // its pane, with the answer.
        if asked.is_some() {
            let new = workspace.panes().map(|pane| pane.id);
            self.asked_for.extend(new.filter(|pane| before.find_pane(*pane).is_none()));
        }
        let mut changed = Vec::new();
        for (id, viewer) in self.clients.iter_mut() {
            let mut view = match asked.take_if(|(client, _)| *client == id) {
                Some((_, view)) => view,
                None if workspace_changed => (*viewer.view).clone(),
                None => continue,
            };
            view.follow(&before, &workspace);
            if view != *viewer.view {
                viewer.view = Arc::new(view);
                changed.push(id);
            }
        }
        if !workspace_changed && changed.is_empty() {
            return;
        }
        if workspace_changed {
            self.workspace = Arc::new(workspace);
            self.reconcile();
            let roots = |workspace: &Workspace| -> Vec<PathBuf> {
                workspace.projects.iter().map(|project| project.root.clone()).collect()
            };
            if roots(&before) != roots(&self.workspace) {
                self.tell_projects();
            }
        }
        self.remember_view();
        self.publish_focus();
        self.show_terminals();
        self.unsaved = true;
        let mut seen = clients::Seen::new(&self.workspace);
        for (id, viewer) in self.clients.iter() {
            if workspace_changed || changed.contains(&id) {
                self.clients.to(id, seen.model(viewer.permit(), &viewer.view));
            }
        }
        if workspace_changed {
            // Closed panes leave the activity right away.
            self.publish_activity();
        }
        self.publish_overviews();
    }

    /// Starts terminals for new panes and stops those of removed panes.
    fn reconcile(&mut self) {
        let wanted: Vec<_> =
            self.workspace.panes().map(|pane| (pane.id, pane.cwd.clone())).collect();
        self.failed.retain(|pane, _| wanted.iter().any(|(id, _)| id == pane));
        // A command waits only for a terminal that exists or will.
        self.launches.retain(|pane, _| wanted.iter().any(|(id, _)| id == pane));
        self.agents_seen.retain(|pane| wanted.iter().any(|(id, _)| id == pane));
        self.guided.retain(|pane, _| wanted.iter().any(|(id, _)| id == pane));
        let workspace = &self.workspace;
        self.table_edits.retain(|tab| workspace.find_tab(tab).is_some());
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
            if self.terminals.get(pane).is_some() || self.failed.contains_key(&pane) {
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
                self.launches.remove(&pane);
                let message = format!("Could not start a terminal: {err}");
                self.failed.insert(pane, message.clone());
                if !self.asked_for.contains(&pane) {
                    self.emit(&Event::Failed { code: ErrorCode::CannotStart, message });
                }
            }
        }
    }

    /// The panes on display: those of the tab each of the owner's clients
    /// shows, and those shared with a guest connected.
    fn shown_panes(&self) -> HashSet<PaneId> {
        let mut shown = HashSet::new();
        for (_, viewer) in self.clients.iter() {
            if let Some(person) = viewer.guest() {
                let shared = self.workspace.shared_with(person);
                shown.extend(shared.map(|(_, _, pane)| pane.id));
            } else {
                let tab = viewer.view.active_tab(&self.workspace);
                shown.extend(tab.iter().flat_map(|tab| tab.panes().iter().map(|pane| pane.id)));
            }
        }
        shown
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
        self.focus_terminals();
    }

    /// Tells the terminals whether they have the focus: the one in the tab
    /// that shows in a window which has it. New ones start with it.
    fn focus_terminals(&mut self) {
        let windows = self.clients.iter().filter(|(client, _)| self.presence.has_focus(*client));
        let focused: HashSet<PaneId> =
            windows.filter_map(|(_, viewer)| viewer.view.focused_pane(&self.workspace)).collect();
        let handles = self.terminals.handles();
        self.unfocused.retain(|pane| handles.iter().any(|(id, _)| id == pane));
        for (pane, terminal) in handles {
            let has = focused.contains(&pane);
            let changed =
                if has { self.unfocused.remove(&pane) } else { self.unfocused.insert(pane) };
            if changed && let Err(err) = terminal.set_focused(has) {
                tracing::debug!(%pane, %err, "terminal gone");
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
        let targets = Targets::of(&self.workspace, &self.terminals, &self.activity);
        self.observer.start(move |processes| monitor::observe(processes, &targets));
    }

    fn on_observation(&mut self, observation: Observation) {
        let cwds = self.monitor.update(observation);
        let mut workspace = (*self.workspace).clone();
        let mut moved = false;
        for (pane, cwd) in &cwds {
            moved |= workspace.set_pane_cwd(*pane, cwd).unwrap_or(false);
        }
        if moved {
            self.replace_workspace(workspace);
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
            self.remember_sessions(&activity);
            let before = std::mem::replace(&mut self.activity, Arc::new(activity));
            self.guide_terminals();
            self.emit(&Event::Activity { activity: Arc::clone(&self.activity) });
            let told = self.attention.between(&before, &self.activity, Instant::now());
            self.tell_attention(&told);
            self.sync_turns(&before);
            self.sharing_follows_agents(&before);
            self.publish_overviews();
        }
    }

    /// Notes in each pane the agent session that runs there, to continue
    /// it when floon starts again; a pane whose agent ended forgets it.
    fn remember_sessions(&mut self, activity: &Activity) {
        let mut workspace = (*self.workspace).clone();
        let mut changed = false;
        for pane in self.workspace.panes() {
            let agent = activity.pane(pane.id).and_then(|pane| pane.agent.as_ref());
            let session = match agent {
                Some(AgentActivity { kind, session: Some(id), .. }) => {
                    self.agents_seen.insert(pane.id);
                    Some(SessionRef { agent: *kind, id: id.clone() })
                }
                // Ended here. Until then, a session waiting to be
                // continued stays, and so does the one noted while the
                // agent's own is not known yet.
                None if self.agents_seen.remove(&pane.id) => None,
                Some(_) | None => continue,
            };
            changed |= workspace.set_pane_session(pane.id, session).unwrap_or(false);
        }
        if changed {
            self.replace_workspace(workspace);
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
                for pane in project.tabs.iter().flat_map(model::Tab::panes) {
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
            self.emit(&Event::Sessions { sessions: Arc::clone(&self.agent_sessions) });
            // Labels follow the sessions' titles.
            self.publish_overviews();
        }
    }

    /// Saves the workspace and view in the background, if they changed.
    fn save(&mut self) {
        let Some(store) = self.store.clone().filter(|_| self.unsaved) else { return };
        let (workspace, view) = (Arc::clone(&self.workspace), Arc::clone(&self.saved_view));
        if self.writer.start(move |()| store.save(&workspace, &view)) {
            self.unsaved = false;
        }
    }

    fn shutdown(&mut self) {
        self.shutting_down = true;
        // Record the latest folders before the shells go away.
        let targets = Targets::of(&self.workspace, &self.terminals, &self.activity);
        if let Some(observation) =
            self.observer.run_here(|processes| monitor::observe(processes, &targets))
        {
            self.on_observation(observation);
        }
        if self.unsaved
            && let Some(store) = &self.store
            && let Err(err) = store.save(&self.workspace, &self.saved_view)
        {
            tracing::error!(%err, "could not save the workspace");
        }
        for pane in self.terminals.ids() {
            self.stop(pane);
        }
        self.emit(&Event::ShutdownComplete);
    }
}

/// `dir` if it still exists, otherwise the home directory.
fn existing_dir(dir: &Path) -> Option<PathBuf> {
    if dir.is_dir() { Some(dir.to_owned()) } else { std::env::home_dir() }
}

/// The commands that continue the agent sessions of `workspace`'s panes,
/// typed once their terminals start.
fn resumes(workspace: &Workspace) -> HashMap<PaneId, String> {
    workspace
        .panes()
        .filter_map(|pane| {
            let session = pane.session.as_ref()?;
            Some((pane.id, agents::resume(session.agent, &session.id)?))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use model::AgentKind;

    use super::*;

    #[test]
    fn panes_continue_the_sessions_they_remember() {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(None, "/src".into());
        let tab = workspace.add_tab(project, None).unwrap();
        let resumed = workspace.project(project).unwrap().tabs[0].first_pane().unwrap();
        let unsafe_id = workspace.find_tab(tab).unwrap().1.first_pane().unwrap();
        let plain = workspace.split_pane(resumed, model::Axis::Horizontal).unwrap();
        let remember = |workspace: &mut Workspace, pane, id: &str| {
            let session = SessionRef { agent: AgentKind::ClaudeCode, id: id.into() };
            workspace.set_pane_session(pane, Some(session)).unwrap();
        };
        remember(&mut workspace, resumed, "abc-1");
        remember(&mut workspace, unsafe_id, "x; rm -rf ~");
        let launches = resumes(&workspace);
        assert_eq!(launches.len(), 1);
        assert!(launches[&resumed].contains("abc-1"));
        assert!(!launches.contains_key(&plain));
    }
}
