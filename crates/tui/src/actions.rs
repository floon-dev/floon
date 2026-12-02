//! Things the user can do. Buttons, menu items, dialogs and keys all produce
//! an [`Action`]; the app performs it in one place.

use std::path::{Path, PathBuf};

use model::{Axis, PaneId, ProjectId, TabId, Target};
use protocol::{Command, ViewCommand};

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Send a command to the engine.
    Command(Command),
    /// Open the rename dialog.
    Rename(Target),
    /// Open the dialog for a new project.
    NewProject,
    /// Open the color menu of a project.
    ChooseColor(ProjectId),
    /// Open the session picker of a project.
    OpenSessions(ProjectId),
    CopySelection,
    Paste(PaneId),
    /// Close after confirmation if programs are running.
    ClosePane(PaneId),
    CloseTab(TabId),
    RemoveProject(ProjectId),
    /// Type a path into the focused terminal.
    InsertPath(PathBuf),
    /// Open a file or folder in the app the system chose for it.
    OpenWithSystem(PathBuf),
    /// Put text on the clipboard, e.g. a path.
    CopyText(String),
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
            Self::ChooseColor(project)
            | Self::OpenSessions(project)
            | Self::RemoveProject(project) => Some(Target::Project(*project)),
            Self::Paste(pane) | Self::ClosePane(pane) => Some(Target::Pane(*pane)),
            Self::CloseTab(tab) => Some(Target::Tab(*tab)),
            Self::NewProject
            | Self::CopySelection
            | Self::InsertPath(_)
            | Self::OpenWithSystem(_)
            | Self::CopyText(_)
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
}

impl MenuEntry {
    fn new(label: &str, action: Action) -> Self {
        Self { label: label.to_owned(), action, danger: false }
    }

    fn danger(label: &str, action: Action) -> Self {
        Self { danger: true, ..Self::new(label, action) }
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
        MenuEntry::new("Rename…", Action::Rename(Target::Project(project))),
        MenuEntry::new("Color…", Action::ChooseColor(project)),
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

/// The ways to split a pane.
#[must_use]
pub fn split_menu(pane: PaneId) -> Vec<MenuEntry> {
    vec![
        MenuEntry::new(
            "Split right",
            Action::Command(Command::SplitPane { pane, axis: Axis::Horizontal }),
        ),
        MenuEntry::new(
            "Split down",
            Action::Command(Command::SplitPane { pane, axis: Axis::Vertical }),
        ),
    ]
}

#[must_use]
pub fn pane_menu(pane: PaneId, has_selection: bool) -> Vec<MenuEntry> {
    let mut entries = Vec::new();
    if has_selection {
        entries.push(MenuEntry::new("Copy", Action::CopySelection));
    }
    entries.push(MenuEntry::new("Paste", Action::Paste(pane)));
    entries.extend(split_menu(pane));
    entries.extend([
        MenuEntry::new("Rename…", Action::Rename(Target::Pane(pane))),
        MenuEntry::danger("Close terminal", Action::ClosePane(pane)),
    ]);
    entries
}

/// What can be done with an entry of the file browser. `root` is the
/// folder at the top of the tree it is in, which relative paths start
/// from; `project` is where a terminal opened in a folder goes.
#[must_use]
pub fn file_menu(
    path: &Path,
    folder: bool,
    root: Option<&Path>,
    project: Option<ProjectId>,
) -> Vec<MenuEntry> {
    let mut entries = vec![MenuEntry::new("Insert path", Action::InsertPath(path.to_owned()))];
    if folder && let Some(project) = project {
        let create = Command::CreateTab { project, launch: None, cwd: Some(path.to_owned()) };
        entries.push(MenuEntry::new("New terminal here", Action::Command(create)));
    }
    entries.push(MenuEntry::new("Open with default app", Action::OpenWithSystem(path.to_owned())));
    entries
        .push(MenuEntry::new("Copy path", Action::CopyText(path.to_string_lossy().into_owned())));
    if let Some(relative) = root
        .and_then(|root| path.strip_prefix(root).ok())
        .filter(|relative| !relative.as_os_str().is_empty())
    {
        entries.push(MenuEntry::new(
            "Copy relative path",
            Action::CopyText(relative.to_string_lossy().into_owned()),
        ));
    }
    entries
}
