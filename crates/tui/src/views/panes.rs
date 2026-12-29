//! The tab card: the panes of the active tab, their headers and the
//! divider lines between them.

use model::Axis;
use protocol::Status;
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Color, Modifier, Style},
    widgets::{Clear, Widget},
};

use super::{
    Button, ICON_BUTTON, NEEDS_YOU, ViewContext, card, display_path, fill_row,
    lines::{Arms, connect},
    pill, pill_width, put, round_ends, text_width, truncate, widen,
};
use crate::{
    geometry::{PaneArea, ScreenLayout},
    hit::{Hit, HitMap, PaneButton},
    widgets::{TerminalView, scrollbar},
};

/// Columns a pane's title keeps in its header: a pill shows only if they
/// are left beside it.
const TITLE_KEPT: u16 = 12;

/// Draws the tab card with all panes; returns where the cursor of the focused pane is.
pub fn render(
    layout: &ScreenLayout,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Position> {
    // The terminals keep the terminal's own background, inset in the frame.
    fill_row(buf, layout.tab_card, Style::new().bg(Color::Reset));
    widen(buf, layout.tab_card, ctx.theme.background());
    card(buf, layout.tab_card, "", 0, ctx.theme.border, Style::new());
    let focused = ctx.state.focused_pane();
    let mut cursor = None;
    // With several panes, those without focus fade, so typing has one place.
    let split = layout.panes.len() > 1;
    for area in &layout.panes {
        let is_focused = focused == Some(area.pane);
        header(area, buf, ctx, hits, is_focused);
        // Below what lies over it.
        hits.add(area.body, Hit::PaneBody(area.pane));
        let body_cursor = body(area, buf, ctx, hits);
        if split && !is_focused {
            // With the bars beside its prompts.
            let bars = bars(area, ctx).into_iter().map(|(at, _)| at);
            for position in area.body.positions().chain(bars) {
                ctx.theme.fade(&mut buf[position]);
            }
        }
        if is_focused && !ctx.modal {
            cursor = body_cursor;
        }
    }
    // Dividers in tree order: parents first, so children can join them.
    for (index, divider) in layout.dividers.iter().enumerate() {
        let hit = Hit::Divider(index);
        let style = if ctx.hovered(hit) { ctx.theme.border_active } else { ctx.theme.border };
        let line = divider.line;
        let (symbol, start, end, arms) = match divider.axis {
            Axis::Horizontal => (
                "│",
                Position::new(line.x, line.y.saturating_sub(1)),
                Position::new(line.x, line.bottom()),
                (Arms::DOWN, Arms::UP),
            ),
            Axis::Vertical => (
                "─",
                Position::new(line.x.saturating_sub(1), line.y),
                Position::new(line.right(), line.y),
                (Arms::RIGHT, Arms::LEFT),
            ),
        };
        for position in line.positions() {
            buf[position].set_symbol(symbol).set_style(style);
        }
        connect(buf, start, arms.0);
        connect(buf, end, arms.1);
        hits.add(line, hit);
    }
    // The lines around the focused pane light up: the card's frame when it
    // is the tab's only pane, with the tab above it.
    if let Some(area) = layout.panes.iter().find(|area| focused == Some(area.pane)) {
        outline(buf, area.area, ctx.focus_frame());
    }
    cursor
}

/// Columns of the card's top frame that light up with the focused pane,
/// when it lies at the top of the card.
#[must_use]
pub fn lit_top(layout: &ScreenLayout, ctx: &ViewContext<'_>) -> Option<std::ops::Range<u16>> {
    let focused = ctx.state.focused_pane()?;
    let area = layout.panes.iter().find(|area| area.pane == focused)?.area;
    (area.y == layout.tab_card.y + 1).then(|| area.x.saturating_sub(1)..area.right() + 1)
}

/// Colors the frame lines around `area`: the card's border and dividers,
/// one cell outside it on every side. A junction with a neighbour's line
/// loses the arm leading to it, e.g. `├` in a corner becomes `╭` and `┤`
/// on the left edge `│`, so the color ends where the pane does.
fn outline(buf: &mut Buffer, area: Rect, style: Style) {
    let ring = Rect::new(
        area.x.saturating_sub(1),
        area.y.saturating_sub(1),
        area.width + 2,
        area.height + 2,
    )
    .intersection(buf.area);
    let edges = [
        Rect { height: 1, ..ring },
        Rect { y: ring.bottom().saturating_sub(1), height: 1, ..ring },
        Rect { width: 1, ..ring },
        Rect { x: ring.right().saturating_sub(1), width: 1, ..ring },
    ];
    for position in edges.into_iter().flat_map(Rect::positions) {
        let (x, y) = (position.x, position.y);
        let left = x < area.x;
        let right = x >= area.right();
        let up = y < area.y;
        let down = y >= area.bottom();
        if !(left || right || up || down) {
            continue;
        }
        let Some(arms) = Arms::of(buf[position].symbol()) else { continue };
        let own = [(left, Arms::LEFT), (right, Arms::RIGHT), (up, Arms::UP), (down, Arms::DOWN)]
            .into_iter()
            .filter(|(side, _)| *side)
            .fold(arms, |arms, (_, arm)| arms.without(arm));
        let cell = &mut buf[position];
        if let Some(symbol) = own.symbol() {
            cell.set_symbol(symbol);
        }
        cell.set_style(style);
    }
}

/// Title and buttons in the first row of a pane; tinted when focused.
fn header(
    area: &PaneArea,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
    focused: bool,
) {
    let row = area.header;
    if row.width < 4 || row.height == 0 {
        return;
    }
    if focused {
        fill_row(buf, row, ctx.theme.active);
    }
    hits.add(row, Hit::PaneHeader(area.pane));

    // Buttons on the right; the last icon ends where the terminal text does.
    // A session that syncs shows how first.
    let sync = super::sync::pane_sync(&ctx.state, ctx.sync, area.pane);
    let syncs = sync.is_some_and(super::sync::shown);
    let shares = super::share::offered(&ctx.state, area.pane);
    let buttons: Vec<PaneButton> = [
        (syncs, PaneButton::Sync),
        (shares, PaneButton::Share),
        (true, PaneButton::Split),
        (true, PaneButton::Close),
    ]
    .into_iter()
    .filter_map(|(shown, button)| shown.then_some(button))
    .collect();
    let buttons_width = u16::try_from(buttons.len()).unwrap_or(0) * ICON_BUTTON;
    let start = row.right().saturating_sub(buttons_width);
    // Too narrow for the buttons: the title gets their room.
    let mut title_end = row.right().saturating_sub(1);
    if start > row.x + 8 {
        title_end = start.saturating_sub(1);
        let mut x = start;
        for kind in buttons {
            let hit = Hit::PaneButton(area.pane, kind);
            x = Button::icon(hit, ctx).draw(buf, x, row.y, ctx, hits).right();
        }
    }

    // Who is in a shared session, or asks to: a pill right before the
    // buttons, which opens its Share dialog.
    if let Some((text, color)) = sharing_pill(area.pane, ctx) {
        let width = pill_width(&text);
        if title_end >= row.x + width + TITLE_KEPT {
            title_end -= width;
            let shown = pill(buf, title_end, row.y, &text, ctx.theme.tint(color), row.right());
            hits.add(shown, Hit::PaneButton(area.pane, PaneButton::Share));
            title_end = title_end.saturating_sub(1);
        }
    }

    // Its session went on on another computer: a pill, which says more
    // when hovered.
    if let Some(text) = sync.and_then(super::sync::newer) {
        let width = pill_width(&text);
        if title_end >= row.x + width + TITLE_KEPT {
            title_end -= width;
            let shown =
                pill(buf, title_end, row.y, &text, ctx.theme.tint(ctx.theme.accent), row.right());
            hits.add(shown, Hit::PaneNewer(area.pane));
            title_end = title_end.saturating_sub(1);
        }
    }

    // An agent asking the user: a pill right before the buttons.
    let status = ctx.state.pane_status(area.pane);
    let mut pill_shown = false;
    if status == Status::NeedsInput {
        let width = pill_width(NEEDS_YOU);
        if title_end >= row.x + width + TITLE_KEPT {
            title_end -= width;
            pill(
                buf,
                title_end,
                row.y,
                NEEDS_YOU,
                ctx.theme.tint(ctx.theme.attention),
                row.right(),
            );
            title_end = title_end.saturating_sub(1);
            pill_shown = true;
        }
    }

    // Title, starting where the terminal text starts: name and status,
    // then folder and branch.
    let label_style = if focused {
        Style::new().fg(ctx.theme.accent).add_modifier(Modifier::BOLD)
    } else {
        ctx.theme.muted
    };
    let available = usize::from(title_end.saturating_sub(area.body.x));
    let label = truncate(&ctx.state.pane_label(area.pane), available);
    let mut x = put(buf, area.body.x, row.y, &label, label_style, title_end).right();
    // The status after the name, unless the pill already tells it.
    let (symbol, symbol_style) = ctx.status_symbol(status);
    if !symbol.is_empty() && !pill_shown {
        x = put(buf, x + 1, row.y, symbol, symbol_style, title_end).right();
    }
    let mut details = Vec::new();
    if let Some((_, _, pane)) = ctx.state.workspace.find_pane(area.pane) {
        details.push(display_path(&pane.cwd));
    }
    if let Some(branch) = ctx.state.pane_activity(area.pane).and_then(|a| a.branch.as_deref()) {
        details.push(ctx.branch_label(branch));
    }
    for detail in details {
        let available = usize::from(title_end.saturating_sub(x + 2));
        if available <= 3 {
            break;
        }
        x = put(buf, x + 2, row.y, &truncate(&detail, available), ctx.theme.muted, title_end)
            .right();
    }
    round_ends(buf, row, Color::Reset);
}

/// What a shared session's pill says: who asks, who writes, or how many
/// are in it.
fn sharing_pill(pane: model::PaneId, ctx: &ViewContext<'_>) -> Option<(String, Color)> {
    let workspace = ctx.state.workspace;
    if let Some(ask) = ctx.sharing.asks(pane).next() {
        let who = crate::sharing::asker(ask, workspace);
        let asks = match ask.kind {
            protocol::AskKind::Join { .. } => "wants in",
            protocol::AskKind::Write { .. } => "asks to write",
        };
        return Some((format!("{who} {asks}"), ctx.theme.attention));
    }
    let guests = ctx.sharing.guests(workspace, pane);
    if guests.is_empty() {
        return None;
    }
    // Shared, but no agent runs there: nothing reaches the guests.
    if ctx.state.pane_activity(pane).is_none_or(|activity| activity.agent.is_none()) {
        return Some((
            "Waiting for the agent".to_owned(),
            ctx.theme.muted.fg.unwrap_or(ctx.theme.accent),
        ));
    }
    if let Some(writer) = guests.iter().find(|guest| guest.writes) {
        return Some((format!("{} writes", writer.name), ctx.theme.accent));
    }
    let first = &guests[0].name;
    let shared = match guests.len() {
        1 => format!("Shared · {first}"),
        count => format!("Shared · {first} +{}", count - 1),
    };
    Some((shared, ctx.theme.accent))
}

/// Draws the terminal screen; returns the cursor position if visible.
fn body(
    area: &PaneArea,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Position> {
    let Some(screen) = ctx.screens.screen(area.pane) else {
        put(buf, area.body.x + 1, area.body.y, "starting…", ctx.theme.muted, area.body.right());
        return None;
    };
    let view = TerminalView::new(&screen);
    view.render(area.body, buf);
    for (at, is_bright) in bars(area, ctx) {
        let style = if is_bright { ctx.theme.border_active } else { ctx.theme.border };
        buf[at].set_symbol("▐").set_style(style);
    }
    scrollbar(area, &screen, buf, ctx, hits);
    if screen.info().seeking {
        seeking(area, buf, ctx, hits);
        return None;
    }
    if let Some(selection) = ctx.selection.filter(|s| s.pane == area.pane && !s.is_empty()) {
        highlight(area.body, buf, |x, y| selection.contains(x, y), ctx);
    }
    view.cursor_position(area.body)
}

/// Says over the first row that a prompt is being sought, with a button to
/// stop.
fn seeking(area: &PaneArea, buf: &mut Buffer, ctx: &ViewContext<'_>, hits: &mut HitMap) {
    const STOP: &str = " Stop  Esc ";
    let row = Rect { height: 1, ..area.body };
    let ground = ctx.theme.active;
    Clear.render(row, buf);
    fill_row(buf, row, ground);
    let from = row.right().saturating_sub(text_width(STOP) + 1).max(row.x);
    let text = format!("{} Looking for your prompt…", ctx.spinner);
    put(buf, row.x + 1, row.y, &text, ground, from);
    Button::new(STOP, Hit::StopSeeking(area.pane), ctx).draw(buf, from, row.y, ctx, hits);
}

/// Where the bars on the left of the user's prompts are, to find these among
/// the answers of an agent, and whether each is bright: while the user goes
/// from prompt to prompt, only that of the one they are at is.
fn bars(area: &PaneArea, ctx: &ViewContext<'_>) -> Vec<(Position, bool)> {
    let screen = ctx.screens.screen(area.pane).filter(|_| area.body.x > area.area.x);
    let Some(screen) = screen else { return Vec::new() };
    let info = screen.info();
    let bar = |rows: screen::PromptRows, is_bright| {
        let rows = rows.row..rows.row.saturating_add(rows.rows).min(area.body.height);
        rows.map(move |row| (Position::new(area.body.x - 1, area.body.y + row), is_bright))
    };
    let prompts = info.prompts.iter().flat_map(|rows| bar(*rows, info.taken_to.is_none()));
    // Drawn last: it is one of them, or a heading in an answer.
    prompts.chain(info.taken_to.into_iter().flat_map(|rows| bar(rows, true))).collect()
}

/// A thin thumb in the column right of the terminal, when there is
/// history to scroll; full-screen programs scroll themselves.
fn scrollbar(
    area: &PaneArea,
    screen: &screen::Screen,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let track = area.scrollbar;
    let info = screen.info();
    if track.is_empty() || info.alternate_screen {
        return;
    }
    let Some(thumb) = scrollbar::thumb(track.height, info.scroll) else { return };
    let hit = Hit::Scrollbar(area.pane);
    let style = if ctx.hovered(hit) || info.scroll.scrolled_back() {
        ctx.theme.border_active
    } else {
        ctx.theme.border
    };
    for y in track.y + thumb.start..track.y + thumb.start + thumb.len {
        buf[(track.x, y)].set_symbol("┃").set_style(style);
    }
    hits.add(track, hit);
}

fn highlight(
    body: Rect,
    buf: &mut Buffer,
    selected: impl Fn(u16, u16) -> bool,
    ctx: &ViewContext<'_>,
) {
    for position in body.positions() {
        if selected(position.x - body.x, position.y - body.y) {
            let cell = &mut buf[position];
            cell.set_style(cell.style().patch(ctx.theme.selection));
        }
    }
}

#[cfg(test)]
mod tests {
    use ratatui::style::Color;

    use super::*;

    /// A card split in two, one above the other:
    /// ```text
    /// ╭───╮
    /// │   │
    /// ├───┤
    /// │   │
    /// ╰───╯
    /// ```
    fn split_card() -> Buffer {
        let mut buf = Buffer::empty(Rect::new(0, 0, 5, 5));
        for (y, row) in ["╭───╮", "│   │", "├───┤", "│   │", "╰───╯"].into_iter().enumerate()
        {
            for (x, symbol) in row.chars().enumerate() {
                buf[(u16::try_from(x).unwrap(), u16::try_from(y).unwrap())]
                    .set_symbol(&symbol.to_string());
            }
        }
        buf
    }

    #[test]
    fn the_focus_colors_the_lines_of_its_pane_only() {
        let mut buf = split_card();
        let lit = Style::new().fg(Color::Red);
        outline(&mut buf, Rect::new(1, 3, 3, 1), lit);
        let colored = |x: u16, y: u16| buf[(x, y)].fg == Color::Red;
        // The corners it shares with the pane above become its own.
        assert_eq!((buf[(0, 2)].symbol(), buf[(4, 2)].symbol()), ("╭", "╮"));
        assert!((0..5).all(|x| colored(x, 2) && colored(x, 4)));
        assert!(colored(0, 3) && colored(4, 3) && colored(0, 4) && colored(4, 4));
        assert!(!colored(0, 1) && !colored(0, 0));
    }

    #[test]
    fn a_divider_ending_at_the_focus_keeps_its_color() {
        // Two panes on the left, one on the right: the divider between
        // the left ones ends in `┤` on the right pane's left edge.
        let mut buf = Buffer::empty(Rect::new(0, 0, 5, 5));
        for (y, row) in ["╭─┬─╮", "│ │ │", "├─┤ │", "│ │ │", "╰─┴─╯"].into_iter().enumerate()
        {
            for (x, symbol) in row.chars().enumerate() {
                buf[(u16::try_from(x).unwrap(), u16::try_from(y).unwrap())]
                    .set_symbol(&symbol.to_string());
            }
        }
        outline(&mut buf, Rect::new(3, 1, 1, 3), Style::new().fg(Color::Red));
        assert_eq!(buf[(2, 2)].symbol(), "│");
        assert_eq!((buf[(2, 0)].symbol(), buf[(2, 4)].symbol()), ("╭", "╰"));
        assert_eq!(buf[(1, 2)].fg, Color::Reset);
    }
}
