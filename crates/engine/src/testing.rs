//! For tests of floon's parts: a stand-in for an agent, as only agent
//! sessions are shared. Built with the `testing` feature only.

use std::{os::unix::fs::PermissionsExt, path::Path, time::Duration};

use model::PaneId;
use protocol::{Command, Event, PaneInput};
use term::{KeyCode, KeyInput, Modifiers};

use crate::{Client, Connection};

/// What the stand-in reads to end.
pub const AGENT_ENDS: &str = "bye";

/// Runs a stand-in for Claude Code in `pane`: a copy of `bash` named
/// `claude` in `dir`, which floon takes for the agent, reading lines until
/// [`AGENT_ENDS`]. A copy of the shell, not a script: macOS names a
/// script's process after its interpreter. Returns once floon sees the
/// agent there; `owner`'s other events until then are passed over.
///
/// # Panics
///
/// If the copy can't be made, or floon doesn't see it within 10 s.
pub async fn start_agent(owner: &mut Client, dir: &Path, pane: PaneId) {
    let agent = dir.join("agent").join("claude");
    if !agent.exists() {
        std::fs::create_dir_all(agent.parent().expect("in a folder")).expect("folder made");
        std::fs::copy("/bin/bash", &agent).expect("bash copied");
        std::fs::set_permissions(&agent, std::fs::Permissions::from_mode(0o755))
            .expect("copy made runnable");
    }
    let reads = format!("while read -r line; do [ \"$line\" = {AGENT_ENDS} ] && exit; done");
    type_line(&owner.connection, pane, &format!("{} -c '{reads}'", agent.display()));
    agent_in(owner, pane, true).await;
}

/// Ends the stand-in in `pane`, and waits until floon sees it ended.
///
/// # Panics
///
/// If floon doesn't see it end within 10 s.
pub async fn end_agent(owner: &mut Client, pane: PaneId) {
    type_line(&owner.connection, pane, AGENT_ENDS);
    agent_in(owner, pane, false).await;
}

/// Types `text` into `pane`, then Enter.
pub fn type_line(engine: &Connection, pane: PaneId, text: &str) {
    for c in text.chars() {
        let key = KeyInput::new(KeyCode::Char(c), Modifiers::empty());
        engine.send(Command::Pane { pane, input: PaneInput::Key(key) });
    }
    let enter = KeyInput::new(KeyCode::Enter, Modifiers::empty());
    engine.send(Command::Pane { pane, input: PaneInput::Key(enter) });
}

/// Waits until floon sees an agent in `pane`, or, not `running`, none.
async fn agent_in(owner: &mut Client, pane: PaneId, running: bool) {
    let seen = async {
        loop {
            let event = owner.events.recv().await.expect("engine running");
            if let Event::Activity { activity } = event
                && activity.pane(pane).is_some_and(|p| p.agent.is_some() == running)
            {
                return;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(10), seen).await.expect("the agent seen");
}
