//! What the interface says of session sync: how a pane's session syncs,
//! and the versions synced elsewhere, as words.

use model::{AgentKind, PaneId};
use protocol::{SessionSync, Snapshot, SyncProgress, SyncState, SyncedVersion};

use super::ago;

/// The agent session in `pane`, if one runs there.
#[must_use]
pub fn pane_session<'a>(state: &Snapshot<'a>, pane: PaneId) -> Option<(AgentKind, &'a str)> {
    let agent = state.pane_activity(pane)?.agent.as_ref()?;
    Some((agent.kind, agent.session.as_deref()?))
}

/// How the session in `pane` syncs, if it ever did here.
#[must_use]
pub fn pane_sync<'a>(
    state: &Snapshot<'_>,
    sync: &'a SyncState,
    pane: PaneId,
) -> Option<&'a SessionSync> {
    let (agent, id) = pane_session(state, pane)?;
    sync.session(agent, id)
}

/// Whether the pane's header shows its sync: while it syncs, and while
/// a sync of it failed or went on elsewhere.
#[must_use]
pub fn shown(session: &SessionSync) -> bool {
    session.mode.is_on() || session.problem.is_some()
}

/// What hovering a session's sync mark says.
#[must_use]
pub fn status(session: &SessionSync) -> String {
    let mut text = match (&session.problem, session.progress) {
        (Some(why), _) => format!("Sync failed: {why} Click to try again."),
        (None, SyncProgress::Syncing) => "Syncing…".to_owned(),
        (None, SyncProgress::Waiting) => "Synced here, goes out soon".to_owned(),
        (None, SyncProgress::Synced) if session.mode.is_on() => "Synced".to_owned(),
        (None, SyncProgress::Synced) => "Not syncing".to_owned(),
    };
    if let Some(newer) = &session.newer {
        text = format!(
            "Newer on {}: close this terminal, then continue it from the project's sessions",
            newer.computer
        );
    }
    if session.code_not_pushed {
        text.push_str(" · Code not pushed: your other computers won't have it");
    }
    text
}

/// What a pane says of its session going on elsewhere.
#[must_use]
pub fn newer(session: &SessionSync) -> Option<String> {
    session.newer.as_ref().map(|newer| format!("Newer on {}", newer.computer))
}

/// A synced version's title, or what stands for it.
#[must_use]
pub fn title(version: &SyncedVersion) -> &str {
    version.title.as_deref().filter(|title| !title.trim().is_empty()).unwrap_or("Untitled session")
}

/// The Continue dialog's lines: the version, and what differs from this
/// checkout's code. `branch` is the branch checked out here.
#[must_use]
pub fn continue_lines(version: &SyncedVersion, branch: Option<&str>, now: u64) -> Vec<String> {
    let mut lines = vec![
        title(version).to_owned(),
        format!(
            "{} · synced from {} {}",
            version.agent.name(),
            version.computer,
            ago(now, version.at)
        ),
    ];
    if let Some(theirs) = version.branch.as_deref()
        && Some(theirs) != branch
    {
        let here = branch.map_or_else(String::new, |branch| format!(" You're on {branch}."));
        lines.push(String::new());
        lines.push(format!("It was on {theirs}.{here} Switch branches first for its code."));
    }
    if !version.pushed && version.commit.is_some() {
        lines.push(String::new());
        lines.push("Its code wasn't pushed. The code here may be behind.".to_owned());
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version() -> SyncedVersion {
        SyncedVersion {
            version: "v".into(),
            agent: AgentKind::ClaudeCode,
            session: "s".into(),
            title: Some("Fix the login".into()),
            computer: "desktop".into(),
            at: 1_000,
            turns: 4,
            branch: Some("feature/x".into()),
            commit: Some("a1b2c3".into()),
            pushed: true,
            newer: false,
        }
    }

    #[test]
    fn continue_says_what_differs_from_here() {
        let lines = continue_lines(&version(), Some("feature/x"), 1_000);
        assert_eq!(lines.len(), 2, "{lines:?}");
        let lines = continue_lines(&version(), Some("main"), 1_000);
        assert!(lines[3].contains("It was on feature/x. You're on main."), "{lines:?}");
        let unpushed = SyncedVersion { pushed: false, ..version() };
        let lines = continue_lines(&unpushed, Some("feature/x"), 1_000);
        assert!(lines[3].contains("wasn't pushed"), "{lines:?}");
    }

    #[test]
    fn a_failed_sync_says_why() {
        let session = SessionSync {
            agent: AgentKind::Codex,
            id: "s".into(),
            mode: protocol::SyncMode::Private,
            progress: SyncProgress::Waiting,
            problem: Some("The remote refused it.".into()),
            code_not_pushed: true,
            newer: None,
        };
        let text = status(&session);
        assert!(text.starts_with("Sync failed: The remote refused it. Click"), "{text}");
        assert!(text.ends_with("won't have it"), "{text}");
    }
}
