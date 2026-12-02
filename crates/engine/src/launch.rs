//! Tabs that start an agent or continue one of its sessions.
//!
//! The agent's command is typed into the tab's new shell once the shell
//! drew its first output, its prompt, so it reads like typed by hand, and
//! the shell stays when the agent quits.

use std::path::PathBuf;

use model::{PaneId, ProjectId};
use protocol::{Event, Launch};
use term::{KeyCode, KeyInput, Modifiers};

use crate::{Engine, agents};

impl Engine {
    /// Opens a tab that starts an agent or continues a session; a session
    /// open in a pane already is focused there instead.
    pub(crate) fn launch(&mut self, project: ProjectId, launch: &Launch, cwd: Option<PathBuf>) {
        let (mut workspace, mut view) = self.model();
        if let Launch::Resume { agent, id } = launch
            && let Some(pane) = self.activity.pane_with_session(*agent, id)
            && view.reveal_pane(&workspace, pane).is_ok()
        {
            return self.replace(workspace, view);
        }
        let Some(command) = agents::command(launch) else {
            self.emit(Event::Error { message: "This session cannot be continued".into() });
            return;
        };
        // A session continues in its own folder, which may be below the root.
        let cwd = match launch {
            Launch::Resume { agent, id } => {
                self.agent_sessions.find(project, *agent, id).map(|session| session.cwd.clone())
            }
            Launch::Agent { .. } => cwd,
        };
        let added = workspace
            .add_tab(project, cwd)
            .and_then(|tab| view.reveal_tab(&workspace, tab).map(|()| tab));
        let tab = match added {
            Ok(tab) => tab,
            Err(err) => return self.emit(Event::Error { message: err.to_string() }),
        };
        let pane = workspace.find_tab(tab).map(|(_, tab)| tab.first_pane());
        self.replace(workspace, view);
        if let Some(pane) = pane {
            self.launches.insert(pane, command);
        }
    }

    /// Types the command waiting for `pane`'s shell, which just drew its
    /// first output.
    pub(crate) fn type_launch(&mut self, pane: PaneId) {
        let Some(command) = self.launches.remove(&pane) else { return };
        let Some(terminal) = self.terminals.get(pane) else { return };
        // Enter apart: within a paste, shells take it as text.
        let enter = KeyInput::new(KeyCode::Enter, Modifiers::empty());
        if let Err(err) = terminal.paste(command).and_then(|()| terminal.send_key(enter)) {
            tracing::warn!(%err, "could not start the agent");
        }
    }
}
