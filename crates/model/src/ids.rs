//! Stable identifiers. ULIDs are unique across machines, which keeps merging
//! state from several computers possible later.

use serde::{Deserialize, Serialize};
use ulid::Ulid;

macro_rules! id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema)]
        #[serde(transparent)]
        pub struct $name(#[schemars(with = "String")] Ulid);

        impl $name {
            /// A new, globally unique id.
            #[must_use]
            pub fn new() -> Self {
                Self(Ulid::generate())
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl std::str::FromStr for $name {
            type Err = ulid::DecodeError;

            /// Reads the id as [`Display`](std::fmt::Display) writes it.
            fn from_str(text: &str) -> Result<Self, Self::Err> {
                text.parse().map(Self)
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.0.fmt(f)
            }
        }
    };
}

id!(
    /// Identifies a project.
    ProjectId
);
id!(
    /// Identifies a tab.
    TabId
);
id!(
    /// Identifies a pane (one terminal).
    PaneId
);
id!(
    /// Identifies a person a session is shared with.
    PersonId
);
