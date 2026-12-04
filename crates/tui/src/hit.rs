//! What is where on screen, for mouse interaction.
//!
//! Views register the areas they draw; mouse events are resolved against
//! the map of the last frame. Later registrations lie on top.

use model::{PaneId, PanelKind, ProjectId, TabId, Tool};
use ratatui::layout::{Position, Rect};

/// Buttons in a pane header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PaneButton {
    /// Opens the menu with the ways to split.
    Split,
    Close,
}

/// Global buttons of the app shell (in the top bar).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShellButton {
    TogglePanel(PanelKind),
    /// Scroll the tab strip.
    TabsBack,
    TabsForward,
    /// List of all tabs, when not all fit.
    TabList,
    Quit,
}

/// The buttons of the git panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GitButton {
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

/// The buttons of the push dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PushButton {
    Push,
    Cancel,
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
    Push,
    Picker,
}

/// The lists of the push dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PushList {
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
    Scrollbar(PaneId),
    /// Index into the frame's dividers.
    Divider(usize),
    PanelEdge(PanelKind),
    Tab(TabId),
    CloseTab(TabId),
    NewTab,
    Project(ProjectId),
    SidebarTab(TabId),
    NewProject,
    /// Expands (`true`) or collapses every project.
    ExpandProjects(bool),
    /// An entry of the "needs you" inbox.
    Inbox(PaneId),
    /// Opens the session picker of a project.
    Sessions(ProjectId),
    /// Index into the session picker's rows.
    PickerRow(usize),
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
    /// The tab of a tool in the tools panel.
    Tool(Tool),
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
    /// Index into the commits of the push dialog.
    PushCommit(usize),
    /// Index into the files of the push dialog's selected commit.
    PushFile(usize),
    PushButton(PushButton),
    /// The title row of a dialog, to drag it by.
    MoveHandle(Movable),
    /// The scrollbar of a list of the push dialog.
    PushScrollbar(PushList),
    /// Index into the files of the diff viewer.
    DiffFile(usize),
    /// Closes the diff viewer.
    DiffClose,
    /// Opens unchanged lines folded in the diff viewer, by the first's
    /// index.
    DiffFold(usize, Unfold),
    /// A scrollbar of the diff viewer.
    DiffScrollbar(DiffPane),
    /// Unfolds (`true`) or folds every group of the git panel.
    ExpandChanges(bool),
    /// Folds every folder of the file browser.
    ResetFolders,
    /// The file browser's scrollbar.
    ToolScrollbar,
}

/// The buttons of a dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DialogButton {
    Cancel,
    Confirm,
}

impl Hit {
    /// Short explanation shown as a tooltip while hovering.
    #[must_use]
    pub fn hint(self) -> Option<&'static str> {
        Some(match self {
            Self::PaneButton(_, PaneButton::Split) => "Split",
            Self::PaneButton(_, PaneButton::Close) => "Close terminal",
            Self::Project(_) => "Expand, collapse or open · right-click for more",
            Self::Tab(_) => "Middle-click to close · right-click for more",
            Self::PaneHeader(_) => "Double-click to rename · right-click for more",
            Self::Divider(_) | Self::PanelEdge(_) => "Drag to resize",
            Self::Scrollbar(_)
            | Self::ToolScrollbar
            | Self::DiffScrollbar(_)
            | Self::PushScrollbar(_) => "Drag to scroll",
            Self::CloseTab(_) => "Close tab",
            Self::NewTab => "New tab · middle-click for a terminal right away",
            Self::SidebarTab(_) => "Open · middle-click to close · right-click for more",
            Self::NewProject => "New project",
            Self::ExpandProjects(true) => "Expand all projects",
            Self::ExpandProjects(false) => "Collapse all projects",
            Self::ExpandChanges(true) => "Expand all groups",
            Self::ExpandChanges(false) => "Collapse all groups",
            Self::Sessions(_) => "Start an agent, or continue one of its saved sessions",
            Self::Inbox(_) => "Jump to this terminal",
            Self::Shell(ShellButton::TogglePanel(_)) => "Show or hide the panel",
            Self::Shell(ShellButton::Quit) => "Quit",
            Self::FileRow(_) | Self::FileMatch(_) => "Double-click to open · right-click for more",
            Self::ChangeRow(_) => "Double-click to show the changes · right-click for more",
            Self::ChangeCheck(_) => "Include in the commit · Space",
            // The app names the commits and the branch.
            Self::GitCount(GitCount::Behind, _) => "Incoming commits, to update with",
            Self::GitCount(GitCount::Ahead, _) => "Commits to push",
            Self::GitCount(GitCount::Gone, _) => "The branch tracked is gone from the remote",
            Self::GitButton(GitButton::Update) => "Fetch, then bring in the incoming commits (↓)",
            Self::GitButton(GitButton::Push) => "Push the commits made here (↑)",
            Self::GitButton(GitButton::Commit) => "Commit the ticked files · Alt+Enter",
            Self::GitButton(GitButton::CommitAndPush) => "Commit the ticked files, then push",
            Self::PushFile(_) => "Double-click to show its changes",
            Self::DiffFile(_) => "Show its changes · double-click to open it",
            Self::PushButton(PushButton::Diff) => "Show the changes · Ctrl+D",
            Self::DiffClose => "Close · Esc",
            Self::MoveHandle(_) => "Drag to move",
            Self::DiffFold(_, Unfold::Down) => "Show 20 more lines, below the code above",
            Self::DiffFold(_, Unfold::Up) => "Show 20 more lines, above the code below",
            Self::DiffFold(_, Unfold::All) => "Show these lines · A shows the whole file",
            Self::FileSearch => "Find files by name · or just type while the tree has the keys",
            Self::ResetFolders => "Collapse all folders",
            Self::Shell(ShellButton::TabsBack | ShellButton::TabsForward) => "Scroll tabs",
            Self::Shell(ShellButton::TabList) => "All tabs",
            Self::UpdateStatus => "Check for updates and install a new version",
            Self::PaneBody(_)
            | Self::MenuItem(_)
            | Self::PickerRow(_)
            | Self::SwitcherRow(_)
            | Self::Starter(_)
            | Self::Tool(_)
            | Self::FileTree
            | Self::ChangesArea
            | Self::CommitMessage
            | Self::PushCommit(_)
            | Self::PushButton(PushButton::Push | PushButton::Cancel)
            | Self::Backdrop
            | Self::Overlay
            | Self::DialogButton(_) => return None,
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
