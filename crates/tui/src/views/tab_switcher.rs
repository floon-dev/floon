//! The tab switcher: the tabs of the project shown, the one shown first, then
//! the others from the one shown last to the one shown longest ago, like
//! Ctrl+Tab in Firefox. Its key goes back to the tab shown before; pressed
//! again within a moment, it goes on down the list. Terminals do not tell
//! when a key is let go, so a short pause chooses the tab instead.

use std::time::{Duration, Instant};

use model::{TabId, View, Workspace};
use ratatui::{
    buffer::Buffer,
    layout::{Margin, Rect},
    style::{Modifier, Style},
};

use super::{Row, ViewContext, centered, fill_rounded, floating_card, lift_text, put};
use crate::hit::{Hit, HitMap};

/// How long the switcher waits for the key again before it chooses.
pub const PAUSE: Duration = Duration::from_millis(900);

/// Widest the switcher gets.
const MAX_WIDTH: u16 = 64;
/// Most rows shown at once.
const MAX_ROWS: u16 = 12;
/// Rows besides the list: frame, blank, blank, footer.
const CHROME: u16 = 4;
/// Columns between the frame and the content.
const PAD_X: u16 = 2;

/// An open tab switcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabSwitcher {
    /// The tabs as they were ordered when it opened; the first one was
    /// shown.
    pub tabs: Vec<TabId>,
    /// The tab shown now.
    pub selected: usize,
    /// When it chooses the selected tab by itself; `None` once the user
    /// moves with the arrows: then it waits for Enter.
    pub until: Option<Instant>,
}

impl TabSwitcher {
    /// A switcher on the tab shown before the one shown now; `None` with
    /// fewer than two tabs.
    #[must_use]
    pub fn open(workspace: &Workspace, view: &View, now: Instant) -> Option<Self> {
        let tabs = view.tabs_by_recency(workspace);
        (tabs.len() > 1).then(|| Self { tabs, selected: 1, until: Some(now + PAUSE) })
    }

    /// The tab shown now.
    #[must_use]
    pub fn tab(&self) -> TabId {
        self.tabs[self.selected]
    }

    /// The tab shown when it opened.
    #[must_use]
    pub fn first(&self) -> TabId {
        self.tabs[0]
    }

    /// Moves `delta` rows, around the ends; the pause starts over, unless
    /// it waits for Enter.
    pub fn step(&mut self, delta: isize, now: Instant) {
        let len = self.tabs.len().cast_signed();
        self.selected = (self.selected.cast_signed() + delta).rem_euclid(len).cast_unsigned();
        if self.until.is_some() {
            self.until = Some(now + PAUSE);
        }
    }

    /// Moves to a row and waits for Enter.
    pub fn select(&mut self, index: usize) {
        if index < self.tabs.len() {
            self.selected = index;
            self.until = None;
        }
    }

    /// Forgets tabs that are gone; returns whether the switcher stays: not
    /// once the tab it started from is gone, which Esc goes back to.
    pub fn retain_existing(&mut self, workspace: &Workspace) -> bool {
        let (selected, started) = (self.tab(), self.tabs.first().copied());
        self.tabs.retain(|tab| workspace.find_tab(*tab).is_some());
        self.selected = self.tabs.iter().position(|tab| *tab == selected).unwrap_or(0);
        started.is_some() && self.tabs.first().copied() == started
    }

    #[must_use]
    pub fn area(&self, screen: Rect) -> Rect {
        let rows = u16::try_from(self.tabs.len()).unwrap_or(MAX_ROWS).min(MAX_ROWS);
        let width = MAX_WIDTH.min(screen.width.saturating_sub(8));
        let height = (rows + CHROME).min(screen.height.saturating_sub(4));
        centered(screen, width, height)
    }

    /// The first row shown, so that the selected one is in view.
    fn scroll(&self, rows: usize) -> usize {
        (self.selected + 1).saturating_sub(rows)
    }
}

pub fn render(
    switcher: &TabSwitcher,
    key: &str,
    screen: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let area = switcher.area(screen);
    let inner = area.inner(Margin::new(PAD_X, 1));
    let title_style = Style::new().add_modifier(Modifier::BOLD);
    let workspace = ctx.state.workspace;
    let project = workspace.find_tab(switcher.first()).map(|(project, _)| project);
    let title =
        project.map_or_else(|| "Switch tab".to_owned(), |p| format!("Switch tab · {}", p.name));
    floating_card(
        buf,
        area,
        (&title, inner.x, title_style),
        ctx.theme.float_border,
        ctx.theme.surface,
    );
    hits.add(area, Hit::Overlay);
    if inner.height < 3 {
        return;
    }
    let list = Rect { height: inner.height.saturating_sub(2), ..inner };
    let outside = ctx.theme.surface_color();
    let rows = usize::from(list.height);
    let visible = switcher.tabs.iter().enumerate().skip(switcher.scroll(rows)).take(rows);
    for (row_y, (index, id)) in (list.y..).zip(visible) {
        let Some((project, tab)) = workspace.find_tab(*id) else { continue };
        let row = Rect::new(list.x, row_y, list.width, 1);
        let highlighted = index == switcher.selected || ctx.hovered(Hit::SwitcherRow(index));
        if highlighted {
            fill_rounded(buf, row, ctx.theme.highlight, outside);
        }
        let (symbol, symbol_style) = ctx.status_symbol(ctx.state.tab_status(tab));
        put(buf, row.x + 2, row.y, symbol, symbol_style, row.right());
        let mut text = Row::new(row, row.x + 4, row.right().saturating_sub(2)).gap(2);
        if let Some(branch) = ctx.state.tab_branch(project, tab) {
            text.detail_shortened(buf, &ctx.branch_label(branch), ctx.theme.muted, 24);
        }
        let style = if index == 0 { ctx.theme.secondary } else { Style::new() };
        // Numbered like in the top bar.
        let number = project.tabs.iter().position(|t| t.id == tab.id).unwrap_or(0) + 1;
        text.label(buf, &format!("{number} {}", ctx.state.tab_label(tab)), style);
        if highlighted {
            lift_text(buf, row, ctx.theme.highlight);
        }
        hits.add(row, Hit::SwitcherRow(index));
    }
    let footer = if switcher.until.is_some() {
        format!("{key} next · Enter or pause to choose · Esc back")
    } else {
        "Enter to choose · Esc back".to_owned()
    };
    put(buf, inner.x + 2, inner.bottom() - 1, &footer, ctx.theme.muted, inner.right());
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn it_goes_round_and_waits_once_the_arrows_move() {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(None, PathBuf::from("/tmp/demo"));
        workspace.add_tab(project, None).unwrap();
        workspace.add_tab(project, None).unwrap();
        let now = Instant::now();
        let mut switcher = TabSwitcher::open(&workspace, &View::default(), now).unwrap();
        assert_eq!(switcher.selected, 1);
        switcher.step(1, now);
        switcher.step(1, now);
        assert_eq!(switcher.selected, 0);
        switcher.step(-1, now + PAUSE);
        assert_eq!((switcher.selected, switcher.until), (2, Some(now + PAUSE * 2)));
        switcher.select(1);
        assert_eq!(switcher.until, None);
        switcher.step(1, now);
        assert_eq!(switcher.until, None);
    }

    #[test]
    fn one_tab_has_nothing_to_switch_to() {
        let mut workspace = Workspace::default();
        workspace.add_project(None, PathBuf::from("/tmp/demo"));
        assert_eq!(TabSwitcher::open(&workspace, &View::default(), Instant::now()), None);
    }
}
