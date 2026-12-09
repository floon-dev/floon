//! A device's session, after its handshake: a task of its own, which opens
//! what the device sends, has the engine do it, and seals what the engine
//! says back. A device that pairs first waits for the user to allow it.

use std::{path::PathBuf, sync::Arc};

use engine::{EngineHandle, ScreenSource, WireClient};
use protocol::{
    Role,
    wire::{ClientMessage, ServerMessage},
};
use relay::wire::Key;
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Bytes;

use crate::{
    hello::{Pairing, PairingMessage},
    noise::Channel,
    relay_link::Departure,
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
        loop {
            let woke = tokio::select! {
                // Before anything else: what a dropped device sent does not run.
                biased;
                _ = &mut self.dropped => return Err("ended by floon".into()),
                frame = self.frames.recv() => Woke::Frame(frame),
                message = client.next() => Woke::Message(message),
            };
            match woke {
                Woke::Frame(None) | Woke::Message(None) => return Ok(()),
                Woke::Frame(Some(frame)) => {
                    let Some(message) = self.channel.open(&frame).map_err(|err| err.to_string())?
                    else {
                        continue;
                    };
                    match serde_json::from_slice::<ClientMessage>(&message) {
                        Ok(message) => client.receive(message),
                        Err(err) => tracing::debug!(%err, "message not understood"),
                    }
                }
                Woke::Message(Some(message)) => self.send(&message).await?,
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
        for frame in self.channel.seal(&json).map_err(|err| err.to_string())? {
            self.departures
                .send(Departure::Frame(self.device, frame))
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
}
