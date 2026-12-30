//! Where everything goes on screen, computed once per frame.

use model::{Axis, Branch, Layout, PaneId, Side, SidebarSide, Split, SplitPath, TabId};
use ratatui::layout::Rect;

use crate::panels::{
    SeenPanels,
    place::{Placed, PlacedArea, PlacedSidebar, Rail},
};

/// Space between two cards; dragging it resizes them.
pub const GAP: u16 = 1;

/// Width of the divider line between two panes of a split.
pub const DIVIDER: u16 = 1;

/// Columns of space around the cards, so they sit inside the window frame.
pub const MARGIN: u16 = 1;

/// Columns between a panel's edge and its content. The bars inset their
/// content by the same amount from the window's margin, so everything on
/// the left starts in one column and everything on the right ends in one.
pub const INSET: u16 = 2;

/// Where a bar's content goes: aligned with the content of the panels.
#[must_use]
pub fn bar_content(bar: Rect) -> Rect {
    let inset = MARGIN + INSET;
    Rect { x: bar.x + inset, width: bar.width.saturating_sub(2 * inset), ..bar }
}

/// Where a panel's content goes.
#[must_use]
pub fn panel_content(card: Rect) -> Rect {
    Rect { x: card.x + INSET, width: card.width.saturating_sub(2 * INSET), ..card }
}

/// Columns of space between the divider lines and the terminal text.
pub const PANE_PADDING: u16 = 1;

/// A pane inside the tab card: a header row and the terminal below. A tab
/// with one pane needs no header: its tab names it and has its buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaneArea {
    pub pane: PaneId,
    /// The whole pane, header included.
    pub area: Rect,
    /// Title and buttons; empty for the only pane of a tab.
    pub header: Rect,
    pub body: Rect,
    /// The column right of the terminal, used for its scrollbar.
    pub scrollbar: Rect,
}

impl PaneArea {
    fn new(pane: PaneId, area: Rect, header: bool) -> Self {
        let (header, rest) = split_top(area, u16::from(header));
        let padding = PANE_PADDING.min(rest.width.saturating_sub(1) / 2);
        let body = Rect { x: rest.x + padding, width: rest.width - 2 * padding, ..rest };
        let scrollbar =
            if padding > 0 { Rect { x: body.right(), width: 1, ..rest } } else { Rect::default() };
        Self { pane, area, header, body, scrollbar }
    }
}

/// The line between the two parts of a split; dragging it moves the split.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Divider {
    pub tab: TabId,
    pub path: SplitPath,
    pub axis: Axis,
    /// The line itself.
    pub line: Rect,
    /// The area the split divides; the ratio is relative to it.
    pub split_area: Rect,
}

impl Divider {
    /// Split ratio for a mouse position on the divided axis.
    #[must_use]
    pub fn ratio_at(&self, column: u16, row: u16) -> f32 {
        let (start, length, at) = match self.axis {
            Axis::Horizontal => (self.split_area.x, self.split_area.width, column),
            Axis::Vertical => (self.split_area.y, self.split_area.height, row),
        };
        let usable = f32::from(length.saturating_sub(DIVIDER).max(1));
        (f32::from(at.saturating_sub(start)) / usable).clamp(Split::MIN_RATIO, Split::MAX_RATIO)
    }
}

/// The app shell: title bar and cards.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScreenLayout {
    /// App name, tabs and global buttons.
    pub top_bar: Rect,
    /// The version, how updates go, and the quit button.
    pub status_bar: Rect,
    /// The sidebars that are open.
    pub sidebars: Vec<PlacedSidebar>,
    /// Those that are folded, each a column at its side.
    pub rails: Vec<Rail>,
    /// The card of the agents waiting for the user, below the panels of the
    /// left sidebar.
    pub inbox: Option<Rect>,
    /// The card of the active tab; the active tab opens into its top border.
    pub tab_card: Rect,
    /// Inside the tab card: the panes of the active tab.
    pub main: Rect,
    pub panes: Vec<PaneArea>,
    pub dividers: Vec<Divider>,
}

impl ScreenLayout {
    #[must_use]
    pub fn compute(area: Rect, seen: SeenPanels<'_>, waiting: usize) -> Self {
        let mut layout = Self::shell(area, seen, waiting);
        if let Some(tab) = seen.view.active_tab(seen.workspace)
            && let Some(tab_layout) = tab.layout()
        {
            let mut path = Vec::new();
            arrange(tab_layout, tab.id, layout.main, &mut path, &mut layout);
            if let [only] = layout.panes.as_mut_slice() {
                *only = PaneArea::new(only.pane, only.area, false);
            }
        }
        layout
    }

    /// The bars, the sidebars and the card, without what is in it; `waiting`
    /// is how many agents wait for the user.
    #[must_use]
    pub fn shell(area: Rect, seen: SeenPanels<'_>, waiting: usize) -> Self {
        let mut layout = Self::default();
        let (top_bar, rest) = split_top(area, 1);
        layout.top_bar = top_bar;
        let (rest, status_bar) = split_bottom(rest, 1);
        layout.status_bar = status_bar;

        let Placed { sidebars, rails, inbox, rest } =
            Placed::of(within_margin(rest), seen, waiting);
        layout.sidebars = sidebars;
        layout.rails = rails;
        layout.inbox = inbox;
        layout.tab_card = rest;
        layout.main = card_inner(rest);
        layout
    }

    #[must_use]
    pub fn pane(&self, pane: PaneId) -> Option<&PaneArea> {
        self.panes.iter().find(|area| area.pane == pane)
    }

    /// The whole screen.
    #[must_use]
    pub fn screen(&self) -> Rect {
        self.top_bar.union(self.status_bar)
    }

    /// What the sidebars and the card share, between the bars.
    #[must_use]
    pub fn middle(&self) -> Rect {
        let screen = self.screen();
        let height = screen.height.saturating_sub(self.top_bar.height + self.status_bar.height);
        within_margin(Rect { y: self.top_bar.bottom(), height, ..screen })
    }

    /// A sidebar, while it is open.
    #[must_use]
    pub fn sidebar(&self, side: SidebarSide) -> Option<&PlacedSidebar> {
        self.sidebars.iter().find(|sidebar| sidebar.side == side)
    }

    /// The rail of a sidebar, while it is folded.
    #[must_use]
    pub fn rail(&self, side: SidebarSide) -> Option<&Rail> {
        self.rails.iter().find(|rail| rail.side == side)
    }

    /// The areas on the screen, of both sidebars.
    pub fn areas(&self) -> impl Iterator<Item = &PlacedArea> {
        self.sidebars.iter().flat_map(|sidebar| &sidebar.areas)
    }
}

/// `area` without the columns around the cards.
fn within_margin(area: Rect) -> Rect {
    Rect { x: area.x + MARGIN, width: area.width.saturating_sub(2 * MARGIN), ..area }
}

/// Inside of a card's one-cell frame.
#[must_use]
pub fn card_inner(card: Rect) -> Rect {
    card.inner(ratatui::layout::Margin::new(1, 1))
}

/// Lays out a layout tree, recording panes and dividers.
fn arrange(node: &Layout, tab: TabId, area: Rect, path: &mut Vec<Branch>, out: &mut ScreenLayout) {
    match node {
        Layout::Pane(pane) => out.panes.push(PaneArea::new(*pane, area, true)),
        Layout::Split(split) => {
            let length = match split.axis {
                Axis::Horizontal => area.width,
                Axis::Vertical => area.height,
            };
            // The divider line; each side keeps at least one cell.
            let usable = length.saturating_sub(DIVIDER);
            let first_len = share(usable, split.ratio);
            let (first, line, second) = match split.axis {
                Axis::Horizontal => {
                    let (a, rest) = split_left(area, first_len);
                    let (line, b) = split_left(rest, DIVIDER);
                    (a, line, b)
                }
                Axis::Vertical => {
                    let (a, rest) = split_top(area, first_len);
                    let (line, b) = split_top(rest, DIVIDER);
                    (a, line, b)
                }
            };
            out.dividers.push(Divider {
                tab,
                path: path.clone(),
                axis: split.axis,
                line,
                split_area: area,
            });
            path.push(Branch::First);
            arrange(&split.first, tab, first, path, out);
            path.pop();
            path.push(Branch::Second);
            arrange(&split.second, tab, second, path, out);
            path.pop();
        }
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to 0..=length"
)]
fn share(length: u16, ratio: f32) -> u16 {
    if length < 2 {
        return length;
    }
    ((f32::from(length) * ratio).round() as u16).clamp(1, length - 1)
}

fn split_left(area: Rect, width: u16) -> (Rect, Rect) {
    let width = width.min(area.width);
    (Rect { width, ..area }, Rect { x: area.x + width, width: area.width - width, ..area })
}

fn split_top(area: Rect, height: u16) -> (Rect, Rect) {
    let height = height.min(area.height);
    (Rect { height, ..area }, Rect { y: area.y + height, height: area.height - height, ..area })
}

fn split_bottom(area: Rect, height: u16) -> (Rect, Rect) {
    let height = height.min(area.height);
    split_top(area, area.height - height)
}

/// The pane beside `from` in the direction `side`: of the panes past its
/// edge that line up with it, the nearest, then the one sharing the most of
/// its edge. `None` at the edge of the tab.
#[must_use]
pub fn neighbor(panes: &[PaneArea], from: PaneId, side: Side) -> Option<PaneId> {
    let origin = panes.iter().find(|pane| pane.pane == from)?.area;
    let span = |a: u16, a_len: u16, b: u16, b_len: u16| {
        (a + a_len).min(b + b_len).saturating_sub(a.max(b))
    };
    panes
        .iter()
        .filter(|pane| pane.pane != from)
        .filter_map(|pane| {
            let area = pane.area;
            let (distance, overlap) = match side {
                Side::Left if area.right() <= origin.x => {
                    (origin.x - area.right(), span(origin.y, origin.height, area.y, area.height))
                }
                Side::Right if area.x >= origin.right() => {
                    (area.x - origin.right(), span(origin.y, origin.height, area.y, area.height))
                }
                Side::Top if area.bottom() <= origin.y => {
                    (origin.y - area.bottom(), span(origin.x, origin.width, area.x, area.width))
                }
                Side::Bottom if area.y >= origin.bottom() => {
                    (area.y - origin.bottom(), span(origin.x, origin.width, area.x, area.width))
                }
                _ => return None,
            };
            (overlap > 0).then_some((distance, std::cmp::Reverse(overlap), pane.pane))
        })
        .min_by_key(|(distance, overlap, _)| (*distance, *overlap))
        .map(|(_, _, pane)| pane)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use model::{View, Workspace};
    use protocol::Plugins;

    use super::*;

    fn workspace() -> (Workspace, PaneId) {
        let mut ws = Workspace::default();
        ws.add_project(None, PathBuf::from("/tmp"));
        let pane = View::default().focused_pane(&ws).unwrap();
        (ws, pane)
    }

    fn workspace_with_split() -> (Workspace, PaneId, PaneId) {
        let (mut ws, first) = workspace();
        let second = ws.split_pane(first, Axis::Horizontal).unwrap();
        (ws, first, second)
    }

    fn compute(area: Rect, ws: &Workspace) -> ScreenLayout {
        compute_with(area, ws, &View::default())
    }

    fn compute_with(area: Rect, workspace: &Workspace, view: &View) -> ScreenLayout {
        let seen = SeenPanels { workspace, view, plugins: &Plugins::default() };
        ScreenLayout::compute(area, seen, 0)
    }

    #[test]
    fn the_only_pane_of_a_tab_has_no_header() {
        let (ws, pane) = workspace();
        let layout = compute(Rect::new(0, 0, 120, 40), &ws);
        let area = layout.pane(pane).unwrap();
        assert_eq!(area.header.height, 0);
        assert_eq!(area.body.y, area.area.y);
        assert_eq!(area.body.height, area.area.height);
    }

    #[test]
    fn cards_and_panes_tile_the_shell() {
        let (ws, first, second) = workspace_with_split();
        let layout = compute(Rect::new(0, 0, 120, 40), &ws);
        assert_eq!(layout.top_bar, Rect::new(0, 0, 120, 1));
        assert_eq!(layout.status_bar, Rect::new(0, 39, 120, 1));
        let left = layout.sidebar(SidebarSide::Left).unwrap();
        // Below it, the agents waiting for the user.
        assert_eq!((left.card, left.edge), (Rect::new(1, 1, 28, 35), Rect::new(29, 1, 1, 38)));
        assert_eq!(layout.inbox, Some(Rect::new(1, 36, 28, 3)));
        let right = layout.sidebar(SidebarSide::Right).unwrap();
        assert_eq!((right.card, right.edge), (Rect::new(81, 1, 38, 38), Rect::new(80, 1, 1, 38)));
        let areas: Vec<_> = layout.areas().map(|area| area.card).collect();
        assert_eq!(areas, [left.card, right.card]);
        assert_eq!(layout.middle(), Rect::new(1, 1, 118, 38));
        assert_eq!(layout.tab_card, Rect::new(30, 1, 50, 38));
        assert_eq!(layout.main, card_inner(layout.tab_card));
        let (a, b) = (layout.pane(first).unwrap(), layout.pane(second).unwrap());
        let divider = &layout.dividers[0];
        assert_eq!(a.area.width + divider.line.width + b.area.width, layout.main.width);
        assert_eq!(divider.line.x, a.area.right());
        assert_eq!(a.header, Rect { height: 1, ..a.area });
        assert_eq!(a.body.y, a.area.y + 1);
        assert_eq!(a.body.width, a.area.width - 2 * PANE_PADDING);
    }

    #[test]
    fn folded_sidebars_leave_a_rail() {
        let (ws, _, _) = workspace_with_split();
        let mut view = View::default();
        for side in SidebarSide::ALL {
            view.set_sidebar_open(&ws, side, false);
        }
        let layout = compute_with(Rect::new(0, 0, 120, 40), &ws, &view);
        assert_eq!(layout.sidebars, []);
        let rails: Vec<_> = layout.rails.iter().map(|rail| (rail.side, rail.area)).collect();
        assert_eq!(
            rails,
            [
                (SidebarSide::Left, Rect::new(1, 1, 3, 38)),
                (SidebarSide::Right, Rect::new(116, 1, 3, 38)),
            ]
        );
        assert_eq!(layout.tab_card, Rect::new(5, 1, 110, 38));
    }

    #[test]
    fn divider_ratio_follows_the_mouse() {
        let (ws, _, _) = workspace_with_split();
        let layout = compute(Rect::new(0, 0, 120, 40), &ws);
        let divider = &layout.dividers[0];
        let quarter = divider.split_area.x + divider.split_area.width / 4;
        assert!((divider.ratio_at(quarter, 0) - 0.25).abs() < 0.02);
        assert!((divider.ratio_at(0, 0) - Split::MIN_RATIO).abs() < f32::EPSILON);
    }

    #[test]
    fn sidebars_are_skipped_when_the_screen_is_too_small() {
        let (ws, _, _) = workspace_with_split();
        let layout = compute(Rect::new(0, 0, 30, 10), &ws);
        assert_eq!(layout.sidebars, []);
        assert_eq!(layout.tab_card.width, 30 - 2 * MARGIN);
    }

    #[test]
    fn neighbors_are_the_panes_beside_and_lined_up() {
        // a | b
        //   | c
        let pane = |x, y, width, height| PaneArea {
            pane: PaneId::new(),
            area: Rect::new(x, y, width, height),
            header: Rect::default(),
            body: Rect::default(),
            scrollbar: Rect::default(),
        };
        let panes = [pane(0, 0, 40, 20), pane(41, 0, 40, 10), pane(41, 11, 40, 9)];
        let [a, b, c] = [panes[0].pane, panes[1].pane, panes[2].pane];
        assert_eq!(neighbor(&panes, a, Side::Right), Some(b));
        assert_eq!(neighbor(&panes, c, Side::Left), Some(a));
        assert_eq!(neighbor(&panes, b, Side::Bottom), Some(c));
        assert_eq!(neighbor(&panes, c, Side::Top), Some(b));
        assert_eq!(neighbor(&panes, a, Side::Left), None);
        assert_eq!(neighbor(&panes, b, Side::Right), None);
        assert_eq!(neighbor(&panes, a, Side::Top), None);
    }
}
