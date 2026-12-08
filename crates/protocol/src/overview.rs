//! What a user interface shows, worked out by floon: for interfaces in
//! other languages, which cannot ask a [`Snapshot`](crate::Snapshot).

use std::collections::BTreeMap;

use model::{PaneId, ProjectId, TabId};
use serde::{Deserialize, Serialize};

use crate::Status;

/// What the receiver shows, from its view of the workspace.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Overview {
    /// Every pane's status and label.
    pub panes: BTreeMap<PaneId, Summary>,
    /// Every tab's: its most urgent pane's status, and its label.
    pub tabs: BTreeMap<TabId, Summary>,
    /// The agents waiting for the user, in the projects shown, in the
    /// workspace's order.
    pub waiting: Vec<PaneId>,
    /// The agents working, in the projects shown.
    pub working: Vec<PaneId>,
    /// The projects shown, in their order; the others are hidden.
    pub projects: Vec<ProjectId>,
    /// How many projects are hidden.
    pub hidden: usize,
}

/// What a pane or tab shows of itself: how it is doing, and its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Summary {
    pub status: Status,
    /// What it is called: the name the user gave, else what runs in it.
    pub label: String,
}

impl Summary {
    #[must_use]
    pub fn new(status: Status, label: String) -> Self {
        Self { status, label }
    }
}
