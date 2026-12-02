//! The contract between user interfaces and the engine.
//!
//! Every user action becomes a [`Command`]; the engine answers with
//! [`Event`]s. All types are serializable so that the same protocol can later
//! run over a socket between a background server and its clients.
//!
//! A [`Snapshot`] of what the engine published answers the questions every
//! user interface asks, so that they all show the same.

mod activity;
mod agent;
mod command;
mod event;
mod files;
mod snapshot;

pub use activity::{Activity, AgentActivity, AgentState, PaneActivity};
pub use agent::{AgentKind, AgentSession, AgentSessions, Launch};
pub use command::{Command, PaneInput, ViewCommand};
pub use event::{Event, ScreenSource};
pub use files::{
    Changes, EntryKind, FileStatus, Folder, FolderEntry, GitStatus, Listings, RowKind, Tree,
    TreeRow, natural_order,
};
pub use snapshot::{Snapshot, Status};
