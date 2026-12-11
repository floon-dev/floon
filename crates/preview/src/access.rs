//! Who may open which project's web app, and which servers its pages may
//! reach: decided from the workspace as it is now, for a device of a person
//! with a role. Every connection is checked against it, and ends when it
//! changes.

use std::sync::Arc;

use model::{Origin, Preview, ProjectId, Workspace};
use protocol::Role;
use tokio::sync::{mpsc, watch};

/// What a device may open of one project's web app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Access {
    /// Open, with the project's name and its web app.
    Open { project: String, preview: Preview },
    /// Closed, and why.
    Closed(Closed),
}

/// Why a project's web app is closed to a device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Closed {
    /// The project is not in floon (any more).
    NoProject,
    /// The device's person may not open web apps.
    NotAllowed,
    /// The project has no web app set.
    NoAddress { project: String },
    /// The project's web app is turned off.
    Off { project: String },
}

/// Why a request is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    Closed(Closed),
    /// The page reached for a server the project does not allow.
    Origin {
        project: String,
        origin: Origin,
        allowed: Vec<Origin>,
    },
}

impl Access {
    /// What a device of a person with `role` may open of `project`'s web
    /// app in `workspace`.
    #[must_use]
    pub fn of(workspace: &Workspace, project: ProjectId, role: Role) -> Self {
        let Some(found) = workspace.project(project) else {
            return Self::Closed(Closed::NoProject);
        };
        if !opens_previews(role) {
            return Self::Closed(Closed::NotAllowed);
        }
        let name = found.name.clone();
        match &found.preview {
            None => Self::Closed(Closed::NoAddress { project: name }),
            Some(preview) if !preview.enabled => Self::Closed(Closed::Off { project: name }),
            Some(preview) => Self::Open { project: name, preview: preview.clone() },
        }
    }

    /// The allowed origin at `host` and `port`, whichever its scheme, as a
    /// `CONNECT` names it.
    pub fn at(&self, host: &str, port: u16) -> Result<&Origin, Refusal> {
        let (project, preview) = self.open()?;
        preview.at(host, port).ok_or_else(|| {
            let origin = Origin::from_authority(&format!("{host}:{port}"), port == 443)
                .unwrap_or_else(|_| preview.address.origin.clone());
            refused(project, preview, origin)
        })
    }

    /// `origin` itself, if the project allows it.
    pub fn allows<'a>(&self, origin: &'a Origin) -> Result<&'a Origin, Refusal> {
        let (project, preview) = self.open()?;
        if preview.origins().any(|allowed| allowed == origin) {
            Ok(origin)
        } else {
            Err(refused(project, preview, origin.clone()))
        }
    }

    fn open(&self) -> Result<(&str, &Preview), Refusal> {
        match self {
            Self::Open { project, preview } => Ok((project, preview)),
            Self::Closed(closed) => Err(Refusal::Closed(closed.clone())),
        }
    }
}

fn refused(project: &str, preview: &Preview, origin: Origin) -> Refusal {
    let allowed = preview.origins().cloned().collect();
    Refusal::Origin { project: project.to_owned(), origin, allowed }
}

/// Ports of servers that control the computer or hold data: a database,
/// Docker, a debugger, SSH. A page that reaches for one is refused as any
/// other, but the device is not told, so that it does not offer allowing
/// it with a tap; it can still be allowed in floon, in the project's
/// settings.
const NOT_OFFERED: [u16; 21] = [
    22,    // SSH
    23,    // Telnet
    25,    // SMTP
    111,   // RPC
    445,   // SMB
    1433,  // SQL Server
    2375,  // Docker
    2376,  // Docker over TLS
    2379,  // etcd
    3306,  // MySQL and MariaDB
    5432,  // PostgreSQL
    5900,  // VNC
    5984,  // CouchDB
    6379,  // Redis
    6443,  // Kubernetes
    9200,  // Elasticsearch
    9222,  // Chrome's debugger
    9229,  // Node's debugger
    10250, // kubelet
    11211, // Memcached
    27017, // MongoDB
];

/// Whether a device may offer to allow `origin` with a tap, when a page
/// reached for it: not a server in [`NOT_OFFERED`].
#[must_use]
pub fn offered(origin: &Origin) -> bool {
    !NOT_OFFERED.contains(&origin.port())
}

/// Whether a person with `role` opens projects' web apps. A colleague's
/// invite will say so for each project it shares.
#[must_use]
pub fn opens_previews(role: Role) -> bool {
    matches!(role, Role::Owner)
}

/// What one connection of a device's browser is checked against: the
/// workspace as the device's session sees it, the project the browser
/// shows, and who the device belongs to. Origins refused are reported, for
/// the device to offer allowing them.
#[derive(Debug, Clone)]
pub struct Gate {
    workspace: watch::Receiver<Arc<Workspace>>,
    project: ProjectId,
    role: Role,
    refused: mpsc::UnboundedSender<(ProjectId, Origin)>,
}

impl Gate {
    #[must_use]
    pub fn new(
        workspace: watch::Receiver<Arc<Workspace>>,
        project: ProjectId,
        role: Role,
        refused: mpsc::UnboundedSender<(ProjectId, Origin)>,
    ) -> Self {
        Self { workspace, project, role, refused }
    }

    /// The access as it is now.
    #[must_use]
    pub fn access(&self) -> Access {
        Access::of(&self.workspace.borrow(), self.project, self.role)
    }

    /// Returns once the access differs from `access`, or the session ended.
    pub(crate) async fn changed_from(&mut self, access: &Access) {
        while self.workspace.changed().await.is_ok() {
            if self.access() != *access {
                return;
            }
        }
    }

    /// Reports that a page reached for `origin`, which is not allowed.
    pub(crate) fn report(&self, origin: &Origin) {
        let _ = self.refused.send((self.project, origin.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace(preview: Option<Preview>) -> (Workspace, ProjectId) {
        let mut workspace = Workspace::default();
        let id = workspace.add_project(Some("shop".into()), "/tmp".into());
        workspace.set_project_preview(id, preview).unwrap();
        (workspace, id)
    }

    fn preview(enabled: bool) -> Preview {
        Preview {
            address: "shop.localhost".parse().unwrap(),
            also: vec!["localhost:5173".parse().unwrap()],
            enabled,
        }
    }

    #[test]
    fn only_an_owner_opens_a_web_app_that_is_on() {
        let (open, id) = workspace(Some(preview(true)));
        assert!(matches!(Access::of(&open, id, Role::Owner), Access::Open { .. }));
        let closed = |workspace: &Workspace, role| match Access::of(workspace, id, role) {
            Access::Closed(closed) => Some(closed),
            Access::Open { .. } => None,
        };
        assert_eq!(closed(&open, Role::Collaborator), Some(Closed::NotAllowed));
        assert_eq!(closed(&open, Role::Watcher), Some(Closed::NotAllowed));
        let (off, _) = workspace(Some(preview(false)));
        let off = Access::of(&off, id, Role::Owner);
        assert!(off.at("shop.localhost", 80).is_err());
        let (none, _) = workspace(None);
        assert!(matches!(Access::of(&none, id, Role::Owner), Access::Closed(_)));
        assert_eq!(closed(&Workspace::default(), Role::Owner), Some(Closed::NoProject));
    }

    #[test]
    fn servers_that_control_the_computer_are_not_offered() {
        assert!(offered(&"localhost:5173".parse().unwrap()));
        assert!(offered(&"shop.localhost".parse().unwrap()));
        assert!(!offered(&"localhost:2375".parse().unwrap()));
        assert!(!offered(&"127.0.0.1:9222".parse().unwrap()));
        assert!(!offered(&"localhost:5432".parse().unwrap()));
    }

    #[test]
    fn pages_reach_only_the_origins_allowed() {
        let (workspace, id) = workspace(Some(preview(true)));
        let access = Access::of(&workspace, id, Role::Owner);
        assert!(access.at("shop.localhost", 80).is_ok());
        assert!(access.at("localhost", 5173).is_ok());
        let Err(Refusal::Origin { origin, allowed, .. }) = access.at("localhost", 3306) else {
            panic!("a port not allowed");
        };
        assert_eq!(origin.to_string(), "http://localhost:3306");
        assert_eq!(allowed.len(), 2);
        // The same host and port, but TLS where the project speaks plain HTTP.
        let secure = Origin::from_authority("shop.localhost:80", true).unwrap();
        assert!(access.allows(&secure).is_err());
        let plain = Origin::from_authority("shop.localhost", false).unwrap();
        assert!(access.allows(&plain).is_ok());
    }
}
