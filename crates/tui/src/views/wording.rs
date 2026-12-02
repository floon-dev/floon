//! How the interface words what the engine reports.

use model::PaneId;
use protocol::{Snapshot, Status};

/// A few words for a status, lowercase: "needs you".
#[must_use]
pub fn status_text(status: Status) -> &'static str {
    match status {
        Status::Idle => "idle",
        Status::Ready => "ready",
        Status::Running => "running",
        Status::Working => "working",
        Status::NeedsInput => "needs you",
    }
}

/// Where a pane is, for lists across projects: "project · 2", its tab's
/// number.
#[must_use]
pub fn pane_place(state: &Snapshot<'_>, pane: PaneId) -> Option<String> {
    let (project, tab, _) = state.workspace.find_pane(pane)?;
    Some(format!("{} · {}", project.name, project.tab_number(tab.id)?))
}
