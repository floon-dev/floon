//! Commands that change the workspace and the view of it.
//!
//! The workspace holds what exists; the view what is shown. What the user
//! creates is shown; what goes away is replaced by its neighbour when the
//! engine hands the change to [`View::follow`].

use model::{PaneId, ProjectId, TabId, View, Workspace};
use protocol::{Command, ViewCommand};

/// What a command opened, or showed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Made {
    Nothing,
    Project(ProjectId),
    Tab(TabId),
    Pane(PaneId),
}

/// Applies a command to the model; says what it opened. Commands for
/// terminals and the like are not model changes and do nothing here.
#[expect(clippy::too_many_lines, reason = "an arm for each command, most of them for elsewhere")]
pub(crate) fn apply(
    workspace: &mut Workspace,
    view: &mut View,
    command: Command,
) -> Result<Made, model::Error> {
    match command {
        Command::CreateProject { name, root } => {
            let project = workspace.add_project(name, root);
            view.select_project(workspace, project)?;
            return Ok(Made::Project(project));
        }
        Command::RemoveProject { project } => workspace.remove_project(project)?,
        Command::SetProjectColor { project, color } => {
            workspace.set_project_color(project, color)?;
        }
        Command::SetProjectHideable { project, hideable } => {
            workspace.set_project_hideable(project, hideable)?;
        }
        Command::SetProjectSync { project, mode } => workspace.set_project_sync(project, mode)?,
        Command::SetProjectPreview { project, preview } => {
            workspace.set_project_preview(project, preview)?;
        }
        Command::AllowPreviewOrigin { project, origin } => {
            workspace.allow_preview_origin(project, origin)?;
        }
        Command::SetProjectRoot { project, root } => workspace.set_project_root(project, root)?,
        Command::CreateTab { project, cwd, .. } => {
            let tab = workspace.add_tab(project, cwd)?;
            view.reveal_tab(workspace, tab)?;
            return Ok(Made::Tab(tab));
        }
        Command::OpenSheet { project, sheet } => {
            let tab = match workspace.sheet_tab(project, &sheet) {
                Some(tab) => tab,
                None => workspace.add_sheet(project, sheet)?,
            };
            view.reveal_tab(workspace, tab)?;
            return Ok(Made::Tab(tab));
        }
        Command::CloseTab { tab } => workspace.remove_tab(tab)?,
        Command::MoveTab { tab, index } => workspace.move_tab(tab, index)?,
        Command::MoveProject { project, index } => workspace.move_project(project, index)?,
        Command::SplitPane { pane, axis, launch: _ } => {
            let new = workspace.split_pane(pane, axis)?;
            view.focus_pane(workspace, new)?;
            return Ok(Made::Pane(new));
        }
        Command::ClosePane { pane } => workspace.remove_pane(pane)?,
        Command::ResizeSplit { tab, path, ratio } => workspace.resize_split(tab, &path, ratio)?,
        Command::Rename { target, name } => workspace.rename(target, &name)?,
        Command::View(command) => apply_view(workspace, view, command)?,
        Command::Pane { .. }
        | Command::Prompt { .. }
        | Command::Answer { .. }
        | Command::Interrupt { .. }
        | Command::WatchFolders { .. }
        | Command::WatchConversations { .. }
        | Command::Subscribe { .. }
        | Command::WatchScreens { .. }
        | Command::SetNotifications { .. }
        | Command::ReadEarlier { .. }
        | Command::ReadImage { .. }
        | Command::ReadWork { .. }
        | Command::PriceTokens { .. }
        | Command::Models { .. }
        | Command::SetModel { .. }
        | Command::ShowPrompt { .. }
        | Command::StopSeeking { .. }
        | Command::File(_)
        | Command::FindFiles { .. }
        | Command::ReadAttachment { .. }
        | Command::Git(_)
        | Command::Database(_)
        | Command::Disk(_)
        | Command::Update(_)
        | Command::Plugin(_)
        | Command::OpenPage { .. }
        | Command::WatchPlugins { .. }
        | Command::Ui(_)
        | Command::Account(_)
        | Command::DismissScreenshot { .. }
        | Command::ClearScreenshots
        | Command::Share { .. }
        | Command::CancelInvite { .. }
        | Command::InviteLink { .. }
        | Command::AskToJoin { .. }
        | Command::Allow { .. }
        | Command::Deny { .. }
        | Command::GiveWriting { .. }
        | Command::TakeWriting { .. }
        | Command::RemoveGuest { .. }
        | Command::StopSharing { .. }
        | Command::ShareWebApp { .. }
        | Command::AskToWrite { .. }
        | Command::GiveBackWriting { .. }
        | Command::Leave { .. }
        | Command::SetSync { .. }
        | Command::SyncNow { .. }
        | Command::ListSynced
        | Command::ContinueSynced { .. }
        | Command::Device(_)
        | Command::Visit(_)
        | Command::WindowUse { .. }
        | Command::Shutdown => {}
    }
    Ok(Made::Nothing)
}

fn apply_view(
    workspace: &Workspace,
    view: &mut View,
    command: ViewCommand,
) -> Result<(), model::Error> {
    match command {
        ViewCommand::SelectProject { project } => view.select_project(workspace, project),
        ViewCommand::SelectTab { tab } => view.select_tab(workspace, tab),
        ViewCommand::PreviewTab { tab } => view.preview_tab(workspace, tab),
        ViewCommand::FocusPane { pane } => view.focus_pane(workspace, pane),
        ViewCommand::RevealPane { pane } => view.reveal_pane(workspace, pane),
        ViewCommand::SetProjectExpanded { project, expanded } => {
            view.set_expanded(workspace, project, expanded)
        }
        ViewCommand::SetAllExpanded { expanded } => {
            view.set_all_expanded(workspace, expanded);
            Ok(())
        }
        ViewCommand::OpenPanel { panel, place } => {
            view.open_panel(workspace, panel, place);
            Ok(())
        }
        ViewCommand::ClosePanel { panel } => {
            view.close_panel(workspace, &panel);
            Ok(())
        }
        ViewCommand::ResizePanels { areas } => {
            view.resize_panels(workspace, &areas);
            Ok(())
        }
        ViewCommand::UsePanelsEverywhere => {
            view.use_panels_everywhere(workspace);
            Ok(())
        }
        ViewCommand::BringBackPanels => {
            view.bring_back_panels(workspace);
            Ok(())
        }
        ViewCommand::SetSidebar { side, open, width } => {
            if let Some(open) = open {
                view.set_sidebar_open(workspace, side, open);
            }
            if let Some(width) = width {
                view.set_sidebar_width(side, width);
            }
            Ok(())
        }
        ViewCommand::UsePlugin { used } => {
            view.use_plugin(used);
            Ok(())
        }
        ViewCommand::SetFolderExpanded { folder, expanded } => {
            view.set_folder_expanded(folder, expanded);
            Ok(())
        }
        ViewCommand::ResetFolders => {
            view.reset_folders();
            Ok(())
        }
        ViewCommand::SetHiding { hiding } => {
            view.set_hiding(hiding);
            Ok(())
        }
        ViewCommand::GroupChangesByFolder { by_folder } => {
            view.set_changes_by_folder(by_folder);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use model::{Axis, ProjectId, TabId, Target};

    use super::*;

    struct Setup {
        workspace: Workspace,
        view: View,
    }

    impl Setup {
        fn new() -> Self {
            Self { workspace: Workspace::default(), view: View::default() }
        }

        fn run(&mut self, command: impl Into<Command>) {
            assert!(self.try_run(command.into()).is_ok());
        }

        /// Like the engine: the view follows the change.
        fn try_run(&mut self, command: Command) -> Result<(), model::Error> {
            let before = self.workspace.clone();
            apply(&mut self.workspace, &mut self.view, command)?;
            self.view.follow(&before, &self.workspace);
            Ok(())
        }

        fn project(&mut self, name: &str) -> ProjectId {
            let root = PathBuf::from(format!("/tmp/{name}"));
            self.run(Command::CreateProject { name: Some(name.into()), root });
            self.view.active_project(&self.workspace).unwrap().id
        }

        fn tab(&mut self, project: ProjectId) -> TabId {
            self.run(Command::CreateTab { project, launch: None, cwd: None });
            self.view.active_tab(&self.workspace).unwrap().id
        }

        fn shown_tab(&self) -> Option<TabId> {
            self.view.active_tab(&self.workspace).map(|tab| tab.id)
        }
    }

    #[test]
    fn a_new_project_and_tab_are_shown() {
        let mut s = Setup::new();
        let a = s.project("a");
        let b = s.project("b");
        assert_eq!(s.view.active_project(&s.workspace).unwrap().id, b);
        let tab = s.tab(a);
        // Opening a tab in another project switches there.
        assert_eq!(s.view.active_project(&s.workspace).unwrap().id, a);
        assert_eq!(s.shown_tab(), Some(tab));
    }

    #[test]
    fn a_project_moved_to_another_folder_opens_new_tabs_there() {
        let mut s = Setup::new();
        let p = s.project("nestr");
        let old = s.tab(p);
        let root = PathBuf::from("/tmp/floon");
        s.run(Command::SetProjectRoot { project: p, root: root.clone() });
        let new = s.tab(p);
        let cwd = |tab| {
            s.workspace
                .find_tab(tab)
                .and_then(|(_, tab)| tab.panes().first())
                .map(|pane| pane.cwd.clone())
        };
        assert_eq!(cwd(new), Some(root));
        // Open terminals stay where they are.
        assert_eq!(cwd(old), Some(PathBuf::from("/tmp/nestr")));
    }

    #[test]
    fn closing_the_shown_tab_shows_the_next_else_the_one_before() {
        let mut s = Setup::new();
        let p = s.project("p");
        let first = s.workspace.project(p).unwrap().tabs[0].id;
        let second = s.tab(p);
        let third = s.tab(p);
        s.run(ViewCommand::SelectTab { tab: second });
        s.run(Command::CloseTab { tab: second });
        assert_eq!(s.shown_tab(), Some(third));
        s.run(Command::CloseTab { tab: third });
        assert_eq!(s.shown_tab(), Some(first));
        s.run(Command::CloseTab { tab: first });
        assert_eq!(s.shown_tab(), None);
        assert!(s.view.active_project(&s.workspace).is_some(), "the project stays");
    }

    #[test]
    fn closing_a_tab_in_the_background_keeps_the_shown_one() {
        let mut s = Setup::new();
        let p = s.project("p");
        let first = s.workspace.project(p).unwrap().tabs[0].id;
        let second = s.tab(p);
        s.run(Command::CloseTab { tab: first });
        assert_eq!(s.shown_tab(), Some(second));
    }

    #[test]
    fn split_focuses_the_new_pane_and_closing_it_returns_the_focus() {
        let mut s = Setup::new();
        s.project("p");
        let first = s.view.focused_pane(&s.workspace).unwrap();
        s.run(Command::SplitPane { pane: first, axis: Axis::Vertical, launch: None });
        let second = s.view.focused_pane(&s.workspace).unwrap();
        assert_ne!(first, second);
        s.run(Command::ClosePane { pane: second });
        assert_eq!(s.view.focused_pane(&s.workspace), Some(first));
        // The last pane takes its tab along.
        s.run(Command::ClosePane { pane: first });
        assert_eq!(s.shown_tab(), None);
    }

    #[test]
    fn removing_the_shown_project_shows_the_one_before_else_the_next() {
        let mut s = Setup::new();
        let a = s.project("a");
        let b = s.project("b");
        let c = s.project("c");
        s.run(ViewCommand::SelectProject { project: b });
        s.run(Command::RemoveProject { project: b });
        assert_eq!(s.view.active_project(&s.workspace).unwrap().id, a);
        s.run(Command::RemoveProject { project: a });
        assert_eq!(s.view.active_project(&s.workspace).unwrap().id, c);
        s.run(Command::RemoveProject { project: c });
        assert!(s.view.active_project(&s.workspace).is_none());
    }

    #[test]
    fn commands_for_what_is_gone_fail_without_changes() {
        let mut s = Setup::new();
        let p = s.project("p");
        let tab = s.workspace.project(p).unwrap().tabs[0].id;
        s.run(Command::CloseTab { tab });
        let before = (s.workspace.clone(), s.view.clone());
        for command in [
            Command::CloseTab { tab },
            Command::Rename { target: Target::Tab(tab), name: "x".into() },
            ViewCommand::SelectTab { tab }.into(),
        ] {
            assert!(s.try_run(command).is_err());
        }
        assert_eq!((s.workspace, s.view), before);
    }

    /// Random sequences of commands, after each of which the view names
    /// only what exists and shows something wherever there is something.
    #[test]
    fn the_view_follows_any_sequence_of_changes() {
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut random = move |below: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            usize::try_from(seed % below as u64).unwrap()
        };
        let mut s = Setup::new();
        for step in 0..5000 {
            let projects: Vec<_> = s.workspace.projects.iter().map(|p| p.id).collect();
            let tabs: Vec<_> =
                s.workspace.projects.iter().flat_map(|p| p.tabs.iter().map(|t| t.id)).collect();
            let panes: Vec<_> = s.workspace.panes().map(|p| p.id).collect();
            let n = random(1000);
            let command: Option<Command> =
                match random(13) {
                    0 if projects.len() < 6 => Some(Command::CreateProject {
                        name: None,
                        root: PathBuf::from(format!("/tmp/{step}")),
                    }),
                    1 => pick(&projects, n).map(|project| Command::RemoveProject { project }),
                    2 => pick(&projects, n).map(|project| Command::CreateTab {
                        project,
                        launch: None,
                        cwd: None,
                    }),
                    3 => pick(&tabs, n).map(|tab| Command::CloseTab { tab }),
                    4 => pick(&panes, n).map(|pane| Command::SplitPane {
                        pane,
                        axis: Axis::Vertical,
                        launch: None,
                    }),
                    5 => pick(&panes, n).map(|pane| Command::ClosePane { pane }),
                    6 => pick(&projects, n)
                        .map(|project| ViewCommand::SelectProject { project }.into()),
                    7 => pick(&tabs, n).map(|tab| ViewCommand::SelectTab { tab }.into()),
                    8 => pick(&panes, n).map(|pane| ViewCommand::FocusPane { pane }.into()),
                    9 => pick(&projects, n).map(|project| {
                        ViewCommand::SetProjectExpanded { project, expanded: n % 2 == 0 }.into()
                    }),
                    10 => pick(&tabs, n).map(|tab| Command::MoveTab { tab, index: n % 4 }),
                    11 => pick(&projects, n)
                        .map(|project| Command::MoveProject { project, index: n % 4 }),
                    _ => None,
                };
            if let Some(command) = command {
                s.try_run(command.clone())
                    .unwrap_or_else(|err| panic!("step {step}: {command:?} failed: {err}"));
            }
            check(&s.workspace, &s.view, step);
        }
    }

    fn pick<T: Copy>(items: &[T], index: usize) -> Option<T> {
        items.get(index % items.len().max(1)).copied()
    }

    fn check(workspace: &Workspace, view: &View, step: usize) {
        // What the view stores names only what exists.
        let stored = serde_json::to_value(view).unwrap();
        let ids = |key: &str| -> Vec<String> {
            match &stored[key] {
                serde_json::Value::Object(map) => map
                    .iter()
                    .flat_map(|(k, v)| [k.clone(), v.as_str().unwrap().to_owned()])
                    .collect(),
                serde_json::Value::Array(items) => {
                    items.iter().map(|v| v.as_str().unwrap().to_owned()).collect()
                }
                serde_json::Value::String(id) => vec![id.clone()],
                _ => Vec::new(),
            }
        };
        let known: Vec<String> = workspace
            .projects
            .iter()
            .flat_map(|p| {
                std::iter::once(p.id.to_string()).chain(p.tabs.iter().flat_map(|t| {
                    std::iter::once(t.id.to_string())
                        .chain(t.panes().iter().map(|p| p.id.to_string()))
                }))
            })
            .collect();
        for key in ["active_project", "active_tabs", "focused", "collapsed"] {
            for id in ids(key) {
                assert!(known.contains(&id), "step {step}: view keeps {key} {id} that is gone");
            }
        }
        // Something is shown wherever there is something.
        assert_eq!(view.active_project(workspace).is_some(), !workspace.projects.is_empty());
        for project in &workspace.projects {
            assert_eq!(view.active_tab_of(project).is_some(), !project.tabs.is_empty());
            for tab in &project.tabs {
                let focused = view.focused_in(tab);
                assert!(focused.is_some_and(|pane| tab.pane(pane).is_some()), "step {step}");
            }
        }
    }
}
