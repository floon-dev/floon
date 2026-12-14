//! One connection to an owner's floon, as a guest: through the relay, the
//! handshake, the owner's answer when joining, then the protocol's
//! messages both ways until it ends.

use std::time::Duration;

use e2e::{
    Channel, Initiator, Kind,
    hello::{DeviceHello, FloonHello, Pairing, PairingMessage},
    link::Link,
};
use futures::{SinkExt, StreamExt};
use protocol::{
    Event,
    wire::{ClientMessage, Hello, PROTOCOL_VERSION, ServerMessage},
};
use relay::wire::{self, FromRelay, Key, ToRelay};
use tokio::sync::mpsc;
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream,
    tungstenite::{Bytes, Message},
};
use zeroize::Zeroizing;

use crate::GuestKey;

type Socket = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

/// How long the relay and floon have to answer a step of the hello.
const ANSWER_IN: Duration = Duration::from_secs(15);

/// How often the connection shows the relay it is alive.
const PING_EVERY: Duration = Duration::from_secs(25);

/// Where to connect to, and how.
#[derive(Debug)]
pub enum To {
    /// Asks to join through a session's link.
    Join(Link),
    /// Comes back to the floon at `floon`, through `relay`, as a guest it
    /// let in before.
    Back { relay: String, floon: Key },
}

/// What the connection tells.
#[derive(Debug)]
pub enum Incoming {
    /// The owner is asked; the code both sides show, to compare.
    Asking { code: String },
    /// In: the floon's name.
    Welcome { floon: String },
    /// A message of the protocol.
    Message(Box<ServerMessage>),
    /// A message of the web apps' tunnel ([`preview::wire`]).
    Tunnel(Vec<u8>),
    /// It ended; nothing follows.
    Ended(End),
}

/// Why a connection ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// The owner did not let the guest in.
    Denied,
    /// The guest is in no session of the floon any more: removed, left,
    /// or the sessions ended.
    Out,
    /// The relay or the floon refused: the link expired, or the guest is
    /// in no session any more.
    Refused(String),
    /// The connection broke.
    Lost(String),
}

/// A connection to a floon, running.
#[derive(Debug)]
pub struct Connection {
    pub incoming: mpsc::UnboundedReceiver<Incoming>,
    outgoing: mpsc::UnboundedSender<Outgoing>,
}

/// What goes to the floon.
#[derive(Debug)]
enum Outgoing {
    Message(ClientMessage),
    Tunnel(Vec<u8>),
}

impl Connection {
    /// Starts connecting `to` a floon, as the guest with `key`, saying
    /// `hello` of itself.
    #[must_use]
    pub fn start(to: To, key: GuestKey, hello: DeviceHello) -> Self {
        let (incoming_tx, incoming) = mpsc::unbounded_channel();
        let (outgoing, outgoing_rx) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            let end = match run(to, &key, &hello, &incoming_tx, outgoing_rx).await {
                Ok(()) => End::Lost("closed".into()),
                Err(end) => end,
            };
            let _ = incoming_tx.send(Incoming::Ended(end));
        });
        Self { incoming, outgoing }
    }

    /// Sends a message of the protocol; lost once the connection ended.
    pub fn send(&self, message: ClientMessage) {
        let _ = self.outgoing.send(Outgoing::Message(message));
    }

    /// What sends, apart from what tells.
    #[must_use]
    pub fn into_parts(self) -> (Sender, mpsc::UnboundedReceiver<Incoming>) {
        (Sender(self.outgoing), self.incoming)
    }
}

/// Sends a connection's messages.
#[derive(Debug, Clone)]
pub struct Sender(mpsc::UnboundedSender<Outgoing>);

impl Sender {
    /// Sends a message of the protocol; lost once the connection ended.
    pub fn send(&self, message: ClientMessage) {
        let _ = self.0.send(Outgoing::Message(message));
    }

    /// Sends a message of the web apps' tunnel; lost once the connection
    /// ended.
    pub fn tunnel(&self, message: Vec<u8>) {
        let _ = self.0.send(Outgoing::Tunnel(message));
    }
}

/// The connection, until it ends.
async fn run(
    to: To,
    key: &GuestKey,
    hello: &DeviceHello,
    incoming: &mpsc::UnboundedSender<Incoming>,
    mut outgoing: mpsc::UnboundedReceiver<Outgoing>,
) -> Result<(), End> {
    let (relay, floon, psk) = match &to {
        To::Join(link) => (link.relay.as_str(), link.floon, Some(link.secret.clone())),
        To::Back { relay, floon } => (relay.as_str(), *floon, None),
    };
    let mut relay = Relay::connect(relay, key).await?;
    let ask = match &psk {
        Some(psk) => ToRelay::Pair { floon, token: wire::pairing_token(psk) },
        None => ToRelay::Watch { keys: vec![floon] },
    };
    relay.tell(&ask).await?;
    relay.until_online(floon).await?;

    // The handshake: floon answers only a guest it knows, or one that has
    // the link's secret.
    let payload = serde_json::to_vec(hello).expect("hellos serialize");
    let (initiator, first) =
        Initiator::start(&key.secret().to_bytes(), &floon, psk.as_deref(), &payload)
            .map_err(|err| End::Lost(err.to_string()))?;
    relay.send(floon, &first).await?;
    let answer = relay.next_frame(floon, Some(ANSWER_IN)).await?;
    let Some((Kind::Accept, answer)) = Kind::split(&answer) else {
        return Err(End::Lost("no answer to the handshake".into()));
    };
    let (said, mut channel, code) =
        initiator.finish(answer).map_err(|err| End::Lost(err.to_string()))?;
    let name =
        serde_json::from_slice::<FloonHello>(&said).map_or_else(|_| String::new(), |h| h.name);

    // Joining, the owner decides; the guest waits as long as it takes.
    if psk.is_some() {
        let _ = incoming.send(Incoming::Asking { code });
        let answer = relay.next_message(floon, &mut channel, None).await?;
        match serde_json::from_slice::<PairingMessage>(&answer) {
            Ok(PairingMessage { pairing: Pairing::Allowed }) => {}
            _ => return Err(End::Denied),
        }
    }

    let hello = Hello {
        protocol: PROTOCOL_VERSION,
        client: format!("{}-guest", meta::APP_NAME),
        version: meta::VERSION.into(),
        sessions_on_request: true,
    };
    relay.say(floon, &mut channel, &ClientMessage::Hello(hello)).await?;
    let _ = incoming.send(Incoming::Welcome { floon: name });

    let mut ping = tokio::time::interval(PING_EVERY);
    loop {
        tokio::select! {
            got = relay.next(None) => {
                let Some(message) = opened(got?, floon, &mut channel)? else { continue };
                if message.first() == Some(&preview::wire::MARK) {
                    if incoming.send(Incoming::Tunnel(Vec::clone(&message))).is_err() {
                        return Ok(());
                    }
                    continue;
                }
                match serde_json::from_slice::<ServerMessage>(&message) {
                    Ok(message) => {
                        // Floon ends the session after telling the guest
                        // they are in none.
                        let out = matches!(
                            &message,
                            ServerMessage::Event(Event::Shared { sessions }) if sessions.is_empty()
                        );
                        if incoming.send(Incoming::Message(Box::new(message))).is_err() {
                            return Ok(());
                        }
                        if out {
                            return Err(End::Out);
                        }
                    }
                    Err(err) => tracing::debug!(%err, "a message not understood"),
                }
            }
            message = outgoing.recv() => match message {
                Some(Outgoing::Message(message)) => relay.say(floon, &mut channel, &message).await?,
                Some(Outgoing::Tunnel(bytes)) => relay.seal(floon, &mut channel, &bytes).await?,
                None => return Ok(()),
            },
            _ = ping.tick() => relay.tell(&ToRelay::Ping).await?,
        }
    }
}

/// The guest's connection to the relay.
struct Relay {
    socket: Socket,
}

impl Relay {
    /// Connects to the relay at `url` and proves the guest's key.
    async fn connect(url: &str, key: &GuestKey) -> Result<Self, End> {
        let address = format!("{}{}", url.trim_end_matches('/'), wire::PATH);
        let (socket, _) =
            tokio::time::timeout(ANSWER_IN, tokio_tungstenite::connect_async(address))
                .await
                .map_err(|_| End::Lost("the relay did not answer".into()))?
                .map_err(|err| End::Lost(err.to_string()))?;
        let mut relay = Self { socket };
        let FromRelay::Challenge { relay: challenge } = relay.next_text().await? else {
            return Err(End::Lost("the relay did not ask for a proof".into()));
        };
        let host = wire::host::of_url(url);
        let hello =
            ToRelay::Hello { key: key.key(), proof: wire::prove(key.secret(), &challenge, &host) };
        relay.tell(&hello).await?;
        match relay.next_text().await? {
            FromRelay::Ready => Ok(relay),
            other => Err(End::Refused(format!("{other:?}"))),
        }
    }

    async fn tell(&mut self, message: &ToRelay) -> Result<(), End> {
        let text = serde_json::to_string(message).expect("relay messages serialize");
        self.socket.send(Message::text(text)).await.map_err(|err| End::Lost(err.to_string()))
    }

    async fn send(&mut self, to: Key, body: &[u8]) -> Result<(), End> {
        let frame = Message::Binary(Bytes::from(wire::frame(&to, body)));
        self.socket.send(frame).await.map_err(|err| End::Lost(err.to_string()))
    }

    /// Sends a message of the protocol, sealed.
    async fn say(
        &mut self,
        to: Key,
        channel: &mut Channel,
        message: &ClientMessage,
    ) -> Result<(), End> {
        let plain = Zeroizing::new(serde_json::to_vec(message).expect("messages serialize"));
        self.seal(to, channel, &plain).await
    }

    /// Sends `plain`, sealed.
    async fn seal(&mut self, to: Key, channel: &mut Channel, plain: &[u8]) -> Result<(), End> {
        let frames = channel.seal(plain).map_err(|err| End::Lost(err.to_string()))?;
        for frame in frames {
            self.send(to, &frame).await?;
        }
        Ok(())
    }

    /// The relay's next message, while saying hello.
    async fn next_text(&mut self) -> Result<FromRelay, End> {
        loop {
            match self.next(Some(ANSWER_IN)).await? {
                Got::Relay(message) => return Ok(message),
                Got::Frame(..) => {}
            }
        }
    }

    /// Waits until the floon is at the relay.
    async fn until_online(&mut self, floon: Key) -> Result<(), End> {
        loop {
            match self.next(None).await? {
                Got::Relay(FromRelay::Online { key }) if key == floon => return Ok(()),
                Got::Relay(FromRelay::Error { message, .. }) => return Err(End::Refused(message)),
                Got::Relay(_) | Got::Frame(..) => {}
            }
        }
    }

    /// The next frame's body from `floon`.
    async fn next_frame(&mut self, floon: Key, wait: Option<Duration>) -> Result<Vec<u8>, End> {
        loop {
            match self.next(wait).await? {
                Got::Frame(from, body) if from == floon => return Ok(body),
                Got::Relay(FromRelay::Offline { key }) if key == floon => {
                    return Err(End::Lost("the floon went offline".into()));
                }
                Got::Relay(FromRelay::Error { message, .. }) => return Err(End::Refused(message)),
                Got::Relay(_) | Got::Frame(..) => {}
            }
        }
    }

    /// The next whole message from `floon`, opened.
    async fn next_message(
        &mut self,
        floon: Key,
        channel: &mut Channel,
        wait: Option<Duration>,
    ) -> Result<Vec<u8>, End> {
        loop {
            let got = self.next(wait).await?;
            if let Some(message) = opened(got, floon, channel)? {
                return Ok(message);
            }
        }
    }

    async fn next(&mut self, wait: Option<Duration>) -> Result<Got, End> {
        loop {
            let next = match wait {
                Some(wait) => tokio::time::timeout(wait, self.socket.next())
                    .await
                    .map_err(|_| End::Lost("no answer".into()))?,
                None => self.socket.next().await,
            };
            match next {
                Some(Ok(Message::Text(text))) => {
                    if let Ok(message) = serde_json::from_str(&text) {
                        return Ok(Got::Relay(message));
                    }
                }
                Some(Ok(Message::Binary(frame))) => {
                    if let Some((from, body)) = wire::split(&frame) {
                        return Ok(Got::Frame(from, body.to_vec()));
                    }
                }
                Some(Ok(Message::Close(_))) | None => return Err(End::Lost("closed".into())),
                Some(Ok(_)) => {}
                Some(Err(err)) => return Err(End::Lost(err.to_string())),
            }
        }
    }
}

/// What `got` completes of a message from `floon`: the whole message
/// once its last part came.
fn opened(got: Got, floon: Key, channel: &mut Channel) -> Result<Option<Vec<u8>>, End> {
    match got {
        Got::Frame(from, body) if from == floon => {
            let Some((Kind::Data, part)) = Kind::split(&body) else { return Ok(None) };
            channel.open(part).map_err(|err| End::Lost(err.to_string()))
        }
        Got::Relay(FromRelay::Offline { key }) if key == floon => {
            Err(End::Lost("the floon went offline".into()))
        }
        Got::Relay(FromRelay::Error { message, .. }) => Err(End::Refused(message)),
        Got::Relay(_) | Got::Frame(..) => Ok(None),
    }
}

/// Something from the relay.
enum Got {
    Relay(FromRelay),
    Frame(Key, Vec<u8>),
}
