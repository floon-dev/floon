//! What can go wrong when syncing. Said in words only where an interface
//! shows it, or a record keeps it for one.

use std::io;

/// Why a sync, a list or a continue failed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SyncError {
    #[error("This project has no remote to sync its sessions to.")]
    NoRemote,
    #[error("This session doesn't sync.")]
    NotSynced,
    #[error("Could not read the sync key: {0}")]
    Key(io::Error),
    #[error("Could not read this computer's id: {0}")]
    ComputerId(io::Error),
    #[error("Could not read the session: {0}")]
    Export(io::Error),
    #[error("Could not restore the session: {0}")]
    Import(io::Error),
    #[error("Could not keep what was synced: {0}")]
    Records(io::Error),
    /// floon's local copy of the remote, or the remote, failed.
    #[error("{0}")]
    Copy(String),
    #[error("A sync could not be read: {0}")]
    Format(#[from] sync::Error),
    #[error("This project's sessions aren't listed yet.")]
    NotListed,
    #[error("This version isn't on the remote any more.")]
    Gone,
    #[error("The session went on meanwhile: list it again.")]
    WentOn,
    #[error("This computer's turns of this session aren't synced yet.")]
    NotPushedYet,
    #[error("An agent floon doesn't know: {0}")]
    UnknownAgent(String),
    #[error("A file of the session under an odd name.")]
    OddName,
    #[error("The sync has no manifest.")]
    NoManifest,
    /// The worker stopped before the job finished, as when it panicked.
    #[error("Could not finish: try again.")]
    Unfinished,
}

/// The local copy says what went wrong in words of its own.
impl From<String> for SyncError {
    fn from(why: String) -> Self {
        Self::Copy(why)
    }
}

impl From<&str> for SyncError {
    fn from(why: &str) -> Self {
        Self::Copy(why.to_owned())
    }
}
