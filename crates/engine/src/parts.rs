//! What parts of floon beside the engine do for its interfaces: serving
//! the user's devices (the `remote` crate), joining others' sessions (the
//! `guest` crate), and updating floon (`service`). The engine keeps nothing
//! of it: it passes on what
//! an interface asks, and tells every interface that has the right how
//! things are. A part holds a [`PartServer`]; the engine's end is a
//! [`Desk`].

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use model::PaneId;
use protocol::{
    DeviceRequest, Devices, ErrorCode, Event, Right, ScreenUpdate, UpdateRequest, Updates,
    VisitRequest, Visits,
};
use term::Screen;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use crate::{
    ClientId, Engine, EngineHandle, ScreenSource,
    clients::{Incoming, Route},
};

/// What reaches the engine from a part that takes `Request`s and tells its
/// `State`.
#[derive(Debug)]
pub(crate) enum FromPart<Request, State> {
    /// It serves from now on, and takes requests here.
    Serving(UnboundedSender<Request>),
    /// How things are now.
    Now(Arc<State>),
}

/// A part's end: what is asked of it, and where it tells how things are.
#[derive(Debug)]
pub struct PartServer<Request, State> {
    engine: UnboundedSender<Incoming>,
    /// Names the part to the engine.
    from: fn(FromPart<Request, State>) -> Incoming,
    requests: UnboundedReceiver<Request>,
    told: Arc<State>,
}

/// The end of the part that serves the user's devices.
pub type DeviceServer = PartServer<DeviceRequest, Devices>;
/// The end of the part that joins others' sessions.
pub type VisitServer = PartServer<VisitRequest, Visits>;
/// The end of the part that updates floon.
pub type UpdateServer = PartServer<UpdateRequest, Updates>;

impl<Request, State: Default + PartialEq> PartServer<Request, State> {
    fn start(
        engine: &UnboundedSender<Incoming>,
        from: fn(FromPart<Request, State>) -> Incoming,
    ) -> Self {
        let (server, requests) = mpsc::unbounded_channel();
        let _ = engine.send(from(FromPart::Serving(server)));
        Self { engine: engine.clone(), from, requests, told: Arc::default() }
    }

    /// What an interface asks next; none once the engine stopped.
    pub async fn next(&mut self) -> Option<Request> {
        self.requests.recv().await
    }

    /// Tells the interfaces how things are, if that changed.
    pub fn publish(&mut self, state: State) {
        if *self.told != state {
            self.told = Arc::new(state);
            let _ = self.engine.send((self.from)(FromPart::Now(Arc::clone(&self.told))));
        }
    }
}

/// The engine's end of a part.
#[derive(Debug)]
pub(crate) struct Desk<Request, State> {
    server: Option<UnboundedSender<Request>>,
    /// How things are, as last told.
    state: Arc<State>,
}

impl<Request, State: Default> Default for Desk<Request, State> {
    fn default() -> Self {
        Self { server: None, state: Arc::default() }
    }
}

impl<Request, State> Desk<Request, State> {
    /// Takes what the part says; how things are, if it said so.
    fn hear(&mut self, from: FromPart<Request, State>) -> Option<Arc<State>> {
        match from {
            FromPart::Serving(server) => {
                self.server = Some(server);
                None
            }
            FromPart::Now(state) => {
                self.state = Arc::clone(&state);
                Some(state)
            }
        }
    }

    /// Passes `request` on; whether a part serves it.
    fn ask(&self, request: Request) -> bool {
        self.server.as_ref().is_some_and(|server| server.send(request).is_ok())
    }
}

/// The screens of others' sessions, as their floons send them: apart from
/// this floon's own, which its devices may watch.
#[derive(Debug, Default)]
pub(crate) struct VisitedScreens(Mutex<HashMap<PaneId, Arc<Screen>>>);

impl VisitedScreens {
    fn lock(&self) -> MutexGuard<'_, HashMap<PaneId, Arc<Screen>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl ScreenSource for VisitedScreens {
    fn screen(&self, pane: PaneId) -> Option<Arc<Screen>> {
        self.lock().get(&pane).cloned()
    }
}

/// Where the part that joins others' sessions puts their screens.
#[derive(Debug)]
pub struct ScreensInto {
    screens: Arc<VisitedScreens>,
    engine: UnboundedSender<Incoming>,
}

impl ScreensInto {
    /// Brings the screen of `pane` up to date.
    pub fn update(&self, pane: PaneId, update: &ScreenUpdate) {
        let mut screens = self.screens.lock();
        let screen = update.apply(screens.get(&pane).map(Arc::as_ref));
        screens.insert(pane, Arc::new(screen));
        drop(screens);
        self.changed(pane);
    }

    /// Forgets the screens of `panes`.
    pub fn forget(&self, panes: impl IntoIterator<Item = PaneId>) {
        for pane in panes {
            if self.screens.lock().remove(&pane).is_some() {
                self.changed(pane);
            }
        }
    }

    fn changed(&self, pane: PaneId) {
        let _ = self.engine.send(Incoming::VisitedScreen(pane));
    }
}

impl EngineHandle {
    /// Takes over serving the user's devices.
    #[must_use]
    pub fn serve_devices(&self) -> DeviceServer {
        PartServer::start(self.incoming(), Incoming::Devices)
    }

    /// Takes over joining others' sessions, and showing their screens.
    #[must_use]
    pub fn serve_visits(&self) -> (VisitServer, ScreensInto) {
        let engine = self.incoming();
        let screens = ScreensInto { screens: self.visited(), engine: engine.clone() };
        (PartServer::start(engine, Incoming::Visits), screens)
    }

    /// Takes over updating floon.
    #[must_use]
    pub fn serve_updates(&self) -> UpdateServer {
        PartServer::start(self.incoming(), Incoming::Updates)
    }
}

impl Engine {
    pub(crate) fn on_devices(&mut self, from: FromPart<DeviceRequest, Devices>) {
        if let Some(devices) = self.devices.hear(from) {
            self.clients.tell_all(Right::Devices, &Event::Devices { devices });
        }
    }

    pub(crate) fn on_visits(&mut self, from: FromPart<VisitRequest, Visits>) {
        if let Some(visits) = self.visits.hear(from) {
            self.clients.tell_all(Right::Visits, &Event::Visits { visits });
        }
    }

    pub(crate) fn on_updates(&mut self, from: FromPart<UpdateRequest, Updates>) {
        if let Some(updates) = self.updates.hear(from) {
            self.clients.tell_all(Right::Host, &Event::Updates { updates });
        }
    }

    pub(crate) fn on_visited_screen(&self, pane: PaneId) {
        self.clients.tell_all(Right::Visits, &Event::Screen { pane });
    }

    /// Tells `client`, just connected, how things are in the parts it has
    /// the right to.
    pub(crate) fn tell_of_parts(&self, client: ClientId) {
        let devices = Arc::clone(&self.devices.state);
        self.clients.tell(client, Right::Devices, Event::Devices { devices });
        let visits = Arc::clone(&self.visits.state);
        self.clients.tell(client, Right::Visits, Event::Visits { visits });
        let updates = Arc::clone(&self.updates.state);
        self.clients.tell(client, Right::Host, Event::Updates { updates });
    }

    pub(crate) fn device_request(&self, route: Route, request: DeviceRequest) {
        if !self.devices.ask(request) {
            self.not_served(route, "This floon serves no devices");
        }
    }

    pub(crate) fn visit_request(&self, route: Route, request: VisitRequest) {
        if !self.visits.ask(request) {
            self.not_served(route, "This floon joins no sessions");
        }
    }

    pub(crate) fn update_request(&self, route: Route, request: UpdateRequest) {
        if !self.updates.ask(request) {
            self.not_served(route, "This floon does not update itself");
        }
    }

    fn not_served(&self, route: Route, why: &str) {
        self.answer_error(route, ErrorCode::NotAllowed, why.to_owned());
    }
}
