//! The guest's side while floon runs: a connection to each floon joined,
//! made again when it breaks; joining through links; and what the
//! interface shows of it: the sessions shared with the guest and their
//! screens.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use e2e::{hello::DeviceHello, link::Link};
use model::{PaneId, ProjectId};
use protocol::{
    Command, Event, RequestId, SharedSession, SharedWebApp, Unshare,
    wire::{ClientMessage, ServerMessage},
};
use relay::wire::Key;
use screen::Screen;
use tokio::sync::{mpsc, watch};

use crate::{
    GuestKey,
    connection::{Connection, End, Incoming, Sender, To},
    joined::{Joined, JoinedFloon},
    tunnel::Tunnel,
    web_app::{self, OpenStream, Served},
};

/// The first wait before connecting again; it doubles up to the longest.
const FIRST_WAIT: Duration = Duration::from_secs(1);
const LONGEST_WAIT: Duration = Duration::from_secs(60);

/// Characters of the name a guest goes by, at most.
const NAME_CHARS: usize = 40;

/// Where the guest keeps its key and the floons joined, and what its
/// device is called.
#[derive(Debug, Clone)]
pub struct Options {
    pub folder: PathBuf,
    /// This computer's name, which owners see with the guest's.
    pub device: String,
}

/// What the interface shows.
#[derive(Debug, Clone, Default)]
pub struct GuestState {
    /// The name the guest last went by.
    pub me: Option<String>,
    /// The floons joined, in the order joined.
    pub floons: Vec<Visited>,
    /// A join under way.
    pub joining: Option<Joining>,
    /// What happened that the guest should hear of, latest last.
    pub notices: Vec<Notice>,
}

/// A floon joined.
#[derive(Debug, Clone)]
pub struct Visited {
    pub key: Key,
    /// Its computer's name.
    pub name: String,
    pub online: bool,
    /// The sessions it shares with the guest.
    pub sessions: Arc<Vec<SharedSession>>,
    /// Its web apps shared with the guest, on this computer.
    pub web_apps: Vec<WebAppHere>,
}

/// A web app shared with the guest, served on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebAppHere {
    pub project: ProjectId,
    /// Where a browser here opens it, e.g. `http://127.0.0.1:41234/admin`.
    pub address: String,
}

impl Visited {
    /// Where `session`'s web app opens here, if it is shared.
    #[must_use]
    pub fn web_app(&self, session: &SharedSession) -> Option<&str> {
        let project = session.web_app.as_ref()?.project;
        let here = self.web_apps.iter().find(|web_app| web_app.project == project)?;
        Some(&here.address)
    }
}

/// Where a join is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Joining {
    Connecting,
    /// The owner is asked; the code both screens show.
    Asking {
        code: String,
    },
    /// It did not work: why.
    Failed(String),
}

/// Something to tell the guest once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// Counts up, so the interface tells only the new ones.
    pub number: u64,
    pub text: String,
}

/// Starts the guest's side.
pub fn start(options: Options) -> std::io::Result<GuestHandle> {
    let key = GuestKey::load_or_create(&options.folder.join("key"))?;
    let joined = Joined::load(&options.folder.join("joined.json"))?;
    let (control, controls) = mpsc::unbounded_channel();
    let (state_tx, state) = watch::channel(Arc::new(GuestState::default()));
    let screens = Arc::new(Screens::default());
    let (incoming_tx, incoming) = mpsc::unbounded_channel();
    let (open_tx, opens) = mpsc::unbounded_channel();
    let mut service = Service {
        options,
        key,
        joined,
        floons: Vec::new(),
        live: HashMap::new(),
        joining: None,
        notices: Vec::new(),
        next: 0,
        incoming_tx,
        open_tx,
        served: HashMap::new(),
        screens: Arc::clone(&screens),
        state: state_tx,
    };
    let known: Vec<JoinedFloon> = service.joined.floons().to_vec();
    for floon in known {
        let Some(key) = floon.key() else { continue };
        service.floons.push(Visited {
            key,
            name: floon.name.clone(),
            online: false,
            sessions: Arc::default(),
            web_apps: Vec::new(),
        });
        service.connect(key, floon.relay.clone(), FIRST_WAIT);
    }
    service.publish();
    tokio::spawn(service.run(controls, incoming, opens));
    Ok(GuestHandle { control, state, screens })
}

/// What the interface asks of the guest's side.
#[derive(Debug)]
enum Control {
    Join { link: String, name: String },
    CancelJoin,
    Send { floon: Key, command: Command },
    WatchScreens { floon: Key, panes: Vec<PaneId> },
}

/// The interface's hold on the guest's side.
#[derive(Debug, Clone)]
pub struct GuestHandle {
    control: mpsc::UnboundedSender<Control>,
    state: watch::Receiver<Arc<GuestState>>,
    screens: Arc<Screens>,
}

impl GuestHandle {
    #[must_use]
    pub fn state(&self) -> watch::Receiver<Arc<GuestState>> {
        self.state.clone()
    }

    /// The screens of the sessions watched.
    #[must_use]
    pub fn screens(&self) -> &Arc<Screens> {
        &self.screens
    }

    /// Asks to join through `link`, going by `name`.
    pub fn join(&self, link: String, name: String) {
        let _ = self.control.send(Control::Join { link, name });
    }

    pub fn cancel_join(&self) {
        let _ = self.control.send(Control::CancelJoin);
    }

    /// Sends `command` to the floon with key `floon`.
    pub fn send(&self, floon: Key, command: Command) {
        let _ = self.control.send(Control::Send { floon, command });
    }

    /// Shows the screens of `panes` of `floon`, and of no others.
    pub fn watch_screens(&self, floon: Key, panes: Vec<PaneId>) {
        let _ = self.control.send(Control::WatchScreens { floon, panes });
    }
}

/// The screens of shared sessions, as their floons send them.
#[derive(Debug, Default)]
pub struct Screens {
    screens: Mutex<HashMap<PaneId, Arc<Screen>>>,
    changed: watch::Sender<u64>,
}

impl Screens {
    #[must_use]
    pub fn screen(&self, pane: PaneId) -> Option<Arc<Screen>> {
        self.screens.lock().expect("screens lock").get(&pane).cloned()
    }

    /// Changes whenever a screen does.
    #[must_use]
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }

    fn update(&self, pane: PaneId, update: &protocol::ScreenUpdate) {
        let mut screens = self.screens.lock().expect("screens lock");
        let screen = update.apply(screens.get(&pane).map(Arc::as_ref));
        screens.insert(pane, Arc::new(screen));
        drop(screens);
        self.changed.send_modify(|count| *count += 1);
    }

    fn forget(&self, panes: impl Iterator<Item = PaneId>) {
        let mut screens = self.screens.lock().expect("screens lock");
        for pane in panes {
            screens.remove(&pane);
        }
    }
}

/// Where what a connection tells comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum From {
    /// The connection to a floon joined, its number.
    Floon(Key, u64),
    /// A join, its number.
    Join(u64),
}

/// What the service hears.
enum Heard {
    Told(From, Incoming),
    /// Time to connect to a floon again, if its connection is still this.
    Retry(Key, u64),
}

/// A connection running.
struct Live {
    number: u64,
    sender: Sender,
    /// The streams of the web apps through it.
    tunnel: Tunnel,
    relay: String,
    /// The panes whose screens are watched.
    watched: Vec<PaneId>,
    /// The sessions left while away that this connection told its floon of.
    told_left: HashSet<PaneId>,
    /// How long to wait before connecting again, if it breaks.
    wait: Duration,
}

/// A join running.
struct Join {
    number: u64,
    sender: Sender,
    relay: String,
    floon: Key,
}

struct Service {
    options: Options,
    key: GuestKey,
    joined: Joined,
    floons: Vec<Visited>,
    live: HashMap<Key, Live>,
    joining: Option<(Joining, Option<Join>)>,
    notices: Vec<Notice>,
    /// Numbers connections, requests and notices.
    next: u64,
    incoming_tx: mpsc::UnboundedSender<Heard>,
    /// Where the web apps served here ask for streams.
    open_tx: mpsc::UnboundedSender<OpenStream>,
    /// The web apps served here, by floon and project, with what they
    /// were served as.
    served: HashMap<(Key, ProjectId), (SharedWebApp, Served)>,
    screens: Arc<Screens>,
    state: watch::Sender<Arc<GuestState>>,
}

impl Service {
    async fn run(
        mut self,
        mut controls: mpsc::UnboundedReceiver<Control>,
        mut incoming: mpsc::UnboundedReceiver<Heard>,
        mut opens: mpsc::UnboundedReceiver<OpenStream>,
    ) {
        loop {
            tokio::select! {
                control = controls.recv() => match control {
                    Some(control) => self.control(control),
                    None => return,
                },
                Some(heard) = incoming.recv() => match heard {
                    Heard::Told(from, told) => self.told(from, told),
                    Heard::Retry(key, number) => self.retry(key, number),
                },
                Some(open) = opens.recv() => {
                    self.open_stream(open);
                    continue;
                }
            }
            self.publish();
        }
    }

    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn hello(&self, name: Option<String>) -> DeviceHello {
        DeviceHello { name: self.options.device.clone(), platform: "floon".into(), person: name }
    }

    /// Starts a connection, telling the service what it hears.
    fn start(&self, to: To, from: From, name: Option<String>) -> Sender {
        let (sender, mut incoming) =
            Connection::start(to, self.key.clone(), self.hello(name)).into_parts();
        let tell = self.incoming_tx.clone();
        tokio::spawn(async move {
            while let Some(told) = incoming.recv().await {
                if tell.send(Heard::Told(from, told)).is_err() {
                    return;
                }
            }
        });
        sender
    }

    /// Connects to a floon joined before.
    fn connect(&mut self, key: Key, relay: String, wait: Duration) {
        let number = self.number();
        let to = To::Back { relay: relay.clone(), floon: key };
        let sender = self.start(to, From::Floon(key, number), self.joined.me().map(str::to_owned));
        let watched = self.live.remove(&key).map(|live| live.watched).unwrap_or_default();
        let tunnel = Tunnel::new(sender.clone());
        let told_left = HashSet::new();
        self.live.insert(key, Live { number, sender, tunnel, relay, watched, told_left, wait });
    }

    /// A stream to a web app, while its floon is online.
    fn open_stream(&mut self, open: OpenStream) {
        let online = self.floons.iter().any(|floon| floon.key == open.floon && floon.online);
        if let Some(live) = self.live.get_mut(&open.floon).filter(|_| online) {
            let _ = open.reply.send(live.tunnel.open(open.project, &open.key));
        }
    }

    /// Serves the web apps of `key`'s sessions that are shared, and only
    /// those; one served keeps its address.
    fn serve_web_apps(&mut self, key: Key) {
        let Some(floon) = self.floons.iter_mut().find(|floon| floon.key == key) else { return };
        let wanted: Vec<SharedWebApp> = floon
            .sessions
            .iter()
            .filter_map(|session| session.web_app.clone())
            .fold(Vec::new(), |mut all, web_app| {
                if !all.iter().any(|known: &SharedWebApp| known.project == web_app.project) {
                    all.push(web_app);
                }
                all
            });
        self.served.retain(|(floon, project), (served_as, _)| {
            *floon != key
                || wanted.iter().any(|web_app| web_app == served_as && web_app.project == *project)
        });
        let mut busy = Vec::new();
        for web_app in wanted {
            let id = (key, web_app.project);
            if self.served.contains_key(&id) {
                continue;
            }
            match web_app::serve(key, &web_app, self.open_tx.clone()) {
                Ok(served) => {
                    for port in &served.busy {
                        busy.push(format!(
                            "Port {port} is in use on this computer. Part of the web app may not load."
                        ));
                    }
                    self.served.insert(id, (web_app, served));
                }
                Err(err) => tracing::warn!(%err, "could not serve a web app"),
            }
        }
        floon.web_apps = self
            .served
            .iter()
            .filter(|((floon, _), _)| *floon == key)
            .map(|((_, project), (_, served))| WebAppHere {
                project: *project,
                address: served.address.clone(),
            })
            .collect();
        for text in busy {
            self.notice(text);
        }
    }

    fn control(&mut self, control: Control) {
        match control {
            Control::Join { link, name } => {
                let name: String = name.trim().chars().take(NAME_CHARS).collect();
                let Some(link) =
                    Link::read(&link).filter(|link| link.purpose == e2e::link::Purpose::Join)
                else {
                    self.joining =
                        Some((Joining::Failed("That is not a link to a session".into()), None));
                    return;
                };
                if let Err(err) = self.joined.set_me(&name) {
                    tracing::warn!(%err, "could not keep the name");
                }
                let number = self.number();
                let (relay, floon) = (link.relay.clone(), link.floon);
                let sender = self.start(To::Join(link), From::Join(number), Some(name));
                let join = Join { number, sender, relay, floon };
                self.joining = Some((Joining::Connecting, Some(join)));
            }
            Control::CancelJoin => self.joining = None,
            Control::Send { floon, command } => {
                let online = self.floons.iter().any(|known| known.key == floon && known.online);
                if let (false, Command::Leave { pane }) = (online, &command) {
                    self.leave_later(floon, *pane);
                    return;
                }
                let id = RequestId(self.number());
                if let Some(live) = self.live.get(&floon) {
                    live.sender.send(ClientMessage::Request { id, command });
                }
            }
            Control::WatchScreens { floon, panes } => {
                if let Some(live) = self.live.get_mut(&floon) {
                    live.watched.clone_from(&panes);
                    live.sender.send(ClientMessage::WatchScreens { panes });
                }
            }
        }
    }

    fn told(&mut self, from: From, told: Incoming) {
        // A join let in goes on as its floon's connection, with its number.
        let number = match from {
            From::Floon(_, number) | From::Join(number) => number,
        };
        let live = self.live.iter().find(|(_, live)| live.number == number).map(|(key, _)| *key);
        match (live, from) {
            (Some(key), _) => self.told_floon(key, told),
            (None, From::Join(number)) => self.told_join(number, told),
            (None, From::Floon(..)) => {}
        }
    }

    /// What a join hears: once in, its connection is the floon's.
    fn told_join(&mut self, number: u64, told: Incoming) {
        let Some((_, Some(join))) = &self.joining else { return };
        if join.number != number {
            return;
        }
        match told {
            Incoming::Asking { code } => {
                if let Some((joining, _)) = &mut self.joining {
                    *joining = Joining::Asking { code };
                }
            }
            Incoming::Welcome { floon: name } => {
                let Some((_, Some(join))) = self.joining.take() else { return };
                let kept = JoinedFloon {
                    relay: join.relay.clone(),
                    key: join.floon.to_text(),
                    name: name.clone(),
                    leaving: Vec::new(),
                };
                if let Err(err) = self.joined.add(kept) {
                    tracing::warn!(%err, "could not keep the floon joined");
                }
                if !self.floons.iter().any(|floon| floon.key == join.floon) {
                    self.floons.push(Visited {
                        key: join.floon,
                        name,
                        online: true,
                        sessions: Arc::default(),
                        web_apps: Vec::new(),
                    });
                }
                // The join's connection goes on as the floon's.
                let watched =
                    self.live.remove(&join.floon).map(|live| live.watched).unwrap_or_default();
                let live = Live {
                    number: join.number,
                    tunnel: Tunnel::new(join.sender.clone()),
                    sender: join.sender,
                    relay: join.relay,
                    watched,
                    told_left: HashSet::new(),
                    wait: FIRST_WAIT,
                };
                self.live.insert(join.floon, live);
                self.set_online(join.floon, true);
            }
            // Messages come after the welcome, as the floon's.
            Incoming::Message(_) | Incoming::Tunnel(_) => {}
            Incoming::Ended(end) => {
                let why = match end {
                    End::Denied => "Not let in".to_owned(),
                    End::Refused(_) => "The link expired. Ask for a new one.".to_owned(),
                    End::Out => "Not in any session".to_owned(),
                    End::Lost(why) => format!("Could not connect: {why}"),
                };
                self.joining = Some((Joining::Failed(why), None));
            }
        }
    }

    fn told_floon(&mut self, key: Key, told: Incoming) {
        match told {
            Incoming::Asking { .. } => {}
            Incoming::Welcome { floon: name } => {
                if let Some(live) = self.live.get_mut(&key) {
                    live.wait = FIRST_WAIT;
                    if !live.watched.is_empty() {
                        live.sender
                            .send(ClientMessage::WatchScreens { panes: live.watched.clone() });
                    }
                }
                if let Some(floon) = self.floons.iter_mut().find(|floon| floon.key == key) {
                    floon.name = name;
                }
                self.set_online(key, true);
            }
            Incoming::Message(message) => match *message {
                ServerMessage::Event(Event::Shared { sessions }) => {
                    let sessions = self.left_away(key, sessions);
                    if let Some(floon) = self.floons.iter_mut().find(|floon| floon.key == key) {
                        let gone = floon
                            .sessions
                            .iter()
                            .map(|session| session.pane)
                            .filter(|pane| !sessions.iter().any(|s| s.pane == *pane));
                        self.screens.forget(gone.collect::<Vec<_>>().into_iter());
                        floon.sessions = sessions;
                    }
                    self.serve_web_apps(key);
                }
                ServerMessage::Event(Event::Unshared { pane, why }) => {
                    // Left while away: the guest heard of it then.
                    if self.joined.leaving(key).contains(&pane) {
                        self.keep_leaving(key, pane, false);
                        return;
                    }
                    let label = self
                        .floons
                        .iter()
                        .flat_map(|floon| floon.sessions.iter())
                        .find(|session| session.pane == pane)
                        .map_or_else(|| "A session".to_owned(), |session| session.label.clone());
                    let text = match why {
                        Unshare::Removed => format!("Removed from {label}"),
                        Unshare::Ended => format!("{label} ended"),
                        Unshare::Left => format!("You left {label}"),
                    };
                    self.notice(text);
                }
                ServerMessage::Event(Event::Error { message, .. }) => self.notice(message),
                ServerMessage::Screen { pane, update } => self.screens.update(pane, &update),
                _ => {}
            },
            Incoming::Tunnel(bytes) => {
                if let Some(live) = self.live.get_mut(&key) {
                    live.tunnel.receive(&bytes);
                }
            }
            Incoming::Ended(End::Out) => self.forget(key),
            Incoming::Ended(end) => {
                tracing::debug!(?end, "a joined floon's connection ended");
                self.set_online(key, false);
                let Some(live) = self.live.get_mut(&key) else { return };
                let (number, wait) = (live.number, live.wait);
                live.wait = (wait * 2).min(LONGEST_WAIT);
                let tell = self.incoming_tx.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(wait).await;
                    let _ = tell.send(Heard::Retry(key, number));
                });
            }
        }
    }

    /// Leaves `key`'s `pane` while its floon is away: gone here at once,
    /// its floon told once it is back.
    fn leave_later(&mut self, key: Key, pane: PaneId) {
        let Some(floon) = self.floons.iter_mut().find(|floon| floon.key == key) else { return };
        let Some(session) = floon.sessions.iter().find(|session| session.pane == pane) else {
            return;
        };
        let text = format!("You left {}", session.label);
        floon.sessions =
            Arc::new(floon.sessions.iter().filter(|s| s.pane != pane).cloned().collect());
        self.screens.forget(std::iter::once(pane));
        self.keep_leaving(key, pane, true);
        self.serve_web_apps(key);
        self.notice(text);
    }

    /// The sessions `key` shares with the guest but those left while it
    /// was away; it is told of those, once a connection, and forgotten
    /// once it is done.
    fn left_away(
        &mut self,
        key: Key,
        sessions: Arc<Vec<SharedSession>>,
    ) -> Arc<Vec<SharedSession>> {
        let leaving = self.joined.leaving(key).to_vec();
        if leaving.is_empty() {
            return sessions;
        }
        for &pane in &leaving {
            if !sessions.iter().any(|session| session.pane == pane) {
                self.keep_leaving(key, pane, false);
                continue;
            }
            let id = RequestId(self.number());
            if let Some(live) = self.live.get_mut(&key)
                && live.told_left.insert(pane)
            {
                live.sender.send(ClientMessage::Request { id, command: Command::Leave { pane } });
            }
        }
        Arc::new(
            sessions.iter().filter(|session| !leaving.contains(&session.pane)).cloned().collect(),
        )
    }

    fn keep_leaving(&mut self, key: Key, pane: PaneId, left: bool) {
        if let Err(err) = self.joined.set_leaving(key, pane, left) {
            tracing::warn!(%err, "could not keep the session left");
        }
    }

    fn retry(&mut self, key: Key, number: u64) {
        let Some(live) = self.live.get(&key).filter(|live| live.number == number) else { return };
        let (relay, wait) = (live.relay.clone(), live.wait);
        self.connect(key, relay, wait);
    }

    /// The guest is in no session of the floon any more.
    fn forget(&mut self, key: Key) {
        self.live.remove(&key);
        self.served.retain(|(floon, _), _| *floon != key);
        if let Some(index) = self.floons.iter().position(|floon| floon.key == key) {
            let floon = self.floons.remove(index);
            self.screens.forget(floon.sessions.iter().map(|session| session.pane));
        }
        if let Err(err) = self.joined.remove(key) {
            tracing::warn!(%err, "could not forget the floon");
        }
    }

    fn set_online(&mut self, key: Key, online: bool) {
        if let Some(floon) = self.floons.iter_mut().find(|floon| floon.key == key) {
            floon.online = online;
        }
    }

    fn notice(&mut self, text: String) {
        let number = self.number();
        self.notices.push(Notice { number, text });
        // The interface reads the last few only.
        if self.notices.len() > 8 {
            self.notices.remove(0);
        }
    }

    fn publish(&self) {
        let state = GuestState {
            me: self.joined.me().map(str::to_owned),
            // One whose every session was left while it was away is gone
            // for the guest, while its floon is still to hear of it.
            floons: self
                .floons
                .iter()
                .filter(|floon| {
                    !floon.sessions.is_empty() || self.joined.leaving(floon.key).is_empty()
                })
                .cloned()
                .collect(),
            joining: self.joining.as_ref().map(|(joining, _)| joining.clone()),
            notices: self.notices.clone(),
        };
        self.state.send_replace(Arc::new(state));
    }
}
