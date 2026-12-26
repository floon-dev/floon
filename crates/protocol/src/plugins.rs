//! Plugins: programs beside floon that add to it, as clients with just the
//! rights the user allowed. What an interface asks about them, and all it
//! shows of them.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::Right;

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

/// What the user does about their plugins. What comes of it shows in
/// [`Plugins`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "method", content = "params")]
pub enum PluginRequest {
    /// Adds a plugin. It runs once it is allowed what it asks for.
    #[serde(rename = "plugin.add")]
    Add { source: PluginSource },
    /// Allows a plugin what it asks for: `access`, as it was shown to the
    /// user. Refused if it asks for something else by now.
    #[serde(rename = "plugin.allow")]
    Allow { plugin: PluginId, access: PluginAccess },
    /// Turns a plugin on or off.
    #[serde(rename = "plugin.enable")]
    Enable { plugin: PluginId, enabled: bool },
    /// Starts a plugin again, also one that failed.
    #[serde(rename = "plugin.restart")]
    Restart { plugin: PluginId },
    /// Removes a plugin and what it kept. The folder of one used in place
    /// stays as it is.
    #[serde(rename = "plugin.remove")]
    Remove { plugin: PluginId },
}

/// Where a plugin comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PluginSource {
    /// A folder on floon's computer, used in place: the plugin starts again
    /// when its files change.
    Folder(PathBuf),
}

/// What a plugin may do, beside its own folder and what it keeps.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginAccess {
    /// What it may do in floon.
    pub rights: Vec<Right>,
    /// The hosts it may reach, e.g. `api.github.com` or `*.example.com`.
    pub net: Vec<String>,
    /// Files and folders it may read.
    pub read: Vec<PathBuf>,
    /// Files and folders it may read and change.
    pub write: Vec<PathBuf>,
    /// Its program is held to none of this: it may do all the user may, as
    /// it asks to, or as this computer cannot limit it.
    pub unlimited: bool,
}

/// The user's plugins, and how they are.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Plugins {
    /// Whether this floon runs plugins: of several windows on a computer,
    /// only the first does. Without, the rest is empty.
    pub served: bool,
    /// Why this computer cannot limit what a plugin's program does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cannot_limit: Option<String>,
    /// By name.
    pub plugins: Vec<Plugin>,
}

/// A plugin the user added.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Plugin {
    pub id: PluginId,
    pub about: PluginAbout,
    pub source: PluginSource,
    /// What it asks for.
    pub access: PluginAccess,
    /// Whether that lets it do all the user may, if only in a roundabout
    /// way: an agent it may prompt runs as the user.
    pub full_access: bool,
    /// Whether the user turned it on.
    pub enabled: bool,
    pub state: PluginState,
}

/// What a plugin says of itself, for a list or a page about it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginAbout {
    pub name: String,
    /// In one sentence.
    pub description: String,
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// As an SPDX identifier, e.g. `MIT`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    /// Its website.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    /// Where its code is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<PluginCategory>,
    /// Its logo, a file in its folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<PathBuf>,
    /// Pictures of it, files in its folder; the first stands for it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<PathBuf>,
}

/// What a plugin is for, to find it by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PluginCategory {
    Agents,
    Appearance,
    Databases,
    Files,
    Git,
    Notifications,
    Productivity,
    Services,
    Testing,
    Other,
}

/// How a plugin is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", tag = "is")]
pub enum PluginState {
    /// Turned off by the user.
    Off,
    /// It asks for more than the user allowed so far.
    Asks,
    /// floon fetches what it needs to run.
    Preparing,
    Starting,
    Running,
    /// Its program ended by itself, without an error.
    Ended,
    /// It does not run; the message says why, for people. floon tries again
    /// once its files change, or when asked to.
    Failed {
        message: String,
    },
}

/// What was added.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginAdded {
    pub plugin: PluginId,
}

#[test]
fn requests_travel_as_json_inside_a_command() {
    let plugin = PluginId("ci-status".into());
    let access = PluginAccess { rights: vec![Right::AgentsRead], ..PluginAccess::default() };
    for request in [
        PluginRequest::Add { source: PluginSource::Folder("/tmp/ci".into()) },
        PluginRequest::Allow { plugin: plugin.clone(), access },
        PluginRequest::Enable { plugin: plugin.clone(), enabled: false },
        PluginRequest::Restart { plugin: plugin.clone() },
        PluginRequest::Remove { plugin },
    ] {
        let command = crate::Command::Plugin(request);
        let json = serde_json::to_string(&command).unwrap();
        assert_eq!(serde_json::from_str::<crate::Command>(&json).unwrap(), command, "{json}");
    }
}
