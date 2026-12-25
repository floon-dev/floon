//! The user interfaces connected to the engine: floon's own terminal
//! interface, and later apps in other processes. Each has its own view of
//! the workspace and receives its own events; the answers to a request go
//! to the client that asked, the rest to all.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc, RwLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

use client::{Client, Connection, Screens, Transport};
use model::{PaneId, PersonId, View, Workspace};
use protocol::{
    AgentSessions, Attention, Command, DeviceRequest, Devices, ErrorCode, Event, Folder, GitStatus,
    Grant, Overview, Permit, RequestId, Right, SharedSession, Snapshot, UpdateRequest, Updates,
    VisitRequest, Visits,
};
use tokio::sync::mpsc::UnboundedSender;

use crate::{Engine, attention, parts::FromPart, presence::Presence};

/// Names a connected client, for as long as it is connected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ClientId(pub(crate) u64);

/// What a client is to the engine: what it may do, and what it is sent.
#[derive(Debug, Clone, Copy)]
pub struct ClientOptions {
    pub permit: Permit,
    /// When it is sent the saved agent sessions.
    pub sessions: SessionsSent,
    /// Whether it is sent its [`Overview`]; an interface that keeps a
    /// [`Snapshot`] works it out itself.
    pub overview: bool,
    /// Whether its view is the one saved.
    pub keeps_view: bool,
}

impl ClientOptions {
    /// floon's own interface.
    pub const INTERFACE: Self = Self {
        permit: Permit::INTERFACE,
        sessions: SessionsSent::Always,
        overview: false,
        keeps_view: true,
    };
    /// A part of floon working for the owner's devices, such as their
    /// notifications and invites.
    pub const SERVICE: Self = Self {
        permit: Permit::SERVICE,
        sessions: SessionsSent::WhileWatched,
        overview: true,
        keeps_view: false,
    };

    /// A device of the owner's, or of a guest's: guests are told of their
    /// sessions in place of an overview.
    #[must_use]
    pub const fn device(grant: Grant) -> Self {
        Self {
            permit: Permit::device(grant),
            sessions: SessionsSent::Always,
            overview: matches!(grant, Grant::Owner),
            keeps_view: false,
        }
    }
}

/// The workspace as clients see it: whole where they may reach databases,
/// else without the tabs of sheets. Worked out once.
pub(crate) struct Seen<'a> {
    whole: &'a Arc<Workspace>,
    without_sheets: Option<Arc<Workspace>>,
}

impl<'a> Seen<'a> {
    pub(crate) fn new(whole: &'a Arc<Workspace>) -> Self {
        Self { whole, without_sheets: None }
    }

    /// The workspace for clients that do not reach databases.
    pub(crate) fn without_sheets(&mut self) -> Arc<Workspace> {
        if !self.whole.has_sheets() {
            return Arc::clone(self.whole);
        }
        let whole = self.whole;
        Arc::clone(self.without_sheets.get_or_insert_with(|| Arc::new(whole.without_sheets())))
    }

    /// The model a client with `permit` is sent, with its `view`.
    pub(crate) fn model(&mut self, permit: Permit, view: &Arc<View>) -> Event {
        if permit.has(Right::Databases) || !self.whole.has_sheets() {
            return Event::Model { workspace: Arc::clone(self.whole), view: Arc::clone(view) };
        }
        let workspace = self.without_sheets();
        let mut view = (**view).clone();
        view.prune(&workspace);
        Event::Model { workspace, view: Arc::new(view) }
    }
}

/// What reaches the engine from its clients.
#[derive(Debug)]
pub(crate) enum Incoming {
    Connect(Connect),
    Request {
        client: ClientId,
        request: RequestId,
        command: Command,
    },
    Disconnect(ClientId),
    /// From the part of floon that serves the user's devices.
    Devices(FromPart<DeviceRequest, Devices>),
    /// From the part of floon that joins others' sessions.
    Visits(FromPart<VisitRequest, Visits>),
    /// What the part that updates floon says.
    Updates(FromPart<UpdateRequest, Updates>),
    /// Watches for screenshots in this folder, or where the system saves
    /// them.
    WatchScreenshots(Option<PathBuf>),
    /// Something went wrong as floon started.
    Problem(String),
    /// The screen of a session joined changed.
    VisitedScreen(PaneId),
    /// Stop, as the system asks: the window closed, or the process is to
    /// end.
    Shutdown,
}

/// A client to connect: who it is, and where its events go.
#[derive(Debug)]
pub(crate) struct Connect {
    client: ClientId,
    options: ClientOptions,
    events: UnboundedSender<Event>,
}

/// When a client is sent the saved agent sessions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionsSent {
    /// First and after every change: floon's own interface, and apps
    /// that do not ask for them.
    Always,
    /// While it watches them ([`Command::WatchSessions`]): a phone, which
    /// needs them only to start an agent, and is spared a long list
    /// sent again whenever an agent works.
    WhileWatched,
}

/// Connects clients to a running engine.
#[derive(Debug, Clone)]
pub struct EngineHandle {
    incoming: UnboundedSender<Incoming>,
    next_client: Arc<AtomicU64>,
    presence: Presence,
    visited: Arc<Screens>,
}

impl EngineHandle {
    pub(crate) fn new(incoming: UnboundedSender<Incoming>, presence: Presence) -> Self {
        Self {
            incoming,
            next_client: Arc::new(AtomicU64::new(1)),
            presence,
            visited: Arc::default(),
        }
    }

    pub(crate) fn incoming(&self) -> &UnboundedSender<Incoming> {
        &self.incoming
    }

    pub(crate) fn visited(&self) -> Arc<Screens> {
        Arc::clone(&self.visited)
    }

    /// Whether the user is at the computer, at the window of an interface,
    /// and sees there what agents ask.
    #[must_use]
    pub fn user_at_the_computer(&self) -> bool {
        self.presence.at_the_computer(Instant::now())
    }

    /// Connects a client: it receives its [`Event::Model`] first, then
    /// what runs and what git does, then every change.
    #[must_use]
    pub fn connect(&self, options: ClientOptions) -> Client {
        let (client, connect) = self.client(options);
        if self.incoming.send(Incoming::Connect(connect)).is_err() {
            tracing::debug!("client not connected: engine stopped");
        }
        client
    }

    /// A new client, and what connects it to the engine.
    pub(crate) fn client(&self, options: ClientOptions) -> (Client, Connect) {
        let client = ClientId(self.next_client.fetch_add(1, Ordering::Relaxed));
        let (events_tx, events) = tokio::sync::mpsc::unbounded_channel();
        let connection = Connection::new(InProcess { client, incoming: self.incoming.clone() });
        (Client { connection, events }, Connect { client, options, events: events_tx })
    }

    /// Lists the screenshots saved in `folder` from now on, or where the
    /// system saves them. Told another folder, it watches there instead
    /// and keeps the list.
    pub fn watch_screenshots(&self, folder: Option<PathBuf>) {
        let _ = self.incoming.send(Incoming::WatchScreenshots(folder));
    }

    /// Tells floon's own interfaces, also those that connect later, what
    /// went wrong as it started.
    pub fn tell_problem(&self, message: String) {
        let _ = self.incoming.send(Incoming::Problem(message));
    }

    /// Waits until the engine saved and stopped.
    pub async fn stopped(&self) {
        self.incoming.closed().await;
    }

    /// Has the engine save and stop, as on quit, without being a client:
    /// for the system's signals.
    pub fn shut_down(&self) {
        let _ = self.incoming.send(Incoming::Shutdown);
    }
}

/// Carries a client's requests to the engine in the same process.
#[derive(Debug)]
struct InProcess {
    client: ClientId,
    incoming: UnboundedSender<Incoming>,
}

impl Transport for InProcess {
    fn send(&self, request: RequestId, command: Command) {
        let message = Incoming::Request { client: self.client, request, command };
        if self.incoming.send(message).is_err() {
            tracing::debug!("request dropped: engine stopped");
        }
    }
}

impl Drop for InProcess {
    fn drop(&mut self) {
        let _ = self.incoming.send(Incoming::Disconnect(self.client));
    }
}

/// Delivers events to clients, also from the engine's background jobs.
/// Every event to a guest passes [`Event::for_guest`] here, whoever sends
/// it: a guest is told only of the panes shared with them.
#[derive(Debug, Clone, Default)]
pub(crate) struct Outbox(Arc<RwLock<HashMap<ClientId, Recipient>>>);

#[derive(Debug)]
struct Recipient {
    events: UnboundedSender<Event>,
    /// For a guest, the panes they see.
    guest: Option<HashSet<PaneId>>,
}

impl Recipient {
    fn send(&self, event: Event) {
        let event = match &self.guest {
            Some(panes) => event.for_guest(panes),
            None => Some(event),
        };
        if let Some(event) = event {
            let _ = self.events.send(event);
        }
    }
}

impl Outbox {
    fn add(&self, client: ClientId, events: UnboundedSender<Event>, guest: bool) {
        let recipient = Recipient { events, guest: guest.then(HashSet::new) };
        self.0.write().unwrap_or_else(std::sync::PoisonError::into_inner).insert(client, recipient);
    }

    fn remove(&self, client: ClientId) {
        self.0.write().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&client);
    }

    /// Sets the panes a guest's client sees.
    pub(crate) fn let_see(&self, client: ClientId, panes: HashSet<PaneId>) {
        let mut clients = self.0.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(Recipient { guest: Some(seen), .. }) = clients.get_mut(&client) {
            *seen = panes;
        }
    }

    /// Sends `event` to one client.
    pub(crate) fn to(&self, client: ClientId, event: Event) {
        let clients = self.0.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(recipient) = clients.get(&client) {
            recipient.send(event);
        }
    }

    /// Sends `event` to every client.
    fn all(&self, event: &Event) {
        let clients = self.0.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        for recipient in clients.values() {
            recipient.send(event.clone());
        }
    }

    /// Tells `route`'s client that its request could not be done.
    pub(crate) fn error(&self, route: Route, code: ErrorCode, message: String) {
        self.to(route.client, Event::Error { request: Some(route.request), code, message });
    }
}

/// Where the answers to a request go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Route {
    pub(crate) client: ClientId,
    pub(crate) request: RequestId,
}

/// What the engine keeps of a connected client.
#[derive(Debug)]
pub(crate) struct Viewer {
    options: ClientOptions,
    pub(crate) view: Arc<View>,
    /// The overview it was sent last, where it is sent them.
    overview: Option<Arc<Overview>>,
    /// The folders its file browser shows.
    folders: Vec<PathBuf>,
    /// The panes whose agents' conversations it shows.
    pub(crate) conversations: Vec<PaneId>,
    /// Whether it watches the saved sessions, where it is sent them only then.
    watches_sessions: bool,
    /// For a guest, the sessions shared with them as last told.
    pub(crate) shared: Option<Arc<Vec<SharedSession>>>,
}

impl Viewer {
    /// Whose it is, and what it may do.
    pub(crate) fn permit(&self) -> Permit {
        self.options.permit
    }

    /// The guest, for a guest's client.
    pub(crate) fn guest(&self) -> Option<PersonId> {
        self.permit().guest()
    }

    /// Whether it is sent the saved sessions now.
    fn wants_sessions(&self) -> bool {
        self.options.sessions == SessionsSent::Always || self.watches_sessions
    }
}

/// The connected clients, each with its own view, and where their events
/// go: added and removed together.
#[derive(Debug, Default)]
pub(crate) struct Clients {
    viewers: BTreeMap<ClientId, Viewer>,
    outbox: Outbox,
}

impl Clients {
    fn add(&mut self, connect: Connect, view: Arc<View>) {
        let Connect { client, options, events } = connect;
        self.outbox.add(client, events, options.permit.guest().is_some());
        let viewer = Viewer {
            options,
            view,
            overview: None,
            folders: Vec::new(),
            conversations: Vec::new(),
            watches_sessions: false,
            shared: None,
        };
        self.viewers.insert(client, viewer);
    }

    /// Forgets `client`; whether it was connected.
    fn remove(&mut self, client: ClientId) -> bool {
        self.outbox.remove(client);
        self.viewers.remove(&client).is_some()
    }

    pub(crate) fn get(&self, client: ClientId) -> Option<&Viewer> {
        self.viewers.get(&client)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (ClientId, &Viewer)> {
        self.viewers.iter().map(|(&id, viewer)| (id, viewer))
    }

    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = (ClientId, &mut Viewer)> {
        self.viewers.iter_mut().map(|(&id, viewer)| (id, viewer))
    }

    /// The owner's clients: floon's own interface and the owner's devices.
    pub(crate) fn owners(&self) -> impl Iterator<Item = ClientId> {
        self.iter().filter(|(_, viewer)| viewer.guest().is_none()).map(|(id, _)| id)
    }

    /// Sends `event` to every client that has `right`.
    pub(crate) fn tell_all(&self, right: Right, event: &Event) {
        for (client, _) in self.iter().filter(|(_, viewer)| viewer.permit().has(right)) {
            self.to(client, event.clone());
        }
    }

    /// Sends `event` to every client that has `right`, except `client`.
    pub(crate) fn tell_others(&self, client: ClientId, right: Right, event: &Event) {
        let others = self.iter().filter(|(id, viewer)| *id != client && viewer.permit().has(right));
        for (other, _) in others {
            self.to(other, event.clone());
        }
    }

    /// Sends `event` to `client`, if it has `right`.
    pub(crate) fn tell(&self, client: ClientId, right: Right, event: Event) {
        if self.get(client).is_some_and(|viewer| viewer.permit().has(right)) {
            self.to(client, event);
        }
    }

    /// Where events go, for background jobs to answer.
    pub(crate) fn outbox(&self) -> &Outbox {
        &self.outbox
    }

    /// Sends `event` to one client.
    pub(crate) fn to(&self, client: ClientId, event: Event) {
        self.outbox.to(client, event);
    }

    /// Sends `event` to every client.
    pub(crate) fn all(&self, event: &Event) {
        self.outbox.all(event);
    }

    /// Takes the panes whose conversations `client` shows; returns those
    /// new to it, `None` for a client not connected.
    pub(crate) fn watch_conversations(
        &mut self,
        client: ClientId,
        panes: Vec<PaneId>,
    ) -> Option<Vec<PaneId>> {
        let viewer = self.viewers.get_mut(&client)?;
        let new = panes.iter().copied().filter(|pane| !viewer.conversations.contains(pane));
        let new = new.collect();
        viewer.conversations = panes;
        Some(new)
    }

    /// Takes whether `client` watches the saved sessions; returns whether
    /// it is sent them now and was not before.
    fn watch_sessions(&mut self, client: ClientId, watch: bool) -> bool {
        let Some(viewer) = self.viewers.get_mut(&client) else { return false };
        let before = viewer.wants_sessions();
        viewer.watches_sessions = watch;
        viewer.wants_sessions() && !before
    }

    /// Sends the saved sessions to the clients that want them.
    pub(crate) fn publish_sessions(&self, sessions: &Arc<AgentSessions>) {
        for (&id, viewer) in &self.viewers {
            if viewer.wants_sessions() {
                self.outbox.to(id, Event::Sessions { sessions: Arc::clone(sessions) });
            }
        }
    }

    /// The panes whose conversations any client shows.
    pub(crate) fn conversations_watched(&self) -> HashSet<PaneId> {
        self.viewers.values().flat_map(|viewer| viewer.conversations.iter().copied()).collect()
    }

    /// The clients that show the conversation in `pane`.
    pub(crate) fn watching_conversation(&self, pane: PaneId) -> Vec<ClientId> {
        let watching =
            self.viewers.iter().filter(|(_, viewer)| viewer.conversations.contains(&pane));
        watching.map(|(&id, _)| id).collect()
    }

    /// Sends each client that wants one its overview, worked out from
    /// `snapshot` with the client's own view, where it changed.
    fn publish_overviews(&mut self, snapshot: Snapshot<'_>) {
        for (&id, viewer) in &mut self.viewers {
            if !viewer.options.overview {
                continue;
            }
            let overview = Snapshot { view: &viewer.view, ..snapshot }.overview();
            if viewer.overview.as_deref() != Some(&overview) {
                let overview = Arc::new(overview);
                viewer.overview = Some(Arc::clone(&overview));
                self.outbox.to(id, Event::Overview { overview });
            }
        }
    }
}

impl Engine {
    /// Connects a client: it starts from the view saved, and learns what
    /// there is.
    pub(crate) fn connect(&mut self, connect: Connect) {
        let (client, permit) = (connect.client, connect.options.permit);
        tracing::info!(?client, ?permit, "client connected");
        let mut view = (*self.saved_view).clone();
        view.prune(&self.workspace);
        let view = Arc::new(view);
        self.clients.add(connect, Arc::clone(&view));
        let model = Seen::new(&self.workspace).model(permit, &view);
        self.clients.to(client, model);
        // Its tab's terminals may have been hidden so far.
        self.show_terminals();
        self.clients.to(client, Event::Activity { activity: Arc::clone(&self.activity) });
        if self.clients.get(client).is_some_and(Viewer::wants_sessions) {
            self.clients.to(client, Event::Sessions { sessions: Arc::clone(&self.agent_sessions) });
        }
        self.clients.to(client, Event::GitBusy { busy: self.git_work.busy() });
        self.tell_sharing(client);
        self.tell_sync(client);
        self.tell_of_parts(client);
        self.tell_table_edits(client);
        self.tell_screenshots(client);
        for message in &self.problems {
            self.clients.tell(client, Right::Host, Event::Problem { message: message.clone() });
        }
        self.publish_overviews();
    }

    /// Takes whether `client` watches the saved sessions, and sends them
    /// to it at once if it starts to.
    pub(crate) fn watch_sessions(&mut self, client: ClientId, watch: bool) {
        if self.clients.watch_sessions(client, watch) {
            self.clients.to(client, Event::Sessions { sessions: Arc::clone(&self.agent_sessions) });
        }
    }

    pub(crate) fn disconnect(&mut self, client: ClientId) {
        tracing::info!(?client, "client disconnected");
        self.presence.forget(client);
        // Its view is where its next connection goes on.
        self.remember_view();
        if self.clients.remove(client) {
            self.publish_sharing();
            self.search.forget(client);
            self.watch_folders();
            self.read_conversations();
            self.show_terminals();
        }
    }

    /// Copies of the workspace and of `client`'s view, to change.
    pub(crate) fn model(&self, client: ClientId) -> (Workspace, View) {
        let view = self.clients.get(client).map_or(&self.saved_view, |viewer| &viewer.view);
        ((*self.workspace).clone(), (**view).clone())
    }

    /// Keeps the view of floon's own interface, to save.
    pub(crate) fn remember_view(&mut self) {
        let keeper = self.clients.iter().find(|(_, viewer)| viewer.options.keeps_view);
        if let Some((_, viewer)) = keeper {
            self.saved_view = Arc::clone(&viewer.view);
        }
    }

    /// Takes the folders `client`'s file browser shows: watches what any
    /// client shows, and sends `client` what is known already of the
    /// folders new to it, which others may have watched before.
    pub(crate) fn show_folders(&mut self, client: ClientId, folders: Vec<PathBuf>) {
        let Some(viewer) = self.clients.viewers.get_mut(&client) else { return };
        let new: Vec<PathBuf> =
            folders.iter().filter(|folder| !viewer.folders.contains(folder)).cloned().collect();
        viewer.folders = folders;
        self.watch_folders();
        for (path, folder) in self.folders.listings(&new) {
            self.clients.to(client, Event::Folder { path, folder });
        }
        for (path, status) in self.folders.statuses(&new) {
            self.clients.to(client, Event::GitStatus { path, status });
        }
    }

    /// Watches the folders that any client's file browser shows.
    fn watch_folders(&mut self) {
        let mut folders: Vec<PathBuf> = Vec::new();
        for (_, viewer) in self.clients.iter() {
            for folder in &viewer.folders {
                if !folders.contains(folder) {
                    folders.push(folder.clone());
                }
            }
        }
        self.folders.watch(folders);
    }

    /// Sends a folder's new listing to the clients that show it.
    pub(crate) fn publish_folder(&self, path: &Path, folder: &Arc<Folder>) {
        for (id, viewer) in self.clients.iter() {
            if viewer.folders.iter().any(|shown| shown == path) {
                let (path, folder) = (path.to_owned(), Arc::clone(folder));
                self.clients.to(id, Event::Folder { path, folder });
            }
        }
    }

    /// Sends what git says about the repository with the work tree `path`
    /// to the clients that show a folder in it.
    pub(crate) fn publish_status(&self, path: &Path, status: &Arc<GitStatus>) {
        for (id, viewer) in self.clients.iter() {
            let shows = viewer
                .folders
                .iter()
                .any(|folder| self.folders.repository_of(folder) == Some(path));
            if shows {
                let (path, status) = (path.to_owned(), Arc::clone(status));
                self.clients.to(id, Event::GitStatus { path, status });
            }
        }
    }

    /// Sends each client its overview, where it changed.
    pub(crate) fn publish_overviews(&mut self) {
        // Told to clients that do not see the sheets.
        let workspace = Seen::new(&self.workspace).without_sheets();
        let snapshot = Snapshot {
            workspace: &workspace,
            view: &self.saved_view,
            activity: &self.activity,
            sessions: &self.agent_sessions,
        };
        self.clients.publish_overviews(snapshot);
        self.publish_sharing();
    }

    /// Tells each client of the agents that ask for attention in the
    /// projects it shows: hidden ones keep working without telling.
    pub(crate) fn tell_attention(&self, told: &[(PaneId, Attention)]) {
        for (id, viewer) in self.clients.iter() {
            // A guest is told of their sessions, wherever the owner looks.
            if viewer.guest().is_some() {
                for &(pane, attention) in told {
                    self.clients.to(id, Event::Attention { pane, attention });
                }
                continue;
            }
            for (pane, attention) in attention::shown(&self.workspace, &viewer.view, told) {
                self.clients.to(id, Event::Attention { pane, attention });
            }
        }
    }

    /// Tells every client.
    pub(crate) fn emit(&self, event: &Event) {
        self.clients.all(event);
    }

    /// Tells the client that asked that its request could not be done.
    pub(crate) fn answer_error(&self, route: Route, code: ErrorCode, message: String) {
        self.clients.outbox().error(route, code, message);
    }
}
