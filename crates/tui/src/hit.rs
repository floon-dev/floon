//! What is where on screen, for mouse interaction.
//!
//! Views register the areas they draw; mouse events are resolved against
//! the map of the last frame. Later registrations lie on top.

use model::{PaneId, ProjectId, SidebarSide, TabId};
use ratatui::layout::{Position, Rect};

use crate::panels::{AreaId, Tool};

/// Buttons in a pane header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PaneButton {
    /// How the session syncs; opens its sync menu, or tries a failed sync
    /// again.
    Sync,
    /// Opens the session's Share dialog: its link, and who is in it.
    Share,
    /// Opens the menu with the ways to split.
    Split,
    Close,
}

/// Global buttons of the app shell (in the top bar).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShellButton {
    /// Folds a sidebar, or opens it.
    ToggleSidebar(SidebarSide),
    /// Scroll the tab strip.
    TabsBack,
    TabsForward,
    /// List of all tabs, when not all fit.
    TabList,
    /// The list of keyboard shortcuts.
    Shortcuts,
    /// Shows or hides the screenshots.
    Screenshots,
    /// Shows the user's devices, and the ways to connect.
    Connect,
    /// Lists what the plugins do.
    Plugins,
    Quit,
}

/// The buttons of the git panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GitButton {
    /// Shows the commits of the branch checked out.
    History,
    Update,
    Push,
    Commit,
    CommitAndPush,
}

/// The counts beside a branch in the git panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GitCount {
    /// Commits to update with.
    Behind,
    /// Commits to push.
    Ahead,
    /// The upstream branch is gone from the remote.
    Gone,
}

/// The buttons of the commits dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CommitsButton {
    Push,
    /// Cancels a push, or closes a history.
    Close,
    /// Updates with the incoming commits shown.
    Update,
    /// Shows the changes of the selected commit.
    Diff,
}

/// The scrolled parts of the diff viewer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiffPane {
    Files,
    Lines,
    /// The diff's lines scrolled sideways.
    Columns,
}

/// The dialogs that can be moved by their title.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Movable {
    Dialog,
    Commits,
    Picker,
}

/// The lists of the commits dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CommitsList {
    Commits,
    Files,
    /// The message of the commit selected.
    Message,
}

/// How a fold of unchanged lines in the diff viewer opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Unfold {
    /// Its first lines, below the code above it.
    Down,
    /// Its last lines, above the code below it.
    Up,
    All,
}

/// An interactive element.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hit {
    PaneBody(PaneId),
    PaneHeader(PaneId),
    PaneButton(PaneId, PaneButton),
    /// Says the pane's session went on on another computer.
    PaneNewer(PaneId),
    /// Stops the way to a prompt that takes long.
    StopSeeking(PaneId),
    Scrollbar(PaneId),
    /// Index into the frame's dividers.
    Divider(usize),
    /// The line beside a sidebar: dragged, it resizes it.
    SidebarEdge(SidebarSide),
    Tab(TabId),
    CloseTab(TabId),
    NewTab,
    Project(ProjectId),
    SidebarTab(TabId),
    /// The projects' panel, beside its rows.
    ProjectsArea,
    NewProject,
    /// Expands (`true`) or collapses every project.
    ExpandProjects(bool),
    /// Shows the hidden projects again.
    ShowHidden,
    /// A field of the project settings.
    SettingsField(SettingsField),
    /// A color swatch of the project settings, by its index.
    SettingsColor(usize),
    /// An agent waiting for the user, where these are listed or counted.
    Inbox(PaneId),
    /// The scrollbar of that list.
    InboxScrollbar,
    /// Opens the session picker of a project.
    Sessions(ProjectId),
    /// Says that a project's folder is missing; asks for another.
    MissingFolder(ProjectId),
    /// Index into the picker's rows.
    PickerRow(usize),
    /// Opens the panel of a row in an area of its own.
    PanelRowAdd(usize),
    /// The way from the list of what plugins do to the Plugins dialog.
    ManagePlugins,
    /// The picker's scrollbar.
    PickerScrollbar,
    /// Index into the tab switcher's tabs.
    SwitcherRow(usize),
    /// How updates go, in the status bar: a click looks for one.
    UpdateStatus,
    /// Index into the buttons shown where the project has no tab.
    Starter(usize),
    Shell(ShellButton),
    MenuItem(usize),
    /// Anywhere outside of an open menu or dialog.
    Backdrop,
    /// Inside a menu or dialog, but not on an element.
    Overlay,
    DialogButton(DialogButton),
    /// A program a dialog would end, by its terminal.
    Running(PaneId),
    /// Counts the rows of the table a dialog tells of.
    CountTable,
    /// An element of the Connect dialog.
    Connect(ConnectHit),
    /// An element of the Share dialog.
    Share(ShareHit),
    /// A part of the Plugins dialog.
    PluginsDialog(PluginsHit),
    /// A session shared with the user, in the sidebar: shows it.
    Visit(PaneId),
    /// A button of the session shared with the user that shows.
    Visiting(VisitButton),
    /// Cancels or closes the join under way.
    JoinClose,
    /// Closes pairing with another floon, or stops it.
    PairClose,
    /// Index into the file browser's rows.
    FileRow(usize),
    /// The file browser below its rows.
    FileTree,
    /// The file browser's search field.
    FileSearch,
    /// Index into the matches of the file browser's search.
    FileMatch(usize),
    /// Index into the rows of the git panel.
    ChangeRow(usize),
    /// The git panel below its rows.
    ChangesArea,
    /// The box ticking a row of the git panel for the next commit.
    ChangeCheck(usize),
    /// The commit message of the git panel.
    CommitMessage,
    GitButton(GitButton),
    /// A count beside the branch of the repository at an index of the git
    /// panel's list; its hint says what it counts.
    GitCount(GitCount, usize),
    /// What a plugin says of something: index into all marks. A click opens
    /// the panel that says more.
    PluginMark(usize),
    /// The branch of the repository at an index of the git panel's list:
    /// a click offers the others to switch to.
    Branch(usize),
    /// Fetches the remotes of the branch picker's repository.
    FetchBranches,
    /// Shows the commits of the branch at an index of the branch picker.
    BranchHistory(usize),
    /// Deletes the branch at an index of the branch picker.
    BranchDelete(usize),
    /// Lists what is in the folder at an index of the folder picker.
    LookInside(usize),
    /// Index into the rows of the commits dialog.
    CommitsRow(usize),
    /// Index into the files of the commits dialog's selected commit.
    CommitsFile(usize),
    CommitsButton(CommitsButton),
    /// The title row of a dialog, to drag it by.
    MoveHandle(Movable),
    /// The scrollbar of a list of the commits dialog.
    CommitsScrollbar(CommitsList),
    /// Index into the files of the diff viewer.
    DiffFile(usize),
    /// A group or folder of the diff viewer's files, by row: folds or
    /// unfolds.
    DiffFolder(usize),
    /// The line between the diff viewer's files and diff: dragged, it
    /// resizes them.
    DiffSplit,
    /// Closes the diff viewer.
    DiffClose,
    /// Opens unchanged lines folded in the diff viewer, by the first's
    /// index.
    DiffFold(usize, Unfold),
    /// A scrollbar of the diff viewer.
    DiffScrollbar(DiffPane),
    /// Unfolds (`true`) or folds every group of the git panel.
    ExpandChanges(bool),
    /// Lists the git panel's files in their folders (`true`), or plainly.
    GroupChanges(bool),
    /// Folds every folder of the file browser.
    ResetFolders,
    /// The scrollbar of a tool's list.
    ToolScrollbar(Tool),
    /// Index into the screenshots.
    Screenshot(usize),
    /// Shows older (`true`) or newer screenshots, when not all fit.
    ScrollScreenshots(bool),
    /// Empties the list of screenshots.
    ClearScreenshots,
    /// In the Database tool.
    Database(DatabaseHit),
    /// In a table's or a console's tab.
    Sheet(SheetHit),
    /// In the dialog that adds or changes a database.
    Connection(ConnectionHit),
    /// In what a plugin shows.
    Plugin(PluginSpot, PluginHit),
    /// The name of a panel in an area, by its place among the tabs there:
    /// shows it, or opens the list of all where it is alone; dragged, it
    /// moves.
    PanelTab(AreaId, usize),
    /// Opens the list of all panels, for an area with several.
    PanelList(AreaId),
    /// Closes the panel that shows in an area.
    ClosePanel(AreaId),
    /// Opens the list of all panels, for an empty sidebar.
    OpenPanel(SidebarSide),
    /// What a toast offers to do, by the toast's id.
    Toast(u64),
    /// The line below an area: dragged, it resizes it and the next one.
    AreaEdge(AreaId),
    /// In a plugin's question.
    Question(QuestionHit),
}

/// Where a plugin's view shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PluginSpot {
    /// In a sidebar.
    Panel(AreaId),
    /// In a tab of its own.
    Page,
}

/// A part of what a plugin shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PluginHit {
    /// Below its rows, and between them.
    Area,
    /// A row or a button, among all there are to choose.
    Stop(usize),
    /// The button of a row's menu.
    More(usize),
    /// The arrow of a row that does something else when chosen.
    Fold(usize),
    /// A point of a chart: the block it is in, and its place there.
    Point(usize, usize),
    /// The text the user writes.
    Text,
    /// The box of a task in it, by its line.
    Box(usize),
    /// A link in it: its line, and which of that.
    Link(usize, usize),
    /// What is done with a key, at the bottom.
    Key(usize),
    /// Its scrollbar.
    Scrollbar,
}

/// A part of the Plugins dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PluginsHit {
    /// A plugin in the list.
    Row(usize),
    /// One of its settings.
    Field(usize),
    /// An option of a setting.
    Choice(usize, usize),
    /// Takes a setting back to its default.
    Reset(usize),
    Button(PluginsButton),
    /// What is searched in the public list.
    Search,
    /// A category of the plugin that shows: finds others of it.
    Category(usize),
    Scrollbar,
    /// The list's.
    ListScrollbar,
    /// Anywhere else in the dialog.
    Pane,
}

/// The buttons of the Plugins dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PluginsButton {
    /// Shows the plugins the user has.
    Installed,
    /// Shows the public list, to search it.
    Discover,
    /// Adds the plugin found, allowed what it says it does.
    Install,
    /// Shows the plugin found among those the user has.
    ShowInstalled,
    /// Searches again, after that failed.
    TryAgain,
    /// Copies the command that makes a plugin.
    CopyNew,
    /// Asks where the plugin to add is.
    Add,
    /// Adds the plugin that is where was typed.
    AddTyped,
    /// Has the plugin be of its newest version.
    Update,
    /// Uses the plugin: the first of what can be opened or run.
    Use,
    /// Opens or runs one of what the plugin has, by its place there.
    Start(usize),
    /// Allows the plugin what it asks for.
    Allow,
    TurnOn,
    TurnOff,
    Restart,
    Log,
    /// Asks whether to remove it.
    AskRemove,
    Remove,
    /// Asks whether the user's agents are told of the plugins.
    AskAgents,
    TellAgents,
    TellNoAgents,
    /// Back to the plugin.
    Back,
    Close,
}

/// A part of a plugin's question.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QuestionHit {
    Field(usize),
    /// An option of a field.
    Choice(usize, usize),
    Cancel,
    Confirm,
}

/// A part of the Database tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DatabaseHit {
    /// A row of the list.
    Row(usize),
    /// Adds a database.
    Add,
    /// Reads the list again.
    Refresh,
    /// The field that filters the tree.
    Filter,
}

/// A part of a table's or a console's tab: its grid, the value shown
/// whole over it, and the console's own parts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SheetHit {
    /// Reads the rows again.
    Reload,
    /// Which rows show, of about how many: counts them.
    Count,
    /// A column's name, which sorts by it.
    Header(usize),
    /// A cell: its row and column.
    Cell(usize, usize),
    /// The rows' area.
    Grid,
    /// The field of the filter.
    Filter,
    /// The field of the order.
    Order,
    Scrollbar,
    /// The sideways scrollbar below the rows.
    Sideways,
    /// The value shown whole.
    Value,
    /// The scrollbar of the value shown whole.
    ValueScrollbar,
    /// Shows JSON as stored if true, else laid out.
    ValueRaw(bool),
    /// Copies the value as shown.
    ValueCopy,
    /// Closes the value.
    ValueClose,
    /// Runs the statement at the cursor of the console.
    Run,
    /// Runs all statements of the console, one after the other.
    RunAll,
    /// Empties the console's results: what ran, and its rows.
    Clear,
    /// The console's text.
    Editor,
    /// The line between the console's text and its results.
    Split,
    /// Whether the database may be changed: toggles it.
    Access,
    /// The value being edited: its text, the button to edit it in an
    /// editor of its own, an enum's choice, and the editor's buttons.
    EditorText,
    EditorFull,
    EditorChoice(usize),
    EditorNull,
    EditorCancel,
    EditorApply,
    /// The bar of the changes held: submits them, shows what would run,
    /// lets go of them.
    Submit,
    Preview,
    Revert,
    /// The failure of a change: selects its row, shows its statement,
    /// closes it.
    FocusFailed,
    FailedDetails,
    DismissFailed,
    /// The table's rows: adds one, marks the selected to delete.
    AddRow,
    DeleteRow,
    /// Confirms what the database asked before it ran.
    Confirm,
    /// The console's transaction: automatic or manual, committed, rolled
    /// back.
    Transaction,
    Commit,
    Rollback,
    /// The console's results: what ran, or the rows of the last.
    Output,
    Result,
    /// What ran, and its scrollbar.
    OutputText,
    OutputScrollbar,
}

impl SheetHit {
    /// Whether it is a part of the value being edited.
    #[must_use]
    pub fn in_editor(self) -> bool {
        matches!(
            self,
            Self::EditorText
                | Self::EditorFull
                | Self::EditorChoice(_)
                | Self::EditorNull
                | Self::EditorCancel
                | Self::EditorApply
        )
    }

    /// Whether it is a part of the value shown whole.
    #[must_use]
    pub fn in_value(self) -> bool {
        matches!(
            self,
            Self::Value
                | Self::ValueScrollbar
                | Self::ValueRaw(_)
                | Self::ValueCopy
                | Self::ValueClose
        )
    }
}

/// A part of the dialog that adds or changes a database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConnectionHit {
    Field(ConnectionField),
    /// A type of database, by its place in [`protocol::DatabaseKind::ALL`].
    Type(usize),
    /// Through an SSH server, or not.
    Via(bool),
    /// A way to sign in to the SSH server, by its place in
    /// [`protocol::SshAuth::ALL`].
    Auth(usize),
    Test,
    /// Trusts the SSH server's key the test showed.
    Trust,
    Save,
    Cancel,
    Remove,
}

/// A field of the dialog that adds or changes a database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConnectionField {
    Type,
    Name,
    Host,
    Port,
    Database,
    /// A database's file, for databases that are one.
    File,
    User,
    Password,
    /// Directly, or through an SSH server.
    Via,
    SshHost,
    SshPort,
    SshUser,
    /// How to sign in to the SSH server.
    SshAuth,
    KeyFile,
    /// The SSH password, or the key's passphrase.
    SshSecret,
}

impl ConnectionField {
    /// Its label.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Type => "Type",
            Self::Name => "Name",
            Self::Host | Self::SshHost => "Host",
            Self::Port | Self::SshPort => "Port",
            Self::Database => "Database",
            Self::File => "File",
            Self::User | Self::SshUser => "User",
            Self::Password | Self::SshSecret => "Password",
            Self::Via => "SSH tunnel",
            Self::SshAuth => "Sign in",
            Self::KeyFile => "Key file",
        }
    }
}

/// The fields of the project settings, in the order Tab goes through them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsField {
    Name,
    Folder,
    Color,
    Hide,
    /// Whether the project's agent sessions sync.
    Sync,
    /// Whether phones open the project's web app.
    Web,
    /// Where its web app runs.
    Address,
    /// Further servers its pages load from.
    Also,
}

impl SettingsField {
    const ALL: [Self; 8] = [
        Self::Name,
        Self::Folder,
        Self::Color,
        Self::Hide,
        Self::Sync,
        Self::Web,
        Self::Address,
        Self::Also,
    ];

    #[must_use]
    pub fn next(self) -> Self {
        let at = Self::ALL.iter().position(|field| *field == self).unwrap_or(0);
        Self::ALL[(at + 1) % Self::ALL.len()]
    }

    #[must_use]
    pub fn previous(self) -> Self {
        let at = Self::ALL.iter().position(|field| *field == self).unwrap_or(0);
        Self::ALL[(at + Self::ALL.len() - 1) % Self::ALL.len()]
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Folder => "Folder",
            Self::Color => "Color",
            Self::Hide => "Hiding",
            Self::Sync => "Sync",
            Self::Web => "Web app",
            Self::Address => "Address",
            Self::Also => "Servers",
        }
    }
}

/// The buttons of a dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DialogButton {
    Cancel,
    Confirm,
}

/// The elements of the Connect dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConnectHit {
    /// Shows the code a phone scans to pair.
    AddPhone,
    /// Shows this computer's link, for the other one.
    AddComputer,
    /// The field for a link from elsewhere.
    Link,
    /// Joins or pairs with the link in the field.
    FollowLink,
    StopPairing,
    /// Copies the link to pair: to open on a phone without a camera, or
    /// to paste on the other computer.
    CopyLink,
    /// Allows the device that asks.
    Allow,
    Deny,
    Close,
    /// Index into the devices paired: chooses it.
    Select(usize),
    /// Removes the device at the index.
    Remove(usize),
    /// Lets the device at the index in again, kept out before.
    Pause(usize),
}

/// The buttons of a session shared with the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VisitButton {
    WebApp,
    AskToWrite,
    GiveBack,
    Leave,
}

/// The elements of the Share dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShareHit {
    /// Opens a link to join, or keeps the open one longer.
    Invite,
    /// Copies the link to join.
    CopyLink,
    /// Answers what was asked first.
    Allow,
    Deny,
    /// Index into the guests: chooses them.
    Select(usize),
    /// Lets the guest at the index write, or takes writing back.
    Writing(usize),
    /// Removes the guest at the index.
    Remove(usize),
    /// Ends the share for every guest.
    StopSharing,
    /// Shares the project's web app with the guests, or stops.
    WebApp,
    Close,
}

impl Hit {
    /// Short explanation shown as a tooltip while hovering.
    #[must_use]
    #[expect(clippy::too_many_lines, reason = "a table: one line per hint")]
    pub fn hint(self) -> Option<&'static str> {
        Some(match self {
            Self::PaneButton(_, PaneButton::Share) => "Share this session",
            Self::PaneButton(_, PaneButton::Split) => "Split terminal",
            Self::PaneButton(_, PaneButton::Close) => "Close terminal",
            Self::PaneHeader(_) => "Double-click to rename",
            Self::StopSeeking(_) => "Stop, and go to the end",
            Self::PaneNewer(_) => "Close this terminal, then continue the newer one from the project's sessions",
            Self::Divider(_)
            | Self::SidebarEdge(_)
            | Self::AreaEdge(_)
            | Self::DiffSplit
            | Self::Sheet(SheetHit::Split) => "Drag to resize",
            Self::Scrollbar(_)
            | Self::ToolScrollbar(_)
            | Self::InboxScrollbar
            | Self::DiffScrollbar(_)
            | Self::CommitsScrollbar(_)
            | Self::PickerScrollbar
            | Self::Plugin(_, PluginHit::Scrollbar)
            | Self::PluginsDialog(PluginsHit::Scrollbar | PluginsHit::ListScrollbar)
            | Self::Sheet(
                SheetHit::Scrollbar
                | SheetHit::ValueScrollbar
                | SheetHit::OutputScrollbar
                | SheetHit::Sideways,
            ) => "Drag to scroll",
            Self::CloseTab(_) => "Close tab",
            Self::NewTab => "New tab",
            Self::NewProject => "New project",
            Self::ExpandProjects(true) => "Expand all projects",
            Self::ExpandProjects(false) => "Collapse all projects",
            Self::ShowHidden => "Show hidden projects",
            Self::Database(DatabaseHit::Add) => "Add a database",
            Self::PanelList(_) => "All panels",
            Self::ClosePanel(_) => "Close",
            Self::PanelRowAdd(_) => "Open in a new area · +",
            Self::ManagePlugins => "Settings, updates, and new plugins",
            Self::Plugin(_, PluginHit::More(_)) => "More · Space",
            Self::Plugin(_, PluginHit::Fold(_)) => "Details · →",
            Self::Plugin(_, PluginHit::Link(..)) => "Open · Ctrl+Click",
            Self::Database(DatabaseHit::Refresh) | Self::Sheet(SheetHit::Reload) => "Read again",
            Self::Sheet(SheetHit::Count) => "Count exactly",
            Self::Sheet(SheetHit::Header(_)) => "Sort by this column",
            Self::Sheet(SheetHit::Run) => {
                "Run the statement at the cursor, or those selected · Alt+Enter"
            }
            Self::Sheet(SheetHit::RunAll) => {
                "Run all, one after the other, until one fails · Ctrl+A, then Alt+Enter"
            }
            Self::Sheet(SheetHit::ValueCopy) => "Copy what is shown (C)",
            Self::Sheet(SheetHit::ValueClose) => "Close (Esc)",
            Self::Sheet(SheetHit::Clear) => "Clear what ran and its rows",
            Self::Sheet(SheetHit::Access) => "Allow changes to this database, or only reading",
            Self::Sheet(SheetHit::EditorFull) => "Edit in a larger editor · Shift+F2",
            Self::Sheet(SheetHit::Submit) => "Make the changes · Alt+Enter",
            Self::Sheet(SheetHit::Preview) => "Show the statements they would run",
            Self::Sheet(SheetHit::Revert) => "Let go of all changes",
            Self::Sheet(SheetHit::AddRow) => "Add a row · Insert",
            Self::Sheet(SheetHit::DeleteRow) => "Delete the selected row · Delete",
            Self::Sheet(SheetHit::Transaction) => "Auto: each statement is committed. Manual: you commit",
            Self::Sheet(SheetHit::Commit) => "Commit the transaction",
            Self::Sheet(SheetHit::Rollback) => "Undo the transaction's changes",
            Self::ExpandChanges(true) => "Expand all",
            Self::ExpandChanges(false) => "Collapse all",
            Self::GroupChanges(true) => "Group by folder",
            Self::GroupChanges(false) => "Stop grouping by folder",
            Self::Sessions(_) => "Start or continue an agent session",
            // The app names the folder.
            Self::Project(_) => "The project's folder",
            Self::MissingFolder(_) => "The project's folder is gone: choose where it is now",
            Self::Inbox(_) => "Go to this terminal",
            Self::Shell(ShellButton::ToggleSidebar(_)) => "Show or hide the sidebar",
            Self::Shell(ShellButton::Quit) => "Quit",
            Self::ChangeCheck(_) => "Include in commit",
            // The app names the commits and the branch.
            Self::GitCount(GitCount::Behind, _) => "Incoming commits",
            Self::GitCount(GitCount::Ahead, _) => "Commits to push",
            Self::GitCount(GitCount::Gone, _) => "Branch deleted on the remote",
            Self::GitButton(GitButton::History) => "Commit history",
            Self::GitButton(GitButton::Update) => "Get incoming commits",
            Self::GitButton(GitButton::Push) => "Push commits",
            Self::GitButton(GitButton::Commit) => "Commit ticked files · Alt+Enter",
            Self::GitButton(GitButton::CommitAndPush) => "Commit ticked files and push",
            Self::CommitsFile(_) => "Double-click to show the diff",
            Self::DiffFile(_) => "Show the diff · double-click to open",
            Self::CommitsButton(CommitsButton::Diff) => "Show the diff · Ctrl+D",
            Self::DiffClose => "Close · Esc",
            Self::MoveHandle(_) | Self::PanelTab(..) => "Drag to move",
            Self::DiffFold(_, Unfold::Down) => "Show 20 more lines down",
            Self::DiffFold(_, Unfold::Up) => "Show 20 more lines up",
            Self::DiffFold(_, Unfold::All) => "Show hidden lines · A for the whole file",
            Self::FileSearch => "Find files by name",
            Self::Database(DatabaseHit::Filter) => "Filter tables by name",
            Self::Branch(_) => "Switch branch",
            Self::FetchBranches => "Fetch, for the remotes' latest branches",
            Self::BranchHistory(_) => "Commit history · Ctrl+L",
            Self::BranchDelete(_) => "Delete branch · Del",
            Self::LookInside(_) => "Look inside · Tab",
            Self::ResetFolders => "Collapse all folders",
            Self::Shell(ShellButton::TabsBack | ShellButton::TabsForward) => "Scroll tabs",
            Self::Shell(ShellButton::TabList) => "All tabs",
            Self::Shell(ShellButton::Shortcuts) => "Keyboard shortcuts",
            Self::Shell(ShellButton::Screenshots) => "Show or hide screenshots",
            Self::Shell(ShellButton::Connect) => "Your devices, or someone's session",
            Self::Shell(ShellButton::Plugins) => "What your plugins can do",
            Self::PluginsDialog(PluginsHit::Reset(_)) => "Back to its default",
            Self::PluginsDialog(PluginsHit::Category(_)) => "Find others of this kind",
            Self::Visiting(VisitButton::WebApp) => "Open their web app in your browser",
            Self::Visiting(VisitButton::AskToWrite) => "Ask the owner to let you write",
            Self::Visiting(VisitButton::GiveBack) => "Stop writing",
            Self::Visiting(VisitButton::Leave) => "Leave this session",
            Self::Connect(ConnectHit::Remove(_)) => "Unpair this device",
            Self::Connect(ConnectHit::Pause(_)) => "Let it connect again",
            Self::Connect(ConnectHit::CopyLink) => "Copy the link to pair",
            Self::Share(ShareHit::Remove(_)) => "Remove from this session",
            Self::Share(ShareHit::StopSharing) => "End it for everyone",
            Self::Share(ShareHit::WebApp) => "Let them open this project's web app",
            Self::ScrollScreenshots(true) => "Older screenshots",
            Self::ScrollScreenshots(false) => "Newer screenshots",
            Self::ClearScreenshots => "Remove all from the list; the files stay",
            Self::UpdateStatus => "Check for updates",
            // Rows of lists and trees say nothing: they show what they are.
            Self::Tab(_)
            | Self::SidebarTab(_)
            | Self::ProjectsArea
            | Self::FileRow(_)
            | Self::FileMatch(_)
            | Self::ChangeRow(_)
            | Self::DiffFolder(_)
            | Self::PaneBody(_)
            | Self::MenuItem(_)
            | Self::PickerRow(_)
            | Self::SwitcherRow(_)
            | Self::Starter(_)
            | Self::FileTree
            | Self::ChangesArea
            | Self::CommitMessage
            | Self::CommitsRow(_)
            | Self::CommitsButton(CommitsButton::Push | CommitsButton::Close | CommitsButton::Update)
            | Self::Backdrop
            | Self::Overlay
            // Its caption says what a click does.
            | Self::Screenshot(_)
            | Self::DialogButton(_)
            | Self::Running(_)
            | Self::CountTable
            | Self::Connect(_)
            | Self::Share(_)
            | Self::Visit(_)
            | Self::JoinClose
            | Self::PairClose
            | Self::Database(DatabaseHit::Row(_))
            | Self::Sheet(
                SheetHit::Cell(..)
                | SheetHit::Grid
                | SheetHit::Filter
                | SheetHit::Order
                | SheetHit::Value
                | SheetHit::ValueRaw(_)
                | SheetHit::Editor
                | SheetHit::EditorText
                | SheetHit::EditorChoice(_)
                | SheetHit::EditorNull
                | SheetHit::EditorCancel
                | SheetHit::EditorApply
                | SheetHit::FocusFailed
                | SheetHit::FailedDetails
                | SheetHit::DismissFailed
                | SheetHit::Confirm
                | SheetHit::Output
                | SheetHit::OutputText
                | SheetHit::Result,
            )
            // Labelled where they are.
            | Self::Connection(_)
            | Self::Plugin(
                _,
                PluginHit::Area
                | PluginHit::Stop(_)
                | PluginHit::Point(..)
                | PluginHit::Text
                | PluginHit::Box(_)
                | PluginHit::Key(_),
            )
            | Self::PluginMark(_)
            | Self::Question(_)
            | Self::PluginsDialog(_)
            | Self::SettingsField(_)
            | Self::SettingsColor(_)
            | Self::OpenPanel(_)
            | Self::Toast(_)
            // Said by what it shows: see the app's tooltips.
            | Self::PaneButton(_, PaneButton::Sync) => return None,
        })
    }
}

/// Interactive areas of one frame.
#[derive(Debug, Default)]
pub struct HitMap {
    areas: Vec<(Rect, Hit)>,
}

impl HitMap {
    pub fn add(&mut self, area: Rect, hit: Hit) {
        if !area.is_empty() {
            self.areas.push((area, hit));
        }
    }

    /// The topmost element at a position.
    #[must_use]
    pub fn at(&self, column: u16, row: u16) -> Option<Hit> {
        let position = Position::new(column, row);
        self.areas.iter().rev().find(|(area, _)| area.contains(position)).map(|(_, hit)| *hit)
    }

    /// Where an element was drawn.
    #[must_use]
    pub fn area_of(&self, hit: Hit) -> Option<Rect> {
        self.areas.iter().rev().find(|(_, h)| *h == hit).map(|(area, _)| *area)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn later_areas_win() {
        let mut map = HitMap::default();
        map.add(Rect::new(0, 0, 10, 10), Hit::NewTab);
        map.add(Rect::new(2, 2, 2, 2), Hit::NewProject);
        assert_eq!(map.at(3, 3), Some(Hit::NewProject));
        assert_eq!(map.at(0, 0), Some(Hit::NewTab));
        assert_eq!(map.at(20, 0), None);
    }
}
