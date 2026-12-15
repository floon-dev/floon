//! What can go wrong restoring a session.

/// Why a sync could not be restored.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Written by a newer floon.
    #[error("this session was synced by a newer floon (format {0}); update floon to continue it")]
    Format(u32),
    /// Not sealed with this sync key, or changed since: never trusted.
    #[error("{0} could not be opened: another sync key, or changed on the way")]
    Sealed(String),
    /// Missing from the store.
    #[error("{0} is missing")]
    Missing(String),
    /// Opened, but not as floon writes it.
    #[error("{0} is not as floon writes it")]
    Malformed(String),
}
