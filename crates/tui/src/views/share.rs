//! The Share dialog of a session: the link and code to join it, what
//! guests ask, and who is in it, to let write or remove.

use std::time::Duration;

use model::PaneId;
use protocol::{Ask, AskKind, Invite};
use qrcode::QrCode;
use ratatui::{
    buffer::Buffer,
    layout::{Margin, Rect},
    style::{Modifier, Style},
};
use remote::RelayState;

use super::{
    ViewContext, centered, dialog_buttons, fill_rounded, floating_card, lift_text,
    phone::{host, minutes},
    put,
    qr::{code, code_size, draw_code},
    text_width, truncate,
};
use crate::{
    hit::{Hit, HitMap, ShareHit},
    sharing::{Guest, Sharing, asker},
};

/// Columns and rows between the frame and the content.
const PAD: (u16, u16) = (4, 2);

/// Width of the dialog without a code to scan.
const WIDTH: u16 = 64;

/// Columns between the code and the steps beside it.
const GAP: u16 = 4;

/// Columns of the steps beside the code.
const STEPS: u16 = 38;

/// Rows of the steps.
const STEPS_ROWS: u16 = 8;

/// How long a link to join holds, for its bar.
const INVITE_FOR: u64 = 5 * 60;

/// The open Share dialog.
#[derive(Debug)]
pub struct ShareDialog {
    /// The session shared.
    pub pane: PaneId,
    /// The guest chosen with the keys.
    pub selected: usize,
}

/// What the dialog reads besides the workspace.
pub struct ShareView<'a> {
    pub dialog: &'a ShareDialog,
    pub sharing: &'a Sharing,
    pub relay: RelayState,
    /// The relay's address, to name it.
    pub relay_url: &'a str,
    /// What went wrong with the remote service, if anything.
    pub problem: Option<&'a str>,
}

/// What the dialog shows.
enum Stage<'a> {
    /// What was asked first, to answer.
    Asking(&'a Ask, usize),
    /// The link, if one is open, and the guests.
    People(Option<Link<'a>>),
}

/// An open link to join, with its code when there is room for it.
struct Link<'a> {
    invite: &'a Invite,
    code: Option<QrCode>,
}

/// Draws the dialog; returns its area.
pub fn render(
    view: &ShareView<'_>,
    screen: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Rect {
    hits.add(screen, Hit::Backdrop);
    let pane = view.dialog.pane;
    let guests = view.sharing.guests(ctx.state.workspace, pane);
    let web_app = Sharing::web_app(ctx.state.workspace, pane);
    let people = people_rows(&guests) + if web_app.is_some() { WEB_APP_ROWS } else { 0 };
    let stage = stage(view, people, screen);
    let (lines, width) = match &stage {
        Stage::Asking(..) => (4, WIDTH),
        Stage::People(Some(Link { code: Some(code), .. })) => {
            let (width, height) = code_size(code);
            (height + 1 + people, width + GAP + STEPS + 2 * PAD.0)
        }
        Stage::People(Some(Link { code: None, .. })) => (STEPS_ROWS + 1 + people, WIDTH),
        Stage::People(None) => (3 + people, WIDTH),
    };
    // A status line and the buttons below.
    let height = lines + 4 + 2 * PAD.1;
    let area = centered(screen, width.min(screen.width), height.min(screen.height));
    let inner = area.inner(Margin::new(PAD.0, PAD.1));
    let bold = Style::new().add_modifier(Modifier::BOLD);
    floating_card(buf, area, ("Share", inner.x, bold), ctx.theme.float_border, ctx.theme.surface);
    hits.add(area, Hit::Overlay);
    let buttons = match stage {
        Stage::Asking(ask, count) => render_ask(ask, count, inner, buf, ctx),
        Stage::People(link) => {
            let label = ctx.state.pane_label(pane);
            let y = if let Some(link) = &link {
                render_link(link, &label, view, inner, buf, ctx)
            } else {
                let title = truncate(&label, usize::from(inner.width));
                put(buf, inner.x, inner.y, &title, bold, inner.right());
                let note = if guests.is_empty() {
                    "Not shared"
                } else {
                    "Invite more people with a link."
                };
                put(buf, inner.x, inner.y + 1, note, ctx.theme.muted, inner.right());
                inner.y + 3
            };
            render_people(view.dialog, &guests, Rect { y, ..inner }, buf, ctx, hits);
            if let Some((address, shared)) = &web_app {
                let y = y + people_rows(&guests) + 1;
                render_web_app(address, *shared, Rect { y, ..inner }, buf, ctx, hits);
            }
            render_status(view, inner, buf, ctx);
            let mut buttons = Vec::new();
            if !guests.is_empty() {
                buttons.push((Hit::Share(ShareHit::StopSharing), "Stop sharing", false));
            }
            if link.as_ref().is_some_and(|link| link.invite.link.is_some()) {
                buttons.push((Hit::Share(ShareHit::CopyLink), "Copy link", true));
                buttons.push((Hit::Share(ShareHit::Close), "Done", false));
            } else {
                buttons.push((Hit::Share(ShareHit::Close), "Done", false));
                buttons.push((Hit::Share(ShareHit::Invite), "Invite", true));
            }
            buttons
        }
    };
    dialog_buttons(&buttons, inner, buf, ctx, hits);
    area
}

/// What the dialog shows, above `people` rows of who is in it.
fn stage<'a>(view: &ShareView<'a>, people: u16, screen: Rect) -> Stage<'a> {
    let pane = view.dialog.pane;
    let mut asks = view.sharing.asks(pane);
    if let Some(ask) = asks.next() {
        return Stage::Asking(ask, asks.count() + 1);
    }
    let Some(invite) = view.sharing.invite(pane) else { return Stage::People(None) };
    // The code only where it fits beside the steps, above the guests.
    let code = invite.link.as_deref().and_then(code).filter(|code| {
        let (width, height) = code_size(code);
        width + GAP + STEPS + 2 * PAD.0 + 2 <= screen.width
            && height + 1 + people + 6 + 2 * PAD.1 <= screen.height
    });
    Stage::People(Some(Link { invite, code }))
}

/// Rows the web app's switch takes: a blank one, the switch, a note.
const WEB_APP_ROWS: u16 = 3;

/// The switch that shares the project's web app, and what it means.
fn render_web_app(
    address: &str,
    shared: bool,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let right = area.right();
    let hit = Hit::Share(ShareHit::WebApp);
    let check = if shared { "[✓]" } else { "[ ]" };
    let check_style = match (shared, ctx.hovered(hit)) {
        (_, true) => ctx.theme.filled_hover(ctx.theme.accent),
        (true, false) => Style::new().fg(ctx.theme.accent),
        (false, false) => ctx.theme.button,
    };
    let drawn = put(buf, area.x, area.y, check, check_style, right);
    let label = put(buf, drawn.right() + 1, area.y, "Share the web app", Style::new(), right);
    let shown = address.trim_start_matches("http://");
    let at = label.right() + 2;
    put(
        buf,
        at,
        area.y,
        &truncate(shown, usize::from(right.saturating_sub(at))),
        ctx.theme.muted,
        right,
    );
    hits.add(Rect::new(area.x, area.y, label.right().saturating_sub(area.x), 1), hit);
    let note =
        if shared { "They use it as you, with your data." } else { "Only the session is shared." };
    put(buf, drawn.right() + 1, area.y + 1, note, ctx.theme.muted, right);
}

/// Rows the guests take: a heading, a row for the owner and one each.
fn people_rows(guests: &[Guest]) -> u16 {
    2 + u16::try_from(guests.len()).unwrap_or(u16::MAX)
}

/// What was asked first: to join, with the code to compare, or to write.
fn render_ask<'a>(
    ask: &Ask,
    count: usize,
    inner: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) -> Vec<(Hit, &'a str, bool)> {
    let (right, bold) = (inner.right(), Style::new().add_modifier(Modifier::BOLD));
    let who = asker(ask, ctx.state.workspace);
    let mut y = inner.y;
    if count > 1 {
        let more = format!("{count} waiting");
        put(buf, right.saturating_sub(text_width(&more)), y, &more, ctx.theme.muted, right);
    }
    let session = ctx.state.pane_label(ask.pane);
    let deny = (Hit::Share(ShareHit::Deny), "Deny", false);
    match &ask.kind {
        AskKind::Join { code, .. } => {
            put(buf, inner.x, y, &format!("{who} wants to join {session}"), bold, right);
            y += 2;
            let shows = "Code on their screen  ";
            put(buf, inner.x, y, shows, Style::new(), right);
            let style = Style::new().fg(ctx.theme.accent).add_modifier(Modifier::BOLD);
            put(buf, inner.x + text_width(shows), y, code, style, right);
            y += 2;
            for line in ["Allow only if it matches.", "They see this session only."] {
                put(buf, inner.x, y, line, ctx.theme.muted, right);
                y += 1;
            }
            vec![deny, (Hit::Share(ShareHit::Allow), "Allow", true)]
        }
        AskKind::Write { .. } => {
            put(buf, inner.x, y, &format!("{who} asks to write in {session}"), bold, right);
            y += 2;
            for line in ["They can type and answer the agent.", "You can take it back anytime."] {
                put(buf, inner.x, y, line, ctx.theme.muted, right);
                y += 1;
            }
            vec![deny, (Hit::Share(ShareHit::Allow), "Let write", true)]
        }
    }
}

/// The link's code and how to join; returns the row below.
fn render_link(
    link: &Link<'_>,
    label: &str,
    view: &ShareView<'_>,
    inner: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) -> u16 {
    let steps = match &link.code {
        Some(code) => {
            let (width, height) = code_size(code);
            draw_code(buf, code, inner.x, inner.y);
            let x = inner.x + width + GAP;
            let y = inner.y + height.saturating_sub(STEPS_ROWS) / 2;
            Rect::new(x, y, inner.right().saturating_sub(x), STEPS_ROWS)
        }
        None => Rect::new(inner.x, inner.y, inner.width, STEPS_ROWS),
    };
    let (x, right) = (steps.x, steps.right());
    let bold = Style::new().add_modifier(Modifier::BOLD);
    let number = Style::new().fg(ctx.theme.accent).add_modifier(Modifier::BOLD);
    put(buf, x, steps.y, &truncate(label, usize::from(steps.width)), bold, right);
    let scan =
        if link.code.is_some() { "Send the link, or let them scan" } else { "Send the link" };
    let lines = [scan, "They open it in floon", "You let each one in"];
    for (row, line) in (steps.y + 2..).zip(lines) {
        let digit = char::from(b'1' + u8::try_from(row - steps.y - 2).unwrap_or(0));
        let at = put(buf, x, row, &digit.to_string(), number, right).right() + 2;
        put(buf, at, row, line, Style::new(), right);
    }
    let status = steps.y + 6;
    let left = link.invite.until.saturating_sub(ctx.now);
    if view.relay == RelayState::Connected && link.invite.link.is_some() {
        let expires = format!("Link works for {}", minutes(Duration::from_secs(left)));
        put(buf, x, status, &expires, ctx.theme.muted, right);
        // What is left of the link's time, as a bar that empties.
        let width = steps.width.min(STEPS);
        let filled =
            u16::try_from(u64::from(width) * left.min(INVITE_FOR) / INVITE_FOR).unwrap_or(width);
        let bar = "━".repeat(usize::from(filled));
        let rest = "━".repeat(usize::from(width - filled));
        let drawn = put(buf, x, status + 1, &bar, Style::new().fg(ctx.theme.accent), right);
        let dim = ctx.theme.muted.add_modifier(Modifier::DIM);
        put(buf, drawn.right(), status + 1, &rest, dim, right);
    } else {
        let making = format!("Connecting to {}…", host(view.relay_url));
        put(buf, x, status, &making, ctx.theme.muted, right);
    }
    match &link.code {
        Some(code) => inner.y + code_size(code).1 + 1,
        None => inner.y + STEPS_ROWS + 1,
    }
}

/// The owner and the guests, each guest's buttons on the row lit or
/// pointed at.
fn render_people(
    dialog: &ShareDialog,
    guests: &[Guest],
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let (right, bold) = (area.right(), Style::new().add_modifier(Modifier::BOLD));
    let mut y = area.y;
    let heading = if guests.is_empty() {
        "PEOPLE".to_owned()
    } else {
        format!("PEOPLE · {}", guests.len() + 1)
    };
    put(buf, area.x, y, &heading, ctx.theme.muted.add_modifier(Modifier::BOLD), right);
    y += 1;
    let end = right.saturating_sub(1);
    let writing = Style::new().fg(ctx.theme.accent);
    // The owner writes while no guest does.
    let you_write = !guests.iter().any(|guest| guest.writes);
    put(buf, area.x + 1, y, "●", writing, right);
    put(buf, area.x + 3, y, "You", bold, right);
    let (state, style) =
        if you_write { ("Writing", writing) } else { ("Watching", ctx.theme.muted) };
    put(buf, end.saturating_sub(text_width(state)), y, state, style, right);
    y += 1;
    let outside = ctx.theme.surface_color();
    for (index, guest) in guests.iter().enumerate() {
        let row = Rect::new(area.x, y, area.width, 1);
        let lit = index == dialog.selected;
        let select = Hit::Share(ShareHit::Select(index));
        let writes = if guest.writes { "Take back" } else { "Let write" };
        let buttons = [(ShareHit::Writing(index), writes), (ShareHit::Remove(index), "Remove")];
        let pointed =
            ctx.hovered(select) || buttons.iter().any(|&(hit, _)| ctx.hovered(Hit::Share(hit)));
        if lit {
            fill_rounded(buf, row, ctx.theme.highlight, outside);
        } else if pointed {
            fill_rounded(buf, row, ctx.theme.hover, outside);
        }
        hits.add(row, select);
        let (dot, dot_style) =
            if guest.online { ("●", writing) } else { ("○", ctx.theme.muted) };
        put(buf, area.x + 1, y, dot, dot_style, right);
        let shown = lit || pointed;
        let (state, state_style) = match (guest.writes, guest.online) {
            (true, _) => ("Writing", writing),
            (false, true) => ("Online", ctx.theme.muted),
            (false, false) => ("Offline", ctx.theme.muted),
        };
        let buttons_width: u16 = buttons.iter().map(|&(_, label)| text_width(label) + 2).sum();
        let tail = if shown { buttons_width } else { text_width(state) };
        let name_right = end.saturating_sub(tail + 2);
        let name = truncate(&guest.name, usize::from(name_right.saturating_sub(area.x + 3)));
        put(buf, area.x + 3, y, &name, bold, name_right);
        if lit {
            lift_text(buf, row, ctx.theme.highlight);
        }
        if shown {
            let words = if lit { ctx.theme.highlight } else { ctx.theme.button };
            let mut x = end;
            for &(hit, label) in buttons.iter().rev() {
                let label = format!(" {label} ");
                x = x.saturating_sub(text_width(&label));
                let hit = Hit::Share(hit);
                let style = match (hit, ctx.hovered(hit)) {
                    (Hit::Share(ShareHit::Remove(_)), true) => {
                        ctx.theme.filled_hover(ctx.theme.danger)
                    }
                    (_, true) => ctx.theme.filled_hover(ctx.theme.accent),
                    (_, false) => words,
                };
                hits.add(put(buf, x, y, &label, style, right), hit);
            }
        } else {
            put(buf, end.saturating_sub(text_width(state)), y, state, state_style, right);
        }
        y += 1;
    }
}

/// What the remote service is doing, above the buttons.
fn render_status(view: &ShareView<'_>, inner: Rect, buf: &mut Buffer, ctx: &ViewContext<'_>) {
    let row = inner.bottom().saturating_sub(3);
    let (status, style) = match (view.problem, view.relay) {
        (Some(problem), _) => (problem.to_owned(), Style::new().fg(ctx.theme.danger)),
        (None, RelayState::Connected) => {
            (format!("End-to-end encrypted · via {}", host(view.relay_url)), ctx.theme.muted)
        }
        (None, _) => return,
    };
    put(buf, inner.x, row, &truncate(&status, usize::from(inner.width)), style, inner.right());
}
