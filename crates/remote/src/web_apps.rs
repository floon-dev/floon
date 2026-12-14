//! A device's web apps, within its session: its browser's connections,
//! which go through the [`Tunnel`] and are checked against the workspace
//! as the device was told it; and the servers their pages reached for but
//! may not, which the device is told of to allow with a tap.

use std::{collections::HashSet, sync::Arc};

use model::{Origin, ProjectId, Workspace};
use protocol::{Grant, wire::ServerMessage};
use tokio::sync::{mpsc, watch};

use crate::tunnel::{Outgoing, Tunnel};

/// The tunnel's messages a device sends before floon told it its
/// workspace, kept at most: its browser's first connections, made as the
/// app connects again.
const EARLY: usize = 1024;

/// Origins refused that a device is told of, at most: a page that reaches
/// for ever more does not grow floon.
const TOLD: usize = 256;

/// What a device's web apps send it.
#[derive(Debug)]
pub(crate) enum Next {
    /// A message of the tunnel.
    Tunnel(Outgoing),
    /// A page reached for a server its project does not allow.
    Refused(ServerMessage),
}

pub(crate) struct WebApps {
    /// The workspace as the device was told it.
    workspace: watch::Sender<Arc<Workspace>>,
    tunnel: Tunnel,
    out: mpsc::UnboundedReceiver<Outgoing>,
    refused: mpsc::UnboundedReceiver<(ProjectId, Origin)>,
    /// The origins refused the device was told of: once each, not with
    /// every request a page makes.
    told: HashSet<(ProjectId, Origin)>,
    /// Until the device is told its workspace, its browser's connections
    /// wait, rather than find no project.
    early: Option<Vec<Vec<u8>>>,
    /// Whether the device may allow servers, and so is told of those
    /// refused: the owner's.
    allows: bool,
}

impl WebApps {
    /// The web apps of a device of a person with `grant`.
    pub(crate) fn new(grant: Grant) -> Self {
        let (workspace, seen) = watch::channel(Arc::new(Workspace::default()));
        let (refused_tx, refused) = mpsc::unbounded_channel();
        let (out_tx, out) = mpsc::unbounded_channel();
        Self {
            workspace,
            tunnel: Tunnel::new(seen, grant, refused_tx, out_tx),
            out,
            refused,
            told: HashSet::new(),
            early: Some(Vec::new()),
            allows: grant == Grant::Owner,
        }
    }

    /// Takes a message of the tunnel from the device.
    pub(crate) fn receive(&mut self, message: Vec<u8>) {
        match &mut self.early {
            Some(early) if early.len() < EARLY => early.push(message),
            Some(_) => tracing::debug!("tunnel message before the workspace dropped"),
            None => self.tunnel.receive(&message),
        }
    }

    /// The device is told `workspace`: its browser's connections are
    /// checked against it, and end if what they reach changed.
    pub(crate) fn shown(&mut self, workspace: &Arc<Workspace>) {
        self.workspace.send_replace(Arc::clone(workspace));
        // An origin allowed is told again if it is taken back.
        self.told.retain(|(project, origin)| {
            !workspace
                .project(*project)
                .and_then(|found| found.preview.as_ref())
                .is_some_and(|preview| preview.allows(origin))
        });
        for message in self.early.take().unwrap_or_default() {
            self.tunnel.receive(&message);
        }
    }

    /// What to send the device next. Cancel safe: nothing is lost when
    /// another branch of a `select!` wins.
    pub(crate) async fn next(&mut self) -> Next {
        loop {
            tokio::select! {
                Some(outgoing) = self.out.recv() => return Next::Tunnel(outgoing),
                Some((project, origin)) = self.refused.recv() => {
                    if let Some(message) = self.tell(project, origin) {
                        return Next::Refused(message);
                    }
                }
                else => std::future::pending().await,
            }
        }
    }

    /// The device is told a page of `project` reached for `origin`: once,
    /// and never of a server that should not be one tap away.
    fn tell(&mut self, project: ProjectId, origin: Origin) -> Option<ServerMessage> {
        let tells = self.allows
            && !origin.controls_the_computer()
            && self.told.len() < TOLD
            && self.told.insert((project, origin.clone()));
        tells.then_some(ServerMessage::PreviewRefused { project, origin })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use model::Preview;

    use super::*;
    use preview::wire::{MARK, Message, Op};

    fn origin(text: &str) -> Origin {
        text.parse().unwrap()
    }

    #[tokio::test]
    async fn the_browser_waits_for_the_workspace() {
        let mut web_apps = WebApps::new(Grant::Owner);
        // A stream that names no project: reset, once it is looked at.
        web_apps.receive(vec![MARK, Op::Open as u8, 0, 0, 0, 7]);
        let waited = tokio::time::timeout(Duration::from_millis(50), web_apps.next()).await;
        assert!(waited.is_err());
        web_apps.shown(&Arc::new(Workspace::default()));
        let Next::Tunnel(reset) = web_apps.next().await else { panic!("no reset") };
        let reset = Message::read(&reset.message).unwrap();
        assert_eq!((reset.op, reset.stream), (Op::Reset, 7));
    }

    #[test]
    fn refusals_are_told_once_and_again_when_taken_back() {
        let mut web_apps = WebApps::new(Grant::Owner);
        let mut workspace = Workspace::default();
        let project = workspace.add_project(None, "/shop".into());
        let vite = origin("localhost:5173");
        assert!(web_apps.tell(project, vite.clone()).is_some());
        assert!(web_apps.tell(project, vite.clone()).is_none());
        // Allowed, then taken back.
        let mut preview =
            Preview { address: "shop.localhost".parse().unwrap(), also: vec![], enabled: true };
        preview.allow(vite.clone());
        workspace.set_project_preview(project, Some(preview)).unwrap();
        web_apps.shown(&Arc::new(workspace.clone()));
        workspace.set_project_preview(project, None).unwrap();
        web_apps.shown(&Arc::new(workspace));
        assert!(web_apps.tell(project, vite).is_some());
    }

    #[test]
    fn guests_are_not_told_of_servers_they_may_not_allow() {
        let mut web_apps = WebApps::new(Grant::Guest(model::PersonId::new()));
        assert!(web_apps.tell(ProjectId::new(), origin("localhost:5173")).is_none());
    }

    #[test]
    fn servers_that_control_the_computer_are_never_told() {
        let mut web_apps = WebApps::new(Grant::Owner);
        assert!(web_apps.tell(ProjectId::new(), origin("localhost:2375")).is_none());
    }
}
