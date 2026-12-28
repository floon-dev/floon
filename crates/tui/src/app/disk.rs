//! What the user interface asks the service about files and folders, whose
//! disk it is: it never looks itself. What the user did goes on with the
//! answer.

use std::path::{Path, PathBuf};

use model::{Axis, ProjectId};
use protocol::{
    Command, DiskReply, DiskRequest, EntryKind, FoundFolders, Launch, RequestId, ViewCommand,
};
use ratatui::layout::Position;

use super::App;
use crate::{
    actions::{self, Action},
    views::{
        menu::Menu,
        picker::{Entry, Picker},
        toast::ToastKind,
    },
    widgets::TextInput,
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
    /// The folder picker lists what is found for what was typed.
    Folders(String),
    /// A project gets the folder made: the one named, or else a new one.
    NewFolder(Option<ProjectId>),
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
            (DiskAsk::Folders(typed), Ok(DiskReply::Folders { folders, create })) => {
                self.list_folders(typed, FoundFolders { folders, create });
            }
            (DiskAsk::NewFolder(project), Ok(DiskReply::Folder { root })) => {
                if self.picker.as_mut().is_some_and(|picker| picker.folder_choice().is_some()) {
                    self.picker = None;
                }
                self.use_folder(project, root);
            }
            (DiskAsk::Picture(path), Ok(DiskReply::Picture { data, .. })) => {
                self.shelf.thumbnails.make(path, data);
                return false;
            }
            (DiskAsk::Picture(path), Err(_)) => {
                return self.shelf.thumbnails.failed(&path) && self.shelf.shown();
            }
            (
                DiskAsk::Open { .. }
                | DiskAsk::Menu(_)
                | DiskAsk::Folders(_)
                | DiskAsk::NewFolder(_),
                Err(why),
            ) => {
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
        let of_plugins = self.file_plugin_entry(entry.path);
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
        let done = checked.and_then(|root| match &dialog.settings {
            Some(settings) => self.save_project_settings(settings, Some(root)),
            None => Ok(()),
        });
        if let Err(error) = done {
            self.dialog = Some(crate::views::dialog::Dialog { error: Some(error), ..dialog });
        }
    }

    /// Lists folders for a new project, or for `project` to move to.
    pub(super) fn open_folders(&mut self, project: Option<ProjectId>) {
        self.picker = Some(Picker::folders(project));
        self.find_folders();
    }

    /// Finds the folders for what is typed in the folder picker, if that is
    /// open. Until then it lists those found before.
    pub(super) fn find_folders(&mut self) {
        let Some(picker) = &mut self.picker else { return };
        let typed = picker.query.value().trim().to_owned();
        let Some(choice) = picker.folder_choice() else { return };
        choice.enter = false;
        self.ask_disk(DiskRequest::FindFolders { typed: typed.clone() }, DiskAsk::Folders(typed));
    }

    /// Lists what was found for `typed`, if that is still what is typed.
    fn list_folders(&mut self, typed: String, found: FoundFolders) {
        let Some(picker) = &mut self.picker else { return };
        if picker.query.value().trim() != typed {
            return;
        }
        let Some(choice) = picker.folder_choice() else { return };
        // Enter came first: it meant the best one. Making a folder waits
        // for the user to see that this is what it does.
        let enter = std::mem::take(&mut choice.enter) && !found.folders.is_empty();
        choice.answer(typed, found);
        picker.reset();
        self.keys_lead = true;
        if enter {
            self.choose_in_picker(0);
        }
    }

    /// Lists what is in the folder at `index` of the folder picker.
    pub(super) fn look_inside(&mut self, index: usize) {
        let ctx = self.view_context();
        let path = self.picker.as_ref().and_then(|picker| picker.path_inside(index, &ctx));
        let (total, rows) = self.picker_size();
        let (Some(path), Some(picker)) = (path, &mut self.picker) else { return };
        if picker.query.value() == path {
            // Inside of it already: on to the first folder there.
            picker.move_selection(1, total, rows);
            return;
        }
        picker.query = TextInput::new(&path);
        self.find_folders();
    }

    /// Takes the folder at `index` of the folder picker for the project;
    /// returns whether one is there.
    pub(super) fn choose_folder(&mut self, index: usize) -> bool {
        let ctx = self.view_context();
        let Some(picker) = &self.picker else { return false };
        let project = picker.project();
        match picker.entries(&ctx).get(index) {
            Some(Entry::Folder(folder, of)) => {
                let (root, of) = (folder.path.clone(), *of);
                self.picker = None;
                match (of, project) {
                    (None, _) => self.use_folder(project, root),
                    // A project has it already: the user goes there.
                    (Some(project), None) => {
                        self.engine.send(ViewCommand::SelectProject { project }.into());
                    }
                    (Some(_), Some(_)) => {}
                }
            }
            Some(Entry::NewFolder(shown)) => {
                let folder = PathBuf::from(shown);
                self.ask_disk(DiskRequest::CreateFolder { folder }, DiskAsk::NewFolder(project));
            }
            _ => return false,
        }
        true
    }

    /// Moves `project` to the folder `root`, or else makes a project of it.
    fn use_folder(&mut self, project: Option<ProjectId>, root: PathBuf) {
        self.engine.send(match project {
            Some(project) => Command::SetProjectRoot { project, root },
            None => Command::CreateProject { name: None, root },
        });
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
