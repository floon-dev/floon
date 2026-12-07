//! What the user's actions do: commands to the engine, dialogs to confirm
//! or name things, the clipboard, and what the interface tells the user.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use model::{Axis, PaneId, ProjectId, Target, Tool};
use protocol::{
    Activity, Command, EntryKind, FileOp, GitRequest, Launch, PaneInput, Snapshot, Status,
    ViewCommand,
};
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
        toast::{Toast, ToastKind},
        wording,
    },
};

/// How long an agent must have worked for its finishing to be told.
const FINISHED_TURN: Duration = Duration::from_secs(10);

/// The agents that stopped working and are done, not asking, after a turn
/// of at least [`FINISHED_TURN`]; `since` keeps when each that works now
/// started.
fn finished_turns(
    since: &mut HashMap<PaneId, Instant>,
    working: &[PaneId],
    ready: &[PaneId],
    now: Instant,
) -> Vec<PaneId> {
    let mut finished = Vec::new();
    since.retain(|pane, started| {
        let still = working.contains(pane);
        if !still && ready.contains(pane) && now.duration_since(*started) >= FINISHED_TURN {
            finished.push(*pane);
        }
        still
    });
    for pane in working {
        since.entry(*pane).or_insert(now);
    }
    finished
}

impl App {
    /// A desktop notification for each agent that just started asking,
    /// while the window is in the background.
    pub(super) fn notify_new_requests(&self, before: &Activity) {
        if self.window_focused || !self.options.config.ui.notifications {
            return;
        }
        let state = self.snapshot();
        let waited = Snapshot { activity: before, ..state }.panes_with(Status::NeedsInput);
        for pane in state.panes_with(Status::NeedsInput) {
            if waited.contains(&pane) {
                continue;
            }
            let title = format!("{} needs you", state.pane_label(pane));
            desktop::notify(&title, &wording::pane_place(&state, pane).unwrap_or_default());
        }
    }

    /// A desktop notification for each agent that finished a turn of at
    /// least [`FINISHED_TURN`], while the window is in the background.
    /// Shorter turns are left out: a redraw alone can look like work.
    pub(super) fn notify_finished_turns(&mut self, now: Instant) {
        let state = self.snapshot();
        let working = state.panes_with(Status::Working);
        let ready = state.panes_with(Status::Ready);
        let finished = finished_turns(&mut self.working_since, &working, &ready, now);
        if self.window_focused || !self.options.config.ui.notifications {
            return;
        }
        let state = self.snapshot();
        for pane in finished {
            let title = format!("{} is done", state.pane_label(pane));
            desktop::notify(&title, &wording::pane_place(&state, pane).unwrap_or_default());
        }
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

    /// Carries out an action; returns whether the application should quit.
    pub(super) fn perform(&mut self, action: Action) -> bool {
        match action {
            Action::Command(Command::Git(request)) => self.send_git(request),
            Action::Command(command) => self.engine.send(command),
            Action::Rename(target) => {
                // Only a name the user gave is edited; an empty field goes
                // back to the default, which follows what runs.
                let current = self.snapshot().custom_name(target).unwrap_or_default();
                self.dialog = Some(Dialog::rename(target, &current));
            }
            Action::NewProject => {
                let folder = self
                    .snapshot()
                    .focused_pane()
                    .and_then(|pane| self.workspace.find_pane(pane))
                    .map_or_else(|| "~".to_owned(), |(_, _, pane)| views::display_path(&pane.cwd));
                self.dialog = Some(Dialog::new_project(&folder));
            }
            Action::ChangeFolder(project) => {
                if let Some(project) = self.workspace.project(project) {
                    let folder = views::display_path(&project.root);
                    self.dialog = Some(Dialog::change_folder(project.id, &project.name, &folder));
                }
            }
            Action::ProjectSettings(project) => self.open_project_settings(project),
            Action::OpenSessions(project) => self.picker = Some(Picker::new_tab(project)),
            Action::CopySelection => self.perform_copy(),
            Action::Paste(pane) => match self.clipboard.paste() {
                Some(text) => {
                    self.engine.send(Command::Pane { pane, input: PaneInput::Paste(text) });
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
                let state = self.snapshot();
                let busy = self.workspace.find_tab(tab).map_or(0, |(_, tab)| {
                    tab.panes.iter().filter(|pane| state.pane_busy(pane.id)).count()
                });
                let busy = (busy > 0).then(|| format!("{} in this tab.", still_running(busy)));
                self.send_unless_busy(Command::CloseTab { tab }, "Close tab?", busy);
            }
            Action::RemoveProject(project) => self.ask_to_remove(project),
            Action::RequestQuit => {
                let state = self.snapshot();
                let busy = self.workspace.panes().filter(|pane| state.pane_busy(pane.id)).count();
                if busy == 0 {
                    return true;
                }
                self.dialog = Some(Dialog::confirm(
                    &format!("Quit {}?", meta::APP_DISPLAY_NAME),
                    vec![
                        format!("{}.", still_running(busy)),
                        "The layout is saved; running programs are stopped.".into(),
                    ],
                    "Quit",
                    Action::Quit,
                ));
            }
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

    /// Asks whether to remove `project`.
    fn ask_to_remove(&mut self, project: ProjectId) {
        let Some(found) = self.workspace.project(project) else { return };
        let terminals = found.tabs.iter().map(|tab| tab.panes.len()).sum();
        self.dialog = Some(Dialog::confirm(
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
            ],
            "Remove",
            Action::Command(Command::RemoveProject { project }),
        ));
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
            None => self.engine.send(command),
        }
    }

    pub(super) fn confirm_dialog(&mut self) -> bool {
        let Some(dialog) = self.dialog.take() else { return false };
        let value =
            dialog.input.as_ref().map(|input| input.value().trim().to_owned()).unwrap_or_default();
        let error = match &dialog.on_confirm {
            OnConfirm::Rename(target) => {
                self.engine.send(Command::Rename { target: *target, name: value });
                None
            }
            OnConfirm::CreateProject => project_folder(&value)
                .map(|root| self.engine.send(Command::CreateProject { name: None, root }))
                .err(),
            OnConfirm::ChangeFolder(project) => project_folder(&value)
                .map(|root| self.engine.send(Command::SetProjectRoot { project: *project, root }))
                .err(),
            OnConfirm::ProjectSettings(_) => match &dialog.settings {
                Some(settings) => self.save_project_settings(settings).err(),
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
            OnConfirm::Close => None,
        };
        // What cannot be done is said in the dialog, which stays open.
        if let Some(error) = error {
            self.dialog = Some(Dialog { error: Some(error), ..dialog });
        }
        false
    }

    /// Opens the settings of `project`.
    fn open_project_settings(&mut self, project: ProjectId) {
        let Some(project) = self.workspace.project(project) else { return };
        let folder = views::display_path(&project.root);
        let key = &self.options.config.keys.hide_projects;
        let key = if key.trim().is_empty() { String::new() } else { crate::keys::label(key) };
        self.dialog = Some(Dialog::project_settings(project, &folder, &key));
    }

    /// Sends what changed in a project's settings; says what cannot be
    /// saved, and then saves nothing.
    fn save_project_settings(
        &mut self,
        settings: &views::project_settings::ProjectSettings,
    ) -> Result<(), String> {
        let Some(project) = self.workspace.project(settings.project) else { return Ok(()) };
        let id = project.id;
        let name = settings.name.value().trim();
        if name.is_empty() {
            return Err("Enter a name for the project".to_owned());
        }
        let folder = settings.folder.value().trim();
        let root = if folder == views::display_path(&project.root) {
            None
        } else {
            Some(project_folder(folder)?).filter(|root| *root != project.root)
        };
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
        self.engine.send(Command::Pane { pane, input: PaneInput::Paste(text) });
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
        self.engine.send(Command::Pane { pane, input: PaneInput::Paste(text) });
        self.shelf.mark_pasted(path);
        self.selection = None;
        self.tools.focus(None);
    }

    /// Opens `file` in the configured editor: in a split beside the
    /// focused terminal, or in a new tab in the folder `cwd`, where the
    /// file browser then shows the same. An image or another file that is
    /// not text opens in the app the system chose for it instead.
    pub(super) fn edit(&mut self, file: PathBuf, cwd: Option<PathBuf>, split: bool) {
        if !engine::is_text(&file) {
            self.perform(Action::OpenWithSystem(file));
            return;
        }
        let editor = match self.options.config.ui.editor.trim() {
            "" => "nano".to_owned(),
            editor => editor.to_owned(),
        };
        let launch = Launch::Edit { editor, file };
        let state = self.snapshot();
        let command = match (split, state.focused_pane(), state.active_project()) {
            (true, Some(pane), _) => {
                Command::SplitPane { pane, axis: Axis::Horizontal, launch: Some(launch) }
            }
            (_, _, Some(project)) => {
                Command::CreateTab { project: project.id, launch: Some(launch), cwd }
            }
            (_, _, None) => return,
        };
        self.engine.send(command);
        // The editor gets the keys.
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
        self.engine.send(ViewCommand::SelectTool { tool: Tool::Files }.into());
        self.tools.focus(Some(Tool::Files));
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
            self.engine.send(Command::Pane { pane, input });
        }
    }

    pub(super) fn toast(&mut self, message: impl Into<String>, kind: ToastKind) {
        self.toasts.push(Toast::new(message, kind));
    }
}

/// "1 program is still running", "3 programs are …".
fn still_running(count: usize) -> String {
    if count == 1 {
        "1 program is still running".into()
    } else {
        format!("{count} programs are still running")
    }
}

/// The folder of a project, as typed; why it cannot be one otherwise.
fn project_folder(folder: &str) -> Result<PathBuf, String> {
    if folder.is_empty() {
        return Err("Enter the folder of the project".to_owned());
    }
    let root = expand_home(folder);
    if root.is_dir() { Ok(root) } else { Err(format!("{folder} is not a folder")) }
}

/// The folder `path` names, with `~` for the home folder and without a
/// trailing `/`, which other programs leave out of the folders they name.
/// `~user` is not expanded.
pub(super) fn expand_home(path: &str) -> PathBuf {
    let in_home = match path.strip_prefix('~') {
        Some("") => Some(""),
        Some(rest) => rest.strip_prefix('/'),
        None => None,
    };
    let path = match (in_home, std::env::home_dir()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(path),
    };
    path.components().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_long_turns_that_end_ready_are_told() {
        let (long, short, asks) = (PaneId::new(), PaneId::new(), PaneId::new());
        let start = Instant::now();
        let mut since = HashMap::new();
        let all = [long, short, asks];
        assert_eq!(finished_turns(&mut since, &all, &[], start), []);
        // A redraw later: the short one is new to work.
        since.insert(short, start + Duration::from_secs(9));
        let end = start + Duration::from_secs(12);
        assert_eq!(finished_turns(&mut since, &[], &[long, short], end), [long]);
        // The one asking now is told by its own notification; none is
        // remembered as working any longer.
        assert!(since.is_empty());
    }

    #[test]
    fn expands_only_the_users_own_home() {
        let home = std::env::home_dir().unwrap();
        assert_eq!(expand_home("~"), home);
        assert_eq!(expand_home("~/code/"), home.join("code"));
        assert_eq!(expand_home("~other/code"), PathBuf::from("~other/code"));
        assert_eq!(expand_home("/tmp/"), PathBuf::from("/tmp"));
    }
}
