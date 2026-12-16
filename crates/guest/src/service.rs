//! The guest's side while floon runs: a connection to each floon joined,
//! made again when it breaks, all through one link to each relay; joining
//! through links; and what the interface shows of it: the sessions shared
//! with the guest and their screens.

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
use relay::wire::{Key, RelayError};
use screen::Screen;
use tokio::sync::{mpsc, watch};

use crate::{
    GuestKey, RelayLink,
    connection::{Connection, End, Incoming, Paired, Running, Sender, To},
    joined::{Joined, JoinedFloon},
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
    /// Where the sync key given when this computer pairs is kept.
    pub sync_identity: PathBuf,
}

/// What the interface shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GuestState {
    /// The name the guest last went by.
    pub me: Option<String>,
    /// The floons joined, in the order joined.
    pub floons: Vec<OwnerFloon>,
    /// A join under way.
    pub joining: Option<Joining>,
    /// This computer pairing with another floon, or how that ended.
    pub pairing: Option<Pairing>,
    /// What happened that the guest should hear of, latest last.
    pub notices: Vec<Notice>,
}

/// An owner's floon the guest joined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnerFloon {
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

impl OwnerFloon {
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

/// Where pairing this computer with another floon is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pairing {
    Connecting,
    /// The other floon's owner is asked; the code both screens show.
    Asking {
        code: String,
    },
    /// Paired with the floon of the computer named: its sessions sync
    /// here.
    Paired {
        floon: String,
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
    let joined = Joined::load(&options.folder.join("joined.json"))?;
    let (control, controls) = mpsc::unbounded_channel();
    let (state_tx, state) = watch::channel(Arc::new(GuestState::default()));
    let screens = Arc::new(Screens::default());
    let (incoming_tx, incoming) = mpsc::unbounded_channel();
    let (open_tx, opens) = mpsc::unbounded_channel();
    let sync_identity = options.sync_identity.clone();
    let mut service = Service {
        options,
        key: None,
        joined,
        links: HashMap::new(),
        floons: Vec::new(),
        live: HashMap::new(),
        joining: None,
        pairing: None,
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
        service.floons.push(OwnerFloon {
            key,
            name: floon.name.clone(),
            online: false,
            sessions: Arc::default(),
            web_apps: Vec::new(),
        });
        service.connect(key, floon.relay.clone(), FIRST_WAIT, Vec::new());
    }
    service.publish();
    tokio::spawn(service.run(controls, incoming, opens));
    Ok(GuestHandle { control, state, screens, sync_identity })
}

/// What the interface asks of the guest's side.
#[derive(Debug)]
enum Control {
    Join {
        link: String,
        name: String,
    },
    CancelJoin,
    Pair {
        link: String,
    },
    /// Stops pairing, or forgets how it ended.
    ClosePairing,
    Send {
        floon: Key,
        command: Command,
    },
    WatchScreens {
        floon: Key,
        panes: Vec<PaneId>,
    },
}

/// The interface's hold on the guest's side.
#[derive(Debug, Clone)]
pub struct GuestHandle {
    control: mpsc::UnboundedSender<Control>,
    state: watch::Receiver<Arc<GuestState>>,
    screens: Arc<Screens>,
    sync_identity: PathBuf,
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

    /// Pairs this computer with the floon whose pairing link is `link`:
    /// it becomes one of that floon's devices, and is given its sync key.
    pub fn pair(&self, link: String) {
        let _ = self.control.send(Control::Pair { link });
    }

    /// Whether this computer has a sync key: its own, made by its first
    /// sync, or given when it paired.
    #[must_use]
    pub fn has_sync_key(&self) -> bool {
        self.sync_identity.exists()
    }

    /// Stops pairing, or forgets how it ended.
    pub fn close_pairing(&self) {
        let _ = self.control.send(Control::ClosePairing);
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

    fn forget(&self, panes: impl IntoIterator<Item = PaneId>) {
        let mut screens = self.screens.lock().expect("screens lock");
        let mut forgot = false;
        for pane in panes {
            forgot |= screens.remove(&pane).is_some();
        }
        drop(screens);
        if forgot {
            self.changed.send_modify(|count| *count += 1);
        }
    }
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

/// This computer pairing with another floon.
struct UnderWay {
    number: u64,
    relay: String,
    task: tokio::task::AbortHandle,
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
    floons: Vec<OwnerFloon>,
    live: HashMap<Key, Live>,
    joining: Option<(Joining, Option<Join>)>,
    pairing: Option<(Pairing, Option<UnderWay>)>,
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
                    // Screens and the web apps' streams show elsewhere.
                    Heard::Told(from, Incoming::Tunnel(bytes)) => {
                        self.tunnel(from, &bytes);
                        continue;
                    }
                    Heard::Told(from, told) => self.told(from, told),
                    Heard::Retry(key, number) => self.retry(key, number),
                    Heard::PairAsking(number, code) => self.pair_asking(number, code),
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
        let pairing = self.pairing.as_ref().and_then(|(_, pairing)| pairing.as_ref());
        let used: HashSet<&str> = self
            .live
            .values()
            .map(|live| live.relay.as_str())
            .chain(joining.map(|join| join.relay.as_str()))
            .chain(pairing.map(|pairing| pairing.relay.as_str()))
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
            Control::Join { link, name } => self.join(&link, &name),
            Control::CancelJoin => self.cancel_join(),
            Control::Pair { link } => self.pair(&link),
            Control::ClosePairing => self.close_pairing(),
            Control::Send { floon, command } => {
                // Asked while its floon is away, only leaving waits for it
                // to come back: the rest was meant for now.
                if !self.is_online(floon) {
                    if let Command::Leave { pane } = command {
                        self.leave_later(floon, pane);
                    }
                    return;
                }
                let id = RequestId(self.number());
                if let Some(live) = self.live.get(&floon) {
                    live.sender.send(ClientMessage::Request { id, command });
                }
            }
            Control::WatchScreens { floon, panes } => {
                let Some(live) = self.live.get_mut(&floon) else { return };
                let unwatched: Vec<PaneId> =
                    live.watched.iter().filter(|pane| !panes.contains(pane)).copied().collect();
                live.watched.clone_from(&panes);
                live.sender.send(ClientMessage::WatchScreens { panes });
                self.screens.forget(unwatched);
            }
        }
    }

    /// Asks to join through `link`, going by `name`, in place of a join
    /// under way.
    fn join(&mut self, link: &str, name: &str) {
        self.cancel_join();
        let name: String = name.trim().chars().take(NAME_CHARS).collect();
        let Some(link) = Link::read(link).filter(|link| link.purpose == e2e::link::Purpose::Join)
        else {
            self.joining = Some((Joining::Failed("That is not a link to a session".into()), None));
            return;
        };
        let relay = match self.link(&link.relay) {
            Ok(relay) => relay,
            Err(err) => {
                self.joining = Some((Joining::Failed(err), None));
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
            self.pairing = Some((Pairing::Failed("That is not a link to pair".into()), None));
            return;
        };
        let relay = match self.link(&link.relay) {
            Ok(relay) => relay,
            Err(err) => {
                self.pairing = Some((Pairing::Failed(err), None));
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
        let pairing = UnderWay { number, relay: url, task: task.abort_handle() };
        self.pairing = Some((Pairing::Connecting, Some(pairing)));
    }

    /// Stops the pairing under way, or forgets how it ended.
    fn close_pairing(&mut self) {
        if let Some((_, Some(pairing))) = self.pairing.take() {
            pairing.task.abort();
            self.drop_unused_links();
        }
    }

    fn pair_asking(&mut self, number: u64, code: String) {
        if let Some((pairing, Some(under_way))) = &mut self.pairing
            && under_way.number == number
        {
            *pairing = Pairing::Asking { code };
        }
    }

    /// A pairing ended: paired, its sync key is kept.
    fn pair_ended(&mut self, number: u64, ended: Result<Paired, End>) {
        let Some((_, Some(under_way))) = &self.pairing else { return };
        if under_way.number != number {
            return;
        }
        let shown = match ended {
            Ok(paired) => {
                match store::save_sync_identity(&self.options.sync_identity, &paired.identity) {
                    Ok(()) => Pairing::Paired { floon: paired.name },
                    Err(err) => Pairing::Failed(format!("Could not keep the sync key: {err}")),
                }
            }
            Err(End::Denied) => Pairing::Failed("Not allowed".into()),
            Err(end) => Pairing::Failed(not_joined(end)),
        };
        self.pairing = Some((shown, None));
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
            && self.floons.iter().any(|known| known.key == floon)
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
            Incoming::Message(_) | Incoming::Tunnel(_) => {}
            Incoming::Ended(end) => {
                let Some((_, Some(join))) = self.joining.take() else { return };
                self.joining = Some((Joining::Failed(not_joined(end)), None));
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
        if !self.floons.iter().any(|floon| floon.key == join.floon) {
            self.floons.push(OwnerFloon {
                key: join.floon,
                name,
                online: true,
                sessions: Arc::default(),
                web_apps: Vec::new(),
            });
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
            live.sender.send(ClientMessage::WatchScreens { panes: live.watched.clone() });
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
                        live.sender
                            .send(ClientMessage::WatchScreens { panes: live.watched.clone() });
                    }
                }
                if let Some(floon) = self.floons.iter_mut().find(|floon| floon.key == key) {
                    floon.name = name;
                }
                self.set_online(key, true);
            }
            Incoming::Message(message) => self.message(key, *message),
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
    fn message(&mut self, key: Key, message: ServerMessage) {
        match message {
            ServerMessage::Event(Event::Shared { sessions }) => {
                let sessions = self.left_away(key, sessions);
                if let Some(floon) = self.floons.iter_mut().find(|floon| floon.key == key) {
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
        if let Some(index) = self.floons.iter().position(|floon| floon.key == key) {
            let floon = self.floons.remove(index);
            self.screens.forget(floon.sessions.iter().map(|session| session.pane));
        }
        if let Err(err) = self.joined.remove(key) {
            tracing::warn!(%err, "could not forget the floon");
        }
    }

    fn is_online(&self, key: Key) -> bool {
        self.floons.iter().any(|floon| floon.key == key && floon.online)
    }

    fn set_online(&mut self, key: Key, online: bool) {
        if let Some(floon) = self.floons.iter_mut().find(|floon| floon.key == key) {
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

    /// Tells the interface what it shows, if that changed.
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
            pairing: self.pairing.as_ref().map(|(pairing, _)| pairing.clone()),
            notices: self.notices.clone(),
        };
        self.state.send_if_modified(|shown| {
            let changed = **shown != state;
            if changed {
                *shown = Arc::new(state);
            }
            changed
        });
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
