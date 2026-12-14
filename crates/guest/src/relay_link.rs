//! The guest's connection to a relay: one for all the floons joined there
//! and the joins under way, since the relay knows a key by one connection
//! only and ends an older one when the same key connects again. What comes
//! is routed by who sent it to the connection with that floon (a
//! [`Route`]), each with its own encrypted channel on top, as floon's own
//! link carries all its devices.
//!
//! It connects again after a loss, waiting longer each time up to half a
//! minute, notices a relay that went silent, and keeps to what the relay
//! takes: a share of what a connection may send each second, and messages
//! no larger than a frame.

use std::{
    collections::{BTreeSet, HashMap, HashSet, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use bytes::Bytes;
use futures::{SinkExt, StreamExt, stream::SplitSink};
use relay::{
    client::{self, Socket},
    wire::{self, FromRelay, Key, RelayError, ToRelay, Token},
};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

use crate::GuestKey;

/// The first wait before connecting again; it doubles up to the longest.
const FIRST_WAIT: Duration = Duration::from_secs(1);
const LONGEST_WAIT: Duration = Duration::from_secs(30);

/// Of what the relay lets a connection send, what the guest sends at
/// most: a web app's large upload waits a little, rather than have the
/// relay end the connection with every floon.
const SHARE_OF_BUDGET: f64 = 0.9;

/// The guest's connection to one relay, shared; it ends once no one holds
/// it or a route of it.
#[derive(Debug, Clone)]
pub struct RelayLink {
    url: Arc<str>,
    key: GuestKey,
    control: mpsc::UnboundedSender<Control>,
    /// Numbers the routes.
    routes: Arc<AtomicU64>,
}

/// What is asked of the link.
#[derive(Debug)]
enum Control {
    /// What `floon` sends goes to `arrivals`, in place of where it went
    /// before.
    Route {
        floon: Key,
        id: u64,
        arrivals: mpsc::UnboundedSender<Arrival>,
        reach: Reach,
    },
    /// The route numbered `id` is done.
    Unroute {
        floon: Key,
        id: u64,
    },
    /// The relay is to tell whether `floon` is online, and let it reach
    /// the guest once it allows.
    Watch(Key),
    Unwatch(Key),
    Frame(Key, Vec<u8>),
    /// Leaves the relay and connects again at once.
    Reconnect,
}

/// How a route reaches its floon.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Reach {
    /// As a guest it lets in: watching it.
    Watch,
    /// With an invite of its, `token` at the relay.
    Pair(Token),
}

/// What reaches a route.
#[derive(Debug)]
pub(crate) enum Arrival {
    /// The floon is at the relay, and the guest may reach it.
    Online,
    /// It went away.
    Offline,
    /// What it sent.
    Frame(Bytes),
    /// The relay did not pair the guest with it.
    Refused(RelayError),
    /// The connection to the relay is lost, or another route took the
    /// floon's: nothing more comes.
    Lost(String),
}

impl RelayLink {
    /// Starts connecting to the relay at `url`, as the guest with `key`.
    #[must_use]
    pub fn start(url: String, key: GuestKey) -> Self {
        let (control, controls) = mpsc::unbounded_channel();
        tokio::spawn(run(url.clone(), key.clone(), controls));
        Self { url: url.into(), key, control, routes: Arc::default() }
    }

    /// The relay's address.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    #[must_use]
    pub fn key(&self) -> &GuestKey {
        &self.key
    }

    /// Routes what `floon` sends to the route returned, reaching it as
    /// `reach` says.
    pub(crate) fn route(&self, floon: Key, reach: Reach) -> Route {
        let id = self.routes.fetch_add(1, Ordering::Relaxed);
        let (arrivals, receiver) = mpsc::unbounded_channel();
        self.ask(Control::Route { floon, id, arrivals, reach });
        Route { floon, id, arrivals: receiver, link: self.clone() }
    }

    /// Stops watching `floon`: the guest is in none of its sessions any
    /// more.
    pub fn unwatch(&self, floon: Key) {
        self.ask(Control::Unwatch(floon));
    }

    /// Leaves the relay and connects again at once: every floon it paired
    /// with then hears the guest went away, which withdraws a join.
    pub fn reconnect(&self) {
        self.ask(Control::Reconnect);
    }

    fn ask(&self, control: Control) {
        let _ = self.control.send(control);
    }
}

/// What one floon sends, through the link; dropped, it no longer comes.
#[derive(Debug)]
pub(crate) struct Route {
    floon: Key,
    id: u64,
    arrivals: mpsc::UnboundedReceiver<Arrival>,
    link: RelayLink,
}

impl Route {
    /// What comes next.
    pub(crate) async fn next(&mut self) -> Arrival {
        self.arrivals
            .recv()
            .await
            .unwrap_or_else(|| Arrival::Lost("another connection to the floon took over".into()))
    }

    /// Sends a frame's body to the floon; lost while the relay is away.
    pub(crate) fn send(&self, body: Vec<u8>) {
        self.link.ask(Control::Frame(self.floon, body));
    }

    /// Watches the floon from now on, as one that lets the guest in.
    pub(crate) fn watch(&self) {
        self.link.ask(Control::Watch(self.floon));
    }
}

impl Drop for Route {
    fn drop(&mut self) {
        self.link.ask(Control::Unroute { floon: self.floon, id: self.id });
    }
}

/// The link, until no one holds it.
async fn run(url: String, key: GuestKey, mut controls: mpsc::UnboundedReceiver<Control>) {
    let mut routes = Routing::default();
    let mut wait = FIRST_WAIT;
    loop {
        let connecting = client::connect(&url, key.secret());
        let ended = match Box::pin(meanwhile(connecting, &mut routes, &mut controls)).await {
            None => return,
            Some(Ok(socket)) => {
                tracing::debug!(url, "the guest connected to the relay");
                wait = FIRST_WAIT;
                carry(socket, &mut routes, &mut controls).await
            }
            Some(Err(err)) => Ended::Lost(err.to_string()),
        };
        match ended {
            Ended::Unused => return,
            Ended::Again => routes.lost("connecting again"),
            Ended::Lost(reason) => {
                tracing::debug!(url, %reason, "the guest's relay connection is lost");
                routes.lost(&reason);
                let jitter = Duration::from_millis(u64::from(wire::random()[0]) * 4);
                let waited = tokio::time::sleep(wait + jitter);
                if meanwhile(waited, &mut routes, &mut controls).await.is_none() {
                    return;
                }
                wait = (wait * 2).min(LONGEST_WAIT);
            }
        }
    }
}

/// How a connection to the relay ended.
enum Ended {
    Lost(String),
    /// Asked to connect again at once.
    Again,
    /// No one holds the link any more.
    Unused,
}

/// Waits for `future` while the relay is away, taking what is asked of the
/// link meanwhile; `None` once no one holds it.
async fn meanwhile<T>(
    future: impl Future<Output = T>,
    routes: &mut Routing,
    controls: &mut mpsc::UnboundedReceiver<Control>,
) -> Option<T> {
    tokio::pin!(future);
    loop {
        tokio::select! {
            done = &mut future => return Some(done),
            control = controls.recv() => {
                // Nothing goes out while the relay is away: once it is
                // back, it is told what it needs.
                let _ = routes.take(control?, false);
            }
        }
    }
}

/// A connection to the relay, ready, until it ends.
async fn carry(
    socket: Socket,
    routes: &mut Routing,
    controls: &mut mpsc::UnboundedReceiver<Control>,
) -> Ended {
    let (sink, mut stream) = socket.split();
    let mut out = Out { sink, budget: wire::Budget::share(SHARE_OF_BUDGET) };
    for message in routes.ready() {
        if let Err(ended) = out.send(message).await {
            return ended;
        }
    }
    let mut ping = tokio::time::interval(client::PING_EVERY);
    loop {
        let sent = tokio::select! {
            message = tokio::time::timeout(client::SILENT_FOR, stream.next()) => match message {
                Ok(Some(Ok(Message::Text(text)))) => {
                    if let Ok(message) = serde_json::from_str(&text) {
                        routes.arrive(message);
                    }
                    Ok(())
                }
                Ok(Some(Ok(Message::Binary(frame)))) => {
                    routes.frame(&frame);
                    Ok(())
                }
                Ok(Some(Ok(Message::Close(_))) | None) => {
                    Err(Ended::Lost("the relay closed the connection".into()))
                }
                Ok(Some(Ok(_))) => Ok(()),
                Ok(Some(Err(err))) => Err(Ended::Lost(err.to_string())),
                Err(_) => Err(Ended::Lost("the relay went silent".into())),
            },
            control = controls.recv() => match control {
                None => Err(Ended::Unused),
                Some(Control::Reconnect) => Err(Ended::Again),
                Some(control) => out.send_all(routes.take(control, true)).await,
            },
            _ = ping.tick() => out.send(Message::Ping(Bytes::new())).await,
        };
        if let Err(ended) = sent {
            return ended;
        }
    }
}

/// What goes to the relay, within its budget.
struct Out {
    sink: SplitSink<Socket, Message>,
    budget: wire::Budget,
}

impl Out {
    async fn send(&mut self, message: Message) -> Result<(), Ended> {
        let wait = self.budget.wait(message.len());
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
        self.sink.send(message).await.map_err(|err| Ended::Lost(err.to_string()))
    }

    async fn send_all(&mut self, messages: Vec<Message>) -> Result<(), Ended> {
        for message in messages {
            self.send(message).await?;
        }
        Ok(())
    }
}

/// Where what the relay passes on goes, and what it was asked.
#[derive(Default)]
struct Routing {
    routes: HashMap<Key, (u64, mpsc::UnboundedSender<Arrival>)>,
    /// The floons watched, in an order of their own, so that the relay is
    /// told the same list the same way.
    watching: BTreeSet<Key>,
    /// The floons the relay said are online.
    online: HashSet<Key>,
    /// Pairings to ask for once connected.
    to_pair: Vec<(Key, Token)>,
    /// Pairings asked for, whose answers come in this order.
    pairing: VecDeque<Key>,
}

impl Routing {
    /// Takes what is asked of the link; what to send the relay, if it is
    /// `connected`.
    fn take(&mut self, control: Control, connected: bool) -> Vec<Message> {
        match control {
            Control::Route { floon, id, arrivals, reach } => {
                self.routes.insert(floon, (id, arrivals));
                match reach {
                    Reach::Watch => {
                        if self.watching.insert(floon) {
                            return self.watch(connected);
                        }
                        // Watched before: the relay does not tell again.
                        if self.online.contains(&floon) {
                            self.tell(floon, Arrival::Online);
                        }
                    }
                    Reach::Pair(token) if connected => {
                        self.pairing.push_back(floon);
                        return vec![client::text(&ToRelay::Pair { floon, token })];
                    }
                    Reach::Pair(token) => self.to_pair.push((floon, token)),
                }
                Vec::new()
            }
            Control::Unroute { floon, id } => {
                if self.routes.get(&floon).is_some_and(|(route, _)| *route == id) {
                    self.routes.remove(&floon);
                    self.to_pair.retain(|(pairing, _)| *pairing != floon);
                }
                Vec::new()
            }
            Control::Watch(floon) if self.watching.insert(floon) => self.watch(connected),
            Control::Unwatch(floon) if self.watching.remove(&floon) => self.watch(connected),
            Control::Frame(to, body) if connected => {
                vec![Message::Binary(wire::frame(&to, &body).into())]
            }
            Control::Watch(_) | Control::Unwatch(_) | Control::Frame(..) | Control::Reconnect => {
                Vec::new()
            }
        }
    }

    /// Tells the relay the floons watched, all of them.
    fn watch(&self, connected: bool) -> Vec<Message> {
        if !connected {
            return Vec::new();
        }
        vec![client::text(&ToRelay::Watch { keys: self.watching.iter().copied().collect() })]
    }

    /// Connected: what the relay is told first. It then says whether each
    /// floon watched is online.
    fn ready(&mut self) -> Vec<Message> {
        let mut messages = Vec::new();
        if !self.watching.is_empty() {
            messages.extend(self.watch(true));
        }
        for (floon, token) in std::mem::take(&mut self.to_pair) {
            self.pairing.push_back(floon);
            messages.push(client::text(&ToRelay::Pair { floon, token }));
        }
        messages
    }

    fn arrive(&mut self, message: FromRelay) {
        match message {
            FromRelay::Online { key } => {
                self.online.insert(key);
                if let Some(at) = self.pairing.iter().position(|floon| *floon == key) {
                    self.pairing.remove(at);
                }
                self.tell(key, Arrival::Online);
            }
            FromRelay::Offline { key } => {
                self.online.remove(&key);
                self.tell(key, Arrival::Offline);
            }
            // The relay answers a pairing it cannot make; the rest is
            // about the connection, which it then ends.
            FromRelay::Error { code: code @ RelayError::InviteUnknown, .. } => {
                if let Some(floon) = self.pairing.pop_front() {
                    self.tell(floon, Arrival::Refused(code));
                }
            }
            FromRelay::Error { code, message } => {
                tracing::debug!(?code, message, "the relay refused");
            }
            FromRelay::Challenge { .. } | FromRelay::Ready | FromRelay::Pong => {}
        }
    }

    fn frame(&self, frame: &Bytes) {
        let Some((from, _)) = wire::split(frame) else { return };
        self.tell(from, Arrival::Frame(frame.slice(32..)));
    }

    fn tell(&self, floon: Key, arrival: Arrival) {
        if let Some((_, route)) = self.routes.get(&floon) {
            let _ = route.send(arrival);
        }
    }

    /// The connection is lost: every route with it, and what the relay
    /// knew.
    fn lost(&mut self, reason: &str) {
        for (_, (_, route)) in self.routes.drain() {
            let _ = route.send(Arrival::Lost(reason.to_owned()));
        }
        self.online.clear();
        self.to_pair.clear();
        self.pairing.clear();
    }
}
