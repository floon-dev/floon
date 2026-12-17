//! Sharing a session with people: the invites and what waits for the
//! owner, as the owner's clients see them; the sessions shared, as a
//! guest's do.

use std::time::Duration;

use model::{PaneId, PersonId, ProjectColor, ProjectId};
use serde::{Deserialize, Serialize};

use crate::Status;

/// How long an invite can be used, to pair a device or to join a
/// session, from when it was opened or kept open longer.
pub const INVITE_FOR: Duration = Duration::from_secs(5 * 60);

/// Invites to join sessions open at once at most: as many as the relay
/// keeps of a floon, but one, which stays free for pairing a device.
pub const MOST_INVITES: usize = 3;

/// Names an invite while it is open.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
)]
#[serde(transparent)]
pub struct InviteId(pub u64);

/// Names what waits for the owner while it waits.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
)]
#[serde(transparent)]
pub struct AskId(pub u64);

/// An open invite to join a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Invite {
    pub id: InviteId,
    pub pane: PaneId,
    /// When it expires, in seconds since 1970.
    pub until: u64,
    /// What to open on the guest's phone or floon, once floon made it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

/// What waits for the owner's answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Ask {
    pub id: AskId,
    pub pane: PaneId,
    #[serde(flatten)]
    pub kind: AskKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum AskKind {
    /// Someone opened an invite and asks to join.
    Join {
        /// As they named themselves.
        name: String,
        /// Their device, e.g. `Pixel 9`.
        device: String,
        /// `android`, `ios`, `linux`, …
        platform: String,
        /// Shown on both screens: allow only if they match.
        code: String,
        /// The person, when their device joined a session before.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        person: Option<PersonId>,
    },
    /// A guest asks to write.
    Write { person: PersonId },
}

/// Who is connected, of the people sessions are shared with.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Presence {
    pub online: Vec<PersonId>,
}

/// A session shared with the receiver, a guest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SharedSession {
    pub pane: PaneId,
    /// What it is called, as the owner sees it.
    pub label: String,
    pub status: Status,
    /// The project it belongs to.
    pub project: String,
    pub color: ProjectColor,
    /// Everyone in it besides the owner, the receiver among them.
    pub guests: Vec<SharedGuest>,
    /// Whether the receiver may write.
    pub writes: bool,
    /// Whether the receiver asked to write and waits.
    pub asked: bool,
    /// No agent runs in it now, e.g. while the owner's floon starts and
    /// resumes it: nothing of it reaches the receiver, neither its screen
    /// nor its conversation, and nothing they send reaches it, until one
    /// runs again. Added in revision 13.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waiting_for_agent: bool,
    /// The project's web app, while the owner shares it and it is on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web_app: Option<SharedWebApp>,
}

/// A project's web app, shared with the guests of one of its sessions:
/// they open it through the owner's floon, as the owner's devices do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SharedWebApp {
    /// The project, which a stream of the tunnel names.
    pub project: ProjectId,
    /// Where it opens, e.g. `http://shop.localhost/admin`.
    pub address: String,
    /// The further servers its pages load from, e.g.
    /// `http://localhost:5173`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<String>,
}

/// A guest, as the other guests see them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SharedGuest {
    pub person: PersonId,
    pub name: String,
    pub writes: bool,
    pub online: bool,
    /// The receiver.
    pub you: bool,
}

/// Why a guest is no longer in a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Unshare {
    /// The owner took them out.
    Removed,
    /// The owner stopped sharing it, or closed it.
    Ended,
    /// They left.
    Left,
}
