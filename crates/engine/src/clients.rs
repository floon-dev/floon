//! The user interfaces connected to the engine: floon's own terminal
//! interface, and later apps in other processes. Each has its own view of
//! the workspace and is told the events it subscribed to.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc, RwLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

use client::{Client, Connection, Screens, Transport};
use model::{PaneId, PersonId, PluginId, Project, TabKind, View, Workspace};
use protocol::{
    Answer, Attention, Command, DeviceRequest, Devices, Event, Failure, Folder, GitStatus, Grant,
    Overview, Permit, PluginContent, PluginTone, PluginViewIn, Plugins, RequestId, Right,
    SharedSession, Snapshot, Subscribed, Topic, Topics, UpdateRequest, Updates, VisitRequest,
    Visits,
};
use tokio::sync::mpsc::UnboundedSender;

use crate::{
    Engine, attention,
    due::Due,
    parts::{ForPlugins, FromPart},
    presence::Presence,
};

/// Names a connected client, for as long as it is connected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ClientId(pub(crate) u64);

/// What a client is to the engine: what it may do, and what it is sent.
#[derive(Debug, Clone)]
pub struct ClientOptions {
    pub permit: Permit,
    /// The events it is told, until it chooses others
    /// ([`Command::Subscribe`]).
    pub topics: Topics,
    /// Whether its view is the one saved.
    pub keeps_view: bool,
    /// For a plugin, which.
    pub plugin: Option<OfPlugin>,
}

/// What a plugin's client is. It is not trusted with the whole disk.
#[derive(Debug, Clone)]
pub struct OfPlugin {
    pub id: PluginId,
    /// It reaches files and repositories of the projects alone, and nothing
    /// in these folders, which are floon's own.
    pub projects_but: Arc<[PathBuf]>,
}

impl ClientOptions {
    /// floon's own interface.
    pub const INTERFACE: Self = Self {
        permit: Permit::INTERFACE,
        topics: Topics::INTERFACE,
        keeps_view: true,
        plugin: None,
    };

    /// A part of floon working for the owner's devices, such as their
    /// notifications and invites, told of `topics`.
    #[must_use]
    pub const fn service(topics: Topics) -> Self {
        Self { permit: Permit::SERVICE, topics, keeps_view: false, plugin: None }
    }

    /// A device of the owner's, or of a guest's, told of `topics`; a guest
    /// always of what is shared with them ([`Topics::GUEST`]).
    #[must_use]
    pub const fn device(grant: Grant, topics: Topics) -> Self {
        let topics = match grant {
            Grant::Owner => topics,
            Grant::Guest(_) => topics.and(Topics::GUEST),
        };
        Self { permit: Permit::device(grant), topics, keeps_view: false, plugin: None }
    }
}

/// The workspace as clients see it: each with the kinds of tabs it may.
/// Worked out once for all that see the same.
pub(crate) struct Seen<'a> {
    whole: &'a Arc<Workspace>,
    /// By whether they see sheets, and pages.
    parts: Vec<([bool; 2], Arc<Workspace>)>,
}

impl<'a> Seen<'a> {
    pub(crate) fn new(whole: &'a Arc<Workspace>) -> Self {
        Self { whole, parts: Vec::new() }
    }

    /// The workspace with its terminals alone.
    pub(crate) fn terminals(&mut self) -> Arc<Workspace> {
        self.by([false; 2])
    }

    fn by(&mut self, sees @ [sheets, pages]: [bool; 2]) -> Arc<Workspace> {
        let kinds = |kind| match kind {
            TabKind::Terminals => true,
            TabKind::Sheet => sheets,
            TabKind::Page => pages,
        };
        if let Some((_, part)) = self.parts.iter().find(|(known, _)| *known == sees) {
            return Arc::clone(part);
        }
        let part = if self.whole.is_seen_whole(kinds) {
            Arc::clone(self.whole)
        } else {
            Arc::new(self.whole.as_seen(kinds))
        };
        self.parts.push((sees, Arc::clone(&part)));
        part
    }

    /// The model a client with `permit` is sent, with its `view`.
    pub(crate) fn model(&mut self, permit: Permit, view: &Arc<View>) -> Event {
        let workspace = self.by([permit.sees(TabKind::Sheet), permit.sees(TabKind::Page)]);
        let mut view = Arc::clone(view);
        if !Arc::ptr_eq(&workspace, self.whole) {
            Arc::make_mut(&mut view).prune(&workspace);
        }
        // Which plugins the user has is for those who may see them.
        if !permit.has(Right::Plugins) && view.names_plugins() {
            Arc::make_mut(&mut view).forget_plugins(|_| true);
        }
        Event::Model { workspace, view }
    }
}

/// What reaches the engine from its clients.
#[derive(Debug)]
pub(crate) enum Incoming {
    Connect(Connect),
    Request {
        client: ClientId,
        request: Option<RequestId>,
        command: Command,
    },
    Disconnect(ClientId),
    /// From the part of floon that serves the user's devices.
    Devices(FromPart<DeviceRequest, Devices>),
    /// From the part of floon that joins others' sessions.
    Visits(FromPart<VisitRequest, Visits>),
    /// What the part that updates floon says.
    Updates(FromPart<UpdateRequest, Updates>),
    /// From the part that runs plugins.
    Plugins(FromPart<ForPlugins, Plugins>),
    /// What a plugin's view shows.
    PluginContent(PluginViewIn, Arc<PluginContent>),
    /// A plugin tells the user something.
    PluginNotice(PluginId, String, PluginTone),
    /// A part's answer to a request.
    Settled(Due, Result<Answer, Failure>),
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

    /// Connects a client: it is told how things are, then every change, of
    /// the topics it is connected with; the workspace first.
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
    fn send(&self, request: Option<RequestId>, command: Command) {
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
/// Every event passes here, whoever sends it: a client is told only what
/// its permit lets it hear ([`Permit::hears`]), of that what it subscribed
/// to, and a guest only of the panes shared with them
/// ([`Event::for_guest`]).
#[derive(Debug, Clone, Default)]
pub(crate) struct Outbox(Arc<RwLock<HashMap<ClientId, Recipient>>>);

#[derive(Debug)]
struct Recipient {
    permit: Permit,
    topics: Topics,
    events: UnboundedSender<Event>,
    /// For a guest, the panes they see.
    guest: Option<HashSet<PaneId>>,
}

impl Recipient {
    fn send(&self, event: Event) {
        let told = event.topic().is_none_or(|topic| self.topics.has(topic));
        if !told || !self.permit.hears(&event) {
            return;
        }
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
    fn add(&self, client: ClientId, events: UnboundedSender<Event>, options: &ClientOptions) {
        let ClientOptions { permit, topics, .. } = *options;
        let guest = permit.guest().map(|_| HashSet::new());
        let recipient = Recipient { permit, topics, events, guest };
        self.0.write().unwrap_or_else(std::sync::PoisonError::into_inner).insert(client, recipient);
    }

    fn remove(&self, client: ClientId) {
        self.0.write().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&client);
    }

    /// Sets the events a client is told.
    fn subscribe(&self, client: ClientId, topics: Topics) {
        let mut clients = self.0.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(recipient) = clients.get_mut(&client) {
            recipient.topics = topics;
        }
    }

    /// Sets the panes a guest's client sees.
    pub(crate) fn let_see(&self, client: ClientId, panes: HashSet<PaneId>) {
        let mut clients = self.0.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(Recipient { guest: Some(seen), .. }) = clients.get_mut(&client) {
            *seen = panes;
        }
    }

    /// Sends `event` to one client, if it may hear it.
    pub(crate) fn to(&self, client: ClientId, event: Event) {
        let clients = self.0.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(recipient) = clients.get(&client) {
            recipient.send(event);
        }
    }

    /// Sends `event` to every client that may hear it.
    fn all(&self, event: &Event) {
        let clients = self.0.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        for recipient in clients.values() {
            recipient.send(event.clone());
        }
    }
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
    /// The plugins' views it shows.
    plugin_views: Vec<PluginViewIn>,
    /// For a guest, the sessions shared with them as last told.
    pub(crate) shared: Option<Arc<Vec<SharedSession>>>,
}

impl Viewer {
    /// Whose it is, and what it may do.
    pub(crate) fn permit(&self) -> Permit {
        self.options.permit
    }

    /// The folders that are not for it, if it reaches the projects alone.
    pub(crate) fn projects_but(&self) -> Option<&[PathBuf]> {
        self.options.plugin.as_ref().map(|plugin| &*plugin.projects_but)
    }

    /// The plugin, for a plugin's client.
    pub(crate) fn plugin(&self) -> Option<&PluginId> {
        self.options.plugin.as_ref().map(|plugin| &plugin.id)
    }

    /// The guest, for a guest's client.
    pub(crate) fn guest(&self) -> Option<PersonId> {
        self.permit().guest()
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
        self.outbox.add(client, events, &options);
        let viewer = Viewer {
            options,
            view,
            overview: None,
            folders: Vec::new(),
            conversations: Vec::new(),
            plugin_views: Vec::new(),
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

    /// Those that have `right`.
    pub(crate) fn having(&self, right: Right) -> impl Iterator<Item = ClientId> {
        self.iter().filter(move |(_, viewer)| viewer.permit().has(right)).map(|(id, _)| id)
    }

    /// Where events go, for background jobs to answer.
    pub(crate) fn outbox(&self) -> &Outbox {
        &self.outbox
    }

    /// Sends `event` to one client, if it may hear it.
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

    /// Takes the plugins' views `client` shows; returns those new to it,
    /// `None` for a client not connected.
    pub(crate) fn watch_plugins(
        &mut self,
        client: ClientId,
        views: Vec<PluginViewIn>,
    ) -> Option<Vec<PluginViewIn>> {
        let viewer = self.viewers.get_mut(&client)?;
        let new = views.iter().filter(|view| !viewer.plugin_views.contains(view)).cloned();
        let new = new.collect();
        viewer.plugin_views = views;
        Some(new)
    }

    /// The plugins' views any client shows.
    pub(crate) fn plugin_views(&self) -> BTreeSet<PluginViewIn> {
        self.viewers.values().flat_map(|viewer| viewer.plugin_views.iter().cloned()).collect()
    }

    /// The clients that show the plugin's view `at`.
    pub(crate) fn watching_plugin(&self, at: &PluginViewIn) -> Vec<ClientId> {
        let watching = self.viewers.iter().filter(|(_, viewer)| viewer.plugin_views.contains(at));
        watching.map(|(&id, _)| id).collect()
    }

    /// Sends each client that wants one its overview, worked out from
    /// `snapshot` with the client's own view, where it changed.
    fn publish_overviews(&mut self, snapshot: Snapshot<'_>) {
        for (&id, viewer) in &mut self.viewers {
            if !viewer.options.topics.has(Topic::Overview) {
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
        let (client, options) = (connect.client, connect.options.clone());
        tracing::info!(?client, permit = ?options.permit, "client connected");
        let mut view = (*self.saved_view).clone();
        view.prune(&self.workspace);
        self.clients.add(connect, Arc::new(view));
        // Its tab's terminals may have been hidden so far.
        self.show_terminals();
        self.tell_topics(client, options.topics);
        self.publish_overviews();
    }

    /// Tells `client` the events in `topics` from now on, and no others;
    /// answers with those it has the right to.
    pub(crate) fn subscribe(&mut self, client: ClientId, topics: &[Topic]) -> Answer {
        let Some(viewer) = self.clients.viewers.get_mut(&client) else { return Answer::Done };
        let permit = viewer.permit();
        let may = |topic: &Topic| {
            permit.guest().is_some() || topic.right().is_none_or(|right| permit.has(right))
        };
        let events: Vec<Topic> = topics.iter().copied().filter(may).collect();
        let mut wanted = Topics::of(&events);
        if permit.guest().is_some() {
            wanted = wanted.and(Topics::GUEST);
        }
        let before = std::mem::replace(&mut viewer.options.topics, wanted);
        if !wanted.has(Topic::Overview) {
            viewer.overview = None;
        }
        self.clients.outbox.subscribe(client, wanted);
        let new: Vec<Topic> = wanted.iter().filter(|topic| !before.has(*topic)).collect();
        self.tell_topics(client, Topics::of(&new));
        if new.contains(&Topic::Overview) {
            self.publish_overviews();
        }
        Answer::Subscribed(Subscribed { events })
    }

    /// Tells `client`, new to them, how things are in `topics`. Its
    /// overview is told when they are published.
    fn tell_topics(&self, client: ClientId, topics: Topics) {
        let Some(viewer) = self.clients.get(client) else { return };
        let tell = |event| self.clients.to(client, event);
        for topic in topics.iter() {
            match topic {
                Topic::Workspace => {
                    tell(Seen::new(&self.workspace).model(viewer.permit(), &viewer.view));
                }
                Topic::Activity => tell(Event::Activity { activity: Arc::clone(&self.activity) }),
                Topic::Focus => tell(Event::Focus { panes: Arc::clone(&self.focus) }),
                Topic::Sessions => {
                    tell(Event::Sessions { sessions: Arc::clone(&self.agent_sessions) });
                }
                Topic::GitBusy => tell(Event::GitBusy { busy: self.git_work.busy() }),
                Topic::Sharing => self.tell_sharing(client),
                Topic::Shared => {
                    if let Some(sessions) = &viewer.shared {
                        tell(Event::Shared { sessions: Arc::clone(sessions) });
                    }
                }
                Topic::Sync => self.tell_sync(client),
                Topic::Devices | Topic::Visits | Topic::Updates | Topic::Plugins => {
                    tell(self.state_of_part(topic));
                }
                Topic::TableEdits => self.tell_table_edits(client),
                Topic::Screenshots => self.tell_screenshots(client),
                Topic::Problem => {
                    for message in &self.problems {
                        tell(Event::Problem { message: message.clone() });
                    }
                }
                // These tell what happens, not how things are.
                Topic::Overview
                | Topic::Attention
                | Topic::PluginNotice
                | Topic::Joined
                | Topic::Unshared
                | Topic::Failed => {}
            }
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
            self.show_plugin_views();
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

    /// Tells which terminal the user looks at in each project, where that
    /// changed. A tab without terminals leaves the one before.
    pub(crate) fn publish_focus(&mut self) {
        let of = |project: &Project| {
            let tab = self.saved_view.active_tab_of(project)?;
            let before = || {
                let pane = self.focus.get(&project.id)?;
                project.tabs.iter().any(|tab| tab.pane(*pane).is_some()).then_some(*pane)
            };
            Some((project.id, self.saved_view.focused_in(tab).or_else(before)?))
        };
        let panes: BTreeMap<_, _> = self.workspace.projects.iter().filter_map(of).collect();
        if panes != *self.focus {
            self.focus = Arc::new(panes);
            self.clients.all(&Event::Focus { panes: Arc::clone(&self.focus) });
        }
    }

    /// Has no view name the plugins that are `gone` for good.
    pub(crate) fn forget_plugins(&mut self, gone: &[PluginId]) {
        let is_gone = |id: &PluginId| gone.contains(id);
        let mut changed = Vec::new();
        for (id, viewer) in self.clients.iter_mut() {
            let mut view = (*viewer.view).clone();
            view.forget_plugins(is_gone);
            if view != *viewer.view {
                viewer.view = Arc::new(view);
                changed.push(id);
            }
        }
        Arc::make_mut(&mut self.saved_view).forget_plugins(is_gone);
        self.unsaved = true;
        let mut seen = Seen::new(&self.workspace);
        for (id, viewer) in self.clients.iter().filter(|(id, _)| changed.contains(id)) {
            self.clients.to(id, seen.model(viewer.permit(), &viewer.view));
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
        // It is about terminals alone.
        let workspace = Seen::new(&self.workspace).terminals();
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
}
