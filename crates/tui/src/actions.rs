//! Things the user can do. Buttons, menu items, dialogs and keys all produce
//! an [`Action`]; the app performs it in one place.

use std::path::{Path, PathBuf};

use model::{Axis, PaneId, ProjectId, TabId, Target};
use protocol::{Command, EntryKind, SyncMode, ViewCommand};

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Send a command to the engine.
    Command(Command),
    /// Open the rename dialog.
    Rename(Target),
    /// Open the dialog for a new project.
    NewProject,
    /// Open the color menu of a project.
    /// Opens a project's settings.
    ProjectSettings(ProjectId),
    /// Ask for another folder of a project, e.g. after it was renamed.
    ChangeFolder(ProjectId),
    /// Open the session picker of a project.
    OpenSessions(ProjectId),
    /// Pair this computer through the pairing link of another floon.
    Pair(String),
    CopySelection,
    Paste(PaneId),
    /// Close after confirmation if programs are running.
    ClosePane(PaneId),
    CloseTab(TabId),
    RemoveProject(ProjectId),
    /// Open a file in the editor: in a new tab in the folder `cwd`, or in
    /// a split beside the focused terminal.
    Edit {
        file: PathBuf,
        cwd: Option<PathBuf>,
        split: bool,
    },
    /// Type a path into the focused terminal.
    InsertPath(PathBuf),
    /// Paste a screenshot into a terminal, the focused one if `None`, as
    /// dropping its file there would.
    PasteScreenshot {
        path: PathBuf,
        pane: Option<PaneId>,
    },
    /// Take a screenshot off the list; the file stays.
    DismissScreenshot(PathBuf),
    /// Open a file or folder in the app the system chose for it.
    OpenWithSystem(PathBuf),
    /// Put text on the clipboard, e.g. a path.
    CopyText(String),
    /// Ask for the name of a new file or folder in `folder`.
    NewEntry {
        folder: PathBuf,
        kind: EntryKind,
    },
    /// Ask for a new name of a file or folder.
    RenameEntry(PathBuf),
    /// Ask whether to move a file or folder to the trash.
    TrashEntry(PathBuf),
    /// Show a file in the file browser: unfold the folders down to it and
    /// select it.
    ShowInFiles(PathBuf),
    /// Shows the changes of the changed files in the diff viewer, from
    /// this one.
    ShowChanges(PathBuf),
    /// Quit after confirmation if programs are running.
    RequestQuit,
    Quit,
}

impl Action {
    /// The project, tab or pane the action is about, if one. An action
    /// whose target is gone has nothing to do.
    #[must_use]
    pub fn target(&self) -> Option<Target> {
        match self {
            Self::Command(command) => command.target(),
            Self::Rename(target) => Some(*target),
            Self::ProjectSettings(project)
            | Self::ChangeFolder(project)
            | Self::OpenSessions(project)
            | Self::RemoveProject(project) => Some(Target::Project(*project)),
            Self::Paste(pane)
            | Self::ClosePane(pane)
            | Self::PasteScreenshot { pane: Some(pane), .. } => Some(Target::Pane(*pane)),
            Self::CloseTab(tab) => Some(Target::Tab(*tab)),
            Self::NewProject
            | Self::Pair(_)
            | Self::CopySelection
            | Self::Edit { .. }
            | Self::InsertPath(_)
            | Self::PasteScreenshot { pane: None, .. }
            | Self::DismissScreenshot(_)
            | Self::OpenWithSystem(_)
            | Self::CopyText(_)
            | Self::NewEntry { .. }
            | Self::RenameEntry(_)
            | Self::TrashEntry(_)
            | Self::ShowInFiles(_)
            | Self::ShowChanges(_)
            | Self::RequestQuit
            | Self::Quit => None,
        }
    }
}

/// An entry of a context menu.
#[derive(Debug, Clone, PartialEq)]
pub struct MenuEntry {
    pub label: String,
    pub action: Action,
    pub danger: bool,
    /// The key that does the same, shown on the right.
    pub shortcut: Option<&'static str>,
    /// Starts a new group: a line is drawn above it.
    pub divided: bool,
}

impl MenuEntry {
    #[must_use]
    pub fn new(label: &str, action: Action) -> Self {
        Self { label: label.to_owned(), action, danger: false, shortcut: None, divided: false }
    }

    #[must_use]
    pub fn danger(label: &str, action: Action) -> Self {
        Self { danger: true, ..Self::new(label, action) }
    }

    #[must_use]
    pub fn shortcut(self, key: &'static str) -> Self {
        Self { shortcut: Some(key), ..self }
    }

    #[must_use]
    pub fn divided(self) -> Self {
        Self { divided: true, ..self }
    }
}

#[must_use]
pub fn project_menu(project: ProjectId) -> Vec<MenuEntry> {
    vec![
        MenuEntry::new(
            "New terminal",
            Action::Command(Command::CreateTab { project, launch: None, cwd: None }),
        ),
        MenuEntry::new("Agent sessions…", Action::OpenSessions(project)),
        MenuEntry::new("Settings…", Action::ProjectSettings(project)),
        MenuEntry::danger("Remove project", Action::RemoveProject(project)),
    ]
}

/// Every tab of a project, to reach tabs that do not fit the tab strip.
#[must_use]
pub fn tab_list(tabs: impl IntoIterator<Item = (TabId, String)>) -> Vec<MenuEntry> {
    tabs.into_iter()
        .enumerate()
        .map(|(index, (tab, label))| {
            MenuEntry::new(
                &format!("{} {label}", index + 1),
                Action::Command(ViewCommand::SelectTab { tab }.into()),
            )
        })
        .collect()
}

#[must_use]
pub fn tab_menu(tab: TabId) -> Vec<MenuEntry> {
    vec![
        MenuEntry::new("Rename…", Action::Rename(Target::Tab(tab))),
        MenuEntry::danger("Close tab", Action::CloseTab(tab)),
    ]
}

/// What to do with a screenshot.
#[must_use]
pub fn screenshot_menu(path: &Path) -> Vec<MenuEntry> {
    vec![
        MenuEntry::new("Paste", Action::PasteScreenshot { path: path.to_owned(), pane: None }),
        MenuEntry::new("Open", Action::OpenWithSystem(path.to_owned())),
        MenuEntry::new("Copy path", Action::CopyText(path.display().to_string())),
        MenuEntry::new("Remove from list", Action::DismissScreenshot(path.to_owned())),
    ]
}

/// The ways to split a pane.
#[must_use]
pub fn split_menu(pane: PaneId) -> Vec<MenuEntry> {
    vec![
        MenuEntry::new(
            "Split right",
            Action::Command(Command::SplitPane { pane, axis: Axis::Horizontal, launch: None }),
        ),
        MenuEntry::new(
            "Split down",
            Action::Command(Command::SplitPane { pane, axis: Axis::Vertical, launch: None }),
        ),
    ]
}

/// Whether the agent session in a pane syncs, for its menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneSync {
    /// No agent session runs there, or floon doesn't sync.
    Unavailable,
    Off,
    On,
}

/// What can be done about a pane's sync.
#[must_use]
pub fn sync_menu(pane: PaneId, sync: PaneSync) -> Vec<MenuEntry> {
    let set = |mode| Action::Command(Command::SetSync { pane, mode });
    match sync {
        PaneSync::Unavailable => Vec::new(),
        PaneSync::Off => vec![MenuEntry::new("Sync this session", set(SyncMode::Private))],
        PaneSync::On => vec![
            MenuEntry::new("Sync now", Action::Command(Command::SyncNow { pane })),
            MenuEntry::new("Stop syncing", set(SyncMode::Off)),
        ],
    }
}

#[must_use]
pub fn pane_menu(pane: PaneId, has_selection: bool, sync: PaneSync) -> Vec<MenuEntry> {
    let mut entries = Vec::new();
    if has_selection {
        entries.push(MenuEntry::new("Copy", Action::CopySelection));
    }
    entries.push(MenuEntry::new("Paste", Action::Paste(pane)));
    entries.extend(split_menu(pane));
    let mut synced = sync_menu(pane, sync);
    if let Some(first) = synced.first_mut() {
        first.divided = true;
    }
    entries.extend(synced);
    let rename = MenuEntry::new("Rename…", Action::Rename(Target::Pane(pane)));
    entries.push(if sync == PaneSync::Unavailable { rename } else { rename.divided() });
    entries.push(MenuEntry::danger("Close terminal", Action::ClosePane(pane)));
    entries
}

/// An entry of the file browser, as its context menu needs it.
#[derive(Debug, Clone, Copy)]
pub struct FileEntry<'a> {
    pub path: &'a Path,
    pub kind: EntryKind,
    /// One of the folders at the top, where terminals are: it is not
    /// renamed or deleted from here.
    pub root: bool,
    /// A file of text, for the editor; else it opens in the app the
    /// system chose for it.
    pub text: bool,
    /// A file git lists as changed: its diff can be shown.
    pub changed: bool,
}

/// Shortcuts of the file browser, shown in its menu.
pub mod file_keys {
    pub const RENAME: &str = "F2";
    pub const DELETE: &str = "Del";
}

/// What can be done with an entry of the file browser, in groups like in
/// editors: open, create, change, then use its path. New entries go into
/// the folder, or beside the file. `root` is the folder at the top of the
/// tree it is in, where its editor starts; `project` is where a terminal
/// opened in a folder goes. Its path is inserted into the terminal
/// (relative to it), or copied whole for elsewhere.
#[must_use]
pub fn file_menu(
    entry: FileEntry<'_>,
    root: Option<&Path>,
    project: Option<ProjectId>,
) -> Vec<MenuEntry> {
    let FileEntry { path, kind, .. } = entry;
    let folder = kind == EntryKind::Folder;
    let mut entries = Vec::new();
    if folder {
        if let Some(project) = project {
            let create = Command::CreateTab { project, launch: None, cwd: Some(path.to_owned()) };
            entries.push(MenuEntry::new("New terminal here", Action::Command(create)));
        }
    } else if entry.text {
        let edit =
            |split| Action::Edit { file: path.to_owned(), cwd: root.map(Path::to_owned), split };
        entries.push(MenuEntry::new("Open", edit(false)));
        entries.push(MenuEntry::new("Open in split", edit(true)));
    } else {
        entries.push(MenuEntry::new("Open", Action::OpenWithSystem(path.to_owned())));
    }
    if entry.changed && !folder {
        entries.push(MenuEntry::new("Show diff", Action::ShowChanges(path.to_owned())));
    }
    let parent = if folder { Some(path) } else { path.parent() };
    if let Some(parent) = parent {
        let mut created = new_entry_menu(parent);
        if let Some(first) = created.first_mut().filter(|_| !entries.is_empty()) {
            first.divided = true;
        }
        entries.extend(created);
    }
    if !entry.root {
        entries.push(
            MenuEntry::new("Rename…", Action::RenameEntry(path.to_owned()))
                .shortcut(file_keys::RENAME)
                .divided(),
        );
        entries.push(
            MenuEntry::danger("Delete…", Action::TrashEntry(path.to_owned()))
                .shortcut(file_keys::DELETE),
        );
    }
    let mut paths = path_entries(path);
    paths[0].divided = true;
    entries.extend(paths);
    if folder || entry.text {
        entries
            .push(MenuEntry::new("Open with default app", Action::OpenWithSystem(path.to_owned())));
    }
    entries
}

/// Creating a file or folder in `folder`.
#[must_use]
pub fn new_entry_menu(folder: &Path) -> Vec<MenuEntry> {
    let new = |kind| Action::NewEntry { folder: folder.to_owned(), kind };
    vec![
        MenuEntry::new("New file…", new(EntryKind::File)),
        MenuEntry::new("New folder…", new(EntryKind::Folder)),
    ]
}

/// What can be done with a changed file of the git panel; `cwd` is where
/// its editor starts. A deleted file has only its changes to show.
#[must_use]
pub fn change_menu(path: &Path, deleted: bool, cwd: Option<&Path>) -> Vec<MenuEntry> {
    let mut entries =
        vec![MenuEntry::new("Show diff", Action::ShowChanges(path.to_owned())).shortcut("Ctrl+D")];
    if !deleted {
        let edit =
            |split| Action::Edit { file: path.to_owned(), cwd: cwd.map(Path::to_owned), split };
        entries.push(MenuEntry::new("Open", edit(false)).shortcut("F4").divided());
        entries.push(MenuEntry::new("Open in split", edit(true)));
        entries.push(MenuEntry::new("Show in files", Action::ShowInFiles(path.to_owned())));
    }
    let mut paths = path_entries(path);
    if let Some(first) = paths.first_mut().filter(|_| !entries.is_empty()) {
        first.divided = true;
    }
    entries.extend(paths);
    entries
}

/// Using a path: typed into the terminal, or copied for elsewhere.
fn path_entries(path: &Path) -> Vec<MenuEntry> {
    vec![
        MenuEntry::new("Insert path", Action::InsertPath(path.to_owned())),
        MenuEntry::new("Copy path", Action::CopyText(path.to_string_lossy().into_owned())),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(entries: &[MenuEntry]) -> Vec<&str> {
        entries.iter().map(|entry| entry.label.as_str()).collect()
    }

    #[test]
    fn a_changed_file_shows_its_diff_from_the_files() {
        let path = Path::new("/p/src/main.rs");
        let file =
            |changed| FileEntry { path, kind: EntryKind::File, root: false, text: true, changed };
        let changed = file_menu(file(true), None, None);
        assert_eq!(labels(&changed)[..3], ["Open", "Open in split", "Show diff"]);
        assert!(matches!(&changed[2].action, Action::ShowChanges(shown) if shown == path));
        assert!(!labels(&file_menu(file(false), None, None)).contains(&"Show diff"));
        let folder =
            FileEntry { path, kind: EntryKind::Folder, root: false, text: true, changed: true };
        assert!(!labels(&file_menu(folder, None, None)).contains(&"Show diff"));
    }
}
