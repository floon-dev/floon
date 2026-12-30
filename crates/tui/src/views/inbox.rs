//! The agents waiting for the user, of all projects shown: a card of its own
//! at the bottom left, below the panels, and a mark on the rail while that
//! sidebar is folded. A click goes to the agent.

use model::PaneId;
use protocol::Status;
use ratatui::{buffer::Buffer, layout::Rect, style::Style};

use super::{NEEDS_YOU, Row, ViewContext, card, fill_rounded, fill_row, list_scrollbar, pill, put};
use crate::{
    geometry::{card_inner, panel_content},
    hit::{Hit, HitMap},
    theme::symbols,
    widgets::ListScroll,
};

/// Rows of the mark on the rail: a dot, and how many wait.
const MARK_ROWS: u16 = 2;

/// How the list is scrolled, and how many rows it has.
#[derive(Debug, Default)]
pub struct Inbox {
    pub scroll: ListScroll,
    pub total: usize,
}

/// Draws the list into its card, `area`.
pub fn render(
    inbox: &mut Inbox,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let waiting = ctx.state.panes_with(Status::NeedsInput);
    let (content, inner) = (panel_content(area), card_inner(area));
    let track = Rect { x: area.right().saturating_sub(1), width: 1, ..inner };
    inbox.total = waiting.len();
    let first = inbox.scroll.layout(inner.height, track, waiting.len(), None);

    // One line says that none waits: a title would only say it again.
    let title = if waiting.is_empty() { "" } else { NEEDS_YOU };
    let style = ctx.theme.tab.fg(ctx.theme.attention);
    let title = card(buf, area, title, content.x, ctx.theme.border, style);
    if waiting.is_empty() {
        put(buf, content.x, inner.y, "No agent needs you", ctx.theme.muted, content.right());
        return;
    }
    let count = waiting.len().to_string();
    let end = content.right();
    pill(buf, title.right(), area.y, &count, ctx.theme.tint(ctx.theme.attention), end);
    let rows = (inner.y..inner.bottom()).map(|y| Rect { y, height: 1, ..inner });
    for (row, pane) in rows.zip(&waiting[first..]) {
        render_row(row, *pane, buf, ctx, hits);
    }
    list_scrollbar(&inbox.scroll, waiting.len(), Hit::InboxScrollbar, buf, ctx, hits);
}

fn render_row(row: Rect, pane: PaneId, buf: &mut Buffer, ctx: &ViewContext<'_>, hits: &mut HitMap) {
    let hit = Hit::Inbox(pane);
    if ctx.hovered(hit) {
        fill_rounded(buf, row, ctx.theme.hover, ctx.theme.bar_color());
    }
    let (start, end) = (row.x + 1, row.right().saturating_sub(1));
    put(buf, start, row.y, symbols::DOT, Style::new().fg(ctx.theme.attention), end);
    let mut text = Row::new(row, start + 2, end).gap(1);
    if let Some((project, _, _)) = ctx.state.workspace.find_pane(pane) {
        text.detail(buf, &project.name, ctx.theme.muted);
    }
    text.label(buf, &ctx.state.pane_label(pane), Style::new());
    hits.add(row, hit);
}

/// Marks at the bottom of a `rail` that agents wait, and how many; a click
/// goes to the first of them.
pub fn render_mark(rail: Rect, buf: &mut Buffer, ctx: &ViewContext<'_>, hits: &mut HitMap) {
    let waiting = ctx.state.panes_with(Status::NeedsInput);
    let inner = card_inner(rail);
    // The sign that opens the sidebar is half way down.
    let Some(first) = waiting.first().filter(|_| inner.height / 2 > MARK_ROWS) else { return };
    let area = Rect { y: inner.bottom() - MARK_ROWS, height: MARK_ROWS, ..inner };
    let hit = Hit::Inbox(*first);
    if ctx.hovered(hit) {
        fill_row(buf, area, ctx.theme.hover);
    }
    // There is one column.
    let count = if waiting.len() < 10 { waiting.len().to_string() } else { "+".into() };
    let style = Style::new().fg(ctx.theme.attention);
    put(buf, area.x, area.y, symbols::DOT, style, area.right());
    put(buf, area.x, area.y + 1, &count, style, area.right());
    // As wide as the rail: one column is hard to hit.
    hits.add(Rect { x: rail.x, width: rail.width, ..area }, hit);
}
