//! What plugins show, as far as it has a place in the workspace.

use serde::{Deserialize, Serialize};

/// Names a plugin, as its manifest does, e.g. `ci-status`.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(transparent)]
pub struct PluginId(pub String);

impl std::fmt::Display for PluginId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Names something a plugin shows: a panel or a page.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct PluginView {
    pub plugin: PluginId,
    /// Its id within the plugin.
    pub view: String,
}

/// A plugin's page, shown in a tab in place of terminals. Only clients that
/// may show plugins are sent such tabs.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginPage {
    #[serde(flatten)]
    pub view: PluginView,
    /// What the page is called, to name its tab also while the plugin does
    /// not run.
    pub title: String,
}
