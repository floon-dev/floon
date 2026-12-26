//! How an agent session syncs (see `docs/design/sync.md`).

use serde::{Deserialize, Serialize};

/// Whether a session syncs, and to whom: off, or to the person's own
/// computers. Team sync adds a mode of its own.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum SyncMode {
    /// It doesn't sync; what was synced stays.
    #[default]
    Off,
    /// To the person's own computers, sealed with their sync key.
    Private,
}

impl SyncMode {
    /// Whether it syncs at all.
    #[must_use]
    pub fn is_on(self) -> bool {
        self != Self::Off
    }
}
