//! New versions of floon: looking for one, and how far that got.

use serde::{Deserialize, Serialize};

/// What the user asks about new versions. What came of it shows in
/// [`Updates`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "method", content = "params")]
pub enum UpdateRequest {
    /// Looks for a new version, and installs it. Nothing while floon
    /// looks for one already.
    #[serde(rename = "update.check")]
    Check,
}

/// What floon knows of new versions of itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Updates {
    /// How the last check went, or how far the one under way is; none
    /// before the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<UpdateProgress>,
}

impl Updates {
    /// Whether a check goes on.
    #[must_use]
    pub fn busy(&self) -> bool {
        matches!(
            self.progress,
            Some(
                UpdateProgress::Checking
                    | UpdateProgress::Downloading { .. }
                    | UpdateProgress::Installing { .. }
            )
        )
    }
}

/// How far a check for a new version got.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum UpdateProgress {
    /// Asking the release server.
    Checking,
    /// The running version is the latest.
    UpToDate,
    /// A newer release exists and is not installed: automatic installs are
    /// off, or this installation does not update itself (`why`).
    Available {
        version: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<Managed>,
    },
    /// Downloading the release; `percent` once the size is known.
    Downloading {
        version: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        percent: Option<u8>,
    },
    /// Verifying and putting the new executable in place.
    Installing { version: String },
    /// Installed; it runs from the next start.
    Installed { from: String, to: String },
    /// The check or the install failed; the next start tries again.
    Failed { installing: bool, error: String },
}

/// Why an installation does not update itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", tag = "by")]
pub enum Managed {
    /// A development build.
    Development,
    /// Disabled through the environment.
    Disabled,
    /// Installed by a package manager, which updates it.
    PackageManager { name: String },
}
