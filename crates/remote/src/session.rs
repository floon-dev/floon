//! A device's session, after its handshake: a task of its own, which opens
//! what the device sends, has the engine do it, and seals what the engine
//! says back; the connections of the device's browser to web apps go
//! through its tunnel. A device that pairs or joins first waits for the
//! user to allow it.

use std::{path::PathBuf, sync::Arc};

use e2e::{
    Channel,
    hello::{Pairing, PairingMessage, SyncMessage},
};
use engine::{EngineHandle, ScreenSource, WireClient};
use protocol::{
    Event, Grant,
    wire::{Notification, PushAddress, ServerMessage},
};
use relay::wire::Key;
use tokio::sync::{OwnedSemaphorePermit, mpsc, oneshot, watch};
use tokio_tungstenite::tungstenite::Bytes;
use zeroize::Zeroizing;

use crate::{
    relay_link::Departure,
    tunnel::Outgoing,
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
    pub(crate) channel: Channel,
    pub(crate) engine: EngineHandle,
    pub(crate) screens: Arc<dyn ScreenSource>,
    /// The device's frames, the kind taken off.
    pub(crate) frames: mpsc::Receiver<Bytes>,
    pub(crate) departures: mpsc::Sender<Departure>,
    /// Told when the session ends.
    pub(crate) ended: mpsc::UnboundedSender<Ended>,
    /// Ends when floon drops the session, as the device is removed or
    /// disconnected: at once, not after what it sent before.
    pub(crate) dropped: oneshot::Receiver<()>,
    /// Where the files that come with its prompts are kept.
    pub(crate) attachments: PathBuf,
    /// Where what the device says of its notifications goes: to floon's
    /// service, which keeps it.
    pub(crate) notifications: mpsc::UnboundedSender<Notifications>,
    /// The workspace, for a guest's web apps: a guest is not told it.
    pub(crate) workspace: watch::Receiver<Arc<model::Workspace>>,
}

/// How a session starts.
pub(crate) enum Start {
    /// A device paired before, or a guest's that joined: it works with
    /// this grant.
    Known(Grant),
    /// A device that pairs or joins: it waits for what the user allows
    /// it, if anything, and then works with that grant.
    Asking(oneshot::Receiver<Option<Allowed>>),
}

/// What the user allowed a device.
pub(crate) struct Allowed {
    pub(crate) grant: Grant,
    /// For a floon that syncs: who syncs, and the sync key, encoded.
    pub(crate) sync: Option<Zeroizing<Vec<u8>>>,
}

impl From<Grant> for Allowed {
    fn from(grant: Grant) -> Self {
        Self { grant, sync: None }
    }
}

/// A session that ended, for floon's service.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Ended {
    pub(crate) device: Key,
    pub(crate) session: u64,
    /// The device is a guest's, who was told they are in no session any
    /// more: floon forgets it.
    pub(crate) out: bool,
}

/// How a session ended of itself.
enum Over {
    /// The device, or the engine, closed it.
    Closed,
    /// Its guest is in no session any more, and was told so.
    Out,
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
    pub(crate) async fn run(mut self, start: Start) {
        let (device, session) = (self.device, self.id);
        let over = self.serve(start).await.unwrap_or_else(|reason| {
            tracing::info!(?device, %reason, "session ended");
            Over::Closed
        });
        let out = matches!(over, Over::Out);
        let _ = self.ended.send(Ended { device, session, out });
    }

    async fn serve(&mut self, start: Start) -> Result<Over, String> {
        let grant = match start {
            Start::Known(grant) => grant,
            Start::Asking(approval) => {
                let allowed = self.wait_for(approval).await?;
                let pairing = if allowed.is_some() { Pairing::Allowed } else { Pairing::Denied };
                self.send(&PairingMessage { pairing }).await?;
                let allowed = allowed.ok_or("pairing denied")?;
                if let Some(identity) = allowed.sync {
                    let message = SyncMessage { sync: String::from_utf8_lossy(&identity).into() };
                    let message = Zeroizing::new(
                        serde_json::to_vec(&message).map_err(|err| err.to_string())?,
                    );
                    self.seal(&message, None).await?;
                }
                allowed.grant
            }
        };
        let guest = grant.guest().is_some();
        let mut client =
            WireClient::new(self.engine.clone(), self.screens.clone(), grant, meta::VERSION)
                .with_attachments(self.attachments.clone())
                .with_notifications(self.keep_notifications());
        let mut web_apps = WebApps::new(grant);
        if guest {
            web_apps.shown(&self.workspace.borrow_and_update());
        }
        loop {
            let woke = tokio::select! {
                // Before anything else: what a dropped device sent does not run.
                biased;
                _ = &mut self.dropped => return Err("ended by floon".into()),
                frame = self.frames.recv() => Woke::Frame(frame),
                message = client.next() => Woke::Message(message),
                next = web_apps.next() => Woke::WebApps(next),
                Ok(()) = self.workspace.changed(), if guest => Woke::Workspace,
            };
            match woke {
                Woke::Workspace => web_apps.shown(&self.workspace.borrow_and_update()),
                Woke::Frame(None) | Woke::Message(None) => return Ok(Over::Closed),
                Woke::Frame(Some(frame)) => {
                    let Some(message) = self.channel.open(&frame).map_err(|err| err.to_string())?
                    else {
                        continue;
                    };
                    if message.first() == Some(&preview::wire::MARK) {
                        web_apps.receive(message);
                        continue;
                    }
                    client.receive(&message);
                }
                Woke::Message(Some(message)) => {
                    let event = match &message {
                        ServerMessage::Notification(Notification::Event(event)) => Some(event),
                        _ => None,
                    };
                    if let Some(Event::Model { workspace, .. }) = event {
                        web_apps.shown(workspace);
                    }
                    self.tell(&message).await?;
                    // A guest in no session any more has nothing to do here.
                    if guest
                        && let Some(Event::Shared { sessions }) = event
                        && sessions.is_empty()
                    {
                        tracing::info!(device = ?self.device, "no session shared any more");
                        return Ok(Over::Out);
                    }
                }
                Woke::WebApps(Next::Tunnel(Outgoing { message, held })) => {
                    self.seal(&message, held).await?;
                }
                Woke::WebApps(Next::Refused(refused)) => {
                    self.tell(&ServerMessage::Notification(refused)).await?;
                }
            }
        }
    }

    /// The user's decision; what the device sends meanwhile is dropped.
    async fn wait_for(
        &mut self,
        mut approval: oneshot::Receiver<Option<Allowed>>,
    ) -> Result<Option<Allowed>, String> {
        loop {
            tokio::select! {
                _ = &mut self.dropped => return Err("ended by floon".into()),
                decision = &mut approval => return Ok(decision.ok().flatten()),
                frame = self.frames.recv() => if frame.is_none() {
                    return Err("the device left before the decision".into());
                },
            }
        }
    }

    /// Where what the device says of its notifications goes.
    fn keep_notifications(
        &self,
    ) -> impl Fn(Option<PushAddress>, bool) + Send + Sync + use<> + 'static {
        let (device, session, told) = (self.device, self.id, self.notifications.clone());
        move |push, away| drop(told.send(Notifications { device, session, push, away }))
    }

    /// Sends a message of the protocol, if it can be told.
    async fn tell(&mut self, message: &ServerMessage) -> Result<(), String> {
        let mut json = Vec::new();
        if let Err(err) = message.write(&mut json) {
            tracing::warn!(%err, "message not sent");
        }
        if json.is_empty() { Ok(()) } else { self.seal(&json, None).await }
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
    /// The workspace changed, for a guest's web apps.
    Workspace,
}
