//! Where the sidebars and their areas go on the screen.

use model::{AreaHeight, Panel, SidebarSide, Sidebars};
use ratatui::layout::Rect;

use super::{AreaId, SeenArea, SeenPanels};
use crate::geometry::GAP;

/// The fewest rows of an area, with its frame.
pub const MIN_HEIGHT: u16 = 5;

/// The side the agents waiting for the user are listed on, below the panels.
pub const INBOX_SIDE: SidebarSide = SidebarSide::Left;

/// The fewest rows of that list, with its frame: one agent, or that none
/// waits.
const INBOX_MIN: u16 = 3;

/// The most, so that the panels keep their room: five agents, then it
/// scrolls.
const INBOX_MAX: u16 = 7;

/// The columns that stay for the terminals.
const MIN_MAIN: u16 = 20;

/// Columns of a folded sidebar: a frame around its sign.
const RAIL_WIDTH: u16 = 3;

/// An area on the screen. Areas touch: the lines of two frames are as far
/// apart from one row to the next as over the gap between two cards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacedArea {
    pub id: AreaId,
    /// Its panels, from left to right.
    pub tabs: Vec<Panel>,
    /// The one that shows.
    pub panel: Panel,
    pub card: Rect,
}

/// A sidebar that is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacedSidebar {
    pub side: SidebarSide,
    /// Where its panels are, from the top of the first area to the bottom of
    /// the last.
    pub card: Rect,
    /// The gap between all of it and the terminals; dragging it resizes both.
    pub edge: Rect,
    /// Those there is room for, from top to bottom.
    pub areas: Vec<PlacedArea>,
}

/// A folded sidebar: a slim card that opens it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rail {
    pub side: SidebarSide,
    pub area: Rect,
}

/// Both sidebars, and what they leave.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Placed {
    pub sidebars: Vec<PlacedSidebar>,
    pub rails: Vec<Rail>,
    /// The agents waiting for the user, where there is room for them.
    pub inbox: Option<Rect>,
    pub rest: Rect,
}

impl Placed {
    /// The sidebars at both ends of `area`, while `waiting` agents wait for
    /// the user.
    #[must_use]
    pub fn of(area: Rect, seen: SeenPanels<'_>, waiting: usize) -> Self {
        let mut placed = Self { rest: area, ..Self::default() };
        for side in SidebarSide::ALL {
            if seen.is_open(side) {
                let width = seen.view.sidebar_width(side);
                if let Some((card, edge, rest)) = columns(placed.rest, side, width) {
                    let (card, inbox) = above_inbox(card, side, seen, waiting);
                    let areas = stack(card, side, seen);
                    placed.inbox = placed.inbox.or(inbox);
                    placed.sidebars.push(PlacedSidebar { side, card, edge, areas });
                    placed.rest = rest;
                }
            } else {
                let (area, _, rest) = split(placed.rest, side, RAIL_WIDTH);
                placed.rails.push(Rail { side, area });
                placed.rest = rest;
            }
        }
        placed
    }
}

/// Whether the sidebar `side` has room in `area` once `panel` is moved
/// there, which may empty the other one.
#[must_use]
pub fn has_room(area: Rect, side: SidebarSide, panel: &Panel, seen: SeenPanels<'_>) -> bool {
    let other = side.other();
    let stays_open = seen.is_open(other) && seen.areas(other).any(|area| !area.has_only(panel));
    let taken = if stays_open { seen.view.sidebar_width(other) } else { RAIL_WIDTH };
    let (_, _, rest) = split(area, other, taken);
    columns(rest, side, seen.view.sidebar_width(side)).is_some()
}

/// The columns of a sidebar as wide as `width`, or as there is room for, its
/// edge, and the rest. `None` where it would leave too little.
fn columns(area: Rect, side: SidebarSide, width: u16) -> Option<(Rect, Rect, Rect)> {
    let width = width.min(area.width.saturating_sub(MIN_MAIN + GAP));
    (width >= Sidebars::MIN_WIDTH).then(|| split(area, side, width))
}

/// `width` columns at the end `side` of `area`, the gap beside them, and the
/// rest.
fn split(area: Rect, side: SidebarSide, width: u16) -> (Rect, Rect, Rect) {
    let width = width.min(area.width);
    let gap = GAP.min(area.width - width);
    let rest = area.width - width - gap;
    let at = |x, width| Rect { x, width, ..area };
    match side {
        SidebarSide::Left => {
            (at(area.x, width), at(area.x + width, gap), at(area.x + width + gap, rest))
        }
        SidebarSide::Right => {
            (at(area.right() - width, width), at(area.x + rest, gap), at(area.x, rest))
        }
    }
}

/// The rows there are for the panels of a sidebar as high as `height`: all,
/// but for the list of waiting agents, which has the fewest it can if they
/// need the others.
#[must_use]
pub fn room(side: SidebarSide, height: u16) -> u16 {
    let has_inbox = side == INBOX_SIDE && height >= MIN_HEIGHT + INBOX_MIN;
    if has_inbox { height - INBOX_MIN } else { height }
}

/// Splits a sidebar into where its panels go and, below them, the list of
/// `waiting` agents. It grows with them, but never so that a panel has to
/// go.
fn above_inbox(
    card: Rect,
    side: SidebarSide,
    seen: SeenPanels<'_>,
    waiting: usize,
) -> (Rect, Option<Rect>) {
    let room = room(side, card.height);
    if room == card.height {
        return (card, None);
    }
    let areas = u16::try_from(fitting(seen.areas(side).count().max(1), room)).unwrap_or(u16::MAX);
    let most = card.height.saturating_sub(areas.saturating_mul(MIN_HEIGHT)).min(INBOX_MAX);
    let wanted = u16::try_from(waiting).unwrap_or(u16::MAX).saturating_add(2);
    let height = wanted.min(most).max(INBOX_MIN);
    let panels = Rect { height: card.height - height, ..card };
    (panels, Some(Rect { y: panels.bottom(), height, ..card }))
}

/// The areas of a sidebar, one below the other in `card`.
fn stack(card: Rect, side: SidebarSide, seen: SeenPanels<'_>) -> Vec<PlacedArea> {
    let areas: Vec<_> = seen.areas(side).collect();
    let parts: Vec<_> = areas.iter().map(|area| area.height).collect();
    let mut y = card.y;
    let place = |(area, height): (SeenArea<'_>, u16)| {
        let card = Rect { y, height, ..card };
        y += height;
        let tabs = area.tabs.into_iter().cloned().collect();
        PlacedArea { id: area.id, tabs, panel: area.shown.clone(), card }
    };
    areas.into_iter().zip(heights(&parts, card.height)).map(place).collect()
}

/// How many of `count` areas fit a sidebar as high as `height`; one always
/// does.
#[must_use]
pub fn fitting(count: usize, height: u16) -> usize {
    count.min(usize::from(height / MIN_HEIGHT).max(1))
}

/// Shares `height` out among the areas that fit, in the ratio of `parts`,
/// none below [`MIN_HEIGHT`]. Parts that are the heights already stay as they
/// are.
fn heights(parts: &[u16], height: u16) -> Vec<u16> {
    let parts = &parts[..fitting(parts.len(), height)];
    if let [_] = parts {
        return vec![height];
    }
    let share = |part: u16, height: u16, all: u32| u32::from(part) * u32::from(height) / all.max(1);
    // Those that would be too low are as low as may be, and leave less to
    // the others, which may be too low then.
    let mut low = vec![false; parts.len()];
    let (left, all) = loop {
        let of_low = u16::try_from(low.iter().filter(|low| **low).count()).unwrap_or(u16::MAX);
        let left = height - of_low * MIN_HEIGHT;
        let all =
            parts.iter().zip(&low).filter(|(_, low)| !**low).map(|(p, _)| u32::from(*p)).sum();
        let next = parts
            .iter()
            .zip(&low)
            .position(|(part, low)| !low && share(*part, left, all) < u32::from(MIN_HEIGHT));
        match next {
            Some(next) => low[next] = true,
            None => break (left, all),
        }
    };
    let mut heights: Vec<u16> =
        parts
            .iter()
            .zip(&low)
            .map(|(part, low)| {
                if *low {
                    MIN_HEIGHT
                } else {
                    u16::try_from(share(*part, left, all)).unwrap_or(left)
                }
            })
            .collect();
    // The rows that rounding left, from the top.
    let mut rounded = height.saturating_sub(heights.iter().sum());
    for (height, _) in heights.iter_mut().zip(&low).filter(|(_, low)| !**low) {
        if rounded > 0 {
            *height += 1;
            rounded -= 1;
        }
    }
    heights
}

impl PlacedSidebar {
    /// The areas once the line below `area` is at `row`: it and the next one
    /// change, the others stay.
    #[must_use]
    pub fn with_line_at(&self, area: AreaId, row: u16) -> Option<Vec<AreaHeight>> {
        let index = self.areas.iter().position(|placed| placed.id == area)?;
        let (upper, lower) = (self.areas[index].card, self.areas.get(index + 1)?.card);
        let both = upper.height + lower.height;
        let most = both.saturating_sub(MIN_HEIGHT).max(MIN_HEIGHT);
        let height = (row + 1).saturating_sub(upper.y).clamp(MIN_HEIGHT, most);
        let area = |(at, placed): (usize, &PlacedArea)| {
            let height = match at.checked_sub(index) {
                Some(0) => height,
                Some(1) => both.saturating_sub(height),
                _ => placed.card.height,
            };
            AreaHeight { panel: placed.panel.clone(), height }
        };
        Some(self.areas.iter().enumerate().map(area).collect())
    }
}

#[cfg(test)]
mod tests {
    use Panel::{Database, Files, Git, Projects};
    use model::{PanelPlace, View};
    use protocol::Plugins;

    use super::{super::tests::with, *};

    #[test]
    fn heights_fill_the_sidebar_exactly() {
        assert_eq!(heights(&[20], 38), [38]);
        assert_eq!(heights(&[20, 20], 38), [19, 19]);
        assert_eq!(heights(&[20, 20], 39), [20, 19]);
        assert_eq!(heights(&[1, 1, 1], 38), [13, 13, 12]);
        for height in 5..60 {
            for parts in [&[1, 100][..], &[100, 1, 1], &[7, 30, 2, 9], &[65535, 65535, 1]] {
                let heights = heights(parts, height);
                assert_eq!(heights.iter().sum::<u16>(), height, "{parts:?} in {height}");
                assert!(heights.iter().all(|height| *height >= MIN_HEIGHT), "{heights:?}");
            }
        }
    }

    #[test]
    fn heights_that_were_dragged_stay_as_they_are() {
        assert_eq!(heights(&[12, 5, 21], 38), [12, 5, 21]);
        // In a window half as high they keep their ratio.
        assert_eq!(heights(&[12, 6, 20], 19), [6, 5, 8]);
    }

    #[test]
    fn areas_without_room_are_left_out_from_below() {
        assert_eq!(heights(&[9, 9, 9], 14), [7, 7]);
        assert_eq!(heights(&[9, 9], 3), [3]);
        assert_eq!(heights(&[9, 9], 0), [0]);
        assert_eq!(heights(&[], 20), [0; 0]);
    }

    fn sidebar(right: &[Panel], area: Rect) -> PlacedSidebar {
        let ((workspace, view), plugins) = (with(right), Plugins::default());
        let seen = SeenPanels { workspace: &workspace, view: &view, plugins: &plugins };
        Placed::of(area, seen, 0).sidebars.pop().unwrap()
    }

    #[test]
    fn a_dragged_line_moves_only_the_two_areas_beside_it() {
        let sidebar = sidebar(&[Files, Git, Database], Rect::new(1, 1, 118, 36));
        let ids: Vec<_> = sidebar.areas.iter().map(|area| area.id).collect();
        let heights = |area: usize, row| -> Option<Vec<u16>> {
            let areas = sidebar.with_line_at(ids[area], row)?;
            Some(areas.iter().map(|area| area.height).collect())
        };
        // From rows 1 to 12, 13 to 24, 25 to 36.
        assert_eq!(heights(0, 12).unwrap(), [12, 12, 12]);
        assert_eq!(heights(0, 15).unwrap(), [15, 9, 12]);
        assert_eq!(heights(1, 20).unwrap(), [12, 8, 16]);
        // Neither goes below what an area needs.
        assert_eq!(heights(0, 0).unwrap(), [5, 19, 12]);
        assert_eq!(heights(1, 90).unwrap(), [12, 19, 5]);
        assert_eq!(heights(2, 30), None, "nothing is below the last");
    }

    /// Whatever the user does, in whatever order and window: a panel is in
    /// one place, and the frames fill their sidebar without a gap.
    #[test]
    fn everything_fits_after_anything_the_user_does() {
        let mut state = 7_u32;
        let mut any = |below: usize| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            usize::try_from(state >> 8).unwrap() % below
        };
        let (workspace, mut view) = with(&[Files]);
        let plugins = Plugins::default();
        for step in 0..20_000 {
            let (panel, other) = (Panel::OWN[any(4)].clone(), Panel::OWN[any(4)].clone());
            let side = SidebarSide::ALL[any(2)];
            let window = Rect::new(1, 1, any(200).try_into().unwrap(), any(60).try_into().unwrap());
            match any(8) {
                0 => view.close_panel(&workspace, &panel),
                1 => view.set_sidebar_open(&workspace, side, any(2) == 0),
                2 => view.set_sidebar_width(side, any(120).try_into().unwrap()),
                3 => {
                    let seen = SeenPanels { workspace: &workspace, view: &view, plugins: &plugins };
                    let placed = Placed::of(window, seen, 0);
                    let areas = placed.sidebars.first().and_then(|sidebar| {
                        let area = sidebar.areas.first()?.id;
                        sidebar.with_line_at(area, any(70).try_into().unwrap())
                    });
                    view.resize_panels(&workspace, &areas.unwrap_or_default());
                }
                4 => view.open_panel(&workspace, panel, None),
                5 => view.open_panel(&workspace, panel, Some(PanelPlace::TabBefore(other))),
                6 => view.open_panel(&workspace, panel, Some(PanelPlace::TabAfter(other))),
                _ => {
                    let above = (any(2) == 0).then_some(other);
                    view.open_panel(&workspace, panel, Some(PanelPlace::NewArea { side, above }));
                }
            }
            let seen = SeenPanels { workspace: &workspace, view: &view, plugins: &plugins };
            let all: Vec<_> =
                SidebarSide::ALL.into_iter().flat_map(|side| seen.areas(side)).collect();
            for panel in &Panel::OWN {
                let times = all.iter().flat_map(|area| &area.tabs).filter(|p| **p == panel).count();
                assert!(times <= 1, "{panel:?} is there {times} times after step {step}");
            }
            assert!(all.iter().all(|area| area.has(area.shown)), "step {step}");
            let placed = Placed::of(window, seen, any(9));
            for sidebar in placed.sidebars {
                let mut top = sidebar.card.y;
                for area in &sidebar.areas {
                    assert_eq!(
                        (area.card.x, area.card.width),
                        (sidebar.card.x, sidebar.card.width)
                    );
                    assert_eq!(area.card.y, top, "step {step}");
                    top = area.card.bottom();
                }
                let is_full = sidebar.areas.is_empty() || top == sidebar.card.bottom();
                assert!(is_full, "step {step} leaves a gap: {sidebar:?} in {window:?}");
                let inbox = placed.inbox.filter(|_| sidebar.side == INBOX_SIDE);
                let below = Rect { y: sidebar.card.bottom(), ..inbox.unwrap_or_default() };
                assert!(inbox.is_none_or(|inbox| inbox == below), "step {step}");
                let end = inbox.map_or(sidebar.card.bottom(), Rect::bottom);
                assert_eq!(end, window.bottom(), "step {step}");
            }
        }
    }

    #[test]
    fn the_waiting_agents_are_below_the_panels_on_the_left() {
        let ((workspace, mut view), plugins) = (with(&[Files]), Plugins::default());
        let rows = |view: &View, height, waiting| {
            let seen = SeenPanels { workspace: &workspace, view, plugins: &plugins };
            let placed = Placed::of(Rect::new(1, 1, 118, height), seen, waiting);
            let left = placed.sidebars.iter().find(|sidebar| sidebar.side == SidebarSide::Left);
            let areas = left.map_or(0, |left| left.areas.len());
            (areas, placed.inbox.map(|inbox| (inbox.y, inbox.height)))
        };
        // One line while none or one waits, up to five, then it scrolls.
        assert_eq!(rows(&view, 38, 0), (1, Some((36, 3))));
        assert_eq!(rows(&view, 38, 1), (1, Some((36, 3))));
        assert_eq!(rows(&view, 38, 3), (1, Some((34, 5))));
        assert_eq!(rows(&view, 38, 40), (1, Some((32, 7))));
        // The panels do not have to go for it.
        for panel in [Git, Database] {
            let place = PanelPlace::NewArea { side: SidebarSide::Left, above: None };
            view.open_panel(&workspace, panel, Some(place));
        }
        assert_eq!(rows(&view, 19, 40), (3, Some((16, 4))));
        assert_eq!(rows(&view, 18, 40), (3, Some((16, 3))));
        // Nor does the last one in a very low window.
        assert_eq!(rows(&view, 7, 2), (1, None));
        // It does not depend on the projects being there.
        for panel in [Projects, Git, Database] {
            view.close_panel(&workspace, &panel);
        }
        view.set_sidebar_open(&workspace, SidebarSide::Left, true);
        assert_eq!(rows(&view, 38, 2), (0, Some((35, 4))));
        view.set_sidebar_open(&workspace, SidebarSide::Left, false);
        assert_eq!(rows(&view, 38, 2), (0, None), "the rail has a mark");
    }

    #[test]
    fn a_sidebar_opens_only_where_the_terminals_keep_room() {
        let ((workspace, view), plugins) = (with(&[Files]), Plugins::default());
        let seen = SeenPanels { workspace: &workspace, view: &view, plugins: &plugins };
        let room = |panel, side, width| has_room(Rect::new(0, 0, width, 20), side, panel, seen);
        assert!(room(&Files, SidebarSide::Right, 148));
        assert!(!room(&Files, SidebarSide::Right, 60));
        // The left one folds when its only panel leaves.
        assert!(room(&Projects, SidebarSide::Right, 60));
    }
}
