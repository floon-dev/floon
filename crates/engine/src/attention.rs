//! When an agent deserves the user's attention: it started to wait for
//! them, or it finished a turn that took a while. Worked out once, here,
//! for every interface's notifications.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use model::{PaneId, View, Workspace};
use protocol::{Activity, Attention, Status};

/// How long an agent must have worked for its finishing to be told:
/// shorter turns are left out, as a redraw alone can look like work.
pub(crate) const FINISHED_TURN: Duration = Duration::from_secs(10);

/// When each agent that works now started.
#[derive(Debug, Default)]
pub(crate) struct Tracker {
    since: HashMap<PaneId, Instant>,
}

impl Tracker {
    /// What changed from `before` to `after` that is worth telling.
    pub(crate) fn between(
        &mut self,
        before: &Activity,
        after: &Activity,
        now: Instant,
    ) -> Vec<(PaneId, Attention)> {
        let status = |activity: &Activity, pane| Status::of(activity.pane(pane));
        let mut told = Vec::new();
        for &pane in after.panes.keys() {
            if status(after, pane) == Status::NeedsInput
                && status(before, pane) != Status::NeedsInput
            {
                told.push((pane, Attention::NeedsYou));
            }
        }
        self.since.retain(|&pane, started| {
            let working = status(after, pane) == Status::Working;
            if !working
                && status(after, pane) == Status::Ready
                && now.duration_since(*started) >= FINISHED_TURN
            {
                told.push((pane, Attention::Done));
            }
            working
        });
        for &pane in after.panes.keys() {
            if status(after, pane) == Status::Working {
                self.since.entry(pane).or_insert(now);
            }
        }
        told
    }
}

/// What of `told` a client with `view` is told: what happens in the
/// projects it shows.
pub(crate) fn shown(
    workspace: &Workspace,
    view: &View,
    told: &[(PaneId, Attention)],
) -> Vec<(PaneId, Attention)> {
    told.iter()
        .copied()
        .filter(|(pane, _)| {
            workspace.find_pane(*pane).is_some_and(|(project, _, _)| view.shows(workspace, project))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use protocol::{AgentActivity, AgentKind, AgentState, PaneActivity};

    use super::*;

    fn activity(states: &[(PaneId, AgentState)]) -> Activity {
        let panes = states
            .iter()
            .map(|&(pane, state)| {
                let agent = AgentActivity {
                    kind: AgentKind::ClaudeCode,
                    state,
                    session: None,
                    question: None,
                };
                (pane, PaneActivity { agent: Some(agent), ..PaneActivity::default() })
            })
            .collect();
        Activity { panes, ..Activity::default() }
    }

    #[test]
    fn waiting_is_told_once_and_long_turns_when_they_end() {
        let (long, short) = (PaneId::new(), PaneId::new());
        let mut tracker = Tracker::default();
        let start = Instant::now();
        let idle = activity(&[(long, AgentState::Idle), (short, AgentState::Idle)]);
        let working = activity(&[(long, AgentState::Working), (short, AgentState::Idle)]);
        assert_eq!(tracker.between(&idle, &working, start), []);
        let both = activity(&[(long, AgentState::Working), (short, AgentState::Working)]);
        let later = start + FINISHED_TURN;
        assert_eq!(tracker.between(&working, &both, later), []);
        // The long turn is told; the one that began late is too short.
        let done = activity(&[(long, AgentState::Idle), (short, AgentState::Idle)]);
        assert_eq!(tracker.between(&both, &done, later), [(long, Attention::Done)]);

        let asking = activity(&[(long, AgentState::NeedsInput), (short, AgentState::Idle)]);
        assert_eq!(tracker.between(&done, &asking, later), [(long, Attention::NeedsYou)]);
        // Still asking: not told again.
        assert_eq!(tracker.between(&asking, &asking, later), []);
    }

    #[test]
    fn hidden_projects_tell_nothing() {
        let mut workspace = Workspace::default();
        let visible = workspace.add_project(None, "/a".into());
        let hidden = workspace.add_project(None, "/b".into());
        workspace.set_project_hideable(hidden, true).unwrap();
        let pane_of = |project| workspace.project(project).unwrap().tabs[0].first_pane().unwrap();
        let told = [(pane_of(visible), Attention::NeedsYou), (pane_of(hidden), Attention::Done)];
        let mut view = View::default();
        assert_eq!(shown(&workspace, &view, &told), told);
        view.set_hiding(true);
        assert_eq!(shown(&workspace, &view, &told), told[..1]);
    }
}
