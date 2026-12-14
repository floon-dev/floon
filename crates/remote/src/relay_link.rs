//! floon's connection to the relay: connects, proves it holds floon's key,
//! then carries messages both ways. It connects again after a loss, waiting
//! longer each time up to half a minute, so that a relay that is down is not
//! hammered.

use std::time::Duration;

use futures::{SinkExt, StreamExt};
use relay::wire::{self, FromRelay, Key, MAX_FRAME, RelayError, ToRelay};
use tokio::{
    sync::{OwnedSemaphorePermit, mpsc},
    task::JoinHandle,
};
use tokio_tungstenite::tungstenite::{Bytes, Message, protocol::WebSocketConfig};

use crate::identity::Identity;

/// How often floon pings the relay, to notice a lost connection.
const PING_EVERY: Duration = Duration::from_secs(25);

/// A relay that says nothing for this long is gone.
const SILENT_FOR: Duration = Duration::from_secs(75);

/// The longest wait before connecting again.
const LONGEST_WAIT: Duration = Duration::from_secs(30);

/// Of what the relay lets a connection send, what floon sends at most: a
/// web app's large page waits a little, rather than have the relay end
/// the connection of every device.
const SHARE_OF_BUDGET: f64 = 0.9;

/// What reaches floon from the relay.
#[derive(Debug)]
pub(crate) enum Arrival {
    /// Connected and known by floon's key.
    Ready,
    /// A device went away; one that comes starts a handshake.
    Offline(Key),
    /// What a device sent.
    Frame(Key, Bytes),
    /// The relay could not do something.
    Refused(RelayError),
    /// The connection is lost; another is on its way.
    Lost,
}

/// What floon sends through the relay.
#[derive(Debug)]
pub(crate) enum Departure {
    Relay(ToRelay),
    Frame(Key, Vec<u8>),
    /// A frame that holds a share of what a device's web app may queue
    /// ([`crate::tunnel::QUEUED`]), given back once it is sent.
    Held(Key, Vec<u8>, OwnedSemaphorePermit),
}

/// A running connection to the relay; ends when dropped.
#[derive(Debug)]
pub(crate) struct RelayLink {
    departures: mpsc::Sender<Departure>,
    /// Stopped when dropped, unless closed.
    task: Option<JoinHandle<()>>,
}

impl RelayLink {
    pub(crate) fn start(url: String, identity: Identity, arrivals: mpsc::Sender<Arrival>) -> Self {
        let (departures, queued) = mpsc::channel(1024);
        let task = tokio::spawn(run(url, identity, arrivals, queued));
        Self { departures, task: Some(task) }
    }

    /// Leaves the relay once what is queued is sent: the last words of
    /// sessions that ended.
    pub(crate) fn close(mut self) {
        // Without its sender, the connection ends after the queue.
        drop(self.task.take());
    }

    pub(crate) fn departures(&self) -> mpsc::Sender<Departure> {
        self.departures.clone()
    }
}

impl Drop for RelayLink {
    fn drop(&mut self) {
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}

async fn run(
    url: String,
    identity: Identity,
    arrivals: mpsc::Sender<Arrival>,
    mut departures: mpsc::Receiver<Departure>,
) {
    let mut wait = Duration::from_secs(1);
    loop {
        let (ready, reason) = match connect(&url, &identity, &arrivals, &mut departures).await {
            Ok(ready) => (ready, "the relay closed the connection".to_owned()),
            Err(Lost { ready, reason }) => (ready, reason),
        };
        // Closed by floon, its queue sent.
        if departures.is_closed() && departures.is_empty() {
            return;
        }
        tracing::info!(%reason, "relay connection lost");
        if arrivals.send(Arrival::Lost).await.is_err() {
            return;
        }
        if ready {
            wait = Duration::from_secs(1);
        }
        // What was queued meanwhile is for sessions that ended with it.
        while departures.try_recv().is_ok() {}
        let jitter = Duration::from_millis(u64::from(wire::random()[0]) * 4);
        tokio::time::sleep(wait + jitter).await;
        wait = (wait * 2).min(LONGEST_WAIT);
    }
}

/// Why a connection ended, and whether it got as far as ready.
struct Lost {
    ready: bool,
    reason: String,
}

impl Lost {
    fn before(reason: impl std::fmt::Display) -> Self {
        Self { ready: false, reason: reason.to_string() }
    }

    fn after(reason: impl std::fmt::Display) -> Self {
        Self { ready: true, reason: reason.to_string() }
    }
}

/// One connection, from its start to its end; whether it was ready.
async fn connect(
    url: &str,
    identity: &Identity,
    arrivals: &mpsc::Sender<Arrival>,
    departures: &mut mpsc::Receiver<Departure>,
) -> Result<bool, Lost> {
    let address = format!("{}{}", url.trim_end_matches('/'), wire::PATH);
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_FRAME))
        .max_frame_size(Some(MAX_FRAME));
    let (socket, _) = tokio_tungstenite::connect_async_with_config(address, Some(config), true)
        .await
        .map_err(Lost::before)?;
    let (mut sink, mut stream) = socket.split();

    let challenge = match next_text(&mut stream).await.map_err(Lost::before)? {
        FromRelay::Challenge { relay } => relay,
        other => return Err(Lost::before(format!("no challenge: {other:?}"))),
    };
    let host = wire::host::of_url(url);
    let hello = ToRelay::Hello {
        key: identity.key(),
        proof: wire::prove(identity.secret(), &challenge, &host),
    };
    sink.send(text(&hello)).await.map_err(Lost::before)?;
    match next_text(&mut stream).await.map_err(Lost::before)? {
        FromRelay::Ready => {}
        other => return Err(Lost::before(format!("not let in: {other:?}"))),
    }
    tracing::info!("connected to the relay");
    let _ = arrivals.send(Arrival::Ready).await;

    let mut ping = tokio::time::interval(PING_EVERY);
    let mut budget = wire::Budget::share(SHARE_OF_BUDGET);
    loop {
        tokio::select! {
            message = tokio::time::timeout(SILENT_FOR, stream.next()) => {
                let message = match message {
                    Ok(Some(Ok(message))) => message,
                    Ok(Some(Err(err))) => return Err(Lost::after(err)),
                    Ok(None) => return Ok(true),
                    Err(_) => return Err(Lost::after("the relay went silent")),
                };
                let arrival = match message {
                    Message::Text(text) => match serde_json::from_str(&text) {
                        Ok(FromRelay::Offline { key }) => Arrival::Offline(key),
                        Ok(FromRelay::Error { code, .. }) => Arrival::Refused(code),
                        Ok(FromRelay::Online { .. } | FromRelay::Challenge { .. } | FromRelay::Ready | FromRelay::Pong) | Err(_) => continue,
                    },
                    Message::Binary(frame) => {
                        let Some((from, _)) = wire::split(&frame) else { continue };
                        Arrival::Frame(from, frame.slice(32..))
                    }
                    Message::Close(_) => return Ok(true),
                    Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => continue,
                };
                if arrivals.send(arrival).await.is_err() {
                    return Ok(true);
                }
            }
            departure = departures.recv() => {
                let (message, held) = match departure {
                    Some(Departure::Relay(message)) => (text(&message), None),
                    Some(Departure::Frame(to, body)) => (Message::Binary(wire::frame(&to, &body).into()), None),
                    Some(Departure::Held(to, body, held)) => (Message::Binary(wire::frame(&to, &body).into()), Some(held)),
                    None => return Ok(true),
                };
                let wait = budget.wait(message.len());
                if !wait.is_zero() {
                    tokio::time::sleep(wait).await;
                }
                sink.send(message).await.map_err(Lost::after)?;
                drop(held);
            }
            _ = ping.tick() => sink.send(Message::Ping(Bytes::new())).await.map_err(Lost::after)?,
        }
    }
}

/// The next text message from the relay, during the hello.
async fn next_text<S>(stream: &mut S) -> Result<FromRelay, String>
where
    S: futures::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    let next = tokio::time::timeout(Duration::from_secs(10), stream.next()).await;
    match next {
        Ok(Some(Ok(Message::Text(text)))) => {
            serde_json::from_str(&text).map_err(|err| err.to_string())
        }
        Ok(Some(Ok(other))) => Err(format!("unexpected message: {other:?}")),
        Ok(Some(Err(err))) => Err(err.to_string()),
        Ok(None) => Err("closed".into()),
        Err(_) => Err("no answer".into()),
    }
}

fn text(message: &ToRelay) -> Message {
    Message::text(serde_json::to_string(message).expect("relay messages serialize"))
}
