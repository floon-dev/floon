//! Things the user can do. Buttons, menu items, dialogs and keys all produce
//! an [`Action`]; the app performs it in one place.

use std::{
    borrow::Cow,
    path::{Path, PathBuf},
};

use config::KeyConfig;
use model::{Axis, PaneId, Panel, PanelPlace, PluginView, ProjectId, TabId, Target};
use protocol::{
    Command, EntryKind, PluginId, PluginTarget, PluginViewIn, PromptSought, SyncMode, ViewCommand,
};

use crate::{hit::PluginSpot, views::plugin_view::Chosen};

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Send a command to the engine.
    Command(Command),
    /// Go to one of the user's prompts in an agent's terminal.
    ShowPrompt(PaneId, PromptSought),
    StopSeeking(PaneId),
    /// Open the rename dialog.
    Rename(Target),
    /// Open the dialog for a new project.
    NewProject,
    /// Open a project's settings.
    ProjectSettings(ProjectId),
    /// Ask for another folder of a project, e.g. after it was renamed.
    ChangeFolder(ProjectId),
    /// Open the session picker of a project.
    OpenSessions(ProjectId),
    /// Pair this computer through the pairing link of another floon.
    Pair(String),
    /// Open the Share dialog of a terminal's agent session.
    Share(PaneId),
    /// Ask whether to sync a terminal's agent session, saying what it does.
    AskToSync(PaneId),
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
    /// Something about the databases of a project.
    Database {
        project: ProjectId,
        action: DatabaseAction,
    },
    /// Something the table or console of a tab was asked to do.
    Sheet {
        tab: TabId,
        action: SheetAction,
    },
    /// Run a command of a plugin's.
    RunPlugin {
        plugin: PluginId,
        command: String,
        at: PluginTarget,
    },
    /// Show a view of a plugin's: its panel, or its tab in the project.
    OpenPluginView {
        view: PluginView,
        project: Option<ProjectId>,
    },
    /// Do something offered in a view of a plugin's.
    ActInPlugin {
        at: PluginViewIn,
        chosen: Chosen,
    },
    /// Do what stands at the bottom of a plugin's view with a key.
    PressPluginKey {
        spot: PluginSpot,
        index: usize,
    },
    /// Open an address in the browser.
    OpenAddress(String),
    /// List what the plugins do, to do it for this.
    ListPlugins(PluginTarget),
    /// Open a panel in a sidebar, at `place` or where it is.
    OpenPanel {
        panel: Panel,
        place: Option<PanelPlace>,
    },
    /// Give every project the panels that show now.
    UsePanelsEverywhere,
    /// Opens the Plugins dialog.
    ManagePlugins,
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
            | Self::RemoveProject(project)
            | Self::Database { project, .. } => Some(Target::Project(*project)),
            Self::Paste(pane)
            | Self::ShowPrompt(pane, _)
            | Self::StopSeeking(pane)
            | Self::Share(pane)
            | Self::AskToSync(pane)
            | Self::ClosePane(pane)
            | Self::PasteScreenshot { pane: Some(pane), .. } => Some(Target::Pane(*pane)),
            Self::RunPlugin { at, .. } | Self::ListPlugins(at) => {
                at.pane.map(Target::Pane).or(at.project.map(Target::Project))
            }
            Self::OpenPluginView { project, .. } => project.map(Target::Project),
            Self::ActInPlugin { at, .. } => Some(Target::Project(at.project)),
            Self::CloseTab(tab) | Self::Sheet { tab, .. } => Some(Target::Tab(*tab)),
            Self::NewProject
            | Self::PressPluginKey { .. }
            | Self::OpenAddress(_)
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
            | Self::ManagePlugins
            | Self::OpenPanel { .. }
            | Self::UsePanelsEverywhere
            | Self::RequestQuit
            | Self::Quit => None,
        }
    }
}

/// What can be done with the databases of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DatabaseAction {
    /// Opens a table of a connection in a tab.
    OpenTable {
        connection: String,
        table: String,
    },
    /// Opens the query console of a connection in a tab; from a table,
    /// with a statement that reads it.
    OpenConsole {
        connection: String,
        table: Option<String>,
    },
    /// Tells the size of a table, and what else its database knows of it.
    TableInfo {
        connection: String,
        table: String,
    },
    /// Lists the databases and their tables again.
    Refresh,
    /// Changes a saved database.
    Change(String),
    /// Asks whether to remove a saved database, by its id and name.
    AskToRemove {
        connection: String,
        name: String,
    },
    Remove(String),
    /// Allows changes to a database, or only reading.
    SetWritable {
        connection: String,
        writable: bool,
    },
}

/// What a table's or a console's tab was asked, once the user agreed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetAction {
    /// Run what the database asked to confirm.
    Confirmed,
    /// Submit the changes held.
    Submit,
    /// Open the row the selected value refers to.
    Follow,
    /// Edit the selected value in the larger editor.
    Edit,
    /// Set the selected value to NULL.
    SetNull,
}

/// The menu of a table's cell: going where its value refers to, if it
/// does, to the table `follows`; editing it, and setting it to NULL,
/// where it may be.
#[must_use]
pub fn cell_menu(tab: TabId, follows: Option<&str>, edit: bool, null: bool) -> Vec<MenuEntry> {
    let act = |action| Action::Sheet { tab, action };
    let mut entries = Vec::new();
    if let Some(table) = follows {
        entries.push(
            MenuEntry::new(&format!("Go to {table}"), act(SheetAction::Follow)).shortcut("Ctrl+B"),
        );
    }
    if edit {
        let entry = MenuEntry::new("Edit…", act(SheetAction::Edit)).shortcut("Shift+F2");
        entries.push(if follows.is_some() { entry.divided() } else { entry });
    }
    if null {
        entries.push(MenuEntry::new("Set NULL", act(SheetAction::SetNull)).shortcut("Ctrl+Alt+N"));
    }
    entries
}

/// What a menu of the Database tool is about.
#[derive(Debug, Clone, Copy)]
pub enum DatabaseItem<'a> {
    /// A database; `env` is the `.env` that names it, if one does.
    Connection {
        id: &'a str,
        name: &'a str,
        env: Option<&'a Path>,
    },
    /// A folder of a database's tables or views.
    Folder,
    Table {
        connection: &'a str,
        table: &'a str,
    },
}

/// The context menu of an entry of the Database tool.
#[must_use]
pub fn database_menu(project: ProjectId, item: DatabaseItem<'_>) -> Vec<MenuEntry> {
    let action = |action| Action::Database { project, action };
    let refresh = MenuEntry::new("Refresh", action(DatabaseAction::Refresh)).shortcut("F5");
    let console = |connection: &str, table: Option<&str>| {
        let open = DatabaseAction::OpenConsole {
            connection: connection.to_owned(),
            table: table.map(str::to_owned),
        };
        MenuEntry::new("Query console", action(open))
    };
    match item {
        DatabaseItem::Connection { id, env: Some(env), .. } => vec![
            console(id, None),
            MenuEntry::new(
                "Open .env",
                Action::Edit {
                    file: env.to_owned(),
                    cwd: env.parent().map(Path::to_owned),
                    split: false,
                },
            )
            .divided(),
            refresh,
        ],
        DatabaseItem::Connection { id, name, env: None } => vec![
            console(id, None),
            MenuEntry::new("Change…", action(DatabaseAction::Change(id.to_owned())))
                .shortcut("F2")
                .divided(),
            refresh,
            MenuEntry::danger(
                "Remove…",
                action(DatabaseAction::AskToRemove {
                    connection: id.to_owned(),
                    name: name.to_owned(),
                }),
            )
            .divided(),
        ],
        DatabaseItem::Folder => vec![refresh],
        DatabaseItem::Table { connection, table } => vec![
            MenuEntry::new(
                "Open",
                action(DatabaseAction::OpenTable {
                    connection: connection.to_owned(),
                    table: table.to_owned(),
                }),
            )
            .shortcut("Enter"),
            console(connection, Some(table)),
            MenuEntry::new(
                "Table info…",
                action(DatabaseAction::TableInfo {
                    connection: connection.to_owned(),
                    table: table.to_owned(),
                }),
            )
            .divided(),
            MenuEntry::new("Copy name", Action::CopyText(table.to_owned())),
            refresh.divided(),
        ],
    }
}

/// An entry of a context menu.
#[derive(Debug, Clone, PartialEq)]
pub struct MenuEntry {
    pub label: String,
    pub action: Action,
    pub danger: bool,
    /// The key that does the same, shown on the right.
    pub shortcut: Option<Cow<'static, str>>,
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
        Self { shortcut: Some(key.into()), ..self }
    }

    #[must_use]
    pub fn divided(self) -> Self {
        Self { divided: true, ..self }
    }
}

/// A project's menu, in groups: working in it, using its folder `root`, and
/// the project itself. `new_tab` is the shortcut that opens a terminal, where
/// it does in this project.
#[must_use]
pub fn project_menu(project: ProjectId, root: &Path, new_tab: Option<String>) -> Vec<MenuEntry> {
    let terminal = Action::Command(Command::CreateTab { project, launch: None, cwd: None });
    let copy = Action::CopyText(root.to_string_lossy().into_owned());
    grouped([
        vec![
            MenuEntry {
                shortcut: new_tab.map(Cow::Owned),
                ..MenuEntry::new("New terminal", terminal)
            },
            MenuEntry::new("Agent sessions…", Action::OpenSessions(project)),
        ],
        vec![
            MenuEntry::new("Open in file manager", Action::OpenWithSystem(root.to_owned())),
            MenuEntry::new("Copy path", copy),
        ],
        vec![
            MenuEntry::new("Settings…", Action::ProjectSettings(project)),
            MenuEntry::danger("Remove project…", Action::RemoveProject(project)),
        ],
    ])
}

/// A menu with the entry of the plugins, if they have one: the last of what
/// is done with the thing. A group that ends with closing or removing it
/// stays below.
#[must_use]
pub fn with_plugins(mut entries: Vec<MenuEntry>, plugins: Option<MenuEntry>) -> Vec<MenuEntry> {
    let Some(plugins) = plugins else { return entries };
    let last = entries.iter().rposition(|entry| entry.divided).unwrap_or(0);
    if entries[last..].iter().any(|entry| entry.danger) {
        entries[last].divided = true;
        entries.insert(last, plugins);
    } else {
        entries.push(plugins);
    }
    entries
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

/// What a terminal's agent session offers: going to the user's prompts,
/// sharing and sync. A plain shell offers none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offers<'a> {
    pub share: bool,
    pub sync: PaneSync,
    /// The shortcuts, those for the prompts among them, where an agent runs.
    pub prompts: Option<&'a KeyConfig>,
}

/// Going to the prompts of the agent in `pane`.
fn prompt_menu(pane: PaneId, offers: Offers<'_>) -> Vec<MenuEntry> {
    let Some(keys) = offers.prompts else { return Vec::new() };
    let entry = |label: &str, prompt, key: &str| MenuEntry {
        shortcut: (!key.trim().is_empty()).then(|| crate::keys::label(key).into()),
        ..MenuEntry::new(label, Action::ShowPrompt(pane, prompt))
    };
    vec![
        entry("Previous prompt", PromptSought::Previous, &keys.previous_prompt),
        entry("Next prompt", PromptSought::Next, &keys.next_prompt),
    ]
}

/// What can be done about a pane's sync.
#[must_use]
pub fn sync_menu(pane: PaneId, sync: PaneSync) -> Vec<MenuEntry> {
    let set = |mode| Action::Command(Command::SetSync { pane, mode });
    match sync {
        PaneSync::Unavailable => Vec::new(),
        PaneSync::Off => vec![MenuEntry::new("Sync…", Action::AskToSync(pane))],
        PaneSync::On => vec![
            MenuEntry::new("Sync now", Action::Command(Command::SyncNow { pane })),
            MenuEntry::new("Stop syncing", set(SyncMode::Off)),
        ],
    }
}

/// Sharing and sync of the agent session in `pane`.
fn session_menu(pane: PaneId, offers: Offers<'_>) -> Vec<MenuEntry> {
    let share = offers.share.then(|| MenuEntry::new("Share…", Action::Share(pane)));
    share.into_iter().chain(sync_menu(pane, offers.sync)).collect()
}

/// The groups one after the other, a line between each; empty ones are
/// left out.
fn grouped(groups: impl IntoIterator<Item = Vec<MenuEntry>>) -> Vec<MenuEntry> {
    let mut entries = Vec::new();
    for mut group in groups {
        if let Some(first) = group.first_mut() {
            first.divided |= !entries.is_empty();
        }
        entries.extend(group);
    }
    entries
}

/// A tab's menu, the same on the tab, its buttons and in the sidebar.
/// A tab with one terminal is that terminal: its entries come first.
#[must_use]
pub fn tab_menu(tab: TabId, only: Option<(PaneId, Offers<'_>)>) -> Vec<MenuEntry> {
    let own = vec![
        MenuEntry::new("Rename tab…", Action::Rename(Target::Tab(tab))),
        MenuEntry::danger("Close tab", Action::CloseTab(tab)),
    ];
    match only {
        Some((pane, offers)) => {
            grouped([prompt_menu(pane, offers), split_menu(pane), session_menu(pane, offers), own])
        }
        None => own,
    }
}

/// A terminal's menu. The only terminal of `alone`, its tab, has the
/// tab's menu after its text's entries.
#[must_use]
pub fn pane_menu(
    pane: PaneId,
    has_selection: bool,
    alone: Option<TabId>,
    offers: Offers<'_>,
) -> Vec<MenuEntry> {
    let copy = has_selection.then(|| MenuEntry::new("Copy", Action::CopySelection));
    let text = copy.into_iter().chain([MenuEntry::new("Paste", Action::Paste(pane))]).collect();
    match alone {
        Some(tab) => grouped([text, tab_menu(tab, Some((pane, offers)))]),
        None => grouped([
            text,
            prompt_menu(pane, offers),
            split_menu(pane),
            session_menu(pane, offers),
            vec![
                MenuEntry::new("Rename terminal…", Action::Rename(Target::Pane(pane))),
                MenuEntry::danger("Close terminal", Action::ClosePane(pane)),
            ],
        ]),
    }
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

    /// Labels with a `|` where a line divides them.
    fn shown(entries: &[MenuEntry]) -> Vec<&str> {
        entries
            .iter()
            .flat_map(|entry| {
                entry.divided.then_some("|").into_iter().chain([entry.label.as_str()])
            })
            .collect()
    }

    #[test]
    fn a_tab_of_one_terminal_has_one_menu_everywhere() {
        let (tab, pane) = (TabId::new(), PaneId::new());
        let agent = Offers { share: true, sync: PaneSync::Off, prompts: None };
        let tab_menu = tab_menu(tab, Some((pane, agent)));
        assert_eq!(
            shown(&tab_menu),
            ["Split right", "Split down", "|", "Share…", "Sync…", "|", "Rename tab…", "Close tab"]
        );
        // Its terminal's menu is the tab's, after its text.
        let in_terminal = pane_menu(pane, true, Some(tab), agent);
        assert_eq!(shown(&in_terminal)[..4], ["Copy", "Paste", "|", "Split right"]);
        assert_eq!(shown(&in_terminal)[3..], shown(&tab_menu)[..]);
    }

    #[test]
    fn what_ends_something_is_last() {
        let plugins = || Some(MenuEntry::new("Plugins…", Action::ManagePlugins));
        let project = project_menu(ProjectId::new(), Path::new("/p"), Some("Alt+N".into()));
        assert_eq!(project[0].shortcut.as_deref(), Some("Alt+N"));
        assert_eq!(
            shown(&with_plugins(project, plugins())),
            [
                "New terminal",
                "Agent sessions…",
                "|",
                "Open in file manager",
                "Copy path",
                "Plugins…",
                "|",
                "Settings…",
                "Remove project…"
            ]
        );
        let shell = Offers { share: false, sync: PaneSync::Unavailable, prompts: None };
        let tab = tab_menu(TabId::new(), Some((PaneId::new(), shell)));
        assert_eq!(
            shown(&with_plugins(tab, plugins())),
            ["Split right", "Split down", "Plugins…", "|", "Rename tab…", "Close tab"]
        );
        // Nothing ends a changed file from its menu.
        let change = change_menu(Path::new("/p/a"), true, None);
        assert_eq!(
            shown(&with_plugins(change, plugins())),
            ["Show diff", "|", "Insert path", "Copy path", "Plugins…"]
        );
        assert_eq!(shown(&with_plugins(tab_menu(TabId::new(), None), None)).len(), 2);
    }

    #[test]
    fn a_plain_shell_offers_no_share_or_sync() {
        let (tab, pane) = (TabId::new(), PaneId::new());
        let shell = Offers { share: false, sync: PaneSync::Unavailable, prompts: None };
        assert_eq!(
            shown(&tab_menu(tab, Some((pane, shell)))),
            ["Split right", "Split down", "|", "Rename tab…", "Close tab"]
        );
        assert_eq!(
            shown(&pane_menu(pane, false, None, shell)),
            ["Paste", "|", "Split right", "Split down", "|", "Rename terminal…", "Close terminal"]
        );
        // A tab of several terminals: its own entries only.
        assert_eq!(shown(&tab_menu(tab, None)), ["Rename tab…", "Close tab"]);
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
