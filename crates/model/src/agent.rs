//! Coding agents, as far as the workspace remembers them: which agent's
//! session runs in a pane, to continue it when floon starts again.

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
    /// Antigravity CLI (`agy`), in place of Gemini CLI. Added in revision 5.
    Antigravity,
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
        Self::Antigravity,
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
            Self::Antigravity => "Antigravity CLI",
            Self::OpenCode => "OpenCode",
            Self::Aider => "Aider",
            Self::CursorAgent => "Cursor Agent",
            Self::Amp => "Amp",
            Self::Copilot => "Copilot",
        }
    }
}

/// An agent's session, by its id.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SessionRef {
    pub agent: AgentKind,
    pub id: String,
}
