//! What the user interface asks the service about files and folders, whose
//! disk it is: it never looks itself. What the user did goes on with the
//! answer.

use std::path::{Path, PathBuf};

use model::Axis;
use protocol::{Command, DiskReply, DiskRequest, EntryKind, Launch, RequestId};
use ratatui::layout::Position;

use super::App;
use crate::{
    actions::{self, Action},
    views::{dialog::OnConfirm, menu::Menu, toast::ToastKind},
};

/// What waits for an answer about the disk.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum DiskAsk {
    /// `file` opens: a text by `editor`, where the user asked for it.
    Open { file: PathBuf, editor: Option<Command> },
    /// The menu of a file opens.
    Menu(FileMenu),
    /// The dialog that names `folder` for a project is confirmed.
    Folder(String),
    /// The picture of a screenshot shows.
    Picture(PathBuf),
}

/// The context menu of a file in the file browser or its search.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct FileMenu {
    pub file: PathBuf,
    /// The folder shown that it is in.
    pub root: Option<PathBuf>,
    pub at: Position,
}

impl App {
    fn ask_disk(&mut self, request: DiskRequest, ask: DiskAsk) {
        let id = self.engine.send(Command::Disk(request));
        self.disk_asks.insert(id, ask);
    }

    /// Goes on with what waited for the answer to `request`; returns
    /// whether the UI has to be redrawn.
    pub(super) fn on_disk_answer(
        &mut self,
        request: RequestId,
        answer: Result<DiskReply, String>,
    ) -> bool {
        let Some(ask) = self.disk_asks.remove(&request) else { return false };
        match (ask, answer) {
            (DiskAsk::Open { file, editor }, Ok(DiskReply::File { text })) => {
                self.open_inspected(file, editor, text);
            }
            (DiskAsk::Menu(menu), Ok(DiskReply::File { text })) => self.open_file_menu(&menu, text),
            (DiskAsk::Folder(typed), Ok(DiskReply::Folder { root })) => {
                self.confirm_folder(&typed, Ok(root));
            }
            (DiskAsk::Folder(typed), Err(why)) => {
                self.confirm_folder(&typed, Err(why));
            }
            (DiskAsk::Picture(path), Ok(DiskReply::Picture { data, .. })) => {
                self.shelf.thumbnails.make(path, data);
                return false;
            }
            (DiskAsk::Picture(path), Err(_)) => {
                return self.shelf.thumbnails.failed(&path) && self.shelf.shown();
            }
            (DiskAsk::Open { .. } | DiskAsk::Menu(_), Err(why)) => {
                self.toast(why, ToastKind::Error);
            }
            (ask, Ok(reply)) => {
                tracing::warn!(?ask, ?reply, "unexpected answer about the disk");
                return false;
            }
        }
        true
    }

    /// Opens `file` in the configured editor: in a split beside the
    /// focused terminal, or in a new tab in the folder `cwd`, where the
    /// file browser then shows the same. An image or another file that is
    /// not text opens in the app the system chose for it instead.
    pub(super) fn edit(&mut self, file: PathBuf, cwd: Option<PathBuf>, split: bool) {
        let editor = match self.options.config.ui.editor.trim() {
            "" => "nano".to_owned(),
            editor => editor.to_owned(),
        };
        let launch = Launch::Edit { editor, file: file.clone() };
        let state = self.snapshot();
        let editor = match (split, state.focused_pane(), state.active_project()) {
            (true, Some(pane), _) => {
                Some(Command::SplitPane { pane, axis: Axis::Horizontal, launch: Some(launch) })
            }
            (_, _, Some(project)) => {
                Some(Command::CreateTab { project: project.id, launch: Some(launch), cwd })
            }
            (_, _, None) => None,
        };
        let inspect = DiskRequest::InspectFile { path: file.clone() };
        self.ask_disk(inspect, DiskAsk::Open { file, editor });
    }

    fn open_inspected(&mut self, file: PathBuf, editor: Option<Command>, text: bool) {
        if !text {
            self.perform(Action::OpenWithSystem(file));
        } else if let Some(command) = editor {
            self.engine.send(command);
            // The editor gets the keys.
            self.tools.focus(None);
        }
    }

    /// Opens the context menu of a file, which offers the editor for a
    /// text.
    pub(super) fn ask_file_menu(&mut self, menu: FileMenu) {
        self.forget_awaited_menu();
        let inspect = DiskRequest::InspectFile { path: menu.file.clone() };
        self.ask_disk(inspect, DiskAsk::Menu(menu));
    }

    /// The user went on: a menu not open yet would come in between.
    pub(super) fn forget_awaited_menu(&mut self) {
        self.disk_asks.retain(|_, ask| !matches!(ask, DiskAsk::Menu(_)));
    }

    fn open_file_menu(&mut self, menu: &FileMenu, text: bool) {
        let entry = actions::FileEntry {
            path: &menu.file,
            kind: EntryKind::File,
            root: false,
            text,
            changed: self.tools.files.has_diff(&menu.file),
        };
        let entries = self.file_menu(entry, menu.root.as_deref());
        self.menu = Some(Menu::new(menu.at, entries));
    }

    /// The menu of a file or folder, with what plugins add to it.
    pub(super) fn file_menu(
        &self,
        entry: actions::FileEntry<'_>,
        root: Option<&Path>,
    ) -> Vec<actions::MenuEntry> {
        let project = self.snapshot().active_project().map(|project| project.id);
        let of_plugins = self.file_plugin_entries(entry.path);
        let mut entries = actions::file_menu(entry, root, project);
        entries.extend(of_plugins);
        entries
    }

    /// Asks whether `folder`, typed in the dialog open, can be a
    /// project's. The dialog stays open until then.
    pub(super) fn check_folder(&mut self, folder: String) {
        let request = DiskRequest::CheckFolder { folder: PathBuf::from(&folder) };
        self.ask_disk(request, DiskAsk::Folder(folder));
    }

    /// Carries out the dialog that asked about the folder `typed`, if it
    /// still names it; what cannot be done is said in it.
    fn confirm_folder(&mut self, typed: &str, checked: Result<PathBuf, String>) {
        let Some(dialog) = self.dialog.take_if(|dialog| dialog.folder() == Some(typed)) else {
            return;
        };
        let done = checked.and_then(|root| {
            match (&dialog.on_confirm, &dialog.settings) {
                (OnConfirm::CreateProject, _) => {
                    self.engine.send(Command::CreateProject { name: None, root });
                }
                (OnConfirm::ChangeFolder(project), _) => {
                    self.engine.send(Command::SetProjectRoot { project: *project, root });
                }
                (_, Some(settings)) => self.save_project_settings(settings, Some(root))?,
                _ => {}
            }
            Ok(())
        });
        if let Err(error) = done {
            self.dialog = Some(crate::views::dialog::Dialog { error: Some(error), ..dialog });
        }
    }

    /// Asks for the pictures of the screenshots at `paths`.
    pub(super) fn ask_pictures(&mut self, paths: Vec<PathBuf>) {
        let (width, height) = self.shelf.thumbnails.pixels();
        for path in paths {
            let request = DiskRequest::ReadScreenshot { path: path.clone(), width, height };
            self.ask_disk(request, DiskAsk::Picture(path));
        }
    }
}
