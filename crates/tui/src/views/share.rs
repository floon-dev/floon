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
    ViewContext, centered, dialog_buttons, floating_card,
    linked::{LinkedRow, host, minutes, relay_status, render_row, render_time_left},
    put,
    qr::{code, code_size, draw_code},
    text_width, truncate,
};
use crate::{
    hit::{Hit, HitMap, ShareHit},
    sharing::{Guest, Sharing, asker},
};

/// Whether `pane` can be shared, or is: only agent sessions are, and a
/// share ends with its agent.
#[must_use]
pub fn offered(state: &protocol::Snapshot<'_>, pane: PaneId) -> bool {
    let shared = state.workspace.find_pane(pane).is_some_and(|(_, _, p)| p.share.is_some());
    shared || state.pane_activity(pane).is_some_and(|activity| activity.agent.is_some())
}

/// Columns and rows between the frame and the content.
const PAD: (u16, u16) = (4, 2);

/// Width of the dialog without a code to scan.
const WIDTH: u16 = 64;

/// Columns between the code and the steps beside it.
const GAP: u16 = 4;

/// Columns of the steps beside the code.
const STEPS: u16 = 38;

/// Rows of the steps.
const STEPS_ROWS: u16 = 10;

/// Rows below what the dialog shows: a blank one, the status line, a blank
/// one and the buttons.
const BELOW: u16 = 4;

/// Columns and rows the dialog keeps from the screen's edges, to show the
/// code to scan.
const MARGIN: u16 = 1;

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
    let (width, height) = match &stage {
        Stage::Asking(..) => size(WIDTH, 4),
        Stage::People(Some(Link { code: Some(code), .. })) => with_code(code, people),
        Stage::People(Some(Link { code: None, .. })) => size(WIDTH, STEPS_ROWS + 1 + people),
        Stage::People(None) => size(WIDTH, 3 + people),
    };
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
                    WHAT.join(" ")
                } else {
                    "Invite more people with a link.".to_owned()
                };
                put(buf, inner.x, inner.y + 1, &note, ctx.theme.muted, inner.right());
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
        let (width, height) = with_code(code, people);
        width + 2 * MARGIN <= screen.width && height + 2 * MARGIN <= screen.height
    });
    Stage::People(Some(Link { invite, code }))
}

/// The dialog's size, around `lines` rows `width` wide with its frame.
fn size(width: u16, lines: u16) -> (u16, u16) {
    (width, lines + BELOW + 2 * PAD.1)
}

/// The dialog's size with `code` beside the steps, and `people` rows
/// below.
fn with_code(code: &QrCode, people: u16) -> (u16, u16) {
    let (width, height) = code_size(code);
    size(width + GAP + STEPS + 2 * PAD.0, height + 1 + people)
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
    for (row, line) in (steps.y + 1..).zip(WHAT) {
        put(buf, x, row, line, ctx.theme.muted, right);
    }
    let scan =
        if link.code.is_some() { "Send the link, or let them scan" } else { "Send the link" };
    let lines = [scan, "They open it in floon or the app", "You let each one in"];
    for (row, line) in (steps.y + 4..).zip(lines) {
        let digit = char::from(b'1' + u8::try_from(row - steps.y - 4).unwrap_or(0));
        let at = put(buf, x, row, &digit.to_string(), number, right).right() + 2;
        put(buf, at, row, line, Style::new(), right);
    }
    // Below the label, what it does, a blank row, the steps and a blank row.
    let status = steps.y + 8;
    let left = Duration::from_secs(link.invite.until.saturating_sub(ctx.now));
    if view.relay == RelayState::Connected && link.invite.link.is_some() {
        let expires = format!("Expires in {}", minutes(left));
        let bar = (x, status, steps.width.min(STEPS));
        render_time_left(&expires, left, protocol::INVITE_FOR, bar, right, buf, ctx);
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
    let right = area.right();
    let mut y = area.y;
    let heading = if guests.is_empty() {
        "PEOPLE".to_owned()
    } else {
        format!("PEOPLE · {}", guests.len() + 1)
    };
    put(buf, area.x, y, &heading, ctx.theme.muted.add_modifier(Modifier::BOLD), right);
    y += 1;
    let writing = Style::new().fg(ctx.theme.accent);
    // The owner always writes, whoever else does.
    put(buf, area.x + 1, y, "●", writing, right);
    put(buf, area.x + 3, y, "You", Style::new().add_modifier(Modifier::BOLD), right);
    let end = right.saturating_sub(1);
    put(buf, end.saturating_sub(text_width(OWNER_PART)), y, OWNER_PART, writing, right);
    y += 1;
    for (index, guest) in guests.iter().enumerate() {
        let state = match (guest.writes, guest.online) {
            (true, _) => ("Writing", writing),
            (false, true) => ("Online", ctx.theme.muted),
            (false, false) => ("Offline", ctx.theme.muted),
        };
        let writes = if guest.writes { "Take back" } else { "Let write" };
        let buttons = [
            (Hit::Share(ShareHit::Writing(index)), writes),
            (Hit::Share(ShareHit::Remove(index)), "Remove"),
        ];
        let row = LinkedRow {
            name: &guest.name,
            online: guest.online,
            state,
            lit: index == dialog.selected,
            select: Hit::Share(ShareHit::Select(index)),
            buttons: &buttons,
        };
        render_row(&row, Rect::new(area.x, y, area.width, 1), buf, ctx, hits);
        y += 1;
    }
}

/// What the owner's row says: they always write, whoever else does.
const OWNER_PART: &str = "Owner";

/// What sharing a session does, in two short lines.
const WHAT: [&str; 2] = ["Others watch this agent live,", "and write when you allow it."];

/// What the remote service is doing, above the buttons: only once it is
/// connected, or a problem; the link says while it connects.
fn render_status(view: &ShareView<'_>, inner: Rect, buf: &mut Buffer, ctx: &ViewContext<'_>) {
    if view.problem.is_none() && view.relay != RelayState::Connected {
        return;
    }
    let (status, style) = relay_status(view.problem, view.relay, view.relay_url, ctx);
    let row = inner.bottom().saturating_sub(3);
    put(buf, inner.x, row, &truncate(&status, usize::from(inner.width)), style, inner.right());
}
