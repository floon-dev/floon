//! What runs in the terminals, as the engine observes it.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};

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
    /// What it asks, while it asks something floon can read from its
    /// screen: a permission, a choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<Question>,
}

/// What an agent asks the user, with the answers to choose from: what an
/// app shows as a card with a button for each.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Question {
    /// Names the question while it is asked. An answer names it, so that
    /// it never lands on a question asked since.
    pub id: String,
    /// The question, e.g. `Do you want to proceed?`.
    pub text: String,
    /// What it is about, as the agent shows it above the question: a
    /// command, a file, an explanation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// The answers, in the agent's order.
    pub options: Vec<String>,
    /// What it is about in a word or two, e.g. `Color`, where the agent
    /// says. Added in revision 9.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<String>,
    /// What each answer means, where the agent says it: one for each of
    /// `options`, empty where it says nothing of one; none at all where it
    /// says nothing of any. Added in revision 9.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub descriptions: Vec<String>,
    /// Several answers may be chosen together, given with
    /// [`Command::Answer`](crate::Command)'s `chosen`. Added in revision 9.
    #[serde(default, skip_serializing_if = "is_false")]
    pub several: bool,
    /// The user may write an answer of their own, given with
    /// [`Command::Answer`](crate::Command)'s `own_answer`. Added in
    /// revision 9.
    #[serde(default, skip_serializing_if = "is_false")]
    pub own_answer: bool,
    /// Where the agent asks several questions together: which this is,
    /// and how many. They are asked one after the other, each once the
    /// one before is answered. Added in revision 9.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<QuestionPart>,
}

/// Where a question is among several asked together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct QuestionPart {
    /// Which it is, from 1.
    pub number: usize,
    /// How many are asked together.
    pub count: usize,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde passes a reference
fn is_false(value: &bool) -> bool {
    !*value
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
    /// Where projects' folders lead that are links, or are in one. Added
    /// in revision 19.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub links: HashMap<ProjectId, PathBuf>,
}

impl Activity {
    /// Only what runs in `panes`.
    #[must_use]
    pub fn only(&self, panes: &HashSet<PaneId>) -> Self {
        let panes = self.panes.iter().filter(|(pane, _)| panes.contains(pane));
        let panes = panes.map(|(pane, activity)| (*pane, activity.clone())).collect();
        Self { panes, ..Self::default() }
    }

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
