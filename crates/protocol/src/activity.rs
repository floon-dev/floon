//! What runs in the terminals, as the engine observes it.

use std::collections::{HashMap, HashSet};

use model::{PaneId, ProjectId};
use serde::{Deserialize, Serialize};

use crate::AgentKind;

/// What an agent is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    /// Quiet: done with its turn, nothing asked.
    Idle,
    /// Producing output on its own.
    Working,
    /// Asking the user something, e.g. a permission or a choice.
    NeedsInput,
}

/// An agent running in a pane.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AgentActivity {
    pub kind: AgentKind,
    pub state: AgentState,
    /// Id of the session it works on, where known: from its command line,
    /// or the session in its folder that changed since it started.
    pub session: Option<String>,
}

/// What the program in a pane is doing.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PaneActivity {
    /// Name of the foreground program, e.g. `bash` or `claude`.
    pub program: String,
    /// A program other than the shell runs in the foreground.
    pub busy: bool,
    /// The foreground program is a coding agent.
    pub agent: Option<AgentActivity>,
    /// Git branch of the pane's folder.
    pub branch: Option<String>,
}

/// Activity of all panes and projects.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Activity {
    pub panes: HashMap<PaneId, PaneActivity>,
    /// Git branch of each project's root folder.
    pub branches: HashMap<ProjectId, String>,
    /// Projects whose folder does not exist, e.g. as it was renamed or
    /// moved: their terminals start in the home folder.
    #[serde(default, skip_serializing_if = "HashSet::is_empty")]
    pub missing: HashSet<ProjectId>,
}

impl Activity {
    #[must_use]
    pub fn pane(&self, pane: PaneId) -> Option<&PaneActivity> {
        self.panes.get(&pane)
    }

    /// The pane whose agent works on session `id` of `agent`.
    #[must_use]
    pub fn pane_with_session(&self, agent: AgentKind, id: &str) -> Option<PaneId> {
        self.panes.iter().find_map(|(pane, activity)| {
            activity
                .agent
                .as_ref()
                .filter(|a| a.kind == agent && a.session.as_deref() == Some(id))
                .map(|_| *pane)
        })
    }
}
