//! Others' floons, reached from this one: the sessions the user joined as
//! a guest, and pairing this computer with another of their own. What an
//! interface asks, and all it shows of them.

use std::sync::Arc;

use model::{PaneId, ProjectId};
use serde::{Deserialize, Serialize};

use crate::{Command, SharedSession};

/// Names another floon: its public key, as text.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(transparent)]
pub struct FloonId(pub String);

/// What the user does in others' floons. What came of it shows in
/// [`Visits`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "method", content = "params")]
pub enum VisitRequest {
    /// Asks to join the session of `link`, going by `name`, in place of a
    /// join under way.
    #[serde(rename = "visit.join")]
    Join { link: String, name: String },
    /// Cancels the join under way, or forgets why it failed.
    #[serde(rename = "visit.cancel_join")]
    CancelJoin,
    /// Pairs this computer with the floon whose pairing link is `link`: it
    /// becomes one of that floon's devices, and is given its sync key.
    #[serde(rename = "visit.pair")]
    Pair { link: String },
    /// Stops pairing, or forgets how it ended.
    #[serde(rename = "visit.close_pairing")]
    ClosePairing,
    /// Has `floon` carry out `command`, as far as it lets a guest.
    #[serde(rename = "visit.send")]
    Send { floon: FloonId, command: Box<Command> },
    /// Watches the screens of `panes` of `floon`, and of no others.
    #[serde(rename = "visit.watch_screens")]
    WatchScreens { floon: FloonId, panes: Vec<PaneId> },
}

/// The floons the user is a guest of, and joining or pairing with one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Visits {
    /// Whether this floon joins others: of several windows on a computer,
    /// only the first does. Without, the rest is empty.
    pub served: bool,
    /// The name the user last went by.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub me: Option<String>,
    /// The floons joined, in the order joined.
    pub floons: Vec<VisitedFloon>,
    /// A join under way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joining: Option<Joining>,
    /// This computer pairing with another floon, or how that ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pairing: Option<Pairing>,
    /// What happened that the user should hear of, latest last.
    pub notices: Vec<Notice>,
}

/// An owner's floon the user joined.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct VisitedFloon {
    pub id: FloonId,
    /// Its computer's name.
    pub name: String,
    pub online: bool,
    /// The sessions it shares with the user.
    pub sessions: Arc<Vec<SharedSession>>,
    /// Its web apps shared with the user, on this computer.
    pub web_apps: Vec<WebAppHere>,
}

impl VisitedFloon {
    /// Where `session`'s web app opens here, if it is shared.
    #[must_use]
    pub fn web_app(&self, session: &SharedSession) -> Option<&str> {
        let project = session.web_app.as_ref()?.project;
        let here = self.web_apps.iter().find(|web_app| web_app.project == project)?;
        Some(&here.address)
    }
}

/// A web app shared with the user, served on this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct WebAppHere {
    pub project: ProjectId,
    /// Where a browser here opens it, e.g. `http://127.0.0.1:41234/admin`.
    pub address: String,
}

/// Where a join is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum Joining {
    Connecting,
    /// The owner is asked; the code both screens show.
    Asking {
        code: String,
    },
    /// It did not work.
    Failed {
        why: String,
    },
}

/// Where pairing this computer with another floon is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum Pairing {
    Connecting,
    /// The other floon's owner is asked; the code both screens show.
    Asking {
        code: String,
    },
    /// Paired with the floon of the computer named: its sessions sync
    /// here.
    Paired {
        floon: String,
    },
    /// It did not work.
    Failed {
        why: String,
    },
}

/// Something to tell the user once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Notice {
    /// Counts up, so that an interface tells only the new ones.
    pub number: u64,
    pub text: String,
}

#[test]
fn requests_travel_as_json_inside_a_command() {
    let floon = FloonId("a-key".into());
    let pane = PaneId::new();
    for request in [
        VisitRequest::Join { link: "l".into(), name: "Ana".into() },
        VisitRequest::CancelJoin,
        VisitRequest::Pair { link: "l".into() },
        VisitRequest::ClosePairing,
        VisitRequest::Send {
            floon: floon.clone(),
            command: Box::new(Command::AskToWrite { pane }),
        },
        VisitRequest::WatchScreens { floon, panes: vec![pane] },
    ] {
        let command = Command::Visit(request);
        let json = serde_json::to_string(&command).unwrap();
        assert_eq!(serde_json::from_str::<Command>(&json).unwrap(), command, "{json}");
    }
}
