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
        atomic::{AtomicU64, Ordering},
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
    peers::{Notices, Peers},
    wire::{self, FromRelay, Key, MAX_FRAME, PATH, RelayError, ToRelay},
};

/// How long the other side may take to answer the challenge.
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

/// Bytes a connection may send each second, on average, and at once.
const BYTES_PER_SECOND: f64 = 2.0 * 1024.0 * 1024.0;
const BYTES_AT_ONCE: f64 = 16.0 * 1024.0 * 1024.0;

/// How the relay runs.
#[derive(Debug, Clone)]
pub struct Config {
    /// Read the sender's address from `X-Forwarded-For`, as set by a
    /// reverse proxy in front, which must then be the only way in.
    pub behind_proxy: bool,
    /// Connections from one address at most.
    pub max_per_address: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self { behind_proxy: false, max_per_address: 64 }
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
    addresses: Mutex<HashMap<IpAddr, usize>>,
    config: Config,
}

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

/// Counts a connection of an address while it lasts.
struct Slot {
    relay: Arc<Relay>,
    address: IpAddr,
}

impl Slot {
    fn take(relay: &Arc<Relay>, address: IpAddr) -> Option<Self> {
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
    let mut forwarded = None;
    let behind_proxy = relay.config.behind_proxy;
    let check = |request: &Request, response: Response| -> Result<Response, ErrorResponse> {
        if request.uri().path() != PATH {
            let mut refusal = ErrorResponse::new(None);
            *refusal.status_mut() = StatusCode::NOT_FOUND;
            return Err(refusal);
        }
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
    let Ok(socket) =
        tokio_tungstenite::accept_hdr_async_with_config(stream, check, Some(config)).await
    else {
        return;
    };
    let address = forwarded.unwrap_or(address.ip());
    let Some(_slot) = Slot::take(&relay, address) else {
        tracing::debug!("too many connections from one address");
        return;
    };
    connected(&relay, socket).await;
}

/// Runs a connection from the challenge to its end.
async fn connected(relay: &Arc<Relay>, socket: WebSocketStream<TcpStream>) {
    let (mut sink, mut stream) = socket.split();
    let challenge = wire::new_secret();
    if sink.send(text(&FromRelay::Challenge { relay: Key::of(&challenge) })).await.is_err() {
        return;
    }
    let hello = tokio::time::timeout(HELLO_WITHIN, stream.next()).await;
    let key = match hello {
        Ok(Some(Ok(Message::Text(hello)))) => match serde_json::from_str(&hello) {
            Ok(ToRelay::Hello { key, proof }) if wire::verify(&challenge, &key, &proof) => {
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

    let mut budget = Budget::new();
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
        }
    };
    relay.tell(notices);
    Ok(None)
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

/// What a connection may still send: refills over time, up to a limit.
struct Budget {
    bytes: f64,
    at: Instant,
}

impl Budget {
    fn new() -> Self {
        Self { bytes: BYTES_AT_ONCE, at: Instant::now() }
    }

    /// Takes `bytes` from the budget; false when it does not hold them.
    #[expect(clippy::cast_precision_loss, reason = "sizes are far below 2^52")]
    fn spend(&mut self, bytes: usize) -> bool {
        let now = Instant::now();
        let refill = now.duration_since(self.at).as_secs_f64() * BYTES_PER_SECOND;
        self.bytes = (self.bytes + refill).min(BYTES_AT_ONCE);
        self.at = now;
        // Every message costs something, so that tiny ones cannot flood.
        let cost = bytes.max(64) as f64;
        if cost > self.bytes {
            return false;
        }
        self.bytes -= cost;
        true
    }
}
