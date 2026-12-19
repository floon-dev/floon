//! The title bar: app name, tabs of the active project and panel toggles.
//!
//! Tabs are pills with soft ends. The active one is on the terminal's own
//! background, its label in its project's color, and joins the tab card
//! below, whose top border opens under it and curves up into the pill's
//! edges. Others are plain text that gets a pill on hover. Draw this after
//! the tab card.
//!
//! When the tabs do not fit, their labels shrink first; if they still do
//! not fit, the strip scrolls. Arrows (and the mouse wheel) scroll it, a
//! list button reaches every tab, and the active tab is scrolled into view
//! whenever it changes. An arrow lights up when a tab hidden on its side
//! needs the user.

use std::ops::Range;

use model::{Tab, TabId};
use protocol::Status;
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};

use super::{
    Button, ICON_BUTTON, ViewContext, fill_rounded, fill_row, put, slot, text_width, truncate,
};
use crate::{
    geometry::{INSET, bar_content},
    hit::{Hit, HitMap, PaneButton, ShellButton},
    table_tabs::{TableTab, TableTabs},
    theme::symbols,
};

/// Columns at each side of a tab: its border and a blank one.
const TAB_SIDE: u16 = 2;

/// Narrowest tab: short labels get room to the close button, so every tab
/// reads as a tab, not a word.
const TAB_MIN_WIDTH: u16 = 22;

/// Label lengths tried in turn until the tabs fit.
const LABEL_SIZES: [usize; 3] = [24, 14, 8];

/// Scroll position of the tab strip; kept between frames.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TabStrip {
    /// First visible tab.
    pub first: usize,
    /// The active tab last scrolled into view, where it ended and the room
    /// there was: it is scrolled into view again when any of them changes,
    /// e.g. as labels grow or the agents' summary takes room.
    revealed: Option<(StripKey, u16, u16)>,
}

/// The strip's scroll position and the tables open, after the terminal
/// tabs.
pub struct Tabs<'a> {
    pub strip: &'a mut TabStrip,
    pub tables: &'a TableTabs,
}

/// A tab of the strip: a terminal tab, or a table open after them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StripKey {
    Terminal(TabId),
    Table(u64),
}

#[derive(Clone, Copy)]
enum StripTab<'a> {
    Terminal(&'a Tab),
    Table(&'a TableTab),
}

impl StripTab<'_> {
    fn key(self) -> StripKey {
        match self {
            Self::Terminal(tab) => StripKey::Terminal(tab.id),
            Self::Table(tab) => StripKey::Table(tab.id),
        }
    }
}

impl TabStrip {
    /// Scrolls by `delta` tabs; the next frame keeps it in range.
    pub fn scroll(&mut self, delta: isize) {
        self.first = self.first.saturating_add_signed(delta);
    }
}

/// One tab as drawn: its label and width.
struct TabCell<'a> {
    tab: StripTab<'a>,
    label: String,
    marker: Option<(&'static str, Style)>,
    status: Status,
    width: u16,
}

/// Draws the bar above `tab_card`, with its tabs lined up over the card:
/// the tabs, what the agents do and the panel toggles.
pub fn render(
    area: Rect,
    tab_card: Rect,
    lit_frame: Option<&Range<u16>>,
    tabs: Tabs<'_>,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    fill_row(buf, area, ctx.theme.bar);
    let left_end = area.x;
    // Up to the column of the cards' right frame.
    let buttons_x = bar_content(area).right() + INSET;
    // What the agents do, before the buttons.
    let start_min = left_end + 3;
    let end =
        agents(buf, buttons_x.saturating_sub(1), area.y, start_min, ctx, hits).saturating_sub(2);

    let Some(project) = ctx.state.active_project() else { return };
    // Two cells in from the card's corner, so the tab joins a straight border.
    let start = (tab_card.x + 2).max(start_min);
    let room = end.saturating_sub(start);
    let Tabs { strip, tables } = tabs;
    // The terminal tabs, then the tables open; the table shown is the
    // active tab, else the terminal tab shown.
    let table_shown = tables.shown(Some(project.id)).map(|tab| tab.id);
    let tabs: Vec<StripTab<'_>> = project
        .tabs
        .iter()
        .map(StripTab::Terminal)
        .chain(tables.of(project.id).map(StripTab::Table))
        .collect();
    let is_active = |tab: StripTab<'_>| match tab {
        StripTab::Terminal(tab) => {
            table_shown.is_none() && ctx.state.view.is_active_tab(project, tab.id)
        }
        StripTab::Table(tab) => table_shown == Some(tab.id),
    };
    if tabs.is_empty() {
        // Nothing to switch to: say where new tabs go instead.
        let name =
            Style::new().fg(ctx.theme.project_color(project.color)).add_modifier(Modifier::BOLD);
        let mut x = put(buf, start + 1, area.y, &project.name, name, end).right() + 2;
        if let Some(branch) = ctx.state.project_branch(project.id) {
            let text = ctx.branch_label(branch);
            x = put(buf, x, area.y, &text, ctx.theme.muted, end).right() + 2;
        }
        if x + ICON_BUTTON <= end {
            add_button(ctx).draw(buf, x, area.y, ctx, hits);
        }
        return;
    }
    let active = tabs.iter().position(|tab| is_active(*tab));

    // Shrink labels until the tabs fit next to the new-tab button.
    let mut cells = Vec::new();
    for size in LABEL_SIZES {
        cells = tabs.iter().enumerate().map(|(i, tab)| cell(i, *tab, size, ctx)).collect();
        if total(&cells) + ICON_BUTTON <= room {
            break;
        }
    }
    let overflow = total(&cells) + ICON_BUTTON > room;

    // Scrolling needs arrows on both sides and the list button.
    let (tabs_x, tabs_room) = if overflow {
        (start + ICON_BUTTON, room.saturating_sub(4 * ICON_BUTTON + 1))
    } else {
        (start, room.saturating_sub(ICON_BUTTON))
    };
    let widths: Vec<u16> = cells.iter().map(|c| c.width + 1).collect();
    let shown = active.map(|i| (tabs[i].key(), widths[..=i].iter().sum(), tabs_room));
    if shown != strip.revealed {
        strip.revealed = shown;
        if let Some(active) = active {
            strip.first = reveal(&widths, tabs_room, strip.first, active);
        }
    }
    strip.first = settle(&widths, tabs_room, strip.first);
    let visible = window(&widths, tabs_room, strip.first);

    let strip_line = Strip { y: area.y, tab_card, lit: lit_frame, end };
    let mut x = tabs_x;
    for cell in &cells[visible.clone()] {
        draw_tab(cell, is_active(cell.tab), x, strip_line, buf, ctx, hits);
        x += cell.width + 1;
    }

    if overflow {
        let hidden = |range: Range<usize>| {
            cells[range].iter().map(|c| c.status).max().unwrap_or(Status::Idle)
        };
        let back = hidden(0..visible.start);
        let forward = hidden(visible.end..cells.len());
        let icons = ctx.theme.icons;
        arrow(icons.scroll_back, ShellButton::TabsBack, back, visible.start > 0, ctx)
            .draw(buf, start, area.y, ctx, hits);
        let x = tabs_x + tabs_room + 1;
        let more = visible.end < cells.len();
        arrow(icons.scroll_forward, ShellButton::TabsForward, forward, more, ctx)
            .draw(buf, x, area.y, ctx, hits);
        let list = Button::new(icons.list, Hit::Shell(ShellButton::TabList), ctx);
        let x = list.draw(buf, x + ICON_BUTTON, area.y, ctx, hits).right();
        add_button(ctx).draw(buf, x, area.y, ctx, hits);
    } else {
        add_button(ctx).draw(buf, x, area.y, ctx, hits);
    }
}

fn cell<'a>(index: usize, tab: StripTab<'a>, size: usize, ctx: &ViewContext<'_>) -> TabCell<'a> {
    let (label, status) = match tab {
        StripTab::Terminal(tab) => (
            format!(" {} {}", index + 1, truncate(&ctx.state.tab_label(tab), size)),
            ctx.state.tab_status(tab),
        ),
        StripTab::Table(table) => {
            (truncate(&table.sheet.label(ctx.theme.icons), size + 3), Status::Idle)
        }
    };
    let label_width = text_width(&label);
    // Busy tabs show their status before the label.
    let marker = (status != Status::Idle).then(|| ctx.status_symbol(status));
    let marker_width = if marker.is_some() { 2 } else { 0 };
    // Side, marker, label, padded buttons, side.
    let buttons = u16::try_from(tab_buttons(tab, ctx).len()).unwrap_or(0) * ICON_BUTTON;
    let width = (TAB_SIDE + marker_width + label_width + buttons + TAB_SIDE).max(TAB_MIN_WIDTH);
    TabCell { tab, label, marker, status, width }
}

/// Counts of agents waiting for the user and working, ending at `end`, the
/// most urgent nearest the buttons; a click jumps to the first of them.
/// Shows only what fits after `start`; returns where they begin.
fn agents(
    buf: &mut Buffer,
    end: u16,
    y: u16,
    start: u16,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> u16 {
    let waiting = ctx.state.panes_with(Status::NeedsInput);
    let working = ctx.state.panes_with(Status::Working);
    let counts = [
        (&waiting, symbols::DOT, Status::NeedsInput, ctx.theme.attention),
        (&working, ctx.spinner, Status::Working, ctx.theme.accent),
    ];
    let mut right = end;
    for (panes, symbol, status, color) in counts {
        let Some(&first) = panes.first() else { continue };
        let label = format!(" {} {}", panes.len(), super::wording::status_text(status));
        let width = text_width(symbol) + text_width(&label);
        // Padded by a cell on each side, like the icon buttons.
        let Some(x) = right.checked_sub(width + 1) else { break };
        if x < start + 1 {
            break;
        }
        slot(buf, Rect::new(x - 1, y, width + 2, 1), Hit::Inbox(first), ctx, hits);
        let symbol_end = put(buf, x, y, symbol, Style::new().fg(color), right).right();
        put(buf, symbol_end, y, &label, ctx.theme.muted, right);
        right = x - 2;
    }
    right + 1
}

/// The buttons of a tab, left to right: of a terminal tab, its session's
/// sync where it syncs, share and split while it has one pane (whose
/// header would hold them otherwise, but the only pane has none), and
/// close; of a table's, close.
fn tab_buttons(tab: StripTab<'_>, ctx: &ViewContext<'_>) -> Vec<Hit> {
    let tab = match tab {
        StripTab::Terminal(tab) => tab,
        StripTab::Table(table) => return vec![Hit::CloseTableTab(table.id)],
    };
    let close = Hit::CloseTab(tab.id);
    if tab.panes.len() == 1 {
        let pane = tab.first_pane();
        let syncs =
            super::sync::pane_sync(&ctx.state, ctx.sync, pane).is_some_and(super::sync::shown);
        let shares = super::share::offered(&ctx.state, pane);
        [
            (syncs, Hit::PaneButton(pane, PaneButton::Sync)),
            (shares, Hit::PaneButton(pane, PaneButton::Share)),
            (true, Hit::PaneButton(pane, PaneButton::Split)),
            (true, close),
        ]
        .into_iter()
        .filter_map(|(shown, hit)| shown.then_some(hit))
        .collect()
    } else {
        vec![close]
    }
}

/// Width of all tabs with the gaps after them.
fn total(cells: &[TabCell<'_>]) -> u16 {
    cells.iter().map(|c| c.width + 1).sum()
}

/// Tabs from `first` that fit into `room`.
fn window(widths: &[u16], room: u16, first: usize) -> Range<usize> {
    let mut used = 0;
    let mut end = first;
    while end < widths.len() && used + widths[end] <= room {
        used += widths[end];
        end += 1;
    }
    first..end
}

/// The first tab that shows `active`, moving as little as possible.
fn reveal(widths: &[u16], room: u16, first: usize, active: usize) -> usize {
    if active < first {
        return active;
    }
    let mut first = first;
    while first < active && !window(widths, room, first).contains(&active) {
        first += 1;
    }
    first
}

/// Keeps `first` in range and the strip full: no empty room at the end
/// while tabs hide at the start.
fn settle(widths: &[u16], room: u16, first: usize) -> usize {
    let mut first = first.min(widths.len().saturating_sub(1));
    while first > 0 && window(widths, room, first - 1).end == widths.len() {
        first -= 1;
    }
    first
}

/// Where tabs are drawn: their row, the card they join and where the strip
/// ends.
#[derive(Debug, Clone, Copy)]
struct Strip<'a> {
    y: u16,
    tab_card: Rect,
    /// Columns of the card's top frame lit by the focused pane.
    lit: Option<&'a Range<u16>>,
    end: u16,
}

fn draw_tab(
    cell: &TabCell<'_>,
    active: bool,
    x: u16,
    strip: Strip,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let Strip { y, tab_card, lit, end } = strip;
    let project = ctx.state.active_project();
    let hit = match cell.tab {
        StripTab::Terminal(tab) => Hit::Tab(tab.id),
        StripTab::Table(tab) => Hit::TableTab(tab.id),
    };
    let buttons = tab_buttons(cell.tab, ctx);
    let tab_area = Rect::new(x, y, cell.width, 1);
    let hovered = ctx.hovered(hit) || buttons.iter().any(|button| ctx.hovered(*button));
    // A pill: the active tab on the terminal's background, which it joins;
    // a hovered one in the hover color.
    if active {
        let fill = ctx.theme.background().map_or(ctx.theme.active, |bg| Style::new().bg(bg));
        fill_rounded(buf, tab_area, fill, ctx.theme.bar_color());
        // The opening lights up with the focused pane right below it.
        let below = lit.is_some_and(|lit| lit.start <= tab_area.x && tab_area.right() <= lit.end);
        let frame = if below { ctx.focus_frame() } else { ctx.theme.border };
        open_border(buf, tab_card, tab_area, frame);
    } else if hovered {
        fill_rounded(buf, tab_area, ctx.theme.hover, ctx.theme.bar_color());
    }
    // The active tab's label in its project's color, as in the sidebar.
    let text_style = match project {
        Some(project) if active => {
            Style::new().fg(ctx.theme.project_color(project.color)).add_modifier(Modifier::BOLD)
        }
        _ => ctx.theme.muted,
    };
    let marker_width = if cell.marker.is_some() { 2 } else { 0 };
    if let Some((symbol, style)) = cell.marker {
        put(buf, x + TAB_SIDE + 1, y, symbol, style, end);
    }
    put(buf, x + TAB_SIDE + marker_width, y, &cell.label, text_style, end);
    hits.add(tab_area, hit);
    // The buttons show on the active and the hovered tab only.
    if active || hovered {
        let count = u16::try_from(buttons.len()).unwrap_or(0);
        let mut button_x = tab_area.right() - TAB_SIDE - count * ICON_BUTTON;
        for button in buttons {
            button_x = Button::icon(button, ctx).draw(buf, button_x, y, ctx, hits).right();
        }
    }
}

/// Opens the card's top border under the active tab, curving up into the
/// middle of the tab's end cells, where its soft ends are: `──╯      ╰──`.
fn open_border(buf: &mut Buffer, tab_card: Rect, tab: Rect, frame: Style) {
    let y = tab_card.y;
    if tab_card.height == 0 || tab.x <= tab_card.x || tab.right() >= tab_card.right() {
        return;
    }
    put(buf, tab.x, y, "╯", frame, tab_card.right());
    for x in tab.x + 1..tab.right() - 1 {
        put(buf, x, y, " ", Style::new(), tab_card.right());
    }
    put(buf, tab.right() - 1, y, "╰", frame, tab_card.right());
}

/// A scroll arrow; dim when there is nothing to scroll to, colored by the
/// most urgent status hidden on its side.
fn arrow<'a>(
    symbol: &'a str,
    button: ShellButton,
    hidden: Status,
    enabled: bool,
    ctx: &ViewContext<'_>,
) -> Button<'a> {
    let idle = match hidden {
        Status::NeedsInput => Style::new().fg(ctx.theme.attention).add_modifier(Modifier::BOLD),
        _ if enabled => ctx.theme.button,
        _ => ctx.theme.border,
    };
    Button::new(symbol, Hit::Shell(button), ctx).idle(idle)
}

fn add_button<'a>(ctx: &ViewContext<'a>) -> Button<'a> {
    Button::new(ctx.theme.icons.add, Hit::NewTab, ctx)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABS: [u16; 6] = [10, 10, 10, 10, 10, 10];

    #[test]
    fn window_holds_the_tabs_that_fit() {
        assert_eq!(window(&TABS, 35, 0), 0..3);
        assert_eq!(window(&TABS, 35, 4), 4..6);
        assert_eq!(window(&TABS, 100, 0), 0..6);
    }

    #[test]
    fn the_active_tab_is_scrolled_into_view() {
        assert_eq!(reveal(&TABS, 35, 0, 5), 3);
        assert_eq!(reveal(&TABS, 35, 4, 1), 1);
        assert_eq!(reveal(&TABS, 35, 2, 3), 2);
    }

    #[test]
    fn scrolling_stops_when_the_last_tab_shows() {
        assert_eq!(settle(&TABS, 35, 5), 3);
        assert_eq!(settle(&TABS, 35, 99), 3);
        assert_eq!(settle(&TABS, 100, 2), 0);
        assert_eq!(settle(&[], 35, 2), 0);
    }
}
