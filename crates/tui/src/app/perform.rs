//! What the user's actions do: commands to the engine, dialogs to confirm
//! or name things, the clipboard, and what the interface tells the user.

use std::path::{Path, PathBuf};

use protocol::{Activity, Command, PaneInput, Snapshot, Status, ViewCommand};
use ratatui::layout::Position;

use super::App;
use crate::{
    actions::{self, Action},
    desktop,
    hit::{Hit, ShellButton},
    views::{
        self,
        dialog::{Dialog, OnConfirm},
        files::{self, Outcome},
        menu::Menu,
        sessions::SessionPicker,
        toast::{Toast, ToastKind},
        wording,
    },
};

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
            Action::ChooseColor(project) => {
                let at = self.below(Hit::Project(project), 4);
                if let Some(current) = self.workspace.project(project).map(|p| p.color) {
                    self.menu = Some(Menu::colors(at, project, current));
                }
            }
            Action::OpenSessions(project) => self.picker = Some(SessionPicker::new(project)),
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
            Action::RemoveProject(project) => {
                let Some(found) = self.workspace.project(project) else { return false };
                let terminals = found.tabs.iter().map(|tab| tab.panes.len()).sum();
                self.dialog = Some(Dialog::confirm(
                    "Remove project?",
                    vec![
                        format!("Removes \"{}\" from {}.", found.name, meta::APP_DISPLAY_NAME),
                        match terminals {
                            0 => "Files are not touched.".to_owned(),
                            1 => "Its terminal will be closed. Files are not touched.".to_owned(),
                            _ => format!(
                                "Its {terminals} terminals will be closed. Files are not touched."
                            ),
                        },
                    ],
                    "Remove",
                    Action::Command(Command::RemoveProject { project }),
                ));
            }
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
            Action::InsertPath(path) => self.insert_path(&path),
            Action::OpenWithSystem(path) => {
                if let Err(err) = desktop::open_with_system(&path) {
                    self.toast(format!("Cannot open {}: {err}", path.display()), ToastKind::Error);
                }
            }
            Action::CopyText(text) => match self.clipboard.copy(&text) {
                Ok(()) => self.toast(format!("Copied {text}"), ToastKind::Info),
                Err(err) => self.toast(format!("Copy failed: {err}"), ToastKind::Error),
            },
            Action::Quit => return true,
        }
        false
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
        match dialog.on_confirm {
            OnConfirm::Rename(target) => {
                self.engine.send(Command::Rename { target, name: value });
                false
            }
            OnConfirm::CreateProject => {
                let root = expand_home(&value);
                if !value.is_empty() && root.is_dir() {
                    self.engine.send(Command::CreateProject { name: None, root });
                } else {
                    let message = if value.is_empty() {
                        "Enter the folder of the project".to_owned()
                    } else {
                        format!("{value} is not a folder")
                    };
                    self.toast(message, ToastKind::Error);
                    self.dialog = Some(Dialog { on_confirm: OnConfirm::CreateProject, ..dialog });
                }
                false
            }
            OnConfirm::Perform(action) => self.perform(action),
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
        self.files.focused = false;
    }

    /// Carries out what a key or click in the file browser asked for.
    pub(super) fn on_files_outcome(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::None => {}
            Outcome::Expand(folder, expanded) => {
                self.engine.send(ViewCommand::SetFolderExpanded { folder, expanded }.into());
            }
            Outcome::Insert(path) => self.insert_path(&path),
            Outcome::Leave => self.files.focused = false,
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

/// The folder `path` names, with `~` for the home folder and without a
/// trailing `/`, which other programs leave out of the folders they name.
/// `~user` is not expanded.
fn expand_home(path: &str) -> PathBuf {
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
    fn expands_only_the_users_own_home() {
        let home = std::env::home_dir().unwrap();
        assert_eq!(expand_home("~"), home);
        assert_eq!(expand_home("~/code/"), home.join("code"));
        assert_eq!(expand_home("~other/code"), PathBuf::from("~other/code"));
        assert_eq!(expand_home("/tmp/"), PathBuf::from("/tmp"));
    }
}
