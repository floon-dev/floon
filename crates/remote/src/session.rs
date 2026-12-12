//! A device's session, after its handshake: a task of its own, which opens
//! what the device sends, has the engine do it, and seals what the engine
//! says back; the connections of the device's browser to web apps go
//! through its tunnel. A device that pairs first waits for the user to
//! allow it.

use std::{path::PathBuf, sync::Arc};

use engine::{EngineHandle, ScreenSource, WireClient};
use protocol::{
    Event, Role,
    wire::{ClientMessage, PushAddress, ServerMessage},
};
use relay::wire::Key;
use tokio::sync::{OwnedSemaphorePermit, mpsc, oneshot};
use tokio_tungstenite::tungstenite::Bytes;

use crate::{
    hello::{Pairing, PairingMessage},
    noise::Channel,
    relay_link::Departure,
    tunnel::{self, Outgoing},
    web_apps::{Next, WebApps},
};

/// Frames queued for a session at most; a device that sends faster than
/// floon reads loses its session.
pub(crate) const QUEUE: usize = 256;

/// What a session works with.
pub(crate) struct Session {
    pub(crate) device: Key,
    /// Tells this session from a later one of the same device.
    pub(crate) id: u64,
    pub(crate) role: Role,
    pub(crate) channel: Channel,
    pub(crate) engine: EngineHandle,
    pub(crate) screens: Arc<dyn ScreenSource>,
    /// The device's frames, the kind taken off.
    pub(crate) frames: mpsc::Receiver<Bytes>,
    pub(crate) departures: mpsc::Sender<Departure>,
    /// Told when the session ends.
    pub(crate) ended: mpsc::UnboundedSender<(Key, u64)>,
    /// For a device that pairs: whether the user allows it.
    pub(crate) approval: Option<oneshot::Receiver<bool>>,
    /// Ends when floon drops the session, as the device is removed or
    /// disconnected: at once, not after what it sent before.
    pub(crate) dropped: oneshot::Receiver<()>,
    /// Where the files that come with its prompts are kept.
    pub(crate) attachments: PathBuf,
    /// Where what the device says of its notifications goes: to floon's
    /// service, which keeps it.
    pub(crate) notifications: mpsc::UnboundedSender<Notifications>,
}

/// What a device said of its notifications, in a session.
#[derive(Debug)]
pub(crate) struct Notifications {
    pub(crate) device: Key,
    pub(crate) session: u64,
    pub(crate) push: Option<PushAddress>,
    pub(crate) away: bool,
}

impl Session {
    pub(crate) async fn run(mut self) {
        let (device, id) = (self.device, self.id);
        if let Err(reason) = self.serve().await {
            tracing::info!(?device, %reason, "session ended");
        }
        let _ = self.ended.send((device, id));
    }

    async fn serve(&mut self) -> Result<(), String> {
        if let Some(approval) = self.approval.take() {
            let allowed = self.wait_for(approval).await?;
            let pairing = if allowed { Pairing::Allowed } else { Pairing::Denied };
            self.send(&PairingMessage { pairing }).await?;
            if !allowed {
                return Err("pairing denied".into());
            }
        }
        let mut client =
            WireClient::new(self.engine.clone(), self.screens.clone(), self.role, meta::VERSION)
                .with_attachments(self.attachments.clone());
        let mut web_apps = WebApps::new(self.role);
        loop {
            let woke = tokio::select! {
                // Before anything else: what a dropped device sent does not run.
                biased;
                _ = &mut self.dropped => return Err("ended by floon".into()),
                frame = self.frames.recv() => Woke::Frame(frame),
                message = client.next() => Woke::Message(message),
                next = web_apps.next() => Woke::WebApps(next),
            };
            match woke {
                Woke::Frame(None) | Woke::Message(None) => return Ok(()),
                Woke::Frame(Some(frame)) => {
                    let Some(message) = self.channel.open(&frame).map_err(|err| err.to_string())?
                    else {
                        continue;
                    };
                    if message.first() == Some(&tunnel::MARK) {
                        web_apps.receive(message);
                        continue;
                    }
                    match serde_json::from_slice::<ClientMessage>(&message) {
                        Ok(ClientMessage::Notifications { push, away }) => {
                            let said =
                                Notifications { device: self.device, session: self.id, push, away };
                            let _ = self.notifications.send(said);
                        }
                        Ok(message) => client.receive(message),
                        Err(err) => tracing::debug!(%err, "message not understood"),
                    }
                }
                Woke::Message(Some(message)) => {
                    if let ServerMessage::Event(Event::Model { workspace, .. }) = &message {
                        web_apps.shown(workspace);
                    }
                    self.send(&message).await?;
                }
                Woke::WebApps(Next::Tunnel(Outgoing { message, held })) => {
                    self.seal(&message, held).await?;
                }
                Woke::WebApps(Next::Refused(message)) => self.send(&message).await?,
            }
        }
    }

    /// The user's decision; what the device sends meanwhile is dropped.
    async fn wait_for(&mut self, mut approval: oneshot::Receiver<bool>) -> Result<bool, String> {
        loop {
            tokio::select! {
                _ = &mut self.dropped => return Err("ended by floon".into()),
                decision = &mut approval => return Ok(decision.unwrap_or(false)),
                frame = self.frames.recv() => if frame.is_none() {
                    return Err("the device left before the decision".into());
                },
            }
        }
    }

    async fn send(&mut self, message: &impl serde::Serialize) -> Result<(), String> {
        let json = serde_json::to_vec(message).map_err(|err| err.to_string())?;
        self.seal(&json, None).await
    }

    /// Seals a message, JSON or the tunnel's, and sends it to the device;
    /// the last of its frames holds `held` until it is sent.
    async fn seal(
        &mut self,
        message: &[u8],
        mut held: Option<OwnedSemaphorePermit>,
    ) -> Result<(), String> {
        let frames = self.channel.seal(message).map_err(|err| err.to_string())?;
        let last = frames.len().saturating_sub(1);
        for (at, frame) in frames.into_iter().enumerate() {
            let departure = match held.take_if(|_| at == last) {
                Some(held) => Departure::Held(self.device, frame, held),
                None => Departure::Frame(self.device, frame),
            };
            self.departures
                .send(departure)
                .await
                .map_err(|_| "the relay connection ended".to_owned())?;
        }
        Ok(())
    }
}

/// What a session woke up for.
enum Woke {
    Frame(Option<Bytes>),
    Message(Option<ServerMessage>),
    WebApps(Next),
}
