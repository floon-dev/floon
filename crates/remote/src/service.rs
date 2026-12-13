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

use engine::{EngineHandle, ScreenSource};
use protocol::{Role, wire::PushService as WirePushService};
use relay::wire::{Key, PushService, RelayError, ToRelay};
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::Instant,
};
use tokio_tungstenite::tungstenite::Bytes;

use crate::{
    devices::{Device, Devices, OWNER, Scope},
    hello::{DeviceHello, FloonHello},
    identity::Identity,
    invite::Invite,
    noise::{Handshake, Kind},
    push::{self, Notification, Watcher},
    relay_link::{Arrival, Departure, RelayLink},
    session::{Notifications, QUEUE, Session},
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
}

/// A device that asks to work with floon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asking {
    pub name: String,
    pub platform: String,
    /// The code the device shows too.
    pub code: String,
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
    let mut service = Service {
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
    ended_tx: mpsc::UnboundedSender<(Key, u64)>,
    notifications_tx: mpsc::UnboundedSender<Notifications>,
    /// What agents ask for attention, while a device takes notifications.
    watcher: Option<Watcher>,
    invite: Option<Invite>,
    asking: Option<Asked>,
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
    decide: oneshot::Sender<bool>,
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
        mut ended: mpsc::UnboundedReceiver<(Key, u64)>,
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
                Some((device, id)) = ended.recv() => self.ended(device, id),
                Some(said) = notifications.recv() => self.notifications(said),
                notification = next(self.watcher.as_mut()) => match notification {
                    Some(notification) => self.notify(&notification),
                    None => self.watcher = None,
                },
                () = expires(invite_until) => self.invite = None,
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
    /// whose app is not open: not connected, or away.
    fn notify(&self, notification: &Notification) {
        let Some(identity) = &self.identity else { return };
        if self.presence.at_the_computer() {
            return;
        }
        for device in self.devices.list() {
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
            Control::Pair => {
                let Some(key) = self.identity().map(Identity::key) else { return };
                let invite = Invite::new(&self.options.relay, key, Instant::now().into_std());
                self.tell_relay(ToRelay::Invite { token: invite.token() });
                self.invite = Some(invite);
            }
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
                self.tell_relay(ToRelay::Allow { keys: self.devices.allowed() });
            }
            Control::Pause(key, paused) => {
                match self.devices.pause(key, paused) {
                    Ok(()) => self.problem = None,
                    Err(err) => self.problem = Some(format!("Could not change the device: {err}")),
                }
                if paused {
                    self.sessions.remove(&key);
                }
                self.tell_relay(ToRelay::Allow { keys: self.devices.allowed() });
            }
        }
    }

    /// Ends the wait of the device that asks.
    fn decide(&mut self, allow: bool) {
        let Some(asked) = self.asking.take() else { return };
        if allow {
            let device = Device {
                key: asked.device,
                name: asked.hello.name,
                platform: asked.hello.platform,
                person: OWNER.into(),
                role: Role::Owner,
                scope: Scope::All,
                paired: now(),
                seen: Some(now()),
                paused: false,
                push: None,
            };
            if let Err(err) = self.devices.add(device) {
                self.problem = Some(format!("Could not keep the device: {err}"));
                let _ = asked.decide.send(false);
                return;
            }
            self.tell_relay(ToRelay::Allow { keys: self.devices.allowed() });
            tracing::info!(device = ?asked.device, "device paired");
        }
        let _ = asked.decide.send(allow);
    }

    async fn arrival(&mut self, arrival: Arrival) {
        match arrival {
            Arrival::Ready => {
                self.relay = RelayState::Connected;
                self.tell_relay(ToRelay::Allow { keys: self.devices.allowed() });
                if let Some(invite) = &self.invite {
                    self.tell_relay(ToRelay::Invite { token: invite.token() });
                }
            }
            Arrival::Offline(key) => self.leave(key),
            Arrival::Frame(from, body) => self.frame(from, &body).await,
            Arrival::Refused(RelayError::Replaced) => {
                self.problem =
                    Some("Another floon with the same key connected to the relay".into());
            }
            Arrival::Refused(code) => tracing::debug!(?code, "refused by the relay"),
            Arrival::Lost => {
                self.relay = RelayState::Connecting;
                self.sessions.clear();
                self.asking = None;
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
                let role = device.role;
                if let Some((channel, _)) = self.handshake(from, None, rest).await {
                    self.start_session(from, role, channel, None);
                    let _ = self.devices.seen(from, now());
                }
            }
            Kind::Pair => {
                if self.asking.is_some() {
                    return;
                }
                let Some(invite) = self.invite.take() else { return };
                let Some((channel, (hello, code))) =
                    self.handshake(from, Some(*invite.secret()), rest).await
                else {
                    // A failed try uses the invite up, as at the relay.
                    return;
                };
                let (decide, approval) = oneshot::channel();
                self.asking = Some(Asked { device: from, hello, code, decide });
                self.start_session(from, Role::Owner, channel, Some(approval));
            }
            Kind::Accept => {}
        }
    }

    /// Answers a device's handshake: the channel, and what the device said
    /// with the code to compare.
    async fn handshake(
        &mut self,
        from: Key,
        psk: Option<[u8; 32]>,
        message: &[u8],
    ) -> Option<(crate::noise::Channel, (DeviceHello, String))> {
        let identity = self.identity.as_ref()?;
        let secret = identity.secret().to_bytes();
        let handshake = match Handshake::read(&secret, psk.as_ref(), message) {
            Ok(handshake) if handshake.device() == from => handshake,
            Ok(_) => {
                tracing::debug!(device = ?from, "handshake under another key");
                return None;
            }
            Err(err) => {
                tracing::debug!(device = ?from, %err, "handshake failed");
                return None;
            }
        };
        let hello = DeviceHello::read(handshake.payload());
        let floon = FloonHello { name: self.options.name.clone() };
        let payload = serde_json::to_vec(&floon).expect("hellos serialize");
        let (answer, channel, code) = handshake.answer(&payload).ok()?;
        let departures = self.link.as_ref()?.departures();
        departures.send(Departure::Frame(from, answer)).await.ok()?;
        Some((channel, (hello, code)))
    }

    fn start_session(
        &mut self,
        device: Key,
        role: Role,
        channel: crate::noise::Channel,
        approval: Option<oneshot::Receiver<bool>>,
    ) {
        let Some(link) = &self.link else { return };
        let (frames_tx, frames) = mpsc::channel(QUEUE);
        let (keep, dropped) = oneshot::channel();
        self.next_session += 1;
        let session = Session {
            device,
            id: self.next_session,
            role,
            channel,
            engine: self.engine.clone(),
            screens: self.screens.clone(),
            frames,
            departures: link.departures(),
            ended: self.ended_tx.clone(),
            approval,
            dropped,
            attachments: self.options.folder.join("attachments"),
            notifications: self.notifications_tx.clone(),
        };
        // A session of before ends as its frames stop.
        self.sessions.insert(
            device,
            Running { id: self.next_session, frames: frames_tx, away: false, _keep: keep },
        );
        tokio::spawn(session.run());
    }

    fn ended(&mut self, device: Key, id: u64) {
        if self.sessions.get(&device).is_some_and(|running| running.id == id) {
            self.sessions.remove(&device);
        }
        if self.asking.as_ref().is_some_and(|asked| asked.device == device) {
            self.asking = None;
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
        let needed =
            !self.devices.allowed().is_empty() || self.invite.is_some() || self.asking.is_some();
        if needed && self.link.is_none() {
            let Some(identity) = self.identity().cloned() else { return };
            self.link = Some(RelayLink::start(
                self.options.relay.clone(),
                identity,
                self.arrivals_tx.clone(),
            ));
            self.relay = RelayState::Connecting;
        } else if !needed && self.link.is_some() {
            self.link = None;
            self.sessions.clear();
            self.relay = RelayState::Off;
        }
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
            }),
            asking: self.asking.as_ref().map(|asked| Asking {
                name: asked.hello.name.clone(),
                platform: asked.hello.platform.clone(),
                code: asked.code.clone(),
            }),
            devices: self
                .devices
                .list()
                .iter()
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
