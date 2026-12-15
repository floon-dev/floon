//! The remote service: one task that keeps floon's paired devices, its
//! invite to pair and the connection to the relay, answers handshakes and
//! starts a session for each device. floon's interface drives it through a
//! [`RemoteHandle`] and shows its [`RemoteState`].
//!
//! floon connects to the relay only while it has paired devices it lets in
//! or an open invite: until a phone pairs, nothing leaves the computer.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use e2e::{
    Channel, Handshake, Kind,
    hello::{DeviceHello, FloonHello, Pairing, PairingMessage, SyncMessage},
};
use engine::{EngineHandle, ScreenSource};
use model::{PaneId, PersonId};
use protocol::{Event, Grant, INVITE_FOR, wire::PushService as WirePushService};
use relay::wire::{Key, PushService, RelayError, ToRelay};
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::Instant,
};
use tokio_tungstenite::tungstenite::Bytes;

use crate::{
    devices::{Device, Devices},
    identity::Identity,
    invite::{Invite, Purpose},
    push::{self, Notification, Watcher},
    relay_link::{Arrival, Departure, RelayLink},
    session::{Ended, Notifications, QUEUE, Session, Start},
    sharing::{Change, Sharer},
};

/// How the remote service runs.
#[derive(Debug, Clone)]
pub struct Options {
    /// The relay's address, e.g. `wss://relay.floon.dev`.
    pub relay: String,
    /// Where floon's key and its paired devices are kept.
    pub folder: PathBuf,
    /// What devices call this floon: the computer's name.
    pub name: String,
    /// Where who syncs sessions here, and their sync key, are kept: given
    /// to a computer that pairs, made first if there are none.
    pub sync_identity: PathBuf,
}

/// What the service shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemoteState {
    pub relay: RelayState,
    /// The open invite to pair.
    pub invite: Option<Shown>,
    /// A device that paired and waits for the user's decision.
    pub asking: Option<Asking>,
    pub devices: Vec<DeviceState>,
    /// What went wrong, for the user.
    pub problem: Option<String>,
}

/// The connection to the relay.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RelayState {
    /// Not needed: nothing paired, nothing to pair.
    #[default]
    Off,
    Connecting,
    Connected,
}

/// An invite as shown: the link for the QR code, and until when it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub link: String,
    pub until: Instant,
    /// To pair a computer, not a phone.
    pub computer: bool,
}

/// A device that asks to work with floon, or a computer to sync with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asking {
    pub name: String,
    pub platform: String,
    /// The code the device shows too.
    pub code: String,
    /// A computer, which asks for the sync key.
    pub computer: bool,
}

/// A paired device as shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceState {
    pub key: Key,
    pub name: String,
    pub platform: String,
    pub connected: bool,
    /// When it was last connected, in seconds since 1970.
    pub seen: Option<u64>,
    /// Disconnected by the user, until let in again.
    pub paused: bool,
}

/// What floon's interface asks of the service.
#[derive(Debug, Clone, Copy)]
enum Control {
    Pair,
    PairComputer,
    StopPairing,
    Decide(bool),
    Remove(Key),
    Pause(Key, bool),
}

/// Drives the remote service; the service ends when the last handle is
/// dropped.
#[derive(Debug, Clone)]
pub struct RemoteHandle {
    control: mpsc::UnboundedSender<Control>,
    state: watch::Receiver<Arc<RemoteState>>,
    presence: Arc<Presence>,
}

/// How long after the user last used floon's window, while it has the
/// focus, they count as at the computer: they see there what an agent
/// asks or did, and no phone is told. A window keeps the focus when the
/// user walks away or the screen locks; they are away once this passed.
const AT_THE_COMPUTER_FOR: std::time::Duration = std::time::Duration::from_secs(120);

/// Whether the user is at floon's window on the computer.
#[derive(Debug, Default)]
struct Presence {
    unfocused: std::sync::atomic::AtomicBool,
    /// When they last used the window.
    used: std::sync::Mutex<Option<std::time::Instant>>,
}

impl Presence {
    fn at_the_computer(&self) -> bool {
        let used = *self.used.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        !self.unfocused.load(std::sync::atomic::Ordering::Relaxed)
            && used.is_some_and(|used| used.elapsed() < AT_THE_COMPUTER_FOR)
    }
}

impl RemoteHandle {
    /// Says whether floon's window on the computer has the focus.
    pub fn window_focused(&self, focused: bool) {
        self.presence.unfocused.store(!focused, std::sync::atomic::Ordering::Relaxed);
    }

    /// Says that the user used floon's window on the computer just now:
    /// while they are there, phones are not told what agents ask or did.
    pub fn window_used(&self) {
        *self.presence.used.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(std::time::Instant::now());
    }

    /// Opens an invite to pair a device, in place of an earlier one.
    pub fn pair(&self) {
        let _ = self.control.send(Control::Pair);
    }

    /// Opens an invite for another computer of the user's, which is
    /// given the sync key once the user allows it.
    pub fn pair_computer(&self) {
        let _ = self.control.send(Control::PairComputer);
    }

    /// Closes the invite, and denies a device that waits.
    pub fn stop_pairing(&self) {
        let _ = self.control.send(Control::StopPairing);
    }

    /// Allows the device that asks, or not.
    pub fn decide(&self, allow: bool) {
        let _ = self.control.send(Control::Decide(allow));
    }

    /// Removes a paired device: it can no longer reach floon.
    pub fn remove(&self, key: Key) {
        let _ = self.control.send(Control::Remove(key));
    }

    /// Disconnects a paired device and keeps it out, or lets it in again;
    /// either way it stays paired.
    pub fn pause(&self, key: Key, paused: bool) {
        let _ = self.control.send(Control::Pause(key, paused));
    }

    /// What the service shows, as it changes.
    #[must_use]
    pub fn state(&self) -> watch::Receiver<Arc<RemoteState>> {
        self.state.clone()
    }
}

/// Starts the service, connected to the engine through `engine`.
pub fn start(
    options: Options,
    engine: EngineHandle,
    screens: Arc<dyn ScreenSource>,
) -> std::io::Result<RemoteHandle> {
    let devices = Devices::load(&options.folder.join("devices.json"))?;
    let (control, controls) = mpsc::unbounded_channel();
    let (state_tx, state) = watch::channel(Arc::new(RemoteState::default()));
    let (arrivals_tx, arrivals) = mpsc::channel(1024);
    let (ended_tx, ended) = mpsc::unbounded_channel();
    let (notifications_tx, notifications) = mpsc::unbounded_channel();
    let presence = Arc::new(Presence::default());
    let sharer = Sharer::start(&engine);
    let mut service = Service {
        sharer,
        joining: HashMap::new(),
        presence: Arc::clone(&presence),
        options,
        identity: None,
        devices,
        engine,
        screens,
        link: None,
        relay: RelayState::Off,
        arrivals_tx,
        ended_tx,
        notifications_tx,
        watcher: None,
        invite: None,
        asking: None,
        sessions: HashMap::new(),
        next_session: 0,
        problem: None,
        state: state_tx,
    };
    service.connect_if_needed();
    service.publish();
    tokio::spawn(service.run(controls, arrivals, ended, notifications));
    Ok(RemoteHandle { control, state, presence })
}

struct Service {
    options: Options,
    /// Whether the user is at the computer, who then sees there what
    /// agents ask.
    presence: Arc<Presence>,
    /// floon's key, made the first time it pairs.
    identity: Option<Identity>,
    devices: Devices,
    engine: EngineHandle,
    screens: Arc<dyn ScreenSource>,
    link: Option<RelayLink>,
    relay: RelayState,
    arrivals_tx: mpsc::Sender<Arrival>,
    ended_tx: mpsc::UnboundedSender<Ended>,
    notifications_tx: mpsc::UnboundedSender<Notifications>,
    /// What agents ask for attention, while a device takes notifications.
    watcher: Option<Watcher>,
    invite: Option<Invite>,
    asking: Option<Asked>,
    /// The invites to shared sessions, and who joined them.
    sharer: Sharer,
    /// Devices that ask to join a session, until the owner answers.
    joining: HashMap<Key, Joining>,
    sessions: HashMap<Key, Running>,
    next_session: u64,
    problem: Option<String>,
    state: watch::Sender<Arc<RemoteState>>,
}

/// A device that paired and waits for the user.
struct Asked {
    device: Key,
    hello: DeviceHello,
    code: String,
    waits: Waits,
}

/// What waits for the user's decision.
enum Waits {
    /// A device's session, which then goes on or ends.
    Device(oneshot::Sender<Option<Grant>>),
    /// A computer's channel, over which it is given the sync key.
    Computer(Channel),
}

/// A device that asks to join a session.
struct Joining {
    hello: DeviceHello,
    decide: oneshot::Sender<Option<Grant>>,
}

/// A running session.
struct Running {
    id: u64,
    frames: mpsc::Sender<Bytes>,
    /// The device's app is in the background: it is notified as if it
    /// were not connected.
    away: bool,
    /// Dropped with the session, which then ends at once.
    _keep: oneshot::Sender<()>,
}

impl Service {
    async fn run(
        mut self,
        mut controls: mpsc::UnboundedReceiver<Control>,
        mut arrivals: mpsc::Receiver<Arrival>,
        mut ended: mpsc::UnboundedReceiver<Ended>,
        mut notifications: mpsc::UnboundedReceiver<Notifications>,
    ) {
        loop {
            let invite_until = self.invite.as_ref().map(Invite::until);
            tokio::select! {
                control = controls.recv() => match control {
                    Some(control) => self.control(control),
                    None => return,
                },
                Some(arrival) = arrivals.recv() => self.arrival(arrival).await,
                Some(ended) = ended.recv() => self.ended(ended),
                Some(said) = notifications.recv() => self.notifications(said),
                notification = next(self.watcher.as_mut()) => match notification {
                    Some(notification) => self.notify(&notification),
                    None => self.watcher = None,
                },
                () = expires(invite_until) => self.invite = None,
                Some(change) = self.sharer.next() => self.shared(change),
            }
            self.connect_if_needed();
            self.watch_if_needed();
            self.publish();
        }
    }

    /// Keeps what a device said of its notifications.
    fn notifications(&mut self, said: Notifications) {
        let Some(running) =
            self.sessions.get_mut(&said.device).filter(|running| running.id == said.session)
        else {
            return;
        };
        running.away = said.away;
        if let Err(err) = self.devices.set_push(said.device, said.push) {
            tracing::warn!(%err, "could not keep where the device is notified");
        }
    }

    /// Follows what changed of sharing.
    fn shared(&mut self, change: Change) {
        match change {
            Change::Opened { id, pane, until } => {
                let Some(key) = self.identity().map(Identity::key) else { return };
                let invite = Invite::new(Purpose::Join, &self.options.relay, key, until);
                self.sharer.open(id, pane, invite);
            }
            Change::Invite(token) => {
                if self.relay == RelayState::Connected {
                    self.tell_relay(ToRelay::Invite { token });
                    self.confirm_invites();
                }
            }
            Change::Answered { device, pane, person } => self.joined(device, pane, person),
        }
    }

    /// Lets in the device that asked to join `pane`, as `person`, or not.
    /// A person let in whose device is gone, or cannot be kept, is taken
    /// out again: no guest stays without a device.
    fn joined(&mut self, device: Key, pane: PaneId, person: Option<PersonId>) {
        let Some(joining) = self.joining.remove(&device) else {
            if let Some(person) = person {
                tracing::info!(?device, "let in after leaving; taken out again");
                self.sharer.remove_guest(pane, person);
            }
            return;
        };
        let Some(person) = person else {
            let _ = joining.decide.send(None);
            return;
        };
        let known = Device {
            key: device,
            name: joining.hello.name,
            platform: joining.hello.platform,
            guest: Some(person),
            paired: now(),
            seen: Some(now()),
            paused: false,
            push: None,
        };
        if let Err(err) = self.devices.add(known) {
            self.problem = Some(format!("Could not keep the device: {err}"));
            let _ = joining.decide.send(None);
            self.sharer.remove_guest(pane, person);
            return;
        }
        self.tell_relay(ToRelay::Allow { keys: self.allowed() });
        tracing::info!(?device, "guest joined");
        let _ = joining.decide.send(Some(Grant::Guest(person)));
    }

    /// The devices the relay lets reach floon: those kept, the guests'
    /// until told they are in no session any more, and those whose session
    /// has yet to end.
    fn allowed(&self) -> Vec<Key> {
        let mut allowed = self.devices.allowed();
        let ending: Vec<Key> =
            self.sessions.keys().filter(|device| !allowed.contains(device)).copied().collect();
        allowed.extend(ending);
        allowed
    }

    /// Watches agents while a device takes notifications, and only then.
    fn watch_if_needed(&mut self) {
        let needed =
            self.devices.list().iter().any(|device| !device.paused && device.push.is_some());
        if needed && self.watcher.is_none() {
            self.watcher = Some(Watcher::start(&self.engine));
        } else if !needed {
            self.watcher = None;
        }
    }

    /// Sends `notification` to each device that takes notifications and
    /// whose app is not open: not connected, or away; to a guest's, only
    /// what a guest is told ([`Event::for_guest`]).
    fn notify(&self, notification: &Notification) {
        let Some(identity) = &self.identity else { return };
        if self.presence.at_the_computer() {
            return;
        }
        let attention =
            Event::Attention { pane: notification.pane, attention: notification.attention };
        let told = |device: &&Device| {
            device
                .guest
                .is_none_or(|person| attention.for_guest(&self.sharer.panes_of(person)).is_some())
        };
        for device in self.devices.list().iter().filter(told) {
            let Some(push) = device.push.as_ref().filter(|_| !device.paused) else { continue };
            if self.sessions.get(&device.key).is_some_and(|running| !running.away) {
                continue;
            }
            let once = relay::wire::new_secret();
            let Some(sealed) = push::seal(identity.secret(), &device.key, &once, notification)
            else {
                continue;
            };
            let service = match push.service {
                WirePushService::Fcm => PushService::Fcm,
            };
            self.tell_relay(ToRelay::Push {
                device: device.key,
                service,
                token: push.token.clone(),
                sealed,
            });
        }
    }

    fn control(&mut self, control: Control) {
        match control {
            Control::Pair => self.invite(Purpose::Pair),
            Control::PairComputer => self.invite(Purpose::Computer),
            Control::StopPairing => {
                self.invite = None;
                self.decide(false);
            }
            Control::Decide(allow) => self.decide(allow),
            Control::Remove(key) => {
                match self.devices.remove(key) {
                    Ok(_) => self.problem = None,
                    Err(err) => self.problem = Some(format!("Could not remove the device: {err}")),
                }
                self.sessions.remove(&key);
                self.tell_relay(ToRelay::Allow { keys: self.allowed() });
            }
            Control::Pause(key, paused) => {
                match self.devices.pause(key, paused) {
                    Ok(()) => self.problem = None,
                    Err(err) => self.problem = Some(format!("Could not change the device: {err}")),
                }
                if paused {
                    self.sessions.remove(&key);
                }
                self.tell_relay(ToRelay::Allow { keys: self.allowed() });
            }
        }
    }

    /// Opens the invite to pair, for `purpose`, in place of any other.
    fn invite(&mut self, purpose: Purpose) {
        let Some(key) = self.identity().map(Identity::key) else { return };
        let until = std::time::Instant::now() + INVITE_FOR;
        let invite = Invite::new(purpose, &self.options.relay, key, until);
        self.tell_relay(ToRelay::Invite { token: invite.token() });
        self.invite = Some(invite);
    }

    /// Ends the wait of the device that asks.
    fn decide(&mut self, allow: bool) {
        let Some(asked) = self.asking.take() else { return };
        let decide = match asked.waits {
            Waits::Device(decide) => decide,
            Waits::Computer(channel) => return self.give_sync_key(asked.device, channel, allow),
        };
        if allow {
            let device = Device {
                key: asked.device,
                name: asked.hello.name,
                platform: asked.hello.platform,
                guest: None,
                paired: now(),
                seen: Some(now()),
                paused: false,
                push: None,
            };
            if let Err(err) = self.devices.add(device) {
                self.problem = Some(format!("Could not keep the device: {err}"));
                let _ = decide.send(None);
                return;
            }
            self.tell_relay(ToRelay::Allow { keys: self.allowed() });
            tracing::info!(device = ?asked.device, "device paired");
        }
        let _ = decide.send(allow.then_some(Grant::Owner));
    }

    /// Tells the computer that asked whether the user allowed it, and if
    /// so gives it who syncs here and their sync key. That is all it is
    /// given: it is no device of floon's.
    fn give_sync_key(&mut self, computer: Key, mut channel: Channel, allow: bool) {
        let identity = if allow {
            match store::load_or_create_sync_identity(&self.options.sync_identity) {
                Ok(identity) => Some(identity),
                Err(err) => {
                    self.problem = Some(format!("Could not read the sync key: {err}"));
                    None
                }
            }
        } else {
            None
        };
        let pairing = if identity.is_some() { Pairing::Allowed } else { Pairing::Denied };
        let mut messages = vec![zeroize::Zeroizing::new(
            serde_json::to_vec(&PairingMessage { pairing }).expect("messages serialize"),
        )];
        if let Some(identity) = &identity {
            let sync = String::from_utf8_lossy(&identity.encode()).into_owned();
            messages.push(zeroize::Zeroizing::new(
                serde_json::to_vec(&SyncMessage { sync }).expect("messages serialize"),
            ));
        }
        let Some(departures) = self.link.as_ref().map(RelayLink::departures) else { return };
        for message in &messages {
            let Ok(frames) = channel.seal(message) else { return };
            for frame in frames {
                if departures.try_send(Departure::Frame(computer, frame)).is_err() {
                    self.problem = Some("Could not reach the computer: try again".into());
                    return;
                }
            }
        }
        if identity.is_some() {
            tracing::info!(?computer, "computer paired: given the sync key");
        }
    }

    async fn arrival(&mut self, arrival: Arrival) {
        match arrival {
            Arrival::Ready => {
                self.relay = RelayState::Connected;
                self.tell_relay(ToRelay::Allow { keys: self.allowed() });
                if let Some(invite) = &self.invite {
                    self.tell_relay(ToRelay::Invite { token: invite.token() });
                }
                for token in self.sharer.tokens() {
                    self.tell_relay(ToRelay::Invite { token });
                }
                self.confirm_invites();
            }
            Arrival::Pong => self.sharer.registered(),
            Arrival::Offline(key) => self.leave(key),
            Arrival::Frame(from, body) => self.frame(from, &body).await,
            Arrival::Refused(RelayError::Replaced) => {
                self.problem =
                    Some("Another floon with the same key connected to the relay".into());
            }
            Arrival::Refused(RelayError::TooMuch) => {
                // Not said of which message: an invite or devices beyond
                // what it keeps.
                self.problem = Some(format!(
                    "The relay keeps at most {} open invites and {} devices of a floon",
                    relay::MAX_INVITES,
                    relay::MAX_LINKS
                ));
            }
            Arrival::Refused(code) => tracing::debug!(?code, "refused by the relay"),
            Arrival::Lost => {
                self.relay = RelayState::Connecting;
                // Its answers do not come; registered again once connected.
                self.sharer.unconfirmed();
                self.sessions.clear();
                self.asking = None;
                self.withdraw_joins();
            }
        }
    }

    /// A device went away: its session ends.
    fn leave(&mut self, key: Key) {
        if self.sessions.remove(&key).is_some()
            && let Err(err) = self.devices.seen(key, now())
        {
            tracing::warn!(%err, "could not note when the device was seen");
        }
        if self.asking.as_ref().is_some_and(|asked| asked.device == key) {
            self.asking = None;
        }
        if self.joining.remove(&key).is_some() {
            self.sharer.withdraw(key);
        }
    }

    /// Withdraws the joins waiting: their devices are gone.
    fn withdraw_joins(&mut self) {
        for device in std::mem::take(&mut self.joining).into_keys() {
            self.sharer.withdraw(device);
        }
    }

    async fn frame(&mut self, from: Key, body: &Bytes) {
        let Some((kind, rest)) = Kind::split(body) else { return };
        match kind {
            Kind::Data => {
                let Some(running) = self.sessions.get(&from) else { return };
                if running.frames.try_send(body.slice(1..)).is_err() {
                    tracing::debug!(device = ?from, "session too slow; ended");
                    self.sessions.remove(&from);
                }
            }
            Kind::Connect => {
                let Some(device) = self.devices.get(from).filter(|device| !device.paused) else {
                    tracing::debug!(device = ?from, "not paired, or paused");
                    return;
                };
                // A guest in no session any more is let in, to be told so.
                let grant = device.grant();
                let Some(handshake) = self.read_handshake(from, None, rest) else { return };
                if let Some((channel, _)) = self.accept(from, handshake).await {
                    self.start_session(from, Start::Known(grant), channel);
                    let _ = self.devices.seen(from, now());
                }
            }
            Kind::Pair => {
                self.pair_or_join(from, rest).await;
                // The relay used up the token the device came with: the
                // invites to join, good for many, are registered again.
                for token in self.sharer.tokens() {
                    self.tell_relay(ToRelay::Invite { token });
                }
            }
            Kind::Accept => {}
        }
    }

    /// A device that saw an invite: pairs with floon's, or asks to join a
    /// session with one of the sessions'.
    async fn pair_or_join(&mut self, from: Key, message: &[u8]) {
        if self.asking.is_some() || self.joining.contains_key(&from) {
            return;
        }
        let pairing = self.invite.as_ref().map(|invite| *invite.secret());
        if let Some(handshake) =
            pairing.and_then(|psk| self.read_handshake(from, Some(&psk), message))
        {
            let computer =
                self.invite.take().is_some_and(|invite| invite.purpose() == Purpose::Computer);
            let Some((channel, (hello, code))) = self.accept(from, handshake).await else { return };
            if computer {
                let waits = Waits::Computer(channel);
                self.asking = Some(Asked { device: from, hello, code, waits });
                return;
            }
            let (decide, approval) = oneshot::channel();
            self.asking = Some(Asked { device: from, hello, code, waits: Waits::Device(decide) });
            self.start_session(from, Start::Asking(approval), channel);
            return;
        }
        let Some(secret) = self.identity.as_ref().map(|identity| identity.secret().to_bytes())
        else {
            return;
        };
        let joined = self.sharer.invite_for(|psk| {
            Handshake::read(&secret, Some(psk), message).ok().filter(|h| h.device() == from)
        });
        let Some((invite, handshake)) = joined else {
            // A failed try uses the invite to pair up, as at the relay.
            self.invite = None;
            return;
        };
        // The owner's own device does not join their sessions as a guest.
        let known = self.devices.get(from).map(|device| device.guest);
        if known == Some(None) {
            tracing::debug!(device = ?from, "the owner's device asked to join");
            return;
        }
        let Some((channel, (hello, code))) = self.accept(from, handshake).await else { return };
        let (decide, approval) = oneshot::channel();
        self.joining.insert(from, Joining { hello: hello.clone(), decide });
        self.start_session(from, Start::Asking(approval), channel);
        self.sharer.ask(invite, from, known.flatten(), hello, code);
    }

    /// Reads a device's first handshake message, under the pre-shared key
    /// `psk` for one that saw an invite.
    fn read_handshake(
        &self,
        from: Key,
        psk: Option<&[u8; 32]>,
        message: &[u8],
    ) -> Option<Handshake> {
        let secret = self.identity.as_ref()?.secret().to_bytes();
        match Handshake::read(&secret, psk, message) {
            Ok(handshake) if handshake.device() == from => Some(handshake),
            Ok(_) => {
                tracing::debug!(device = ?from, "handshake under another key");
                None
            }
            Err(err) => {
                tracing::debug!(device = ?from, %err, "handshake failed");
                None
            }
        }
    }

    /// Answers a device's handshake: the channel, and what the device said
    /// with the code to compare.
    async fn accept(
        &mut self,
        from: Key,
        handshake: Handshake,
    ) -> Option<(Channel, (DeviceHello, String))> {
        let hello = DeviceHello::read(handshake.payload());
        let floon = FloonHello { name: self.options.name.clone() };
        let payload = serde_json::to_vec(&floon).expect("hellos serialize");
        let (answer, channel, code) = handshake.answer(&payload).ok()?;
        let departures = self.link.as_ref()?.departures();
        departures.send(Departure::Frame(from, answer)).await.ok()?;
        Some((channel, (hello, code)))
    }

    fn start_session(&mut self, device: Key, start: Start, channel: Channel) {
        let Some(link) = &self.link else { return };
        let (frames_tx, frames) = mpsc::channel(QUEUE);
        let (keep, dropped) = oneshot::channel();
        self.next_session += 1;
        let session = Session {
            device,
            id: self.next_session,
            channel,
            engine: self.engine.clone(),
            screens: self.screens.clone(),
            frames,
            departures: link.departures(),
            ended: self.ended_tx.clone(),
            dropped,
            attachments: self.options.folder.join("attachments"),
            notifications: self.notifications_tx.clone(),
            workspace: self.sharer.workspace(),
        };
        // A session of before ends as its frames stop.
        self.sessions.insert(
            device,
            Running { id: self.next_session, frames: frames_tx, away: false, _keep: keep },
        );
        tokio::spawn(session.run(start));
    }

    fn ended(&mut self, Ended { device, session, out }: Ended) {
        if self.sessions.get(&device).is_some_and(|running| running.id == session) {
            self.sessions.remove(&device);
            if out {
                self.forget_guest(device);
            }
            // A guest in no session any more is let in no more.
            if !self.allowed().contains(&device) {
                self.tell_relay(ToRelay::Allow { keys: self.allowed() });
            }
        }
        if self.asking.as_ref().is_some_and(|asked| asked.device == device) {
            self.asking = None;
        }
        if !self.sessions.contains_key(&device) && self.joining.remove(&device).is_some() {
            self.sharer.withdraw(device);
        }
    }

    /// Forgets the device of a guest who was told they are in no session
    /// any more, unless they joined one since.
    fn forget_guest(&mut self, device: Key) {
        let guests = self.sharer.guests();
        let Some(person) = self.devices.get(device).and_then(|device| device.guest) else { return };
        if guests.contains(&person) {
            return;
        }
        match self.devices.remove(device) {
            Ok(_) => tracing::info!(?device, "a guest's device forgotten"),
            Err(err) => tracing::warn!(%err, "could not forget a guest's device"),
        }
    }

    /// floon's key, made now if it is not yet.
    fn identity(&mut self) -> Option<&Identity> {
        if self.identity.is_none() {
            match Identity::load_or_create(&self.options.folder.join("key")) {
                Ok(identity) => self.identity = Some(identity),
                Err(err) => {
                    self.problem = Some(format!("Could not read or make floon's key: {err}"));
                }
            }
        }
        self.identity.as_ref()
    }

    /// Connects to the relay while there is something to connect for, and
    /// disconnects when there is not.
    fn connect_if_needed(&mut self) {
        let needed = !self.allowed().is_empty()
            || self.invite.is_some()
            || self.asking.is_some()
            || self.sharer.inviting()
            || !self.joining.is_empty()
            // A session ends itself, after its last words.
            || !self.sessions.is_empty();
        if needed && self.link.is_none() {
            let Some(identity) = self.identity().cloned() else { return };
            self.link = Some(RelayLink::start(
                self.options.relay.clone(),
                identity,
                self.arrivals_tx.clone(),
            ));
            self.relay = RelayState::Connecting;
        } else if !needed && let Some(link) = self.link.take() {
            link.close();
            self.withdraw_joins();
            self.relay = RelayState::Off;
        }
    }

    /// Asks the relay to confirm the invites sent to it: the relay does
    /// not answer an invite, but answers a ping only once it took what came
    /// before. Their links show once it does, so that a guest can use one
    /// at once.
    fn confirm_invites(&mut self) {
        self.sharer.sent();
        self.tell_relay(ToRelay::Ping);
    }

    fn tell_relay(&self, message: ToRelay) {
        if self.relay != RelayState::Connected {
            // Sent again once connected.
            return;
        }
        if let Some(link) = &self.link
            && link.departures().try_send(Departure::Relay(message)).is_err()
        {
            tracing::warn!("relay queue full; message dropped");
        }
    }

    fn publish(&self) {
        let state = RemoteState {
            relay: self.relay,
            invite: self.invite.as_ref().map(|invite| Shown {
                link: invite.link().to_owned(),
                until: Instant::from_std(invite.until()),
                computer: invite.purpose() == Purpose::Computer,
            }),
            asking: self.asking.as_ref().map(|asked| Asking {
                name: asked.hello.name.clone(),
                platform: asked.hello.platform.clone(),
                code: asked.code.clone(),
                computer: matches!(asked.waits, Waits::Computer(_)),
            }),
            // The owner's; a guest's show with their sessions.
            devices: self
                .devices
                .list()
                .iter()
                .filter(|device| device.guest.is_none())
                .map(|device| DeviceState {
                    key: device.key,
                    name: device.name.clone(),
                    platform: device.platform.clone(),
                    connected: self.sessions.contains_key(&device.key),
                    seen: device.seen,
                    paused: device.paused,
                })
                .collect(),
            problem: self.problem.clone(),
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

/// The next notification of `watcher`, or never without one.
async fn next(watcher: Option<&mut Watcher>) -> Option<Notification> {
    match watcher {
        Some(watcher) => watcher.next().await,
        None => std::future::pending().await,
    }
}

/// Waits until the invite expires, or forever without one.
async fn expires(until: Option<std::time::Instant>) {
    match until {
        Some(until) => tokio::time::sleep_until(Instant::from_std(until)).await,
        None => std::future::pending().await,
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use super::*;

    #[test]
    fn the_user_is_at_the_computer_while_they_use_its_focused_window() {
        let presence = Presence::default();
        // Not before they used it: floon may have started on its own.
        assert!(!presence.at_the_computer());
        *presence.used.lock().unwrap() = Some(std::time::Instant::now());
        assert!(presence.at_the_computer());
        presence.unfocused.store(true, Ordering::Relaxed);
        assert!(!presence.at_the_computer());
        presence.unfocused.store(false, Ordering::Relaxed);
        // Gone for a while, though the window kept the focus.
        let long_ago = std::time::Instant::now().checked_sub(AT_THE_COMPUTER_FOR * 2);
        *presence.used.lock().unwrap() = long_ago;
        assert!(!presence.at_the_computer());
    }
}
