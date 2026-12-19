//! Tabs and panes that start a program: an agent, a session of one to
//! continue, or an editor.
//!
//! The command is typed into the new shell once the shell drew its first
//! output, its prompt, so it reads like typed by hand. An agent leaves the
//! shell behind when it quits; an editor replaces it, so that its pane
//! closes with it, like a file closed in an editor.

use std::path::PathBuf;

use model::{Axis, PaneId, ProjectId, Target};
use protocol::{ErrorCode, Launch, shell};
use term::{KeyCode, KeyInput, Modifiers};

use crate::{Engine, Route, agents};

/// The shell command that carries out `launch`; `None` for an agent floon
/// cannot start, or a session id not plain enough to type into a shell.
fn command(launch: &Launch) -> Option<String> {
    match launch {
        Launch::Agent { agent } => Some(agents::start(*agent)),
        Launch::Resume { agent, id } => agents::resume(*agent, id),
        // A leading space keeps it out of the shell's history, where
        // shells are set up so, like Ubuntu's bash.
        Launch::Edit { editor, file } => {
            Some(format!(" exec {editor} {}", shell::quote(&file.to_string_lossy())))
        }
    }
}

/// What a pane that runs `launch` is called: an editor's by its file.
fn pane_name(launch: &Launch) -> Option<String> {
    match launch {
        Launch::Edit { file, .. } => Some(file.file_name()?.to_string_lossy().into_owned()),
        Launch::Agent { .. } | Launch::Resume { .. } => None,
    }
}

impl Engine {
    /// Opens a tab that runs `launch`; a session open in a pane already is
    /// focused there instead.
    pub(crate) fn launch(
        &mut self,
        route: Route,
        project: ProjectId,
        launch: &Launch,
        cwd: Option<PathBuf>,
    ) {
        let (mut workspace, mut view) = self.model(route.client);
        // Running there, or about to continue there as floon starts.
        if let Launch::Resume { agent, id } = launch
            && let Some(pane) = self.activity.pane_with_session(*agent, id).or_else(|| {
                workspace.panes().find_map(|pane| {
                    let session = pane.session.as_ref()?;
                    (session.agent == *agent && session.id == *id).then_some(pane.id)
                })
            })
            && view.reveal_pane(&workspace, pane).is_ok()
        {
            return self.replace(route, workspace, view);
        }
        let Some(command) = command(launch) else {
            let message = "This session cannot be continued".to_owned();
            return self.answer_error(route, ErrorCode::CannotStart, message);
        };
        // A session continues in its own folder, which may be below the root.
        let cwd = match launch {
            Launch::Resume { agent, id } => self
                .agent_sessions
                .find(project, *agent, id)
                .map(|session| session.cwd.clone())
                .or(cwd),
            Launch::Agent { .. } | Launch::Edit { .. } => cwd,
        };
        let added = workspace
            .add_tab(project, cwd)
            .and_then(|tab| view.reveal_tab(&workspace, tab).map(|()| tab));
        let tab = match added {
            Ok(tab) => tab,
            Err(err) => return self.answer_error(route, (&err).into(), err.to_string()),
        };
        let Some(pane) = workspace.find_tab(tab).and_then(|(_, tab)| tab.first_pane()) else {
            return;
        };
        self.start(route, workspace, view, pane, launch, command);
    }

    /// Splits `pane`; the new pane runs `launch`.
    pub(crate) fn launch_split(&mut self, route: Route, pane: PaneId, axis: Axis, launch: &Launch) {
        let Some(command) = command(launch) else {
            let message = "This cannot be started".to_owned();
            return self.answer_error(route, ErrorCode::CannotStart, message);
        };
        let (mut workspace, mut view) = self.model(route.client);
        let split = workspace
            .split_pane(pane, axis)
            .and_then(|new| view.focus_pane(&workspace, new).map(|()| new));
        match split {
            Ok(new) => self.start(route, workspace, view, new, launch, command),
            Err(err) => self.answer_error(route, (&err).into(), err.to_string()),
        }
    }

    /// Takes the workspace with the new `pane`, which is to run `launch`
    /// once its shell is ready.
    fn start(
        &mut self,
        route: Route,
        mut workspace: model::Workspace,
        view: model::View,
        pane: PaneId,
        launch: &Launch,
        command: String,
    ) {
        if let Some(name) = pane_name(launch) {
            let _ = workspace.rename(Target::Pane(pane), &name);
        }
        // Before the terminal starts: one that cannot start forgets it.
        self.launches.insert(pane, command);
        self.replace(route, workspace, view);
    }

    /// Types the command waiting for `pane`'s shell, which just drew its
    /// first output.
    pub(crate) fn type_launch(&mut self, pane: PaneId) {
        let Some(command) = self.launches.remove(&pane) else { return };
        let Some(terminal) = self.terminals.get(pane) else { return };
        // Enter apart: within a paste, shells take it as text.
        let enter = KeyInput::new(KeyCode::Enter, Modifiers::empty());
        if let Err(err) = terminal.paste(command).and_then(|()| terminal.send_key(enter)) {
            tracing::warn!(%err, "could not start the program");
        }
    }
}

#[cfg(test)]
mod tests {
    use protocol::AgentKind;

    use super::*;

    #[test]
    fn editors_replace_the_shell_and_name_their_pane() {
        let edit = Launch::Edit { editor: "nano".into(), file: "/p/it's.md".into() };
        assert_eq!(command(&edit).as_deref(), Some(r" exec nano '/p/it'\''s.md'"));
        assert_eq!(pane_name(&edit).as_deref(), Some("it's.md"));
        let agent = Launch::Agent { agent: AgentKind::ClaudeCode };
        assert_eq!(command(&agent).as_deref(), Some("claude"));
        assert_eq!(pane_name(&agent), None);
    }
}
