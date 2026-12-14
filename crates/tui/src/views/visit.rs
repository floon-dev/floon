//! A session someone shares with the user, in place of the active tab:
//! a header with whose it is and the user's part, and the owner's
//! terminal as their floon sends it.

use guest::Visited;
use protocol::SharedSession;
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Color, Modifier, Style},
    widgets::{Clear, Widget},
};
use screen::Screen;

use super::{ViewContext, card, fill_row, put, round_ends, text_width, truncate, widen};
use crate::{
    geometry::{PANE_PADDING, card_inner},
    hit::{Hit, HitMap, VisitButton},
    widgets::TerminalView,
};

/// What the view shows.
pub struct VisitView<'a> {
    pub floon: &'a Visited,
    pub session: &'a SharedSession,
    pub screen: Option<&'a Screen>,
}

/// Draws the session in the tab card; returns where the cursor is while
/// the user writes.
pub fn render(
    view: &VisitView<'_>,
    tab_card: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Position> {
    // Over the user's own panes, drawn beneath.
    Clear.render(tab_card, buf);
    widen(buf, tab_card, ctx.theme.background());
    card(buf, tab_card, "", 0, ctx.theme.border, Style::new());
    // Covers the user's own panes beneath.
    hits.add(tab_card, Hit::Overlay);
    let main = card_inner(tab_card);
    if main.height < 2 || main.width < 10 {
        return None;
    }
    let header = Rect { height: 1, ..main };
    let body = Rect {
        x: main.x + PANE_PADDING,
        y: main.y + 1,
        width: main.width.saturating_sub(2 * PANE_PADDING),
        height: main.height - 1,
    };
    render_header(view, header, body.x, buf, ctx, hits);
    render_body(view, body, buf, ctx)
}

fn render_header(
    view: &VisitView<'_>,
    row: Rect,
    text_x: u16,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    fill_row(buf, row, ctx.theme.active);
    let session = view.session;
    // The buttons on the right, by the user's part.
    let mut buttons: Vec<(VisitButton, &str)> = Vec::new();
    if view.floon.web_app(session).is_some() {
        buttons.push((VisitButton::WebApp, "Web app"));
    }
    if view.floon.online {
        if session.writes {
            buttons.push((VisitButton::GiveBack, "Give back"));
        } else if !session.asked {
            buttons.push((VisitButton::AskToWrite, "Ask to write"));
        }
    }
    buttons.push((VisitButton::Leave, "Leave"));
    let mut x = row.right().saturating_sub(1);
    for &(button, label) in buttons.iter().rev() {
        let label = format!(" {label} ");
        x = x.saturating_sub(text_width(&label));
        let hit = Hit::Visiting(button);
        let style = match (button, ctx.hovered(hit)) {
            (VisitButton::Leave, true) => ctx.theme.filled_hover(ctx.theme.danger),
            (_, true) => ctx.theme.filled_hover(ctx.theme.accent),
            (VisitButton::AskToWrite, false) => ctx.theme.selected,
            (_, false) => ctx.theme.button,
        };
        hits.add(put(buf, x, row.y, &label, style, row.right()), hit);
        x = x.saturating_sub(1);
    }
    // What the user may do, before the buttons.
    let (part, part_style) = match (view.floon.online, session.writes, session.asked) {
        (false, _, _) => ("Offline", ctx.theme.muted),
        (true, true, _) => ("Writing", Style::new().fg(ctx.theme.accent)),
        (true, false, true) => ("Asked to write…", ctx.theme.muted),
        (true, false, false) => ("Watching", ctx.theme.muted),
    };
    let part_x = x.saturating_sub(text_width(part) + 1);
    put(buf, part_x, row.y, part, part_style, x);
    let end = part_x.saturating_sub(2);

    // Name and status, then whose it is.
    let label_style = Style::new().fg(ctx.theme.accent).add_modifier(Modifier::BOLD);
    let label = truncate(&session.label, usize::from(end.saturating_sub(text_x)));
    let mut at = put(buf, text_x, row.y, &label, label_style, end).right();
    let (symbol, symbol_style) = ctx.status_symbol(session.status);
    if !symbol.is_empty() {
        at = put(buf, at + 1, row.y, symbol, symbol_style, end).right();
    }
    // Whose it is, and its project when its name does not say.
    let whose = if session.project == session.label {
        view.floon.name.clone()
    } else {
        format!("{} · {}", view.floon.name, session.project)
    };
    let room = usize::from(end.saturating_sub(at + 2));
    if room > 3 {
        put(buf, at + 2, row.y, &truncate(&whose, room), ctx.theme.muted, end);
    }
    round_ends(buf, row, Color::Reset);
}

/// The owner's terminal, at its own size: from the top left, the rest of
/// the room quiet.
fn render_body(
    view: &VisitView<'_>,
    body: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) -> Option<Position> {
    let Some(screen) = view.screen else {
        let text = if view.floon.online { "Loading…" } else { "The owner's floon is offline" };
        put(buf, body.x + 1, body.y, text, ctx.theme.muted, body.right());
        return None;
    };
    let size = screen.size();
    let shown =
        Rect { width: size.cols.min(body.width), height: size.rows.min(body.height), ..body };
    TerminalView::new(screen).render(shown, buf);
    // Cut off: say so in the last row, where the user looks for more.
    if size.cols > body.width || size.rows > body.height {
        let note = format!(" Their terminal is {}×{} ", size.cols, size.rows);
        let x = body.right().saturating_sub(text_width(&note));
        put(buf, x, body.bottom().saturating_sub(1), &note, ctx.theme.muted, body.right());
    }
    (view.session.writes && !ctx.modal)
        .then(|| TerminalView::new(screen).cursor_position(shown))
        .flatten()
}
