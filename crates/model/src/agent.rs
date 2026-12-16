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
    /// Its id, as the protocol and synced versions name it, e.g.
    /// `claude_code`.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude_code",
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
            Self::OpenCode => "open_code",
        }
    }

    /// The agent of the id `id`, if floon knows it.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|agent| agent.id() == id)
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_the_names_on_the_wire() {
        for agent in AgentKind::ALL {
            assert_eq!(serde_json::to_value(agent).unwrap(), agent.id());
            assert_eq!(AgentKind::from_id(agent.id()), Some(agent));
        }
        assert_eq!(AgentKind::from_id("gemini"), None);
    }
}
