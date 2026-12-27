//! What parts of floon beside the engine do for its interfaces: serving
//! the user's devices (the `remote` crate), joining others' sessions (the
//! `guest` crate), running plugins (the `plugins` crate), and updating floon
//! (`service`). The engine keeps nothing of it: it passes on what an
//! interface asks, and tells every interface that has the right how things
//! are. A part holds a [`PartServer`]; the engine's end is a
//! [`Desk`].

use std::{collections::BTreeSet, path::PathBuf, sync::Arc};

use client::Screens;
use model::PaneId;
use protocol::{
    AccountRequest, Answer, DeviceRequest, Devices, ErrorCode, Event, Failure, PluginContent,
    PluginId, PluginRequest, PluginTone, PluginViewIn, Plugins, Right, ScreenUpdate, Topic,
    UiRequest, UpdateRequest, Updates, VisitRequest, Visits,
};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use crate::{
    Engine, EngineHandle,
    clients::{Incoming, Viewer},
    due::Due,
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
/// The end of the part that runs plugins. It answers itself, as only it can
/// tell whether a folder holds a plugin.
pub type PluginServer = PartServer<ForPlugins, Plugins>;

/// What the part that runs plugins is asked or told.
#[derive(Debug)]
pub enum ForPlugins {
    /// The user wants something of it.
    Asked(PluginRequest, Due),
    /// A plugin wants to show something.
    Ui(PluginId, UiRequest, Due),
    /// A plugin wants to do something as the user.
    Account(PluginId, AccountRequest, Due),
    /// These views show now, in any interface.
    Shown(BTreeSet<PluginViewIn>),
    /// The folders of the projects there are now. Told first of all.
    Projects(Vec<PathBuf>),
}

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

    /// Gives the answer that is `due`, after what was published before.
    pub fn answer(&self, due: Due, outcome: Result<Answer, Failure>) {
        let _ = self.engine.send(Incoming::Settled(due, outcome));
    }
}

impl PluginServer {
    /// Tells what a plugin's view shows, to those that show it.
    pub fn show(&self, at: PluginViewIn, content: PluginContent) {
        let _ = self.engine.send(Incoming::PluginContent(at, Arc::new(content)));
    }

    /// Tells the user something a plugin says.
    pub fn notify(&self, plugin: PluginId, message: String, tone: PluginTone) {
        let _ = self.engine.send(Incoming::PluginNotice(plugin, message, tone));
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
        self.pass(request).is_ok()
    }

    /// Passes `request` on; it comes back where no part serves it.
    fn pass(&self, request: Request) -> Result<(), Request> {
        match &self.server {
            Some(server) => server.send(request).map_err(|unsent| unsent.0),
            None => Err(request),
        }
    }
}

/// Where the part that joins others' sessions puts their screens.
#[derive(Debug)]
pub struct ScreensInto {
    /// Apart from this floon's own, which its devices may watch.
    screens: Arc<Screens>,
    engine: UnboundedSender<Incoming>,
}

impl ScreensInto {
    /// Brings the screen of `pane` up to date.
    pub fn update(&self, pane: PaneId, update: &ScreenUpdate) {
        self.screens.update(pane, update);
        self.changed(pane);
    }

    /// Forgets the screens of `panes`.
    pub fn forget(&self, panes: impl IntoIterator<Item = PaneId>) {
        for pane in panes {
            if self.screens.forget(pane) {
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

    /// Takes over running plugins.
    #[must_use]
    pub fn serve_plugins(&self) -> PluginServer {
        PartServer::start(self.incoming(), Incoming::Plugins)
    }
}

impl Engine {
    pub(crate) fn on_devices(&mut self, from: FromPart<DeviceRequest, Devices>) {
        if let Some(devices) = self.devices.hear(from) {
            self.emit(&Event::Devices { devices });
        }
    }

    pub(crate) fn on_visits(&mut self, from: FromPart<VisitRequest, Visits>) {
        if let Some(visits) = self.visits.hear(from) {
            self.emit(&Event::Visits { visits });
        }
    }

    pub(crate) fn on_updates(&mut self, from: FromPart<UpdateRequest, Updates>) {
        if let Some(updates) = self.updates.hear(from) {
            self.emit(&Event::Updates { updates });
        }
    }

    pub(crate) fn on_plugins(&mut self, from: FromPart<ForPlugins, Plugins>) {
        let serves = matches!(from, FromPart::Serving(_));
        let before = Arc::clone(&self.plugins.state);
        if let Some(plugins) = self.plugins.hear(from) {
            let is_there = |id: &PluginId| plugins.plugins.iter().any(|plugin| plugin.id == *id);
            let known = before.plugins.iter().map(|plugin| plugin.id.clone());
            let gone: Vec<_> = known.filter(|id| !is_there(id)).collect();
            if !gone.is_empty() {
                self.forget_plugins(&gone);
            }
            self.emit(&Event::Plugins { plugins });
        }
        // Interfaces may show some already.
        if serves {
            self.tell_projects();
            self.tell_shown(self.clients.plugin_views());
        }
    }

    /// The plugins there are, and how they are.
    pub(crate) fn plugins_now(&self) -> &Plugins {
        &self.plugins.state
    }

    pub(crate) fn tell_shown(&self, views: BTreeSet<PluginViewIn>) {
        let _ = self.plugins.ask(ForPlugins::Shown(views));
    }

    pub(crate) fn tell_projects(&self) {
        let roots = self.workspace.projects.iter().map(|project| project.root.clone());
        let _ = self.plugins.ask(ForPlugins::Projects(roots.collect()));
    }

    pub(crate) fn on_visited_screen(&self, pane: PaneId) {
        for client in self.clients.having(Right::Visits) {
            self.clients.to(client, Event::Screen { pane });
        }
    }

    /// How things are in the part `topic` is about.
    pub(crate) fn state_of_part(&self, topic: Topic) -> Event {
        match topic {
            Topic::Devices => Event::Devices { devices: Arc::clone(&self.devices.state) },
            Topic::Visits => Event::Visits { visits: Arc::clone(&self.visits.state) },
            Topic::Plugins => Event::Plugins { plugins: Arc::clone(&self.plugins.state) },
            _ => Event::Updates { updates: Arc::clone(&self.updates.state) },
        }
    }

    pub(crate) fn device_request(&self, request: DeviceRequest) -> Result<Answer, Failure> {
        served(self.devices.ask(request), "This floon serves no devices")
    }

    pub(crate) fn visit_request(&self, request: VisitRequest) -> Result<Answer, Failure> {
        served(self.visits.ask(request), "This floon joins no sessions")
    }

    pub(crate) fn update_request(&self, request: UpdateRequest) -> Result<Answer, Failure> {
        served(self.updates.ask(request), "This floon does not update itself")
    }

    pub(crate) fn plugin_request(&self, due: Due, request: PluginRequest) {
        self.for_plugins(ForPlugins::Asked(request, due));
    }

    /// Passes on what the client `due` to wants, made with `request`, which
    /// only a plugin can.
    pub(crate) fn of_a_plugin(&self, due: Due, request: impl FnOnce(PluginId, Due) -> ForPlugins) {
        match self.clients.get(due.client()).and_then(Viewer::plugin) {
            Some(plugin) => self.for_plugins(request(plugin.clone(), due)),
            None => due.fail(ErrorCode::NotAllowed, "Only a plugin can do that"),
        }
    }

    fn for_plugins(&self, request: ForPlugins) {
        if let Err(
            ForPlugins::Asked(_, due) | ForPlugins::Ui(_, _, due) | ForPlugins::Account(_, _, due),
        ) = self.plugins.pass(request)
        {
            due.fail(ErrorCode::NotAllowed, "This floon runs no plugins");
        }
    }
}

/// Done once a part has it: what comes of it shows in how things are.
fn served(passed_on: bool, why_not: &str) -> Result<Answer, Failure> {
    if passed_on { Ok(Answer::Done) } else { Err(Failure::new(ErrorCode::NotAllowed, why_not)) }
}
