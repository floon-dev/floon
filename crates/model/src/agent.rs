//! Coding agents, as far as the workspace remembers them: which agent's
//! session runs in a pane, to continue it when floon starts again.

use serde::{Deserialize, Serialize};

/// A coding agent floon supports: it recognises its process, starts it,
/// tells its state and continues its sessions. Antigravity (Antigravity
/// CLI, `agy`) took the place of Gemini CLI in revision 5, when the agents
/// floon only recognised were left out.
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
    Antigravity,
    OpenCode,
}

impl AgentKind {
    /// Every agent floon knows.
    pub const ALL: [Self; 4] = [Self::ClaudeCode, Self::Codex, Self::Antigravity, Self::OpenCode];

    /// Product name for display.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::Antigravity => "Antigravity",
            Self::OpenCode => "OpenCode",
        }
    }
}

/// An agent's session, by its id.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SessionRef {
    pub agent: AgentKind,
    pub id: String,
}
