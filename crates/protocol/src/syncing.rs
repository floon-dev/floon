//! Session sync, as an interface shows it: which sessions sync and how
//! that goes, and the versions synced to each project's remote, to
//! continue here. See `docs/design/sync.md`.

use std::collections::HashMap;

use model::{AgentKind, ProjectId, SyncMode};
use serde::{Deserialize, Serialize};

/// What syncs: sent to floon's own interface first and after every
/// change, in [`Event::Sync`](crate::Event).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SyncState {
    /// Whether this floon syncs sessions at all.
    pub available: bool,
    /// Whether this computer has a sync key: made by its first sync, or
    /// given when it was paired with another computer.
    pub has_key: bool,
    /// The sessions this computer syncs, or synced.
    pub sessions: Vec<SessionSync>,
    /// Each project's versions not open here, the latest first.
    pub projects: HashMap<ProjectId, Vec<SyncedVersion>>,
}

impl SyncState {
    /// How the session `id` of `agent` syncs, if it ever did here.
    #[must_use]
    pub fn session(&self, agent: AgentKind, id: &str) -> Option<&SessionSync> {
        self.sessions.iter().find(|session| session.agent == agent && session.id == id)
    }

    /// The versions of `project` to continue, the latest first.
    #[must_use]
    pub fn versions(&self, project: ProjectId) -> &[SyncedVersion] {
        self.projects.get(&project).map_or(&[], Vec::as_slice)
    }

    /// The version `version` of `project`.
    #[must_use]
    pub fn version(&self, project: ProjectId, version: &str) -> Option<&SyncedVersion> {
        self.versions(project).iter().find(|listed| listed.version == version)
    }
}

/// A session this computer syncs, or synced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SessionSync {
    pub agent: AgentKind,
    /// The agent's id of the session.
    pub id: String,
    /// How it syncs after each turn.
    pub mode: SyncMode,
    pub progress: SyncProgress,
    /// Why its last sync failed, until one works.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// Its code was not on the remote at its last sync: other computers
    /// don't have it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub code_not_pushed: bool,
    /// Another computer synced it since this one last had it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub newer: Option<Newer>,
}

/// Where a session's sync is.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum SyncProgress {
    /// The remote has all of it.
    #[default]
    Synced,
    /// Saved here; it goes out with the next push.
    Waiting,
    /// Being saved or pushed now.
    Syncing,
}

/// A later sync from another computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Newer {
    /// That computer's name.
    pub computer: String,
    /// When, in seconds since the Unix epoch.
    pub at: u64,
}

/// A version on the project's remote, to continue here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SyncedVersion {
    /// The version's id, for [`Command::ContinueSynced`](crate::Command).
    pub version: String,
    pub agent: AgentKind,
    /// The agent's id of the session.
    pub session: String,
    pub title: Option<String>,
    /// The computer that synced it last.
    pub computer: String,
    /// When, in seconds since the Unix epoch.
    pub at: u64,
    /// Its syncs so far.
    pub turns: u32,
    /// The code it was on: the branch and its commit, and whether the
    /// commit was on the remote.
    pub branch: Option<String>,
    pub commit: Option<String>,
    pub pushed: bool,
    /// Synced from another computer since this one last had it.
    pub newer: bool,
}
