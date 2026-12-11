//! A device's session, after its handshake: a task of its own, which opens
//! what the device sends, has the engine do it, and seals what the engine
//! says back; the connections of the device's browser to web apps go
//! through its tunnel. A device that pairs first waits for the user to
//! allow it.

use std::{collections::HashSet, path::PathBuf, sync::Arc};

use engine::{EngineHandle, ScreenSource, WireClient};
use model::{Origin, ProjectId, Workspace};
use protocol::{
    Event, Role,
    wire::{ClientMessage, ServerMessage},
};
use relay::wire::Key;
use tokio::sync::{OwnedSemaphorePermit, mpsc, oneshot, watch};
use tokio_tungstenite::tungstenite::Bytes;

use crate::{
    hello::{Pairing, PairingMessage},
    noise::Channel,
    relay_link::Departure,
    tunnel::{self, Outgoing, Tunnel},
};

/// Frames queued for a session at most; a device that sends faster than
/// floon reads loses its session.
pub(crate) const QUEUE: usize = 256;

/// The tunnel's messages a device sends before floon told it its
/// workspace, kept at most: its browser's first connections, made as the
/// app connects again.
const EARLY: usize = 1024;

/// Origins refused that a session tells its device of, at most: a page
/// that reaches for ever more does not grow floon.
const TOLD: usize = 256;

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
        // The workspace as this device is told it, which its browser's
        // connections are checked against.
        let (workspace, seen) = watch::channel(Arc::new(Workspace::default()));
        let (refused_tx, mut refused) = mpsc::unbounded_channel();
        let (tunnel_tx, mut tunnel_out) = mpsc::unbounded_channel();
        let mut tunnel = Tunnel::new(seen, self.role, refused_tx, tunnel_tx);
        let mut told: HashSet<(ProjectId, Origin)> = HashSet::new();
        // Until the device is told its workspace, its browser's connections
        // wait, rather than find no project.
        let mut early: Option<Vec<Vec<u8>>> = Some(Vec::new());
        loop {
            let woke = tokio::select! {
                // Before anything else: what a dropped device sent does not run.
                biased;
                _ = &mut self.dropped => return Err("ended by floon".into()),
                frame = self.frames.recv() => Woke::Frame(frame),
                message = client.next() => Woke::Message(message),
                Some(message) = tunnel_out.recv() => Woke::Tunnel(message),
                Some(refused) = refused.recv() => Woke::Refused(refused),
            };
            match woke {
                Woke::Frame(None) | Woke::Message(None) => return Ok(()),
                Woke::Frame(Some(frame)) => {
                    let Some(message) = self.channel.open(&frame).map_err(|err| err.to_string())?
                    else {
                        continue;
                    };
                    if message.first() == Some(&tunnel::MARK) {
                        match &mut early {
                            Some(early) if early.len() < EARLY => early.push(message),
                            Some(_) => {
                                tracing::debug!("tunnel message before the workspace dropped");
                            }
                            None => tunnel.receive(&message),
                        }
                        continue;
                    }
                    match serde_json::from_slice::<ClientMessage>(&message) {
                        Ok(message) => client.receive(message),
                        Err(err) => tracing::debug!(%err, "message not understood"),
                    }
                }
                Woke::Message(Some(message)) => {
                    if let ServerMessage::Event(Event::Model { workspace: shown, .. }) = &message {
                        workspace.send_replace(Arc::clone(shown));
                        // An origin allowed is told again if it is taken back.
                        told.retain(|(project, origin)| {
                            !shown
                                .project(*project)
                                .and_then(|found| found.preview.as_ref())
                                .is_some_and(|preview| {
                                    preview.origins().any(|allowed| allowed == origin)
                                })
                        });
                        for message in early.take().unwrap_or_default() {
                            tunnel.receive(&message);
                        }
                    }
                    self.send(&message).await?;
                }
                Woke::Tunnel(Outgoing { message, held }) => self.seal(&message, held).await?,
                Woke::Refused((project, origin)) => {
                    // Once per origin, not with every request a page makes;
                    // and never a server that should not be one tap away.
                    if preview::offered(&origin)
                        && told.len() < TOLD
                        && told.insert((project, origin.clone()))
                    {
                        self.send(&ServerMessage::PreviewRefused { project, origin }).await?;
                    }
                }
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
    Tunnel(Outgoing),
    Refused((ProjectId, Origin)),
}
