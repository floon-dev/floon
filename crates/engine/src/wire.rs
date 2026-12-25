//! A client in another process, speaking the protocol of [`protocol::wire`]:
//! what it sends becomes the requests of an engine client, and what the
//! engine tells that client becomes messages to it, with the screens of the
//! panes it watches. How the messages travel is the caller's: a relay, a
//! socket.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use model::PaneId;
use protocol::{
    Command, ErrorCode, Event, Grant, Right, Rights, ScreenUpdate, VisitRequest,
    wire::{ClientMessage, Refusal, ServerMessage, greet, refused},
};
use term::Screen;
use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore},
    time::Instant,
};

use crate::{Client, ClientOptions, EngineHandle, ScreenSource, SessionsSent, attachments};

/// How often a watched screen is sent at most: often enough to follow an
/// agent's output, rarely enough that a busy terminal costs little.
const SCREEN_EVERY: Duration = Duration::from_millis(150);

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
    /// Connected once the client said hello in a protocol floon speaks.
    client: Option<Client>,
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
    /// Where it may be the window, for floon's own interface.
    window: Option<WindowPlace>,
    /// Held while it is.
    in_window: Option<OwnedSemaphorePermit>,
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
    /// A device with `grant`; `floon` is floon's version, told in the
    /// welcome.
    #[must_use]
    pub fn new(
        handle: EngineHandle,
        screens: Arc<dyn ScreenSource>,
        grant: Grant,
        floon: impl Into<String>,
    ) -> Self {
        Self::with(handle, screens, None, (ClientOptions::device(grant), SCREEN_EVERY), floon)
    }

    /// floon's own interface, in a process of its own on this computer: it
    /// may do all, and is sent every screen as soon as it takes it. Of
    /// those given the same `window`, one at a time is a window that
    /// follows its view; the others ask and go, such as `floon project`.
    #[must_use]
    pub fn interface(
        handle: EngineHandle,
        screens: Arc<dyn ScreenSource>,
        visited: Arc<dyn ScreenSource>,
        window: WindowPlace,
        floon: impl Into<String>,
    ) -> Self {
        let options = (ClientOptions::INTERFACE, Duration::ZERO);
        let client = Self::with(handle, screens, Some(visited), options, floon);
        Self { window: Some(window), ..client }
    }

    /// A client of the owner's with just these `rights`, such as a plugin.
    #[must_use]
    pub fn limited(
        handle: EngineHandle,
        screens: Arc<dyn ScreenSource>,
        rights: Rights,
        floon: impl Into<String>,
    ) -> Self {
        let mut options = ClientOptions::device(Grant::Owner);
        options.permit.rights = rights;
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
            options,
            screens_every,
            sees: options.permit.guest().map(|_| HashSet::new()),
            floon: floon.into(),
            client: None,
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
            window: None,
            in_window: None,
        }
    }

    /// Takes the files that come with prompts, keeping them in `folder`.
    #[must_use]
    pub fn with_attachments(mut self, folder: PathBuf) -> Self {
        self.attachments = Some(folder);
        self
    }

    /// Whether the connection is over: floon refused the client, or
    /// stopped.
    #[must_use]
    pub fn ended(&self) -> bool {
        self.ended && self.ready.is_empty()
    }

    /// Takes a message of the client's. What it answers right away comes
    /// from [`next`](Self::next).
    pub fn receive(&mut self, message: ClientMessage) {
        match message {
            ClientMessage::Hello(hello) => {
                if self.client.is_some() || self.ended {
                    return;
                }
                // Files come only where they are kept, from the owner.
                let takes_files = self.attachments.is_some() && self.sees.is_none();
                let mut answer =
                    greet(&hello, &self.floon, takes_files.then_some(attachments::LIMITS));
                if hello.follow_view
                    && let Some(window) = &self.window
                    && let ServerMessage::Welcome { .. } = answer
                {
                    self.in_window = Arc::clone(&window.0).try_acquire_owned().ok();
                    if self.in_window.is_none() {
                        answer = refused(Refusal::WindowOpen);
                    }
                }
                if matches!(answer, ServerMessage::Welcome { .. }) {
                    tracing::info!(
                        client = hello.client,
                        version = hello.version,
                        "client connected"
                    );
                    let sessions = if hello.sessions_on_request {
                        SessionsSent::WhileWatched
                    } else {
                        SessionsSent::Always
                    };
                    let keeps_view = self.options.keeps_view && hello.follow_view;
                    let options = ClientOptions { sessions, keeps_view, ..self.options };
                    self.follows_view = hello.follow_view && self.sees.is_none();
                    self.client = Some(self.handle.connect(options));
                } else {
                    self.ended = true;
                }
                self.ready.push_back(answer);
            }
            ClientMessage::Request { id, command } => {
                if self.client.is_none() {
                    return;
                }
                // Files are kept and read here, by the connection of one of
                // the owner's devices; the engine refuses them from any other
                // client.
                let folder = self.attachments.clone().filter(|_| self.sees.is_none());
                let command = match (command, folder) {
                    (Command::ReadAttachment { file }, Some(folder)) => {
                        let event = match attachments::read(&folder, &file) {
                            Ok(data) => Event::Attachment { request: id, file, data },
                            Err(message) => Event::Error {
                                request: Some(id),
                                code: ErrorCode::NotFound,
                                message,
                            },
                        };
                        self.ready.push_back(ServerMessage::Event(event));
                        return;
                    }
                    (Command::Prompt { pane, text, attachments }, Some(folder))
                        if !attachments.is_empty() =>
                    {
                        match attachments::attach(&folder, &attachments, &text) {
                            Ok(text) => Command::Prompt { pane, text, attachments: Vec::new() },
                            Err(message) => {
                                let code = ErrorCode::CannotChangeFile;
                                let error = Event::Error { request: Some(id), code, message };
                                self.ready.push_back(ServerMessage::Event(error));
                                return;
                            }
                        }
                    }
                    (command, _) => command,
                };
                if let Command::Visit(VisitRequest::WatchScreens { panes, .. }) = &command {
                    self.watch_visited(panes);
                }
                if let Some(client) = &self.client {
                    client.connection.send_as(id, command);
                }
            }
            // The device's, not the engine's: its connection keeps it.
            ClientMessage::Notifications { .. } => {}
            ClientMessage::WatchScreens { panes } => {
                self.wanted = panes;
                self.watch_screens();
            }
        }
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
                self.ready.push_back(ServerMessage::Event(event));
            }
            Event::Shared { sessions } if self.sees.is_some() => {
                // Only the screens of those an agent runs in.
                let live = sessions.iter().filter(|session| !session.waiting_for_agent);
                self.sees = Some(live.map(|session| session.pane).collect());
                self.watch_screens();
                self.ready.push_back(ServerMessage::Event(Event::Shared { sessions }));
            }
            Event::ShutdownComplete => {
                self.ready.push_back(ServerMessage::Event(event));
                self.ended = true;
            }
            event => self.ready.push_back(ServerMessage::Event(event)),
        }
    }

    /// Watches the screens wanted that the client may see.
    fn watch_screens(&mut self) {
        let may = self.options.permit.has(Right::Terminals);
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
                self.ready.push_back(ServerMessage::Screen { pane: *pane, update });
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
                self.ready.push_back(ServerMessage::VisitedScreen { pane: *pane, update });
            }
            watched.sent = screen;
            watched.sent.is_some()
        });
    }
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
