//! The guest's side while floon runs: a connection to each floon joined,
//! made again when it breaks, all through one link to each relay; joining
//! through links. What the user asks reaches it through the engine, as a
//! [`VisitRequest`]; how things are goes back the same way, as [`Visits`],
//! and the screens of the sessions watched beside it.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use e2e::{hello::DeviceHello, link::Link};
use engine::{EngineHandle, ScreensInto, VisitServer};
use model::{PaneId, ProjectId};
use protocol::{
    Answer, Command, Event, FloonId, Joining, Notice, Pairing, SharedSession, SharedWebApp,
    Unshare, VisitRequest, VisitedFloon, Visits, WebAppHere,
    wire::{Notification, Told},
};
use relay::wire::{Key, RelayError};
use tokio::sync::{mpsc, oneshot};

use crate::{
    GuestKey, RelayLink,
    connection::{Connection, End, Incoming, Paired, Running, Sender, To},
    joined::{Joined, JoinedFloon},
    pairing::{self, KeepSyncKey, PairedFloons, PairingState},
    tunnel::Tunnel,
    web_app::{self, OpenStream, Served},
};

/// The first wait before connecting again; it doubles up to the longest.
const FIRST_WAIT: Duration = Duration::from_secs(1);
const LONGEST_WAIT: Duration = Duration::from_secs(60);

/// Characters of the name a guest goes by, at most.
const NAME_CHARS: usize = 40;

/// The notices kept: the interface reads the last few only.
const NOTICES_KEPT: usize = 8;

/// Where the guest keeps its key and the floons joined, and what its
/// device is called.
#[derive(Debug, Clone)]
pub struct Options {
    pub folder: PathBuf,
    /// This computer's name, which owners see with the guest's.
    pub device: String,
    /// Keeps the sync key given when this computer pairs.
    pub keep_sync_key: KeepSyncKey,
}

/// The guest's side, running until this is dropped.
#[derive(Debug)]
pub struct Guest {
    _running: oneshot::Sender<()>,
}

/// Starts the guest's side, for the interfaces of `engine`.
pub fn start(options: Options, engine: &EngineHandle) -> std::io::Result<Guest> {
    let joined = Joined::load(&options.folder.join("joined.json"))?;
    let (running, dropped) = oneshot::channel();
    let (incoming_tx, incoming) = mpsc::unbounded_channel();
    let (open_tx, opens) = mpsc::unbounded_channel();
    let paired = PairedFloons::load(&options.folder.join("paired.json"))?;
    let (desk, screens) = engine.serve_visits();
    let mut service = Service {
        options,
        key: None,
        joined,
        links: HashMap::new(),
        floons: Vec::new(),
        live: HashMap::new(),
        joining: None,
        pairing: PairingState::default(),
        paired,
        notices: Vec::new(),
        next: 0,
        incoming_tx,
        open_tx,
        served: HashMap::new(),
        screens,
        desk,
    };
    let known: Vec<JoinedFloon> = service.joined.floons().to_vec();
    for floon in known {
        let Some(key) = floon.key() else { continue };
        service.floons.push((key, visited(key, floon.name.clone(), false)));
        service.connect(key, floon.relay.clone(), FIRST_WAIT, Vec::new());
    }
    service.publish();
    tokio::spawn(service.run(dropped, incoming, opens));
    Ok(Guest { _running: running })
}

/// A floon joined, before it told its sessions.
fn visited(key: Key, name: String, online: bool) -> VisitedFloon {
    let id = FloonId(key.to_text());
    VisitedFloon { id, name, online, sessions: Arc::default(), web_apps: Vec::new() }
}

/// Where what a connection tells comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    /// The connection to a floon joined, its number.
    Floon(Key, u64),
    /// A join, its number.
    Join(u64),
}

/// What the service hears.
enum Heard {
    Told(Source, Incoming),
    /// Time to connect to a floon again, if its connection is still this.
    Retry(Key, u64),
    /// The pairing numbered so is asked, with this code.
    PairAsking(u64, String),
    /// The pairing numbered so ended.
    PairEnded(u64, Result<Paired, End>),
}

/// A connection running.
struct Live {
    number: u64,
    sender: Sender,
    /// Dropped, the connection ends.
    _running: Running,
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
    running: Running,
    relay: String,
    floon: Key,
    /// Of a floon joined before: the panes its connection watched, which
    /// the join took the place of. Connected again if the join fails.
    replaced: Option<Vec<PaneId>>,
}

struct Service {
    options: Options,
    /// Made the first time the guest joins.
    key: Option<GuestKey>,
    joined: Joined,
    /// The links to the relays, by address, each shared by every
    /// connection through it.
    links: HashMap<String, RelayLink>,
    floons: Vec<(Key, VisitedFloon)>,
    live: HashMap<Key, Live>,
    joining: Option<(Joining, Option<Join>)>,
    pairing: PairingState,
    /// The floons on the person's other computers paired with.
    paired: PairedFloons,
    notices: Vec<Notice>,
    /// Numbers connections, requests and notices.
    next: u64,
    incoming_tx: mpsc::UnboundedSender<Heard>,
    /// Where the web apps served here ask for streams.
    open_tx: mpsc::UnboundedSender<OpenStream>,
    /// The web apps served here, by floon and project, with what they
    /// were served as.
    served: HashMap<(Key, ProjectId), (SharedWebApp, Served)>,
    screens: ScreensInto,
    /// Where the user's requests come from, and how things are goes.
    desk: VisitServer,
}

impl Service {
    async fn run(
        mut self,
        mut dropped: oneshot::Receiver<()>,
        mut incoming: mpsc::UnboundedReceiver<Heard>,
        mut opens: mpsc::UnboundedReceiver<OpenStream>,
    ) {
        loop {
            tokio::select! {
                _ = &mut dropped => return,
                request = self.desk.next() => match request {
                    Some(request) => self.request(request),
                    None => return,
                },
                Some(heard) = incoming.recv() => match heard {
                    // Screens and the web apps' streams show elsewhere.
                    Heard::Told(from, Incoming::Tunnel(bytes)) => {
                        self.tunnel(from, &bytes);
                        continue;
                    }
                    Heard::Told(from, told) => self.told(from, told),
                    Heard::Retry(key, number) => self.retry(key, number),
                    Heard::PairAsking(number, code) => self.pairing.asking(number, code),
                    Heard::PairEnded(number, ended) => self.pair_ended(number, ended),
                },
                Some(open) = opens.recv() => {
                    self.open_stream(open);
                    continue;
                }
            }
            self.publish();
        }
    }

    fn floon_mut(&mut self, key: Key) -> Option<&mut VisitedFloon> {
        self.floons.iter_mut().find(|(known, _)| *known == key).map(|(_, floon)| floon)
    }

    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn hello(&self, name: Option<String>) -> DeviceHello {
        DeviceHello {
            name: self.options.device.clone(),
            platform: "floon".into(),
            person: name,
            syncs: false,
        }
    }

    /// The guest's key, made now if it is not yet.
    fn key(&mut self) -> Result<GuestKey, String> {
        if self.key.is_none() {
            let key = GuestKey::load_or_create(&self.options.folder.join("key"))
                .map_err(|err| format!("Could not read or make this computer's key: {err}"))?;
            self.key = Some(key);
        }
        Ok(self.key.clone().expect("the key, just made"))
    }

    /// The link to the relay at `url`, made now if there is none yet.
    fn link(&mut self, url: &str) -> Result<RelayLink, String> {
        if let Some(link) = self.links.get(url) {
            return Ok(link.clone());
        }
        let link = RelayLink::start(url.to_owned(), self.key()?);
        self.links.insert(url.to_owned(), link.clone());
        Ok(link)
    }

    /// Leaves the relays no connection goes through any more.
    fn drop_unused_links(&mut self) {
        let joining = self.joining.as_ref().and_then(|(_, join)| join.as_ref());
        let used: HashSet<&str> = self
            .live
            .values()
            .map(|live| live.relay.as_str())
            .chain(joining.map(|join| join.relay.as_str()))
            .chain(self.pairing.relay())
            .collect();
        self.links.retain(|url, _| used.contains(url.as_str()));
    }

    /// Dials a floon through `link`, telling the service what it hears.
    fn dial(
        &self,
        link: &RelayLink,
        to: To,
        source: Source,
        name: Option<String>,
    ) -> (Sender, Running) {
        let (sender, mut incoming, running) =
            Connection::start(link, to, self.hello(name)).into_parts();
        let tell = self.incoming_tx.clone();
        tokio::spawn(async move {
            while let Some(told) = incoming.recv().await {
                if tell.send(Heard::Told(source, told)).is_err() {
                    return;
                }
            }
        });
        (sender, running)
    }

    /// Connects to a floon joined before, watching `watched`'s screens
    /// once in.
    fn connect(&mut self, key: Key, relay: String, wait: Duration, watched: Vec<PaneId>) {
        let link = match self.link(&relay) {
            Ok(link) => link,
            Err(err) => {
                tracing::warn!(%err, "cannot connect to a floon joined");
                return;
            }
        };
        let number = self.number();
        let me = self.joined.me().map(str::to_owned);
        let (sender, running) =
            self.dial(&link, To::Back { floon: key }, Source::Floon(key, number), me);
        let tunnel = Tunnel::new(sender.clone());
        let told_left = HashSet::new();
        let live =
            Live { number, sender, _running: running, tunnel, relay, watched, told_left, wait };
        self.live.insert(key, live);
    }

    /// A stream to a web app, while it is served and its floon is online.
    fn open_stream(&mut self, open: OpenStream) {
        if !self.served.contains_key(&(open.floon, open.project)) || !self.is_online(open.floon) {
            return;
        }
        if let Some(live) = self.live.get_mut(&open.floon) {
            let _ = open.reply.send(live.tunnel.open(open.project, &open.key));
        }
    }

    /// Serves the web apps of `key`'s sessions that are shared, and only
    /// those; one served keeps its address.
    fn serve_web_apps(&mut self, key: Key) {
        let Some((_, floon)) = self.floons.iter_mut().find(|(known, _)| *known == key) else {
            return;
        };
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

    /// Carries out what the user asks. What names a floon by what is no
    /// key is about none joined.
    fn request(&mut self, request: VisitRequest) {
        match request {
            VisitRequest::Join { link, name } => self.join(&link, &name),
            VisitRequest::CancelJoin => self.cancel_join(),
            VisitRequest::Pair { link } => self.pair(&link),
            VisitRequest::ClosePairing => self.close_pairing(),
            VisitRequest::Send { floon, command } => {
                if let Some(floon) = Key::from_text(&floon.0) {
                    self.send(floon, *command);
                }
            }
            VisitRequest::WatchScreens { floon, panes } => {
                if let Some(floon) = Key::from_text(&floon.0) {
                    self.watch_screens(floon, panes);
                }
            }
        }
    }

    /// Sends `command` to `floon`. Asked while it is away, only leaving
    /// waits for it to come back: the rest was meant for now.
    fn send(&mut self, floon: Key, command: Command) {
        if !self.is_online(floon) {
            if let Command::Leave { pane } = command {
                self.leave_later(floon, pane);
            }
            return;
        }
        if let Some(live) = self.live.get(&floon) {
            live.sender.send(command);
        }
    }

    /// Shows the screens of `panes` of `floon`, and of no others.
    fn watch_screens(&mut self, floon: Key, panes: Vec<PaneId>) {
        let Some(live) = self.live.get_mut(&floon) else { return };
        let unwatched: Vec<PaneId> =
            live.watched.iter().filter(|pane| !panes.contains(pane)).copied().collect();
        live.watched.clone_from(&panes);
        live.sender.send(Command::WatchScreens { panes });
        self.screens.forget(unwatched);
    }

    /// Asks to join through `link`, going by `name`, in place of a join
    /// under way.
    fn join(&mut self, link: &str, name: &str) {
        self.cancel_join();
        let name: String = name.trim().chars().take(NAME_CHARS).collect();
        let Some(link) = Link::read(link).filter(|link| link.purpose == e2e::link::Purpose::Join)
        else {
            self.joining =
                Some((Joining::Failed { why: "That is not a link to a session".into() }, None));
            return;
        };
        let relay = match self.link(&link.relay) {
            Ok(relay) => relay,
            Err(err) => {
                self.joining = Some((Joining::Failed { why: err }, None));
                return;
            }
        };
        if let Err(err) = self.joined.set_me(&name) {
            tracing::warn!(%err, "could not keep the name");
        }
        let number = self.number();
        let floon = link.floon;
        // A floon joined before is joined again on its own connection,
        // which takes the place of the one before.
        let replaced = self.live.remove(&floon).map(|live| live.watched);
        if replaced.is_some() {
            self.set_online(floon, false);
        }
        let (sender, running) = self.dial(&relay, To::Join(link), Source::Join(number), Some(name));
        let join = Join { number, sender, running, relay: relay.url().to_owned(), floon, replaced };
        self.joining = Some((Joining::Connecting, Some(join)));
    }

    /// Pairs with the floon of `link`, in place of a pairing under way.
    fn pair(&mut self, link: &str) {
        self.close_pairing();
        let Some(link) = Link::read(link).filter(|link| link.purpose == e2e::link::Purpose::Pair)
        else {
            self.pairing.show(Pairing::Failed { why: "That is not a link to pair".into() });
            return;
        };
        let relay = match self.link(&link.relay) {
            Ok(relay) => relay,
            Err(err) => {
                self.pairing.show(Pairing::Failed { why: err });
                return;
            }
        };
        let number = self.number();
        let hello = self.hello(None);
        let tell = self.incoming_tx.clone();
        let url = relay.url().to_owned();
        let task = tokio::spawn(async move {
            let asking = {
                let tell = tell.clone();
                move |code| {
                    let _ = tell.send(Heard::PairAsking(number, code));
                }
            };
            let ended = crate::connection::pair(&relay, link, hello, asking).await;
            let _ = tell.send(Heard::PairEnded(number, ended));
        });
        self.pairing.start(number, url, task.abort_handle());
    }

    /// Stops the pairing under way, or forgets how it ended.
    fn close_pairing(&mut self) {
        if self.pairing.close() {
            self.drop_unused_links();
        }
    }

    /// A pairing ended: paired, what it gave is kept.
    fn pair_ended(&mut self, number: u64, ended: Result<Paired, End>) {
        let Some(relay) = self.pairing.ended(number) else { return };
        let shown = match ended {
            Ok(paired) => {
                pairing::keep(&paired, relay, &self.options.keep_sync_key, &mut self.paired)
            }
            Err(End::Denied) => Pairing::Failed { why: "Not allowed".into() },
            Err(end) => Pairing::Failed { why: not_joined(end) },
        };
        self.pairing.show(shown);
        self.drop_unused_links();
    }

    /// Cancels the join under way: its connection stops, and while the
    /// owner was still to decide, the relay is left and connected again,
    /// so that the owner's floon hears the guest went away and withdraws
    /// the ask.
    fn cancel_join(&mut self) {
        let Some((_, Some(join))) = self.joining.take() else { return };
        let link = self.links.get(&join.relay).cloned();
        self.join_ended(join);
        if let Some(link) = link {
            link.reconnect();
        }
    }

    /// A join is over without letting the guest in: the floon it took the
    /// place of is connected to again.
    fn join_ended(&mut self, join: Join) {
        let Join { floon, relay, replaced, running, .. } = join;
        drop(running);
        if let Some(watched) = replaced
            && self.floons.iter().any(|(known, _)| *known == floon)
        {
            self.connect(floon, relay, FIRST_WAIT, watched);
        }
        self.drop_unused_links();
    }

    fn told(&mut self, from: Source, told: Incoming) {
        // A join let in goes on as its floon's connection, with its number.
        let number = match from {
            Source::Floon(_, number) | Source::Join(number) => number,
        };
        let live = self.live.iter().find(|(_, live)| live.number == number).map(|(key, _)| *key);
        match (live, from) {
            (Some(key), _) => self.told_floon(key, told),
            (None, Source::Join(number)) => self.told_join(number, told),
            (None, Source::Floon(..)) => {}
        }
    }

    /// The web apps' streams, from the connection that is its floon's.
    fn tunnel(&mut self, from: Source, bytes: &[u8]) {
        let number = match from {
            Source::Floon(_, number) | Source::Join(number) => number,
        };
        if let Some(live) = self.live.values_mut().find(|live| live.number == number) {
            live.tunnel.receive(bytes);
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
                self.welcome(join, name);
            }
            // Messages come after the welcome, as the floon's.
            Incoming::Told(_) | Incoming::Tunnel(_) => {}
            Incoming::Ended(end) => {
                let Some((_, Some(join))) = self.joining.take() else { return };
                self.joining = Some((Joining::Failed { why: not_joined(end) }, None));
                self.join_ended(join);
            }
        }
    }

    /// A join let in: the floon is kept, and the join's connection goes on
    /// as the floon's.
    fn welcome(&mut self, join: Join, name: String) {
        let kept = JoinedFloon {
            relay: join.relay.clone(),
            key: join.floon.to_text(),
            name: name.clone(),
            leaving: Vec::new(),
        };
        if let Err(err) = self.joined.add(kept) {
            tracing::warn!(%err, "could not keep the floon joined");
        }
        if !self.floons.iter().any(|(known, _)| *known == join.floon) {
            self.floons.push((join.floon, visited(join.floon, name, true)));
        }
        let live = Live {
            number: join.number,
            tunnel: Tunnel::new(join.sender.clone()),
            sender: join.sender,
            _running: join.running,
            relay: join.relay,
            watched: join.replaced.unwrap_or_default(),
            told_left: HashSet::new(),
            wait: FIRST_WAIT,
        };
        if !live.watched.is_empty() {
            live.sender.send(Command::WatchScreens { panes: live.watched.clone() });
        }
        self.live.insert(join.floon, live);
        self.set_online(join.floon, true);
    }

    fn told_floon(&mut self, key: Key, told: Incoming) {
        match told {
            Incoming::Asking { .. } | Incoming::Tunnel(_) => {}
            Incoming::Welcome { floon: name } => {
                if let Some(live) = self.live.get_mut(&key) {
                    live.wait = FIRST_WAIT;
                    if !live.watched.is_empty() {
                        live.sender.send(Command::WatchScreens { panes: live.watched.clone() });
                    }
                }
                if let Some(floon) = self.floon_mut(key) {
                    floon.name = name;
                }
                self.set_online(key, true);
            }
            Incoming::Told(told) => self.message(key, *told),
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

    /// A message of the protocol from `key`.
    fn message(&mut self, key: Key, message: Told) {
        let told = match message {
            Told::Notification(told) => told,
            Told::Answer { answer: Answer::Failed(failure), .. } => {
                return self.notice(failure.message);
            }
            Told::Answer { .. } | Told::Initialized(_) => return,
        };
        match told {
            Notification::Event(Event::Shared { sessions }) => {
                let sessions = self.left_away(key, sessions);
                if let Some((_, floon)) = self.floons.iter_mut().find(|(known, _)| *known == key) {
                    let gone: Vec<PaneId> = floon
                        .sessions
                        .iter()
                        .map(|session| session.pane)
                        .filter(|pane| !sessions.iter().any(|s| s.pane == *pane))
                        .collect();
                    self.screens.forget(gone);
                    floon.sessions = sessions;
                }
                self.serve_web_apps(key);
            }
            Notification::Event(Event::Unshared { pane, why }) => {
                // Left while away: the guest heard of it then.
                if self.joined.leaving(key).contains(&pane) {
                    self.keep_leaving(key, pane, false);
                    return;
                }
                let label = self
                    .floons
                    .iter()
                    .flat_map(|(_, floon)| floon.sessions.iter())
                    .find(|session| session.pane == pane)
                    .map_or_else(|| "A session".to_owned(), |session| session.label.clone());
                let text = match why {
                    Unshare::Removed => format!("Removed from {label}"),
                    Unshare::Ended => format!("{label} ended"),
                    Unshare::Left => format!("You left {label}"),
                };
                self.notice(text);
            }
            Notification::Screen { pane, update } => self.screens.update(pane, &update),
            _ => {}
        }
    }

    /// Leaves `key`'s `pane` while its floon is away: gone here at once,
    /// its floon told once it is back.
    fn leave_later(&mut self, key: Key, pane: PaneId) {
        let Some((_, floon)) = self.floons.iter_mut().find(|(known, _)| *known == key) else {
            return;
        };
        let Some(session) = floon.sessions.iter().find(|session| session.pane == pane) else {
            return;
        };
        let text = format!("You left {}", session.label);
        floon.sessions =
            Arc::new(floon.sessions.iter().filter(|s| s.pane != pane).cloned().collect());
        self.screens.forget([pane]);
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
            let shared = sessions.iter().any(|session| session.pane == pane);
            if let Some(live) = self.live.get_mut(&key)
                && live.told_left.insert(pane)
                && shared
            {
                live.sender.send(Command::Leave { pane });
            }
            if !shared {
                self.keep_leaving(key, pane, false);
            }
        }
        Arc::new(
            sessions.iter().filter(|session| !leaving.contains(&session.pane)).cloned().collect(),
        )
    }

    /// Whether the guest left what `key` shared while it was away, though it
    /// may have heard of it by now.
    fn left_all(&self, key: Key) -> bool {
        let told = self.live.get(&key).is_some_and(|live| !live.told_left.is_empty());
        told || !self.joined.leaving(key).is_empty()
    }

    fn keep_leaving(&mut self, key: Key, pane: PaneId, left: bool) {
        if let Err(err) = self.joined.set_leaving(key, pane, left) {
            tracing::warn!(%err, "could not keep the session left");
        }
    }

    fn retry(&mut self, key: Key, number: u64) {
        let Some(live) = self.live.get(&key).filter(|live| live.number == number) else { return };
        let (relay, wait) = (live.relay.clone(), live.wait);
        let watched = live.watched.clone();
        self.connect(key, relay, wait, watched);
    }

    /// The guest is in no session of the floon any more.
    fn forget(&mut self, key: Key) {
        if let Some(live) = self.live.remove(&key)
            && let Some(link) = self.links.get(&live.relay)
        {
            link.unwatch(key);
        }
        self.drop_unused_links();
        self.served.retain(|(floon, _), _| *floon != key);
        if let Some(index) = self.floons.iter().position(|(known, _)| *known == key) {
            let (_, floon) = self.floons.remove(index);
            self.screens.forget(floon.sessions.iter().map(|session| session.pane));
        }
        if let Err(err) = self.joined.remove(key) {
            tracing::warn!(%err, "could not forget the floon");
        }
    }

    fn is_online(&self, key: Key) -> bool {
        self.floons.iter().any(|(known, floon)| *known == key && floon.online)
    }

    fn set_online(&mut self, key: Key, online: bool) {
        if let Some(floon) = self.floon_mut(key) {
            floon.online = online;
        }
    }

    fn notice(&mut self, text: String) {
        let number = self.number();
        self.notices.push(Notice { number, text });
        if self.notices.len() > NOTICES_KEPT {
            self.notices.remove(0);
        }
    }

    /// Tells the interfaces how things are, if that changed.
    fn publish(&mut self) {
        let visits = Visits {
            served: true,
            me: self.joined.me().map(str::to_owned),
            // One whose every session was left while it was away is gone
            // for the guest, while its floon is still to hear of it, and
            // to let the guest go.
            floons: self
                .floons
                .iter()
                .filter(|(key, floon)| !floon.sessions.is_empty() || !self.left_all(*key))
                .map(|(_, floon)| floon.clone())
                .collect(),
            joining: self.joining.as_ref().map(|(joining, _)| joining.clone()),
            pairing: self.pairing.shown().cloned(),
            notices: self.notices.clone(),
        };
        self.desk.publish(visits);
    }
}

/// Why a join did not let the guest in, for the guest.
fn not_joined(end: End) -> String {
    match end {
        End::Denied => "Not let in".to_owned(),
        End::Refused(code) => refused(code).to_owned(),
        End::Out => "Not in any session".to_owned(),
        End::Lost(why) => format!("Could not connect: {why}"),
    }
}

/// What the relay's refusal to pair means, for the guest.
fn refused(code: RelayError) -> &'static str {
    match code {
        RelayError::InviteUnknown => "The link expired. Ask for a new one.",
        RelayError::Unreachable => "The owner's floon cannot be reached.",
        RelayError::TooMuch => "The relay is busy. Try again in a moment.",
        RelayError::Replaced => "Another floon with this computer's key connected to the relay.",
        RelayError::BadHello | RelayError::BadMessage | RelayError::NotPushed => {
            "The relay did not let this computer in."
        }
    }
}
