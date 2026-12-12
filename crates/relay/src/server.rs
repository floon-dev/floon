//! The relay's server: takes WebSocket connections, checks that each holds
//! the key it claims, and passes frames between linked keys.
//!
//! Each connection runs as a task of its own, reading; a second task writes
//! what is queued for it. The table of peers is locked only to look up or
//! change it, never across a wait. A receiver too slow to keep up loses its
//! connection rather than holding up its senders: frames are never dropped,
//! as the two ends' encryption counts every message.

use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use futures::{SinkExt, StreamExt};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{Notify, mpsc},
};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        Message,
        handshake::server::{ErrorResponse, Request, Response},
        http::StatusCode,
        protocol::WebSocketConfig,
    },
};

use crate::{
    fcm::Fcm,
    peers::{Notices, Peers},
    wire::{
        self, FromRelay, Key, MAX_FRAME, MAX_PUSH_TOKEN, MAX_SEALED, PATH, PUSH_EVERY,
        PUSHES_AT_ONCE, PushService, RelayError, ToRelay,
    },
};

/// How long the other side may take to open the WebSocket, and then to
/// answer the challenge.
const HELLO_WITHIN: Duration = Duration::from_secs(10);

/// A connection that sends nothing for this long, not even the answer to
/// a ping, is gone.
const SILENT_FOR: Duration = Duration::from_secs(75);

/// How often the relay pings, which keeps connections through proxies and
/// NAT open.
const PING_EVERY: Duration = Duration::from_secs(25);

/// Messages queued for a connection at most; a receiver further behind is
/// too slow.
const QUEUE: usize = 512;

/// How the relay runs.
#[derive(Debug, Clone)]
pub struct Config {
    /// Read the sender's address from `X-Forwarded-For`, as set by a
    /// reverse proxy in front, which must then be the only way in.
    pub behind_proxy: bool,
    /// Connections from one address at most; an IPv6 address counts with
    /// its /64, which one user is given whole.
    pub max_per_address: usize,
    /// Connections at most, those still opening included.
    pub max_connections: usize,
    /// The hosts the relay is reached at, as clients dial them
    /// (`relay.example`, `relay.example:8443`). A hello proves a key only
    /// for the host it names, so that a relay cannot pass on to this one
    /// a proof made for it: a relay others use must name its hosts. Left
    /// empty, as for one at home, the host each client asks for counts.
    pub hosts: Vec<String>,
    /// Sends push notifications through Firebase; without it, the relay
    /// sends none.
    pub fcm: Option<Arc<Fcm>>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            behind_proxy: false,
            max_per_address: 64,
            max_connections: 10_000,
            hosts: Vec::new(),
            fcm: None,
        }
    }
}

/// Where a connected key's messages go, and how to end its connection.
#[derive(Debug, Clone)]
struct Outbox {
    messages: mpsc::Sender<Message>,
    end: Arc<Notify>,
}

impl Outbox {
    /// Queues `message`; ends the connection if it is too far behind.
    fn send(&self, message: Message) {
        if let Err(mpsc::error::TrySendError::Full(_)) = self.messages.try_send(message) {
            tracing::debug!("receiver too slow; disconnected");
            self.end.notify_one();
        }
    }
}

#[derive(Debug, Default)]
struct Relay {
    peers: Mutex<Peers<Outbox>>,
    connections: AtomicU64,
    /// Connections open, those still opening included.
    open: AtomicUsize,
    addresses: Mutex<HashMap<IpAddr, usize>>,
    /// The push notifications each floon may still send.
    pushes: Mutex<HashMap<Key, Pushes>>,
    config: Config,
}

/// The push notifications a floon may still send: refills over time, up
/// to a limit.
#[derive(Debug, Clone, Copy)]
struct Pushes {
    left: f64,
    at: Instant,
}

impl Pushes {
    fn full(now: Instant) -> Self {
        Self { left: PUSHES_AT_ONCE, at: now }
    }

    /// Refilled for the time since it was last used.
    fn refilled(self, now: Instant) -> Self {
        let refill = now.duration_since(self.at).as_secs_f64() / PUSH_EVERY.as_secs_f64();
        Self { left: (self.left + refill).min(PUSHES_AT_ONCE), at: now }
    }

    /// Takes one; false when none is left.
    fn take(&mut self, now: Instant) -> bool {
        *self = self.refilled(now);
        if self.left < 1.0 {
            return false;
        }
        self.left -= 1.0;
        true
    }
}

/// Floons whose pushes are kept count of at most before those refilled
/// whole are forgotten.
const PUSHES_KEPT: usize = 1024;

impl Relay {
    fn peers(&self) -> std::sync::MutexGuard<'_, Peers<Outbox>> {
        self.peers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Delivers what the peers are to be told.
    fn tell(&self, notices: Notices) {
        if notices.is_empty() {
            return;
        }
        let peers = self.peers();
        for (key, notice) in notices {
            if let Some(out) = peers.out(key) {
                out.send(text(&notice));
            }
        }
    }
}

/// Serves connections from `listener` until the process ends.
pub async fn serve(listener: TcpListener, config: Config) {
    let relay = Arc::new(Relay { config, ..Relay::default() });
    loop {
        let (stream, address) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(err) => {
                // E.g. out of file descriptors: wait, rather than spin.
                tracing::warn!(%err, "could not accept a connection");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let _ = stream.set_nodelay(true);
        tokio::spawn(connection(relay.clone(), stream, address));
    }
}

/// Counts a connection while it lasts.
struct Open(Arc<Relay>);

impl Open {
    fn take(relay: &Arc<Relay>) -> Option<Self> {
        let open = relay.open.fetch_add(1, Ordering::Relaxed);
        let taken = Self(relay.clone());
        (open < relay.config.max_connections).then_some(taken)
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.0.open.fetch_sub(1, Ordering::Relaxed);
    }
}

/// What an address counts as: an IPv6 address as its /64.
fn counted(address: IpAddr) -> IpAddr {
    match address {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => IpAddr::V6((u128::from(v6) & !u128::from(u64::MAX)).into()),
        },
        v4 @ IpAddr::V4(_) => v4,
    }
}

/// Counts a connection of an address while it lasts.
struct Slot {
    relay: Arc<Relay>,
    address: IpAddr,
}

impl Slot {
    fn take(relay: &Arc<Relay>, address: IpAddr) -> Option<Self> {
        let address = counted(address);
        let mut addresses = relay.addresses.lock().unwrap_or_else(PoisonError::into_inner);
        let count = addresses.entry(address).or_default();
        if *count >= relay.config.max_per_address {
            return None;
        }
        *count += 1;
        Some(Self { relay: relay.clone(), address })
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut addresses = self.relay.addresses.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(count) = addresses.get_mut(&self.address) {
            *count -= 1;
            if *count == 0 {
                addresses.remove(&self.address);
            }
        }
    }
}

async fn connection(relay: Arc<Relay>, stream: TcpStream, address: SocketAddr) {
    // Counted from the start, so that connections that never finish
    // opening cannot pile up.
    let Some(_open) = Open::take(&relay) else {
        tracing::debug!("too many connections");
        return;
    };
    // Behind a proxy, the address is only known from the request.
    let direct = if relay.config.behind_proxy {
        None
    } else {
        let Some(slot) = Slot::take(&relay, address.ip()) else {
            tracing::debug!("too many connections from one address");
            return;
        };
        Some(slot)
    };
    let mut forwarded = None;
    let mut host = String::new();
    let behind_proxy = relay.config.behind_proxy;
    let hosts = &relay.config.hosts;
    let check = |request: &Request, response: Response| -> Result<Response, ErrorResponse> {
        let refuse = |status| {
            let mut refusal = ErrorResponse::new(None);
            *refusal.status_mut() = status;
            Err(refusal)
        };
        if request.uri().path() != PATH {
            return refuse(StatusCode::NOT_FOUND);
        }
        let asked = request.headers().get("host").and_then(|value| value.to_str().ok());
        let Some(asked) = asked.map(wire::host::normalized) else {
            return refuse(StatusCode::BAD_REQUEST);
        };
        if !hosts.is_empty() && !hosts.iter().any(|known| wire::host::normalized(known) == asked) {
            return refuse(StatusCode::MISDIRECTED_REQUEST);
        }
        host = asked;
        if behind_proxy {
            forwarded = request
                .headers()
                .get("x-forwarded-for")
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.rsplit(',').next())
                .and_then(|value| value.trim().parse::<IpAddr>().ok());
        }
        Ok(response)
    };
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_FRAME))
        .max_frame_size(Some(MAX_FRAME));
    let opening = tokio_tungstenite::accept_hdr_async_with_config(stream, check, Some(config));
    let Ok(Ok(socket)) = tokio::time::timeout(HELLO_WITHIN, opening).await else {
        return;
    };
    let _slot = if let Some(slot) = direct {
        slot
    } else {
        let Some(slot) = Slot::take(&relay, forwarded.unwrap_or(address.ip())) else {
            tracing::debug!("too many connections from one address");
            return;
        };
        slot
    };
    connected(&relay, socket, &host).await;
}

/// Runs a connection from the challenge to its end; `host` is the relay's
/// as the other side dialed it.
async fn connected(relay: &Arc<Relay>, socket: WebSocketStream<TcpStream>, host: &str) {
    let (mut sink, mut stream) = socket.split();
    let challenge = wire::new_secret();
    if sink.send(text(&FromRelay::Challenge { relay: Key::of(&challenge) })).await.is_err() {
        return;
    }
    let hello = tokio::time::timeout(HELLO_WITHIN, stream.next()).await;
    let key = match hello {
        Ok(Some(Ok(Message::Text(hello)))) => match serde_json::from_str(&hello) {
            Ok(ToRelay::Hello { key, proof }) if wire::verify(&challenge, &key, &proof, host) => {
                Some(key)
            }
            _ => None,
        },
        _ => None,
    };
    let Some(key) = key else {
        let refusal =
            FromRelay::Error { code: RelayError::BadHello, message: "No valid hello".into() };
        let _ = sink.send(text(&refusal)).await;
        let _ = sink.close().await;
        return;
    };

    let (messages, mut queued) = mpsc::channel(QUEUE);
    let out = Outbox { messages, end: Arc::new(Notify::new()) };
    let id = relay.connections.fetch_add(1, Ordering::Relaxed);
    let (replaced, notices) = relay.peers().join(key, id, out.clone());
    if let Some(old) = replaced {
        let notice =
            FromRelay::Error { code: RelayError::Replaced, message: "Connected again".into() };
        old.send(text(&notice));
        old.end.notify_one();
    }
    relay.tell(notices);
    out.send(text(&FromRelay::Ready));
    tracing::debug!(?key, "connected");

    let writer = tokio::spawn(async move {
        let mut ping = tokio::time::interval(PING_EVERY);
        loop {
            let message = tokio::select! {
                message = queued.recv() => match message {
                    Some(message) => message,
                    None => break,
                },
                _ = ping.tick() => Message::Ping(tokio_tungstenite::tungstenite::Bytes::new()),
            };
            if sink.send(message).await.is_err() {
                break;
            }
        }
        let _ = sink.close().await;
    });

    let mut budget = wire::Budget::new();
    loop {
        let message = tokio::select! {
            message = tokio::time::timeout(SILENT_FOR, stream.next()) => message,
            () = out.end.notified() => break,
        };
        let Ok(Some(Ok(message))) = message else { break };
        if !budget.spend(message.len()) {
            out.send(text(&FromRelay::Error {
                code: RelayError::TooMuch,
                message: "Slow down".into(),
            }));
            break;
        }
        match message {
            Message::Text(message) => match take(relay, key, &message) {
                Ok(None) => {}
                Ok(Some(answer)) => out.send(text(&answer)),
                Err(code) => out.send(text(&FromRelay::Error { code, message: String::new() })),
            },
            Message::Binary(frame) => pass_on(relay, key, &frame, &out),
            Message::Close(_) => break,
            Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => {}
        }
    }

    let notices = relay.peers().leave(key, id);
    relay.tell(notices);
    // The writer ends once nothing can queue for it any more.
    drop(out);
    writer.abort();
    tracing::debug!(?key, "disconnected");
}

/// Takes a message to the relay from `key`; what to answer it, if
/// anything.
fn take(relay: &Relay, key: Key, message: &str) -> Result<Option<FromRelay>, RelayError> {
    let message: ToRelay = serde_json::from_str(message).map_err(|_| RelayError::BadMessage)?;
    let notices = {
        let mut peers = relay.peers();
        match message {
            ToRelay::Hello { .. } => return Err(RelayError::BadMessage),
            ToRelay::Allow { keys } => peers.allow(key, keys)?,
            ToRelay::Invite { token } => {
                peers.invite(key, token, Instant::now())?;
                Vec::new()
            }
            ToRelay::Pair { floon, token } => peers.pair(key, floon, token, Instant::now())?,
            ToRelay::Watch { keys } => peers.watch(key, keys)?,
            ToRelay::Ping => return Ok(Some(FromRelay::Pong)),
            ToRelay::Push { device, service, token, sealed } => {
                if !peers.allows(key, device) {
                    return Err(RelayError::Unreachable);
                }
                drop(peers);
                push(relay, key, service, token, sealed)?;
                return Ok(None);
            }
        }
    };
    relay.tell(notices);
    Ok(None)
}

/// Sends a push notification from `floon` through `service`, if the
/// relay can and the floon may.
fn push(
    relay: &Relay,
    floon: Key,
    service: PushService,
    token: String,
    sealed: String,
) -> Result<(), RelayError> {
    if token.len() > MAX_PUSH_TOKEN || sealed.len() > MAX_SEALED {
        return Err(RelayError::BadMessage);
    }
    let fcm = match service {
        PushService::Fcm => relay.config.fcm.clone(),
    };
    let Some(fcm) = fcm else { return Err(RelayError::NotPushed) };
    {
        let now = Instant::now();
        let mut pushes = relay.pushes.lock().unwrap_or_else(PoisonError::into_inner);
        if pushes.len() > PUSHES_KEPT {
            pushes.retain(|_, left| left.refilled(now).left < PUSHES_AT_ONCE);
        }
        if !pushes.entry(floon).or_insert_with(|| Pushes::full(now)).take(now) {
            return Err(RelayError::NotPushed);
        }
    }
    tokio::task::spawn_blocking(move || {
        if let Err(err) = fcm.send(&token, &sealed) {
            tracing::warn!(?floon, %err, "push notification not sent");
        }
    });
    Ok(())
}

/// Passes a frame from `from` on to the key it names, under the sender's
/// key; tells the sender when that key cannot be reached.
fn pass_on(relay: &Relay, from: Key, frame: &[u8], sender: &Outbox) {
    let Some((to, body)) = wire::split(frame) else {
        sender
            .send(text(&FromRelay::Error { code: RelayError::BadMessage, message: String::new() }));
        return;
    };
    let out = relay.peers().route(from, to).cloned();
    match out {
        Ok(out) => out.send(Message::Binary(wire::frame(&from, body).into())),
        Err(_) => sender.send(text(&FromRelay::Offline { key: to })),
    }
}

fn text(message: &FromRelay) -> Message {
    Message::text(serde_json::to_string(message).expect("relay messages serialize"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ipv6_address_counts_as_its_64() {
        let one: IpAddr = "2001:db8:1:2:aaaa::1".parse().unwrap();
        let other: IpAddr = "2001:db8:1:2:bbbb::2".parse().unwrap();
        assert_eq!(counted(one), counted(other));
        assert_ne!(counted(one), counted("2001:db8:1:3::1".parse().unwrap()));
        let mapped: IpAddr = "::ffff:192.0.2.1".parse().unwrap();
        assert_eq!(counted(mapped), "192.0.2.1".parse::<IpAddr>().unwrap());
    }

    #[tokio::test]
    async fn a_relay_that_names_its_hosts_is_reached_only_at_them() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        let config = Config { hosts: vec!["relay.example".into()], ..Config::default() };
        tokio::spawn(serve(listener, config));
        let refused = tokio_tungstenite::connect_async(format!("ws://{at}{PATH}")).await;
        assert!(refused.is_err());
    }

    #[tokio::test]
    async fn connections_still_opening_count() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        let config = Config { max_connections: 2, ..Config::default() };
        tokio::spawn(serve(listener, config));
        // Two connections that never open the WebSocket hold the places.
        let _held = [TcpStream::connect(at).await.unwrap(), TcpStream::connect(at).await.unwrap()];
        let third = TcpStream::connect(at).await.unwrap();
        let closed = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                third.readable().await.unwrap();
                let mut byte = [0; 1];
                // The relay says nothing before the WebSocket opens: what
                // can be read is the end.
                match third.try_read(&mut byte) {
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {}
                    _ => return,
                }
            }
        })
        .await;
        assert!(closed.is_ok(), "the third connection was not turned away");
    }
}
