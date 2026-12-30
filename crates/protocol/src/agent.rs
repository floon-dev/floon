//! Coding agents, and the sessions they saved.

use std::{collections::HashMap, path::PathBuf};

use model::ProjectId;
use serde::{Deserialize, Serialize};

pub use model::AgentKind;

/// What a new tab or pane runs in its shell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum Launch {
    /// A new session of an agent, which starts with `prompt` if given.
    Agent {
        agent: AgentKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prompt: Option<String>,
    },
    /// Continues a session of [`AgentSessions`].
    Resume { agent: AgentKind, id: String },
    /// Opens `file` in `editor`, a shell command such as `nano` or
    /// `micro -ruler false`; the pane closes when the editor quits.
    Edit { editor: String, file: PathBuf },
    /// Runs `command` in the user's shell, e.g. `npm run dev`. With
    /// `exec lazygit` the pane closes when that quits.
    Run {
        command: String,
        /// What the pane is called; without it, by what runs.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Gives it all the room there is, e.g. for a game: the sidebars
        /// are folded while its tab shows, and as before beside any other
        /// and once the pane closes. The user can open them all the same.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        wide: bool,
    },
}

/// A session an agent saved, which can be continued.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AgentSession {
    pub agent: AgentKind,
    /// The agent's own id of the session.
    pub id: String,
    /// The agent's title for it, or else its first prompt.
    pub title: String,
    /// Folder it runs in.
    pub cwd: PathBuf,
    /// Git branch it last worked on, if the agent records it.
    pub branch: Option<String>,
    /// Last change, in seconds since the Unix epoch.
    pub updated: u64,
    /// Size of the agent's record of it, in bytes: how long it ran.
    #[serde(default)]
    pub size: u64,
}

/// Saved agent sessions by project, and the agents that can start new ones.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AgentSessions {
    /// Agents the engine can start that are installed.
    pub installed: Vec<AgentKind>,
    /// Sessions in each project's folder, most recent first; those open in
    /// a pane included, see [`AgentActivity::session`].
    pub projects: HashMap<ProjectId, Vec<AgentSession>>,
}

impl AgentSessions {
    /// The sessions of `project`, most recent first.
    #[must_use]
    pub fn of(&self, project: ProjectId) -> &[AgentSession] {
        self.projects.get(&project).map_or(&[], Vec::as_slice)
    }

    /// Session `id` of `agent` in `project`.
    #[must_use]
    pub fn find(&self, project: ProjectId, agent: AgentKind, id: &str) -> Option<&AgentSession> {
        self.of(project).iter().find(|session| session.agent == agent && session.id == id)
    }
}

/// The models an agent offers in a session, and the one it uses: what
/// `agent.models` answers.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AgentModels {
    /// All the agent offers to this user, in its order.
    pub models: Vec<ModelChoice>,
    /// The model and effort the session uses, where floon can tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<ModelInUse>,
}

/// A model an agent offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ModelChoice {
    /// Names it in `agent.set_model`.
    pub id: String,
    /// What people call it, e.g. `Opus 5.6`.
    pub name: String,
    /// The efforts it takes, from the least; none where it takes no
    /// choice of effort.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub efforts: Vec<EffortChoice>,
    /// The family it is shown under, e.g. `Opus`, after the models before
    /// it of the same family, newest first; none where the agent offers no
    /// family of more than one model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// How hard a model thinks, as the agent offers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct EffortChoice {
    /// Names it in `agent.set_model`, e.g. `xhigh`.
    pub id: String,
    /// What people call it, e.g. `Extra high`.
    pub name: String,
}

/// The model a session uses, and its effort.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ModelInUse {
    /// A [`ModelChoice::id`].
    pub model: String,
    /// An [`EffortChoice::id`] of it, where it takes one and floon can
    /// tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}
