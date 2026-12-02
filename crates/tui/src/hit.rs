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
    /// Folds every folder of the file browser.
    ResetFolders,
    /// The file browser's scrollbar.
    FileScrollbar,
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
            Self::Scrollbar(_) | Self::FileScrollbar => "Drag to scroll",
            Self::CloseTab(_) => "Close tab",
            Self::NewTab => "New tab · middle-click for a terminal right away",
            Self::SidebarTab(_) => "Open · middle-click to close · right-click for more",
            Self::NewProject => "New project",
            Self::ExpandProjects(true) => "Expand all projects",
            Self::ExpandProjects(false) => "Collapse all projects",
            Self::Sessions(_) => "Start an agent, or continue one of its saved sessions",
            Self::Inbox(_) => "Jump to this terminal",
            Self::Shell(ShellButton::TogglePanel(PanelKind::Projects)) => "Show or hide projects",
            Self::Shell(ShellButton::TogglePanel(PanelKind::Tools)) => "Show or hide files",
            Self::Shell(ShellButton::Quit) => "Quit",
            Self::FileRow(_) => "Double-click to insert the path · right-click for more",
            Self::ResetFolders => "Collapse all folders",
            Self::Shell(ShellButton::TabsBack | ShellButton::TabsForward) => "Scroll tabs",
            Self::Shell(ShellButton::TabList) => "All tabs",
            Self::PaneBody(_)
            | Self::MenuItem(_)
            | Self::PickerRow(_)
            | Self::Starter(_)
            | Self::Tool(_)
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
