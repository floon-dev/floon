//! A session someone shares with the user, in place of the active tab:
//! a header with whose it is and the user's part, and the owner's
//! terminal as their floon sends it.

use guest::OwnerFloon;
use protocol::SharedSession;
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Color, Modifier, Style},
    widgets::{Clear, Widget},
};
use screen::Screen;

use super::{
    ViewContext, buttons_ending, card, fill_row, put, round_ends, text_width, truncate, widen,
};
use crate::{
    geometry::{PANE_PADDING, card_inner},
    hit::{Hit, HitMap, VisitButton},
    widgets::TerminalView,
};

/// The narrowest and lowest card a session shows in: a header and a row.
const SMALLEST: (u16, u16) = (10, 2);

/// Columns between the header's buttons.
const BUTTONS_GAP: u16 = 1;

/// Columns whose session it is needs at least, to be worth showing.
const WHOSE_AT_LEAST: usize = 4;

/// What the view shows.
pub struct VisitView<'a> {
    pub floon: &'a OwnerFloon,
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
    if main.width < SMALLEST.0 || main.height < SMALLEST.1 {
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

/// No agent runs in the session now: nothing of it shows.
const WAITING: &str = "Waiting for the agent";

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
    // The buttons on the right, by the user's part; asking to write the
    // one to press.
    let mut buttons: Vec<(Hit, &str, bool)> = Vec::new();
    if view.floon.web_app(session).is_some() {
        buttons.push((Hit::Visiting(VisitButton::WebApp), "Web app", false));
    }
    if view.floon.online {
        if session.writes {
            buttons.push((Hit::Visiting(VisitButton::GiveBack), "Give back", false));
        } else if !session.asked {
            buttons.push((Hit::Visiting(VisitButton::AskToWrite), "Ask to write", true));
        }
    }
    buttons.push((Hit::Visiting(VisitButton::Leave), "Leave", false));
    let end = (row.right().saturating_sub(1), row.y);
    let x = buttons_ending(&buttons, end, BUTTONS_GAP, buf, ctx, hits).saturating_sub(BUTTONS_GAP);
    // What the user may do, before the buttons.
    let (part, part_style) = match (view.floon.online, session.writes, session.asked) {
        (false, _, _) => ("Offline", ctx.theme.muted),
        _ if session.waiting_for_agent => (WAITING, ctx.theme.muted),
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
    if room >= WHOSE_AT_LEAST {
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
    if view.floon.online && view.session.waiting_for_agent {
        put(buf, body.x + 1, body.y, WAITING, ctx.theme.muted, body.right());
        return None;
    }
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
