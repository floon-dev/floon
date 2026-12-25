//! One connection to an owner's floon, as a guest: through the guest's
//! link to the relay ([`RelayLink`]), the handshake, the owner's answer
//! when joining, then the protocol's messages both ways until it ends.

use std::time::Duration;

use e2e::{
    Channel, Initiator, Kind,
    hello::{DeviceHello, FloonHello, Pairing, PairingMessage, SyncMessage},
    link::{Link, Purpose},
};
use protocol::{
    Answer, Command, Event, RequestId, Topic,
    wire::{Calls, INITIALIZING, Initialize, Notification, PROTOCOL_VERSION, Program, Told},
};
use relay::wire::{self, Key, RelayError};
use tokio::{sync::mpsc, task::AbortHandle};
use zeroize::Zeroizing;

use crate::relay_link::{Arrival, Reach, RelayLink, Route};

/// How long the floon has to answer the handshake.
const ANSWER_IN: Duration = Duration::from_secs(15);

/// Where to connect to, and how.
#[derive(Debug)]
pub enum To {
    /// Asks to join through a session's link.
    Join(Link),
    /// Comes back to the floon with key `floon`, as a guest it let in
    /// before.
    Back { floon: Key },
}

/// What the connection tells.
#[derive(Debug)]
pub enum Incoming {
    /// The owner is asked; the code both sides show, to compare.
    Asking { code: String },
    /// In: the floon's name.
    Welcome { floon: String },
    /// A message of the protocol.
    Told(Box<Told>),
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
    /// The relay did not pair the guest with the floon, which invited it:
    /// the invite is used up, run out, or its floon is offline.
    Refused(RelayError),
    /// The connection broke.
    Lost(String),
}

/// A connection to a floon, running until it is dropped.
#[derive(Debug)]
pub struct Connection {
    pub incoming: mpsc::UnboundedReceiver<Incoming>,
    sender: Sender,
    running: Running,
}

/// What goes to the floon.
#[derive(Debug)]
enum Outgoing {
    Request(Command),
    Tunnel(Vec<u8>),
}

impl Connection {
    /// Starts connecting `to` a floon through `relay`, as its guest,
    /// saying `hello` of itself.
    #[must_use]
    pub fn start(relay: &RelayLink, to: To, hello: DeviceHello) -> Self {
        let (incoming_tx, incoming) = mpsc::unbounded_channel();
        let (outgoing, outgoing_rx) = mpsc::unbounded_channel();
        let relay = relay.clone();
        let task = tokio::spawn(async move {
            let end = match run(&relay, to, &hello, &incoming_tx, outgoing_rx).await {
                Ok(()) => End::Lost("closed".into()),
                Err(end) => end,
            };
            let _ = incoming_tx.send(Incoming::Ended(end));
        });
        Self { incoming, sender: Sender(outgoing), running: Running(task.abort_handle()) }
    }

    /// Asks the floon for `command`; lost once the connection ended.
    pub fn send(&self, command: Command) {
        self.sender.send(command);
    }

    /// What sends, what tells, and what keeps it running, apart.
    #[must_use]
    pub fn into_parts(self) -> (Sender, mpsc::UnboundedReceiver<Incoming>, Running) {
        (self.sender, self.incoming, self.running)
    }
}

/// A connection's task: dropped, the connection ends at once, whatever it
/// waits for, and what it was asked to send is not sent.
#[derive(Debug)]
pub struct Running(AbortHandle);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Sends a connection's messages.
#[derive(Debug, Clone)]
pub struct Sender(mpsc::UnboundedSender<Outgoing>);

impl Sender {
    /// Asks the floon for `command`; lost once the connection ended.
    pub fn send(&self, command: Command) {
        let _ = self.0.send(Outgoing::Request(command));
    }

    /// Sends a message of the web apps' tunnel; lost once the connection
    /// ended.
    pub fn tunnel(&self, message: Vec<u8>) {
        let _ = self.0.send(Outgoing::Tunnel(message));
    }
}

/// The connection, until it ends.
async fn run(
    relay: &RelayLink,
    to: To,
    hello: &DeviceHello,
    incoming: &mpsc::UnboundedSender<Incoming>,
    mut outgoing: mpsc::UnboundedReceiver<Outgoing>,
) -> Result<(), End> {
    let (floon, psk) = match &to {
        To::Join(link) => (link.floon, Some(link.secret.clone())),
        To::Back { floon } => (*floon, None),
    };
    let reach = match &psk {
        Some(psk) => Reach::Pair(wire::pairing_token(psk)),
        None => Reach::Watch,
    };
    let mut route = relay.route(floon, reach);
    until_online(&mut route).await?;

    // The handshake: floon answers only a guest it knows, or one that has
    // the link's secret.
    let payload = serde_json::to_vec(hello).expect("hellos serialize");
    let secret = Zeroizing::new(relay.key().secret().to_bytes());
    let (initiator, first) = Initiator::start(&secret, &floon, psk.as_deref(), &payload)
        .map_err(|err| End::Lost(err.to_string()))?;
    route.send(first);
    let answer = tokio::time::timeout(ANSWER_IN, handshake_answer(&mut route))
        .await
        .map_err(|_| End::Lost("the floon did not answer".into()))??;
    let (said, mut channel, code) =
        initiator.finish(&answer).map_err(|err| End::Lost(err.to_string()))?;
    let name =
        serde_json::from_slice::<FloonHello>(&said).map_or_else(|_| String::new(), |h| h.name);

    // Joining, the owner decides; the guest waits as long as it takes, or
    // until the join is dropped.
    if psk.is_some() {
        let _ = incoming.send(Incoming::Asking { code });
        let answer = next_message(&mut route, &mut channel).await?;
        match serde_json::from_slice::<PairingMessage>(&answer) {
            Ok(PairingMessage { pairing: Pairing::Allowed }) => route.watch(),
            _ => return Err(End::Denied),
        }
    }

    let mut talk = Talk { route, channel, calls: Calls::default(), last: INITIALIZING };
    let client =
        Program { name: format!("{}-guest", meta::APP_NAME), version: meta::VERSION.into() };
    let who = Initialize { protocol: PROTOCOL_VERSION, client, window: false };
    let first = talk.calls.initialize(who).map_err(|err| End::Lost(err.to_string()))?;
    talk.seal(&first)?;
    // The sessions shared it is told unasked.
    talk.ask(&Command::Subscribe { events: vec![Topic::Unshared] })?;
    // What was asked before the welcome was asked of a floon away: it is
    // not for now.
    while outgoing.try_recv().is_ok() {}
    let _ = incoming.send(Incoming::Welcome { floon: name });

    loop {
        tokio::select! {
            message = next_message(&mut talk.route, &mut talk.channel) => {
                if !talk.pass_on(message?, incoming)? {
                    return Ok(());
                }
            }
            message = outgoing.recv() => match message {
                Some(Outgoing::Request(command)) => talk.ask(&command)?,
                Some(Outgoing::Tunnel(bytes)) => talk.seal(&bytes)?,
                None => return Ok(()),
            },
        }
    }
}

/// A connection the floon let in: what is said through it.
struct Talk {
    route: Route,
    channel: Channel,
    calls: Calls,
    /// The last request made.
    last: RequestId,
}

impl Talk {
    fn ask(&mut self, command: &Command) -> Result<(), End> {
        self.last.0 += 1;
        match self.calls.write(Some(self.last), command) {
            Ok(message) => self.seal(&Zeroizing::new(message)),
            Err(err) => {
                tracing::warn!(%err, "request not sent");
                Ok(())
            }
        }
    }

    /// Sends `plain`, sealed.
    fn seal(&mut self, plain: &[u8]) -> Result<(), End> {
        let frames = self.channel.seal(plain).map_err(|err| End::Lost(err.to_string()))?;
        for frame in frames {
            self.route.send(frame);
        }
        Ok(())
    }

    /// Passes a message from the floon on; whether anyone still listens.
    fn pass_on(
        &mut self,
        message: Vec<u8>,
        incoming: &mpsc::UnboundedSender<Incoming>,
    ) -> Result<bool, End> {
        if message.first() == Some(&preview::wire::MARK) {
            return Ok(incoming.send(Incoming::Tunnel(message)).is_ok());
        }
        let text = String::from_utf8_lossy(&message);
        let told = match self.calls.read(&text) {
            Ok(Some(told)) => told,
            Ok(None) => return Ok(true),
            Err(err) => {
                tracing::debug!(%err, "a message not understood");
                return Ok(true);
            }
        };
        match &told {
            // Of another version: it ends the connection.
            Told::Answer { request: INITIALIZING, answer: Answer::Failed(failure) } => {
                return Err(End::Lost(failure.message.clone()));
            }
            // It ends the session after telling the guest they are in none.
            Told::Notification(Notification::Event(Event::Shared { sessions }))
                if sessions.is_empty() =>
            {
                let _ = incoming.send(Incoming::Told(Box::new(told)));
                return Err(End::Out);
            }
            _ => {}
        }
        Ok(incoming.send(Incoming::Told(Box::new(told))).is_ok())
    }
}

/// What pairing with a floon on another of the user's computers gives.
#[derive(Debug)]
pub struct Paired {
    /// The floon's key: this floon is one of its devices now, and can
    /// come back to it ([`To::Back`]).
    pub floon: Key,
    /// What it calls itself: its computer's name.
    pub name: String,
    /// Who syncs there, and their sync key.
    pub identity: sync::Identity,
}

/// Pairs with the floon that made `link`, on another of the user's
/// computers, like a phone, saying `hello` of itself as a floon that
/// syncs: tells `asking` the code both show once that floon's user is
/// asked, waits for them as long as it takes, and is given who syncs and
/// their sync key. The connection ends there.
pub async fn pair(
    relay: &RelayLink,
    link: Link,
    hello: DeviceHello,
    asking: impl FnOnce(String),
) -> Result<Paired, End> {
    if link.purpose != Purpose::Pair {
        return Err(End::Lost("not a link to pair".into()));
    }
    let mut route = relay.route(link.floon, Reach::Pair(wire::pairing_token(&link.secret)));
    until_online(&mut route).await?;
    let hello = DeviceHello { syncs: true, ..hello };
    let payload = serde_json::to_vec(&hello).expect("hellos serialize");
    let secret = Zeroizing::new(relay.key().secret().to_bytes());
    let (initiator, first) = Initiator::start(&secret, &link.floon, Some(&link.secret), &payload)
        .map_err(|err| End::Lost(err.to_string()))?;
    route.send(first);
    let answer = tokio::time::timeout(ANSWER_IN, handshake_answer(&mut route))
        .await
        .map_err(|_| End::Lost("the floon did not answer".into()))??;
    let (said, mut channel, code) =
        initiator.finish(&answer).map_err(|err| End::Lost(err.to_string()))?;
    let name =
        serde_json::from_slice::<FloonHello>(&said).map_or_else(|_| String::new(), |h| h.name);
    asking(code);
    let decided = next_message(&mut route, &mut channel).await?;
    match serde_json::from_slice::<PairingMessage>(&decided) {
        // One of the floon's devices now: watched, as the relay does.
        Ok(PairingMessage { pairing: Pairing::Allowed }) => route.watch(),
        _ => return Err(End::Denied),
    }
    let given = Zeroizing::new(next_message(&mut route, &mut channel).await?);
    let message: SyncMessage = serde_json::from_slice(&given)
        .map_err(|_| End::Lost("the floon gave no sync key".into()))?;
    let identity = sync::Identity::decode(message.sync.as_bytes())
        .ok_or_else(|| End::Lost("an odd sync key".into()))?;
    Ok(Paired { floon: link.floon, name, identity })
}

/// Waits until the floon is at the relay, and reachable.
async fn until_online(route: &mut Route) -> Result<(), End> {
    loop {
        match route.next().await {
            Arrival::Online => return Ok(()),
            Arrival::Offline | Arrival::Frame(_) => {}
            Arrival::Refused(code) => return Err(End::Refused(code)),
            Arrival::Lost(why) => return Err(End::Lost(why)),
        }
    }
}

/// The next frame's body from the floon.
async fn next_frame(route: &mut Route) -> Result<bytes::Bytes, End> {
    loop {
        match route.next().await {
            Arrival::Frame(body) => return Ok(body),
            Arrival::Online => {}
            Arrival::Offline => return Err(End::Lost("the floon went offline".into())),
            Arrival::Refused(code) => return Err(End::Refused(code)),
            Arrival::Lost(why) => return Err(End::Lost(why)),
        }
    }
}

/// The floon's answer to the handshake. What it still sends of a
/// connection before this one, over the same link to the relay, is passed
/// over: it ends that one as this one starts.
async fn handshake_answer(route: &mut Route) -> Result<bytes::Bytes, End> {
    loop {
        let frame = next_frame(route).await?;
        match Kind::split(&frame) {
            Some((Kind::Accept, answer)) => return Ok(bytes::Bytes::copy_from_slice(answer)),
            Some((Kind::Data, _)) => {}
            _ => return Err(End::Lost("no answer to the handshake".into())),
        }
    }
}

/// The next whole message from the floon, opened.
async fn next_message(route: &mut Route, channel: &mut Channel) -> Result<Vec<u8>, End> {
    loop {
        let body = next_frame(route).await?;
        let Some((Kind::Data, part)) = Kind::split(&body) else { continue };
        if let Some(message) = channel.open(part).map_err(|err| End::Lost(err.to_string()))? {
            return Ok(message);
        }
    }
}
