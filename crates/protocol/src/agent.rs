//! Coding agents, and the sessions they saved.

use std::{collections::HashMap, path::PathBuf};

use model::ProjectId;
use serde::{Deserialize, Serialize};

/// A coding agent the engine recognises by its process.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum AgentKind {
    ClaudeCode,
    Codex,
    Gemini,
    OpenCode,
    Aider,
    CursorAgent,
    Amp,
    Copilot,
}

impl AgentKind {
    /// Every agent floon knows.
    pub const ALL: [Self; 8] = [
        Self::ClaudeCode,
        Self::Codex,
        Self::Gemini,
        Self::OpenCode,
        Self::Aider,
        Self::CursorAgent,
        Self::Amp,
        Self::Copilot,
    ];

    /// Product name for display.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::Gemini => "Gemini CLI",
            Self::OpenCode => "OpenCode",
            Self::Aider => "Aider",
            Self::CursorAgent => "Cursor Agent",
            Self::Amp => "Amp",
            Self::Copilot => "Copilot",
        }
    }
}

/// What a new tab or pane runs in its shell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum Launch {
    /// A new session of an agent.
    Agent { agent: AgentKind },
    /// Continues a session of [`AgentSessions`].
    Resume { agent: AgentKind, id: String },
    /// Opens `file` in `editor`, a shell command such as `nano` or
    /// `micro -ruler false`; the pane closes when the editor quits.
    Edit { editor: String, file: PathBuf },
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
