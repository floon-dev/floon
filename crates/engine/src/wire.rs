//! A client in another process, speaking the protocol of [`protocol::wire`]:
//! what it sends becomes the requests of an engine client, and what the
//! engine tells that client becomes messages to it, with the screens of the
//! panes it watches. How the messages travel is the caller's: a relay, a
//! socket.

use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use model::PaneId;
use protocol::{
    Answer, Command, ErrorCode, Event, Failure, FileData, Grant, PluginCall, PluginValue,
    RequestId, Right, Rights, ScreenUpdate, ShownView, Topics, VisitRequest,
    wire::{
        ClientMessage, Id, Initialize, Initialized, NotUnderstood, Notification, PROTOCOL_REVISION,
        PROTOCOL_VERSION, Program, PushAddress, ServerMessage, UnsupportedProtocolData,
    },
};
use term::Screen;
use tokio::{
    io::{AsyncWrite, AsyncWriteExt},
    sync::{OwnedSemaphorePermit, Semaphore},
    time::Instant,
};

use crate::{
    Client, ClientOptions, Due, EngineHandle, OfPlugin, ScreenSource, attachments, calls::Calls,
};

/// How often a watched screen is sent at most: often enough to follow an
/// agent's output, rarely enough that a busy terminal costs little.
const SCREEN_EVERY: Duration = Duration::from_millis(150);

/// Takes what a device says of its notifications: where they go, and
/// whether its user is away from the app.
type KeepNotifications = Box<dyn Fn(Option<PushAddress>, bool) + Send + Sync>;

/// One client in another process.
pub struct WireClient {
    handle: EngineHandle,
    screens: Arc<dyn ScreenSource>,
    /// The screens of others' sessions joined, for a client that may join
    /// them.
    visited: Option<Arc<dyn ScreenSource>>,
    options: ClientOptions,
    /// How often screens are sent at most.
    screens_every: Duration,
    /// For a guest, the panes shared with them, as the engine last said:
    /// the only screens they are sent.
    sees: Option<HashSet<PaneId>>,
    floon: String,
    /// Connected once the client initialized, in the protocol floon speaks.
    client: Option<Client>,
    /// The requests the engine has yet to answer, as the client named them.
    asked: HashMap<RequestId, Id>,
    /// The screens of the panes its view shows are sent without asking.
    follows_view: bool,
    /// The screens the client asked for.
    wanted: Vec<PaneId>,
    /// Whether the client was sent its first model.
    modelled: bool,
    /// Those it is sent, each as last sent.
    watched: HashMap<PaneId, Watched>,
    /// Those of others' sessions it is sent.
    watched_visited: HashMap<PaneId, Watched>,
    /// When the changed screens are sent next.
    screens_due: Option<Instant>,
    last_screens: Option<Instant>,
    /// Messages ready to go out.
    ready: VecDeque<ServerMessage>,
    ended: bool,
    /// Where the files that come with prompts are kept; without it, none
    /// are taken.
    attachments: Option<PathBuf>,
    /// Where its notifications are kept; without it, it has none.
    notifications: Option<KeepNotifications>,
    /// Where it may be the window, for floon's own interface.
    window: Option<WindowPlace>,
    /// Held while it is.
    in_window: Option<OwnedSemaphorePermit>,
    /// What floon asked of it, for a plugin.
    calls: Calls,
}

/// A message on its way to a client as a line of JSON. It is written bit by
/// bit, so that a client slow to read is heard meanwhile, and the engine's
/// newer screens replace those not sent.
#[derive(Debug, Default)]
pub struct OutgoingLine {
    line: Vec<u8>,
    written: usize,
}

impl OutgoingLine {
    /// Whether all of it is written: only then comes the next.
    #[must_use]
    pub fn is_sent(&self) -> bool {
        self.written == self.line.len()
    }

    /// Takes the next message.
    pub fn put(&mut self, message: &ServerMessage) {
        self.line.clear();
        self.written = 0;
        if let Err(err) = message.write(&mut self.line) {
            tracing::warn!(%err, "message not sent");
        }
        if !self.line.is_empty() {
            self.line.push(b'\n');
        }
    }

    /// Writes some of it. Nothing is lost when this is given up.
    pub async fn write_some(&mut self, to: &mut (impl AsyncWrite + Unpin)) -> std::io::Result<()> {
        match to.write(&self.line[self.written..]).await? {
            0 => Err(std::io::ErrorKind::WriteZero.into()),
            bytes => {
                self.written += bytes;
                Ok(())
            }
        }
    }
}

/// The place of the one window that shows the workspace; free again once
/// its client is dropped.
#[derive(Debug, Clone)]
pub struct WindowPlace(Arc<Semaphore>);

impl Default for WindowPlace {
    fn default() -> Self {
        Self(Arc::new(Semaphore::new(1)))
    }
}

#[derive(Default)]
struct Watched {
    sent: Option<Arc<Screen>>,
    changed: bool,
}

impl std::fmt::Debug for WireClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WireClient").field("permit", &self.options.permit).finish_non_exhaustive()
    }
}

impl WireClient {
    /// A device with `grant`; `floon` is floon's version, told as it
    /// connects.
    #[must_use]
    pub fn new(
        handle: EngineHandle,
        screens: Arc<dyn ScreenSource>,
        grant: Grant,
        floon: impl Into<String>,
    ) -> Self {
        Self::with(
            handle,
            screens,
            None,
            (ClientOptions::device(grant, Topics::NONE), SCREEN_EVERY),
            floon,
        )
    }

    /// floon's own interface, in a process of its own on this computer: it
    /// may do all, and is sent every screen as soon as it takes it. Of
    /// those given the same `window`, one at a time is a window that
    /// follows its view; the others, and all without one, ask and go, such
    /// as `floon project`.
    #[must_use]
    pub fn interface(
        handle: EngineHandle,
        screens: Arc<dyn ScreenSource>,
        visited: Arc<dyn ScreenSource>,
        window: Option<WindowPlace>,
        floon: impl Into<String>,
    ) -> Self {
        let options = ClientOptions { topics: Topics::NONE, ..ClientOptions::INTERFACE };
        let options = (options, Duration::ZERO);
        let client = Self::with(handle, screens, Some(visited), options, floon);
        Self { window, ..client }
    }

    /// The plugin `plugin`, with just these `rights`, and that to show
    /// things of its own. It reaches the files of projects alone, but
    /// nothing in the folders it names, floon's own.
    #[must_use]
    pub fn plugin(
        handle: EngineHandle,
        screens: Arc<dyn ScreenSource>,
        plugin: OfPlugin,
        rights: Rights,
        floon: impl Into<String>,
    ) -> Self {
        let mut options = ClientOptions::device(Grant::Owner, Topics::NONE);
        options.permit.rights = rights.and(Rights::of(&[Right::Ui]));
        options.plugin = Some(plugin);
        Self::with(handle, screens, None, (options, SCREEN_EVERY), floon)
    }

    fn with(
        handle: EngineHandle,
        screens: Arc<dyn ScreenSource>,
        visited: Option<Arc<dyn ScreenSource>>,
        (options, screens_every): (ClientOptions, Duration),
        floon: impl Into<String>,
    ) -> Self {
        Self {
            handle,
            screens,
            visited,
            screens_every,
            sees: options.permit.guest().map(|_| HashSet::new()),
            options,
            floon: floon.into(),
            client: None,
            asked: HashMap::new(),
            follows_view: false,
            wanted: Vec::new(),
            modelled: false,
            watched: HashMap::new(),
            watched_visited: HashMap::new(),
            screens_due: None,
            last_screens: None,
            ready: VecDeque::new(),
            ended: false,
            attachments: None,
            notifications: None,
            window: None,
            in_window: None,
            calls: Calls::default(),
        }
    }

    /// Takes the files that come with prompts, keeping them in `folder`.
    #[must_use]
    pub fn with_attachments(mut self, folder: PathBuf) -> Self {
        self.attachments = Some(folder);
        self
    }

    /// Has `keep` take what the client says of its notifications.
    #[must_use]
    pub fn with_notifications(
        mut self,
        keep: impl Fn(Option<PushAddress>, bool) + Send + Sync + 'static,
    ) -> Self {
        self.notifications = Some(Box::new(keep));
        self
    }

    /// Whether the connection is over: floon refused the client, or
    /// stopped.
    #[must_use]
    pub fn ended(&self) -> bool {
        self.ended && self.ready.is_empty()
    }

    /// Whether the client said who it is, and was let in.
    #[must_use]
    pub fn initialized(&self) -> bool {
        self.client.is_some()
    }

    /// Asks a plugin to do something; what comes of it is `due`.
    pub fn call(&mut self, call: PluginCall, due: Due) {
        let message = self.calls.ask(call, due);
        self.ready.push_back(message);
    }

    /// How many calls the plugin has not answered yet.
    #[must_use]
    pub fn calls(&self) -> usize {
        self.calls.waiting()
    }

    /// Says of all calls not answered that nothing comes of them any more,
    /// and why.
    pub fn give_up_calls(&mut self, why: &str) {
        self.calls.give_up(why);
    }

    /// Tells a plugin what its settings are.
    pub fn tell_settings(&mut self, settings: BTreeMap<String, PluginValue>) {
        let told = Notification::PluginSettings { settings };
        self.ready.push_back(ServerMessage::Notification(told));
    }

    /// Tells a plugin which of its views show.
    pub fn tell_shown(&mut self, views: Vec<ShownView>) {
        self.ready.push_back(ServerMessage::Notification(Notification::UiShown { views }));
    }

    /// How many answers it is still to be given.
    #[must_use]
    pub fn owes(&self) -> usize {
        self.asked.len() + self.ready.len()
    }

    /// Takes a message of the client's. What is answered right away comes
    /// from [`next`](Self::next).
    pub fn receive(&mut self, message: &[u8]) {
        if self.ended {
            return;
        }
        match ClientMessage::read(message) {
            Ok(ClientMessage::Initialize { id, who }) => match self.initialize(&who) {
                Ok(server) => self.ready.push_back(ServerMessage::Initialized { id, server }),
                Err(failure) => self.fail(Some(id), failure),
            },
            Ok(ClientMessage::Request { id, command }) => self.request(id, command),
            Ok(ClientMessage::Answer { id, outcome }) => self.calls.answered(&id, outcome),
            Err(NotUnderstood { id, answered: true, failure, .. }) => self.fail(id, failure),
            Err(NotUnderstood { failure, .. }) => tracing::debug!(?failure, "not understood"),
        }
    }

    /// Connects the client. One refused may not go on, but for one that
    /// says who it is once more.
    fn initialize(&mut self, who: &Initialize) -> Result<Initialized, Failure> {
        if self.client.is_some() {
            return Err(Failure::new(ErrorCode::NotInitialized, "Initialized already"));
        }
        let refuse = |this: &mut Self, code, why: &str| {
            this.ended = true;
            Failure::new(code, why)
        };
        if who.protocol != PROTOCOL_VERSION {
            let speaks = if who.protocol < PROTOCOL_VERSION { "a newer" } else { "an older" };
            let why = format!("floon speaks {speaks} protocol, version {PROTOCOL_VERSION}");
            let detail = UnsupportedProtocolData { protocol: PROTOCOL_VERSION };
            return Err(refuse(self, ErrorCode::UnsupportedProtocol, &why).with(&detail));
        }
        if who.window {
            let Some(place) = &self.window else {
                return Err(refuse(self, ErrorCode::NotAllowed, "Not a window of this computer"));
            };
            self.in_window = Arc::clone(&place.0).try_acquire_owned().ok();
            if self.in_window.is_none() {
                return Err(refuse(self, ErrorCode::WindowOpen, "Open in another window already"));
            }
        }
        tracing::info!(client = who.client.name, version = who.client.version, "client connected");
        let keeps_view = self.options.keeps_view && who.window;
        self.follows_view = who.window;
        self.client =
            Some(self.handle.connect(ClientOptions { keeps_view, ..self.options.clone() }));
        // Files come only where they are kept, from the owner.
        let takes_files = self.folder_for_files().is_some();
        Ok(Initialized {
            protocol: PROTOCOL_VERSION,
            revision: PROTOCOL_REVISION,
            server: Program { name: "floon".to_owned(), version: self.floon.clone() },
            rights: self.options.permit.rights(),
            attachments: takes_files.then_some(attachments::LIMITS),
        })
    }

    /// Has the engine do `command`, but for what the connection does.
    fn request(&mut self, id: Option<Id>, command: Command) {
        if self.client.is_none() {
            let why = "`initialize` comes first";
            return self.fail(id, Failure::new(ErrorCode::NotInitialized, why));
        }
        match self.connections_part(command) {
            Ok(Part::Answered(answer)) => {
                if let Some(id) = id {
                    self.ready.push_back(ServerMessage::Answer { id, answer });
                }
            }
            Ok(Part::Engines(command)) => {
                let Some(client) = &self.client else { return };
                if let Some(id) = id {
                    self.asked.insert(client.connection.send(command), id);
                } else {
                    client.connection.tell(command);
                }
            }
            Err(failure) => self.fail(id, failure),
        }
    }

    /// Does what of `command` is the connection's: its screens, its
    /// notifications, and the files kept for it.
    fn connections_part(&mut self, command: Command) -> Result<Part, Failure> {
        let done = Ok(Part::Answered(Answer::Done));
        command.check_named()?;
        match command {
            Command::WatchScreens { panes } => {
                if !self.options.permit.has(Right::TerminalsRead) {
                    return Err(self.options.permit.lacks(Right::TerminalsRead));
                }
                self.wanted = panes;
                self.watch_screens();
                done
            }
            Command::SetNotifications { push, away } if self.notifications.is_some() => {
                if let Some(keep) = &self.notifications {
                    keep(push, away);
                }
                done
            }
            // The engine refuses files from a client that may not bring any.
            Command::ReadAttachment { file } if self.folder_for_files().is_some() => {
                let folder = self.folder_for_files().unwrap_or_default();
                let data = attachments::read(&folder, &file)
                    .map_err(|why| Failure::new(ErrorCode::NotFound, why))?;
                Ok(Part::Answered(Answer::File(FileData { data })))
            }
            Command::Prompt { pane, text, attachments }
                if !attachments.is_empty() && self.folder_for_files().is_some() =>
            {
                let folder = self.folder_for_files().unwrap_or_default();
                let text = attachments::attach(&folder, &attachments, &text)
                    .map_err(|why| Failure::new(ErrorCode::CannotChangeFile, why))?;
                Ok(Part::Engines(Command::Prompt { pane, text, attachments: Vec::new() }))
            }
            command => {
                if let Command::Visit(VisitRequest::WatchScreens { panes, .. }) = &command {
                    self.watch_visited(panes);
                }
                Ok(Part::Engines(command))
            }
        }
    }

    /// Where files that come with prompts are kept, for one of the owner's
    /// devices.
    fn folder_for_files(&self) -> Option<PathBuf> {
        self.attachments.clone().filter(|_| self.sees.is_none())
    }

    fn fail(&mut self, id: Option<Id>, failure: Failure) {
        self.ready.push_back(ServerMessage::Failed { id, failure });
    }

    /// The next message to the client; `None` once the connection is over.
    pub async fn next(&mut self) -> Option<ServerMessage> {
        loop {
            if let Some(message) = self.ready.pop_front() {
                return Some(message);
            }
            if self.ended {
                return None;
            }
            let due = self.screens_due;
            let Some(client) = &mut self.client else {
                std::future::pending::<()>().await;
                unreachable!()
            };
            let woke = tokio::select! {
                // Events that wait first: of screens that changed several
                // times, only the last is sent.
                biased;
                event = client.events.recv() => Woke::Event(event.map(Box::new)),
                () = sleep_until(due) => Woke::Screens,
            };
            match woke {
                Woke::Event(Some(event)) => self.event(*event),
                Woke::Event(None) => self.ended = true,
                Woke::Screens => self.send_screens(),
            }
        }
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::Screen { pane } => {
                if let Some(watched) = self.watched.get_mut(&pane) {
                    watched.changed = true;
                    self.schedule_screens();
                } else if let Some(visited) = &self.visited
                    && (self.watched_visited.contains_key(&pane) || visited.screen(pane).is_some())
                {
                    self.watched_visited.entry(pane).or_default().changed = true;
                    self.schedule_screens();
                }
            }
            Event::Model { ref workspace, ref view } if self.follows_view => {
                let shown = view.active_tab(workspace).map(model::Tab::panes);
                self.wanted = shown.into_iter().flatten().map(|pane| pane.id).collect();
                self.watch_screens();
                // A tab's screens come before it shows; the first of all
                // events is the model.
                if std::mem::replace(&mut self.modelled, true) && self.screens_due.is_some() {
                    self.send_screens();
                }
                self.tell(event);
            }
            Event::Shared { sessions } if self.sees.is_some() => {
                // Only the screens of those an agent runs in.
                let live = sessions.iter().filter(|session| !session.waiting_for_agent);
                self.sees = Some(live.map(|session| session.pane).collect());
                self.watch_screens();
                self.tell(Event::Shared { sessions });
            }
            Event::ShutdownComplete => {
                self.tell(event);
                self.ended = true;
            }
            Event::Answer { request, answer } => {
                if let Some(id) = self.asked.remove(&request) {
                    self.ready.push_back(ServerMessage::Answer { id, answer });
                }
            }
            event => self.tell(event),
        }
    }

    fn tell(&mut self, event: Event) {
        self.ready.push_back(ServerMessage::Notification(Notification::Event(event)));
    }

    /// Watches the screens wanted that the client may see.
    fn watch_screens(&mut self) {
        let may = self.options.permit.has(Right::TerminalsRead);
        let sees = |pane: &PaneId| may && self.sees.as_ref().is_none_or(|sees| sees.contains(pane));
        let mut watched = HashMap::with_capacity(self.wanted.len());
        for pane in self.wanted.iter().filter(|pane| sees(pane)) {
            let screen = self.watched.remove(pane).unwrap_or(Watched { sent: None, changed: true });
            watched.insert(*pane, screen);
        }
        self.watched = watched;
        self.schedule_screens();
    }

    /// Sends the screens of others' sessions already there, as another
    /// interface watched them before: they need not change again.
    fn watch_visited(&mut self, panes: &[PaneId]) {
        let Some(visited) = &self.visited else { return };
        for pane in panes.iter().filter(|pane| visited.screen(**pane).is_some()) {
            self.watched_visited.entry(*pane).or_default().changed = true;
        }
        self.schedule_screens();
    }

    fn schedule_screens(&mut self) {
        if self.screens_due.is_none()
            && self.watched.values().chain(self.watched_visited.values()).any(|w| w.changed)
        {
            let now = Instant::now();
            let due = self.last_screens.map_or(now, |last| (last + self.screens_every).max(now));
            self.screens_due = Some(due);
        }
    }

    fn send_screens(&mut self) {
        self.screens_due = None;
        self.last_screens = Some(Instant::now());
        for (pane, watched) in &mut self.watched {
            if !std::mem::take(&mut watched.changed) {
                continue;
            }
            let Some(screen) = self.screens.screen(*pane) else { continue };
            if let Some(update) = ScreenUpdate::between(watched.sent.as_deref(), &screen) {
                let screen = Notification::Screen { pane: *pane, update };
                self.ready.push_back(ServerMessage::Notification(screen));
            }
            watched.sent = Some(screen);
        }
        let Some(visited) = &self.visited else { return };
        self.watched_visited.retain(|pane, watched| {
            if !std::mem::take(&mut watched.changed) {
                return true;
            }
            let screen = visited.screen(*pane);
            let update = screen
                .as_deref()
                .and_then(|screen| ScreenUpdate::between(watched.sent.as_deref(), screen));
            if update.is_some() || screen.is_none() {
                let screen = Notification::VisitedScreen { pane: *pane, update };
                self.ready.push_back(ServerMessage::Notification(screen));
            }
            watched.sent = screen;
            watched.sent.is_some()
        });
    }
}

/// What of a request is left once the connection did its part.
enum Part {
    /// Nothing: this is the answer.
    Answered(Answer),
    Engines(Command),
}

/// What [`WireClient::next`] woke up for.
enum Woke {
    Event(Option<Box<Event>>),
    Screens,
}

/// Waits until `due`, or forever without one.
async fn sleep_until(due: Option<Instant>) {
    match due {
        // Due already: a timer would round it up to the next millisecond.
        Some(due) if due <= Instant::now() => {}
        Some(due) => tokio::time::sleep_until(due).await,
        None => std::future::pending().await,
    }
}
