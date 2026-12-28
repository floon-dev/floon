//! Tabs and panes that start a program: an agent, a session of one to
//! continue, or an editor.
//!
//! The command is typed into the new shell once the shell drew its first
//! output, its prompt, so it reads like typed by hand. An agent leaves the
//! shell behind when it quits; an editor replaces it, so that its pane
//! closes with it, like a file closed in an editor.

use std::path::PathBuf;

use model::{Axis, PaneId, ProjectId, Target};
use protocol::{Answer, ErrorCode, Failure, Launch, shell};
use term::{KeyCode, KeyInput, Modifiers};

use crate::{ClientId, Engine, agents, commands};

/// The shell command that carries out `launch`; `None` for an agent floon
/// cannot start, or a session id not plain enough to type into a shell.
fn command(launch: &Launch) -> Option<String> {
    match launch {
        Launch::Agent { agent, prompt } => Some(agents::start(*agent, prompt.as_deref())),
        Launch::Resume { agent, id } => agents::resume(*agent, id),
        // A leading space keeps it out of the shell's history, where
        // shells are set up so, like Ubuntu's bash.
        Launch::Edit { editor, file } => {
            Some(format!(" exec {editor} {}", shell::quote(&file.to_string_lossy())))
        }
        Launch::Run { command, .. } => Some(command.clone()),
    }
}

/// What a pane that runs `launch` is called: an editor's by its file.
fn pane_name(launch: &Launch) -> Option<String> {
    match launch {
        Launch::Edit { file, .. } => Some(file.file_name()?.to_string_lossy().into_owned()),
        Launch::Run { name, .. } => name.clone(),
        Launch::Agent { .. } | Launch::Resume { .. } => None,
    }
}

/// Whether the program takes the place of the shell, so that nothing is
/// left in its pane without it.
fn replaces_shell(command: &str) -> bool {
    command.trim_start().starts_with("exec ")
}

impl Engine {
    /// Opens a tab that runs `launch`; a session open in a pane already is
    /// focused there instead.
    pub(crate) fn launch(
        &mut self,
        client: ClientId,
        project: ProjectId,
        launch: &Launch,
        cwd: Option<PathBuf>,
    ) -> Result<Answer, Failure> {
        let (mut workspace, mut view) = self.model(client);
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
            self.replace(client, workspace, view);
            return self.opened(commands::Made::Pane(pane));
        }
        let Some(command) = command(launch) else {
            return Err(Failure::new(ErrorCode::CannotStart, "This session cannot be continued"));
        };
        // A session continues in its own folder, which may be below the root.
        let cwd = match launch {
            Launch::Resume { agent, id } => self
                .agent_sessions
                .find(project, *agent, id)
                .map(|session| session.cwd.clone())
                .or(cwd),
            Launch::Agent { .. } | Launch::Edit { .. } | Launch::Run { .. } => cwd,
        };
        let added = workspace
            .add_tab(project, cwd)
            .and_then(|tab| view.reveal_tab(&workspace, tab).map(|()| tab));
        let tab = added.map_err(|err| Failure::from(&err))?;
        let pane = workspace.find_tab(tab).and_then(|(_, tab)| tab.first_pane());
        let pane = pane.expect("a new tab has a pane");
        self.start(client, workspace, view, pane, launch, command)
    }

    /// Splits `pane`; the new pane runs `launch`.
    pub(crate) fn launch_split(
        &mut self,
        client: ClientId,
        pane: PaneId,
        axis: Axis,
        launch: &Launch,
    ) -> Result<Answer, Failure> {
        let command = command(launch)
            .ok_or_else(|| Failure::new(ErrorCode::CannotStart, "This cannot be started"))?;
        let (mut workspace, mut view) = self.model(client);
        let new = workspace
            .split_pane(pane, axis)
            .and_then(|new| view.focus_pane(&workspace, new).map(|()| new))
            .map_err(|err| Failure::from(&err))?;
        self.start(client, workspace, view, new, launch, command)
    }

    /// Takes the workspace with the new `pane`, which is to run `launch`
    /// once its shell is ready.
    fn start(
        &mut self,
        client: ClientId,
        mut workspace: model::Workspace,
        view: model::View,
        pane: PaneId,
        launch: &Launch,
        command: String,
    ) -> Result<Answer, Failure> {
        if let Some(name) = pane_name(launch) {
            let _ = workspace.rename(Target::Pane(pane), &name);
        }
        if let Launch::Run { wide: true, .. } = launch {
            let _ = workspace.widen_pane(pane);
        }
        if replaces_shell(&command) {
            let _ = workspace.make_fleeting(pane);
        }
        // Before the terminal starts: one that cannot start forgets it.
        self.launches.insert(pane, command);
        self.replace(client, workspace, view);
        self.opened(commands::Made::Pane(pane))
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
        let agent = Launch::Agent { agent: AgentKind::ClaudeCode, prompt: None };
        assert_eq!(command(&agent).as_deref(), Some("claude"));
        assert_eq!(pane_name(&agent), None);
        assert!(replaces_shell(&command(&edit).unwrap()));
        assert!(!replaces_shell(&command(&agent).unwrap()));
    }
}
