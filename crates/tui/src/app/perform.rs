//! What the user's actions do: commands to the engine, dialogs to confirm
//! or name things, the clipboard, and what the interface tells the user.

use std::path::{Path, PathBuf};

use model::{PaneId, PanelTab, ProjectId, Target, Tool};
use protocol::{Attention, Command, EntryKind, FileOp, GitRequest, PaneInput, Status, ViewCommand};
use ratatui::layout::Position;

use super::App;
use crate::{
    actions::{self, Action},
    desktop,
    hit::{Hit, ShellButton},
    views::{
        self,
        changes::ChangeOutcome,
        dialog::{Dialog, OnConfirm},
        files::{self, Outcome},
        menu::Menu,
        picker::Picker,
        running::{Ending, Running},
        toast::{Toast, ToastKind},
        wording,
    },
};

impl App {
    /// A desktop notification of what an agent needs, while the window
    /// is in the background. The engine tells only agents shown.
    pub(super) fn notify(&self, pane: PaneId, attention: Attention) {
        if self.window_focused || !self.options.config.ui.notifications {
            return;
        }
        let state = self.snapshot();
        let label = state.pane_label(pane);
        let title = match attention {
            Attention::NeedsYou => format!("{label} needs you"),
            Attention::Done => format!("{label} is done"),
        };
        desktop::notify(&title, &wording::pane_place(&state, pane).unwrap_or_default());
    }

    /// Window title: the app, the active project, and how many agents wait.
    pub(super) fn update_title(&mut self) {
        let waiting = self.snapshot().panes_with(Status::NeedsInput).len();
        let mut title = meta::APP_DISPLAY_NAME.to_owned();
        if let Some(project) = self.snapshot().active_project() {
            title = format!("{title} — {}", project.name);
        }
        if waiting > 0 {
            title = format!("({waiting}) {title}");
        }
        if title != self.title {
            desktop::set_title(&title);
            self.title = title;
        }
    }

    /// Opens the list of all tabs below its button.
    pub(super) fn open_tab_list(&mut self) {
        let state = self.snapshot();
        let Some(project) = state.active_project() else { return };
        let entries =
            actions::tab_list(project.tabs.iter().map(|tab| (tab.id, state.tab_label(tab))));
        self.open_menu_below(Hit::Shell(ShellButton::TabList), 0, entries);
    }

    /// Opens a menu below the element `hit`, `dx` columns in.
    pub(super) fn open_menu_below(&mut self, hit: Hit, dx: u16, entries: Vec<actions::MenuEntry>) {
        self.menu = Some(Menu::new(self.below(hit, dx), entries));
    }

    /// The cell below the element `hit` as last drawn, `dx` columns in.
    pub(super) fn below(&self, hit: Hit, dx: u16) -> Position {
        self.hits.area_of(hit).map_or(Position::ORIGIN, |a| Position::new(a.x + dx, a.y + 1))
    }

    fn open_sessions(&mut self, project: ProjectId) {
        self.picker = Some(Picker::new_tab(project));
        // Synced elsewhere since they were last listed: listed again.
        if self.sync.available {
            self.engine.send(Command::ListSynced);
        }
    }

    /// Carries out an action; returns whether the application should quit.
    pub(super) fn perform(&mut self, action: Action) -> bool {
        match action {
            Action::Command(Command::Git(request)) => self.send_git(request),
            Action::Command(command) => {
                self.engine.send(command);
            }
            Action::ShowPrompt(pane, prompt) => self.show_prompt(pane, prompt),
            Action::StopSeeking(pane) => self.stop_seeking(pane),
            Action::Rename(target) => {
                // Only a name the user gave is edited; an empty field goes
                // back to the default, which follows what runs.
                let current = self.snapshot().custom_name(target).unwrap_or_default();
                self.dialog = Some(Dialog::rename(target, &current));
            }
            Action::NewProject => self.open_folders(None),
            Action::ChangeFolder(project) => self.open_folders(Some(project)),
            Action::ProjectSettings(project) => self.open_project_settings(project),
            Action::OpenSessions(project) => self.open_sessions(project),
            Action::Pair(link) => self.start_pairing(link),
            Action::Share(pane) => self.open_share(pane),
            Action::RunPlugin { .. }
            | Action::OpenPluginView { .. }
            | Action::ActInPlugin { .. }
            | Action::ManagePlugins
            | Action::ListPlugins(_) => self.perform_for_plugins(action),
            Action::Panel(action) => self.perform_on_panels(action),
            Action::AskToSync(pane) => self.ask_to_sync(pane),
            Action::CopySelection => self.perform_copy(),
            Action::Paste(pane) => match self.clipboard.paste() {
                Some(text) => {
                    self.engine.tell(Command::Pane { pane, input: PaneInput::Paste(text) });
                }
                None => {
                    self.toast(
                        "Clipboard unavailable; use your terminal's paste",
                        ToastKind::Error,
                    );
                }
            },
            Action::ClosePane(pane) => {
                let busy = self.snapshot().pane_busy(pane).then(|| {
                    let program = self.snapshot().pane_label(pane);
                    format!("{program} is still running in this terminal.")
                });
                self.send_unless_busy(Command::ClosePane { pane }, "Close terminal?", busy);
            }
            Action::CloseTab(tab) => {
                let close = Command::CloseTab { tab };
                if let Some(running) = Running::find(Ending::Tab(tab), &self.snapshot()) {
                    let action = Action::Command(close);
                    let dialog = Dialog::confirm("Close tab?", Vec::new(), "Close", action);
                    self.dialog = Some(dialog.ending(Some(running)));
                    return false;
                }
                // A tab of a table or a console has no terminals.
                let unsaved = self.sheets.get(tab).and_then(|sheet| sheet.view.unsaved());
                self.send_unless_busy(close, "Close tab?", unsaved);
            }
            Action::RemoveProject(project) => self.ask_to_remove(project),
            Action::RequestQuit => return self.request_quit(),
            Action::Edit { file, cwd, split } => self.edit(file, cwd, split),
            Action::InsertPath(path) => self.insert_path(&path),
            Action::PasteScreenshot { path, pane } => self.paste_screenshot(path, pane),
            Action::DismissScreenshot(path) => {
                self.engine.send(Command::DismissScreenshot { path });
            }
            Action::OpenWithSystem(path) => {
                if let Err(err) = desktop::open_with_system(&path) {
                    self.toast(format!("Cannot open {}: {err}", path.display()), ToastKind::Error);
                }
            }
            Action::Database { project, action } => {
                self.on_database_action(project, action);
            }
            Action::Sheet { tab, action } => self.on_sheet_action(tab, action),
            Action::CopyText(text) => match self.clipboard.copy(&text) {
                Ok(()) => self.toast(format!("Copied {text}"), ToastKind::Info),
                Err(err) => self.toast(format!("Copy failed: {err}"), ToastKind::Error),
            },
            Action::NewEntry { folder, kind } => {
                let place = self.tools.files.place(&folder);
                self.dialog = Some(Dialog::new_entry(&folder, kind, &place));
            }
            Action::RenameEntry(path) => {
                self.dialog = Some(Dialog::rename_entry(&path, self.tools.files.kind_of(&path)));
            }
            Action::TrashEntry(path) => self.ask_to_trash(path),
            Action::ShowInFiles(path) => self.show_in_files(&path),
            Action::ShowChanges(path) => self.show_changes(&path),
            Action::Quit => return true,
        }
        false
    }

    /// Quits at once unless that would interrupt programs: then asks
    /// first. Returns whether to quit now.
    fn request_quit(&mut self) -> bool {
        // Nothing ends with the window: floon holds all there is.
        if self.on_quit == super::OnQuit::LeaveFloon {
            return true;
        }
        let running = Running::find(Ending::All, &self.snapshot());
        let mut lines = Vec::new();
        if running.is_some() {
            lines.push("Programs stop; agents' sessions are restored next time.".into());
        }
        lines.extend(self.sheets.unsaved());
        if lines.is_empty() {
            return true;
        }
        let title = format!("Quit {}?", meta::APP_DISPLAY_NAME);
        self.dialog = Some(Dialog::confirm(&title, lines, "Quit", Action::Quit).ending(running));
        false
    }

    /// Asks whether to remove `project`.
    fn ask_to_remove(&mut self, project: ProjectId) {
        let Some(found) = self.workspace.project(project) else { return };
        let terminals = found.tabs.iter().map(|tab| tab.panes().len()).sum();
        let running = Running::find(Ending::Project(project), &self.snapshot());
        let dialog = Dialog::confirm(
            "Remove project?",
            vec![
                format!("Removes \"{}\" from {}.", found.name, meta::APP_DISPLAY_NAME),
                match terminals {
                    0 => "Files are not touched.".to_owned(),
                    1 => "Its terminal will be closed. Files are not touched.".to_owned(),
                    _ => {
                        format!("Its {terminals} terminals will be closed. Files are not touched.")
                    }
                },
            ]
            .into_iter()
            // Its tables and consoles: what they would lose.
            .chain(found.tabs.iter().filter_map(|tab| self.sheets.get(tab.id)?.view.unsaved()))
            .collect(),
            "Remove",
            Action::Command(Command::RemoveProject { project }),
        );
        self.dialog = Some(dialog.ending(running));
    }

    /// Leaves the dialog for one of the programs it lists.
    pub(super) fn open_running(&mut self, pane: PaneId) {
        self.dialog = None;
        self.perform(Action::Command(ViewCommand::RevealPane { pane }.into()));
    }

    /// Keeps the programs a dialog lists to what runs.
    pub(super) fn refresh_running(&mut self) {
        let Some(mut dialog) = self.dialog.take() else { return };
        if let Some(running) = &mut dialog.running {
            running.refresh(&self.snapshot());
        }
        self.dialog = Some(dialog);
    }

    /// Asks whether to move `path` to the trash.
    fn ask_to_trash(&mut self, path: PathBuf) {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let (title, what) = match self.tools.files.kind_of(&path) {
            EntryKind::Folder => ("Delete folder?", format!("“{name}” and everything in it")),
            EntryKind::File => ("Delete file?", format!("“{name}”")),
        };
        let lines = vec![
            format!("{what} will be moved to the trash,"),
            "where it can be restored from.".into(),
        ];
        let trash = Action::Command(Command::File(FileOp::Trash { path }));
        self.dialog = Some(Dialog::confirm(title, lines, "Delete", trash));
    }

    /// Sends `command`, or first asks to confirm it with `title` where
    /// something still runs, as `busy` tells.
    pub(super) fn send_unless_busy(&mut self, command: Command, title: &str, busy: Option<String>) {
        match busy {
            Some(line) => {
                let action = Action::Command(command);
                self.dialog = Some(Dialog::confirm(title, vec![line], "Close", action));
            }
            None => {
                self.engine.send(command);
            }
        }
    }

    pub(super) fn confirm_dialog(&mut self) -> bool {
        // A folder is checked first; the dialog goes on with the answer.
        if let Some(folder) = self.folder_to_check() {
            self.check_folder(folder);
            return false;
        }
        let Some(dialog) = self.dialog.take() else { return false };
        let value =
            dialog.input.as_ref().map(|input| input.value().trim().to_owned()).unwrap_or_default();
        let error = match &dialog.on_confirm {
            OnConfirm::Rename(target) => {
                self.engine.send(Command::Rename { target: *target, name: value });
                None
            }
            OnConfirm::ProjectSettings(_) => match &dialog.settings {
                Some(settings) => self.save_project_settings(settings, None).err(),
                None => None,
            },
            OnConfirm::NewEntry { folder, kind } => {
                match protocol::entry_path(folder, &value, true, None, &self.tools.files.listings) {
                    Ok(path) => {
                        self.create_entry(folder, path, *kind);
                        None
                    }
                    Err(err) => Some(err.to_string()),
                }
            }
            OnConfirm::RenameEntry(from) => self.rename_entry(from, &value).err(),
            OnConfirm::NewBranch { repository, branches } => {
                let problem = branches.new_branch_problem(&value);
                if problem.is_none() {
                    let repository = repository.clone();
                    self.send_git(GitRequest::CreateBranch { repository, name: value });
                }
                problem
            }
            OnConfirm::Perform(action) => return self.perform(action.clone()),
            OnConfirm::JoinAs(link) if value.is_empty() => Some("Enter your name".to_owned()),
            OnConfirm::JoinAs(link) => {
                self.join_as(link, &value);
                None
            }
            OnConfirm::Close => None,
        };
        // What cannot be done is said in the dialog, which stays open.
        if let Some(error) = error {
            self.dialog = Some(Dialog { error: Some(error), ..dialog });
        }
        false
    }

    /// The folder the dialog open names for a project, if it needs a
    /// check: a project's settings keep theirs unless it was changed, and
    /// without a name they are not saved anyway.
    fn folder_to_check(&self) -> Option<String> {
        let dialog = self.dialog.as_ref()?;
        if let Some(settings) = &dialog.settings {
            let project = self.workspace.project(settings.project)?;
            let kept = settings.folder.value().trim() == views::display_path(&project.root);
            if kept || settings.name.value().trim().is_empty() {
                return None;
            }
        }
        dialog.folder().map(str::to_owned)
    }

    /// Opens the settings of `project`.
    fn open_project_settings(&mut self, project: ProjectId) {
        let Some(project) = self.workspace.project(project) else { return };
        let folder = views::display_path(&project.root);
        let key = &self.options.config.keys.hide_projects;
        let key = if key.trim().is_empty() { String::new() } else { crate::keys::label(key) };
        self.dialog = Some(Dialog::project_settings(project, &folder, &key));
    }

    /// Sends what changed in a project's settings, with `root` its folder
    /// if another was typed; says what cannot be saved, and then saves
    /// nothing.
    pub(super) fn save_project_settings(
        &mut self,
        settings: &views::project_settings::ProjectSettings,
        root: Option<PathBuf>,
    ) -> Result<(), String> {
        let Some(project) = self.workspace.project(settings.project) else { return Ok(()) };
        let id = project.id;
        let name = settings.name.value().trim();
        if name.is_empty() {
            return Err("Enter a name for the project".to_owned());
        }
        let root = root.filter(|root| *root != project.root);
        let preview = settings.preview()?;
        let mut commands = Vec::new();
        if name != project.name {
            commands.push(Command::Rename { target: Target::Project(id), name: name.to_owned() });
        }
        if let Some(root) = root {
            commands.push(Command::SetProjectRoot { project: id, root });
        }
        if settings.color != project.color {
            commands.push(Command::SetProjectColor { project: id, color: settings.color });
        }
        if settings.hideable != project.hideable {
            commands.push(Command::SetProjectHideable { project: id, hideable: settings.hideable });
        }
        let sync =
            if settings.sync { protocol::SyncMode::Private } else { protocol::SyncMode::Off };
        if sync != project.sync {
            commands.push(Command::SetProjectSync { project: id, mode: sync });
        }
        if preview != project.preview {
            commands.push(Command::SetProjectPreview { project: id, preview });
        }
        for command in commands {
            self.engine.send(command);
        }
        Ok(())
    }

    /// Renames the entry at `from` to `name` and keeps it selected.
    fn rename_entry(&mut self, from: &Path, name: &str) -> Result<(), String> {
        let folder = from.parent().unwrap_or(from);
        let to = protocol::entry_path(folder, name, false, Some(from), &self.tools.files.listings)
            .map_err(|err| err.to_string())?;
        if to != from {
            let rename = FileOp::Rename { from: from.to_owned(), to: to.clone() };
            self.engine.send(Command::File(rename));
            self.tools.files.pending = Some(to);
        }
        Ok(())
    }

    /// Creates the entry at `path` in `folder`, unfolds the folders down to
    /// it and selects it once it shows. A new file opens in the editor,
    /// like in editors.
    fn create_entry(&mut self, folder: &Path, path: PathBuf, kind: EntryKind) {
        let op = match kind {
            EntryKind::File => FileOp::CreateFile { path: path.clone() },
            EntryKind::Folder => FileOp::CreateFolder { path: path.clone() },
        };
        self.engine.send(Command::File(op));
        let unfold = path.ancestors().skip(1).take_while(|above| above.starts_with(folder));
        for above in unfold.collect::<Vec<_>>().into_iter().rev() {
            let folder = above.to_owned();
            self.engine.send(ViewCommand::SetFolderExpanded { folder, expanded: true }.into());
        }
        self.tools.files.pending = Some(path.clone());
        self.tools.focus(Some(Tool::Files));
        if kind == EntryKind::File {
            let cwd = self.tools.files.root_containing(folder);
            let cwd = cwd.map(Path::to_owned);
            self.edit(path, cwd, false);
        }
    }

    pub(super) fn perform_copy(&mut self) {
        let Some(selection) = self.selection else { return };
        let Some(screen) = self.screens.screen(selection.pane) else { return };
        let text = selection.text(&screen);
        if text.is_empty() {
            return;
        }
        match self.clipboard.copy(&text) {
            Ok(()) => {
                self.toast(format!("Copied {} characters", text.chars().count()), ToastKind::Info);
            }
            Err(err) => self.toast(format!("Copy failed: {err}"), ToastKind::Error),
        }
    }

    /// Types `path` into the focused terminal, relative to its folder, and
    /// gives it the keys to type on.
    pub(super) fn insert_path(&mut self, path: &Path) {
        let state = self.snapshot();
        let Some(pane) = state.focused_pane() else {
            self.toast("Open a terminal to insert the path into", ToastKind::Error);
            return;
        };
        let cwd = self.workspace.find_pane(pane).map(|(_, _, pane)| pane.cwd.clone());
        let text = files::shell_path(path, cwd.as_deref());
        self.engine.tell(Command::Pane { pane, input: PaneInput::Paste(text) });
        self.tools.focus(None);
    }

    /// Pastes a screenshot into `pane`, else the focused terminal, as
    /// dropping its file there would: its path, which agents like Claude
    /// Code attach as an image.
    pub(super) fn paste_screenshot(&mut self, path: PathBuf, pane: Option<PaneId>) {
        let Some(pane) = pane.or_else(|| self.snapshot().focused_pane()) else {
            self.toast("Open a terminal to paste the screenshot into", ToastKind::Error);
            return;
        };
        let text = files::shell_path(&path, None);
        self.engine.tell(Command::Pane { pane, input: PaneInput::Paste(text) });
        self.shelf.mark_pasted(path);
        self.selection = None;
        self.tools.focus(None);
    }

    /// Carries out what a key or click in the file browser asked for.
    pub(super) fn on_files_outcome(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::None => {}
            Outcome::Expand(folder, expanded) => {
                self.engine.send(ViewCommand::SetFolderExpanded { folder, expanded }.into());
            }
            Outcome::Open(file) => {
                let cwd = self.tools.files.root_containing(&file).map(Path::to_owned);
                self.edit(file, cwd, false);
            }
            Outcome::Leave => self.tools.focus(None),
            Outcome::Rename(path) => {
                self.perform(Action::RenameEntry(path));
            }
            Outcome::Trash(path) => self.ask_to_trash(path),
        }
    }

    /// Opens the selected match of the file search, and shows it in the
    /// tree: a file in the editor, a folder unfolded. The search ends.
    pub(super) fn open_match(&mut self) {
        let Some(found) = self.tools.files.search.current().cloned() else { return };
        self.tools.files.search.close();
        self.reveal_in_tree(&found.path, found.kind);
        if found.kind == EntryKind::File {
            self.edit(found.path, Some(found.root), false);
        }
    }

    /// Unfolds the tree down to `path` (a folder itself too) and selects
    /// it once it shows.
    fn reveal_in_tree(&mut self, path: &Path, kind: EntryKind) {
        let Some(root) = self.tools.files.root_containing(path).map(Path::to_owned) else { return };
        let mut folders: Vec<PathBuf> = path
            .ancestors()
            .skip(1)
            .take_while(|above| above.starts_with(&root))
            .map(Path::to_owned)
            .collect();
        if kind == EntryKind::Folder {
            folders.push(path.to_owned());
        }
        for folder in folders {
            self.engine.send(ViewCommand::SetFolderExpanded { folder, expanded: true }.into());
        }
        self.tools.files.pending = Some(path.to_owned());
    }

    /// Switches to the file browser and shows `path` in it.
    fn show_in_files(&mut self, path: &Path) {
        self.show_tab(PanelTab::Files);
        self.reveal_in_tree(path, EntryKind::File);
    }

    /// Carries out what a key or click in the git panel asked for.
    pub(super) fn on_changes_outcome(&mut self, outcome: ChangeOutcome) {
        match outcome {
            ChangeOutcome::None => {}
            ChangeOutcome::Open(file) => {
                let cwd = self.tools.files.root_containing(&file).map(Path::to_owned);
                self.edit(file, cwd, false);
            }
            ChangeOutcome::Leave => self.tools.focus(None),
            outcome @ (ChangeOutcome::Diff(_) | ChangeOutcome::Commit { .. }) => {
                self.on_changes_git(&outcome);
            }
        }
    }

    pub(super) fn send_to_focused(&self, input: PaneInput) {
        if let Some(pane) = self.snapshot().focused_pane() {
            self.engine.tell(Command::Pane { pane, input });
        }
    }

    pub(super) fn toast(&mut self, message: impl Into<String>, kind: ToastKind) {
        self.toasts.push(Toast::new(message, kind));
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::HashMap, sync::Arc};

    use crossterm::event::KeyCode;
    use protocol::{Activity, AgentActivity, AgentKind, AgentState, Event, PaneActivity};

    use super::*;
    use crate::{app::testing::TestApp, hit::DialogButton};

    /// What runs, by terminal: an agent's state, or else a program.
    fn runs(test: &mut TestApp, programs: &[(PaneId, Option<AgentState>)]) {
        let panes: HashMap<PaneId, PaneActivity> = programs
            .iter()
            .map(|&(pane, state)| {
                let agent = state.map(|state| AgentActivity {
                    kind: AgentKind::ClaudeCode,
                    state,
                    session: None,
                    question: None,
                });
                let program = "sleep".to_owned();
                (pane, PaneActivity { program, busy: true, agent, branch: None })
            })
            .collect();
        let activity = Arc::new(Activity { panes, ..Activity::default() });
        test.app.on_engine_event(Event::Activity { activity });
        test.settle();
    }

    fn lit(test: &TestApp) -> Option<PaneId> {
        test.app.dialog.as_ref()?.running.as_ref()?.lit
    }

    fn lists(test: &TestApp, pane: PaneId) -> bool {
        test.app.hits.area_of(Hit::Running(pane)).is_some()
    }

    #[test]
    fn quitting_lists_what_it_would_stop_and_leads_there() {
        let mut test = TestApp::new((100, 40), &[]);
        assert!(test.app.perform(Action::RequestQuit), "nothing runs");
        let panes: Vec<PaneId> = test.app.workspace.panes().map(|pane| pane.id).collect();
        runs(&mut test, &[(panes[0], None), (panes[1], Some(AgentState::Idle))]);
        assert!(!test.app.perform(Action::RequestQuit));
        test.settle();
        // An agent that waits goes on next time.
        assert!(lists(&test, panes[0]) && !lists(&test, panes[1]));
        // It works again: the list follows.
        runs(&mut test, &[(panes[0], None), (panes[1], Some(AgentState::Working))]);
        assert!(lists(&test, panes[1]));

        // The keys go down the list, and up from it back to the button.
        test.key(KeyCode::Down);
        test.key(KeyCode::Down);
        test.key(KeyCode::Down);
        assert_eq!(lit(&test), Some(panes[1]));
        // Its program ends: they go to the one left.
        runs(&mut test, &[(panes[0], None)]);
        assert_eq!(lit(&test), Some(panes[0]));
        test.key(KeyCode::Up);
        assert_eq!(lit(&test), None);
        test.click(Hit::Running(panes[0]));
        assert!(test.app.dialog.is_none());
        assert_eq!(test.done.last(), Some(&ViewCommand::RevealPane { pane: panes[0] }));
    }

    #[test]
    fn a_program_is_listed_by_the_name_of_its_tab() {
        let mut test = TestApp::new((100, 40), &[]);
        let mut workspace = (*test.app.workspace).clone();
        let tab = workspace.projects[0].tabs[0].id;
        let pane = workspace.projects[0].tabs[0].first_pane().unwrap();
        workspace.rename(Target::Tab(tab), "tests").unwrap();
        let view = Arc::clone(&test.app.view);
        test.app.on_engine_event(Event::Model { workspace: Arc::new(workspace), view });
        runs(&mut test, &[(pane, None)]);
        test.app.perform(Action::RequestQuit);
        test.settle();
        let row = test.text_of(Hit::Running(pane));
        assert!(row.contains("tests") && row.contains("sleep"), "{row}");
    }

    #[test]
    fn closing_and_removing_list_only_their_own() {
        let mut test = TestApp::new((100, 40), &[]);
        let panes: Vec<PaneId> = test.app.workspace.panes().map(|pane| pane.id).collect();
        runs(&mut test, &[(panes[0], None), (panes[1], Some(AgentState::Idle))]);
        let project = test.app.workspace.projects[1].id;
        let tab = test.app.workspace.projects[1].tabs[0].id;
        for action in [Action::CloseTab(tab), Action::RemoveProject(project)] {
            test.app.perform(action);
            test.settle();
            assert!(lists(&test, panes[1]) && !lists(&test, panes[0]));
            test.key(KeyCode::Esc);
        }
    }

    #[test]
    fn many_programs_scroll_and_leave_room_for_the_buttons() {
        let mut test = TestApp::new((60, 12), &[]);
        let project = test.app.workspace.projects[0].id;
        let mut workspace = (*test.app.workspace).clone();
        for _ in 0..20 {
            workspace.add_tab(project, None).unwrap();
        }
        let panes: Vec<PaneId> = workspace.panes().map(|pane| pane.id).collect();
        let view = Arc::clone(&test.app.view);
        test.app.on_engine_event(Event::Model { workspace: Arc::new(workspace), view });
        runs(&mut test, &panes.iter().map(|pane| (*pane, None)).collect::<Vec<_>>());
        test.app.perform(Action::RequestQuit);
        for pane in &panes {
            test.key(KeyCode::Down);
            assert_eq!(lit(&test), Some(*pane));
            assert!(lists(&test, *pane));
            test.place_of(Hit::DialogButton(DialogButton::Confirm));
        }
    }
}
