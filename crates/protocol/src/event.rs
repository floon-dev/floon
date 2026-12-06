//! What the engine tells user interfaces.

use std::{path::PathBuf, sync::Arc};

use model::{PaneId, View, Workspace};
use screen::Screen;
use serde::{Deserialize, Serialize};

use crate::{Activity, AgentSessions, Folder, Found, GitReply, GitStatus, Screenshot};

/// A notification from the engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum Event {
    /// The workspace or the receiver's view of it changed; carries both,
    /// complete, so that they never disagree.
    Model { workspace: Arc<Workspace>, view: Arc<View> },
    /// The screen of a pane changed; read it through a [`ScreenSource`].
    Screen { pane: PaneId },
    /// Programs in panes started or stopped.
    Activity { activity: Arc<Activity> },
    /// What a watched folder contains, first and after every change.
    Folder { path: PathBuf, folder: Arc<Folder> },
    /// What git says about the repository with the work tree `path`, one
    /// that watched folders are in; first and after every change.
    GitStatus { path: PathBuf, status: Arc<GitStatus> },
    /// The answer to [`Command::FindFiles`](crate::Command): what matches
    /// `query` in `roots`. Sent again when reading the folders finished.
    FilesFound { roots: Vec<PathBuf>, query: String, found: Arc<Found> },
    /// The answer to a [`Command::Git`](crate::Command).
    Git(GitReply),
    /// The screenshots taken since the engine was asked to watch for
    /// them, the latest first; sent after every change.
    Screenshots { screenshots: Arc<Vec<Screenshot>> },
    /// Saved agent sessions changed.
    Sessions { sessions: Arc<AgentSessions> },
    /// A command could not be carried out.
    Error { message: String },
    /// All terminals are stopped and the workspace and view are saved.
    ShutdownComplete,
}

/// Read access to the latest screen of every pane.
pub trait ScreenSource: Send + Sync {
    fn screen(&self, pane: PaneId) -> Option<Arc<Screen>>;
}
