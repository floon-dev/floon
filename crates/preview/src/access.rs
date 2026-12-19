//! Who may open which project's web app, and which servers its pages may
//! reach: decided from the workspace as it is now, for a device of a person
//! with a grant. Every connection is checked against it, and ends when it
//! changes.

use std::sync::Arc;

use model::{Origin, Preview, ProjectId, Workspace};
use protocol::Grant;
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
    /// What a device of a person with `grant` may open of `project`'s web
    /// app in `workspace`.
    #[must_use]
    pub fn of(workspace: &Workspace, project: ProjectId, grant: Grant) -> Self {
        let Some(found) = workspace.project(project) else {
            return Self::Closed(Closed::NoProject);
        };
        if !opens_web_app(workspace, project, grant) {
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
        if preview.allows(origin) {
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

/// Whether a device with `grant` opens `project`'s web app: the owner's
/// do; a guest's while one of its sessions is shared with them with it, as
/// [`Workspace::opens_web_app`] decides for floon's every part.
#[must_use]
pub fn opens_web_app(workspace: &Workspace, project: ProjectId, grant: Grant) -> bool {
    match grant {
        Grant::Owner => true,
        Grant::Guest(person) => workspace.opens_web_app(person, project),
    }
}

/// What one connection of a device's browser is checked against: the
/// workspace as the device's session sees it, the project the browser
/// shows, and who the device belongs to. Origins refused are reported, for
/// the device to offer allowing them.
#[derive(Debug, Clone)]
pub struct Gate {
    workspace: watch::Receiver<Arc<Workspace>>,
    project: ProjectId,
    grant: Grant,
    refused: mpsc::UnboundedSender<(ProjectId, Origin)>,
}

impl Gate {
    #[must_use]
    pub fn new(
        workspace: watch::Receiver<Arc<Workspace>>,
        project: ProjectId,
        grant: Grant,
        refused: mpsc::UnboundedSender<(ProjectId, Origin)>,
    ) -> Self {
        Self { workspace, project, grant, refused }
    }

    /// The access as it is now.
    #[must_use]
    pub fn access(&self) -> Access {
        Access::of(&self.workspace.borrow(), self.project, self.grant)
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
    fn the_owner_opens_a_web_app_that_is_on() {
        let (open, id) = workspace(Some(preview(true)));
        assert!(matches!(Access::of(&open, id, Grant::Owner), Access::Open { .. }));
        let closed = |workspace: &Workspace, grant| match Access::of(workspace, id, grant) {
            Access::Closed(closed) => Some(closed),
            Access::Open { .. } => None,
        };
        assert_eq!(closed(&open, Grant::Guest(model::PersonId::new())), Some(Closed::NotAllowed));
        let (off, _) = workspace(Some(preview(false)));
        let off = Access::of(&off, id, Grant::Owner);
        assert!(off.at("shop.localhost", 80).is_err());
        let (none, _) = workspace(None);
        assert!(matches!(Access::of(&none, id, Grant::Owner), Access::Closed(_)));
        assert_eq!(closed(&Workspace::default(), Grant::Owner), Some(Closed::NoProject));
    }

    #[test]
    fn a_guest_opens_the_web_app_of_a_session_shared_with_it() {
        let (mut workspace, id) = workspace(Some(preview(true)));
        let pane = workspace.project(id).unwrap().tabs[0].panes()[0].id;
        let ana = workspace.add_person("Ana");
        workspace.add_guest(pane, ana).unwrap();
        let opens = |workspace: &Workspace| {
            matches!(Access::of(workspace, id, Grant::Guest(ana)), Access::Open { .. })
        };
        assert!(!opens(&workspace));
        workspace.share_web_app(pane, true).unwrap();
        assert!(opens(&workspace));
        // Out of the session, out of the web app.
        workspace.remove_guest(pane, ana).unwrap();
        assert!(!opens(&workspace));
    }

    #[test]
    fn pages_reach_only_the_origins_allowed() {
        let (workspace, id) = workspace(Some(preview(true)));
        let access = Access::of(&workspace, id, Grant::Owner);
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
