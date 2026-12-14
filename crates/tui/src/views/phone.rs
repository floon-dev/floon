//! The phone dialog: pairing a phone with the code it scans, allowing it
//! once it asks, and the phones paired, to disconnect or remove.

use std::{sync::Arc, time::Duration};

use qrcode::QrCode;
use ratatui::{
    buffer::Buffer,
    layout::{Margin, Rect},
    style::{Modifier, Style},
};
use remote::{RelayState, RemoteState};

use super::{
    ViewContext, ago, centered, dialog_buttons, fill_rounded, floating_card, lift_text, put,
    qr::{code, code_size, draw_code},
    text_width, truncate,
};
use crate::hit::{Hit, HitMap, PhoneHit};

/// Columns and rows between the frame and the content.
const PAD: (u16, u16) = (4, 2);

/// Width of the dialog without a code to scan.
const WIDTH: u16 = 72;

/// Columns between the code and the steps beside it.
const GAP: u16 = 4;

/// Columns of the steps beside the code.
const STEPS: u16 = 36;

/// The open phone dialog.
#[derive(Debug, Default)]
pub struct PhoneDialog {
    /// The paired phone chosen with the keys.
    pub selected: usize,
}

/// What the dialog shows, which depends on where pairing is.
enum Stage<'a> {
    /// A phone paired and waits for the user's decision.
    Asking(&'a remote::Asking),
    /// The code to scan.
    Invite(&'a remote::Shown, QrCode),
    /// The paired phones.
    Phones,
}

fn stage(state: &RemoteState) -> Stage<'_> {
    if let Some(asking) = &state.asking {
        return Stage::Asking(asking);
    }
    if let Some(invite) = &state.invite
        && let Some(code) = code(&invite.link)
    {
        return Stage::Invite(invite, code);
    }
    Stage::Phones
}

/// A button of the dialog: what it does, its label, and whether Enter
/// presses it.
type DialogButton = (PhoneHit, &'static str, bool);

/// Draws the dialog.
pub fn render(
    dialog: &PhoneDialog,
    remote: &Arc<RemoteState>,
    relay: &str,
    screen: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Rect {
    hits.add(screen, Hit::Backdrop);
    let shown = stage(remote);
    let (lines, width): (u16, u16) = match &shown {
        Stage::Asking(_) => (6, WIDTH),
        Stage::Invite(_, code) => {
            let (width, height) = code_size(code);
            let lines = invite_rows(height, beside(code, screen));
            if beside(code, screen) {
                (lines, width + GAP + STEPS + 2 * PAD.0)
            } else {
                (lines, width.max(WIDTH - 2 * PAD.0) + 2 * PAD.0)
            }
        }
        Stage::Phones => {
            let rows = u16::try_from(remote.devices.len().max(1)).unwrap_or(u16::MAX);
            (rows + 6, WIDTH)
        }
    };
    let height = lines + 2 + 2 * PAD.1;
    let area = centered(screen, width.min(screen.width), height.min(screen.height));
    let inner = area.inner(Margin::new(PAD.0, PAD.1));
    let bold = Style::new().add_modifier(Modifier::BOLD);
    floating_card(buf, area, ("Phone", inner.x, bold), ctx.theme.float_border, ctx.theme.surface);
    hits.add(area, Hit::Overlay);
    let buttons = match shown {
        Stage::Asking(asking) => render_asking(asking, inner, buf, ctx),
        Stage::Invite(invite, code) => {
            let side = beside(&code, screen);
            render_invite(invite, &code, side, remote.relay, relay, inner, buf, ctx)
        }
        Stage::Phones => render_phones(dialog, remote, relay, inner, buf, ctx, hits),
    };
    let buttons: Vec<_> = buttons
        .into_iter()
        .map(|(hit, label, primary)| (Hit::Phone(hit), label, primary))
        .collect();
    dialog_buttons(&buttons, inner, buf, ctx, hits);
    area
}

fn render_asking(
    asking: &remote::Asking,
    inner: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) -> Vec<DialogButton> {
    let (right, bold) = (inner.right(), Style::new().add_modifier(Modifier::BOLD));
    let mut y = inner.y;
    let platform =
        if asking.platform.is_empty() { String::new() } else { format!(" ({})", asking.platform) };
    let asks = format!("{}{platform} wants access", asking.name);
    put(buf, inner.x, y, &asks, bold, right);
    y += 2;
    let shows = "Code on the phone  ";
    put(buf, inner.x, y, shows, Style::new(), right);
    let code = Style::new().fg(ctx.theme.accent).add_modifier(Modifier::BOLD);
    put(buf, inner.x + text_width(shows), y, &asking.code, code, right);
    y += 2;
    for line in ["Allow only if it matches.", "The phone can then do all you can with your agents."]
    {
        put(buf, inner.x, y, line, ctx.theme.muted, right);
        y += 1;
    }
    vec![(PhoneHit::Deny, "Deny", false), (PhoneHit::Allow, "Allow", true)]
}

/// Whether the steps fit beside the code; otherwise they go below it.
fn beside(code: &QrCode, screen: Rect) -> bool {
    let (width, height) = code_size(code);
    width + GAP + STEPS + 2 * PAD.0 + 2 <= screen.width
        && invite_rows(height, true) + 4 + 2 * PAD.1 <= screen.height
}

/// Rows the code stage takes, less two: the code, the steps beside or
/// below it, a blank row and the buttons.
fn invite_rows(code_height: u16, side: bool) -> u16 {
    if side { code_height } else { code_height + STEPS_ROWS + 1 }
}

#[expect(clippy::too_many_arguments, reason = "one stage of the dialog, drawn in place")]
fn render_invite(
    invite: &remote::Shown,
    code: &QrCode,
    side: bool,
    state: RelayState,
    relay: &str,
    inner: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) -> Vec<DialogButton> {
    let buttons =
        vec![(PhoneHit::CopyLink, "Copy link", false), (PhoneHit::StopPairing, "Cancel", false)];
    let right = inner.right();
    let (code_width, code_height) = code_size(code);
    if invite_rows(code_height, side) + 2 > inner.height || code_width > inner.width {
        let mut y = inner.y;
        for line in
            ["Too small for the code.", "Enlarge the window, or open this link on the phone:"]
        {
            put(buf, inner.x, y, line, Style::new(), right);
            y += 1;
        }
        let link = truncate(&invite.link, usize::from(inner.width));
        put(buf, inner.x, y + 1, &link, ctx.theme.muted, right);
        return buttons;
    }
    let left = invite.until.saturating_duration_since(tokio::time::Instant::now());
    let steps = if side {
        draw_code(buf, code, inner.x, inner.y);
        let x = inner.x + code_width + GAP;
        // The steps sit level with the code's middle.
        let y = inner.y + code_height.saturating_sub(STEPS_ROWS) / 2;
        Rect::new(x, y, right.saturating_sub(x), STEPS_ROWS)
    } else {
        draw_code(buf, code, inner.x + inner.width.saturating_sub(code_width) / 2, inner.y);
        Rect::new(inner.x, inner.y + code_height + 1, inner.width, STEPS_ROWS)
    };
    render_steps(steps, left, state, relay, buf, ctx);
    buttons
}

/// Rows the steps beside the code take.
const STEPS_ROWS: u16 = 8;

/// How to pair, and how long the code holds.
fn render_steps(
    area: Rect,
    left: Duration,
    state: RelayState,
    relay: &str,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    let (x, right) = (area.x, area.right());
    let bold = Style::new().add_modifier(Modifier::BOLD);
    let number = Style::new().fg(ctx.theme.accent).add_modifier(Modifier::BOLD);
    put(buf, x, area.y, "Pair a phone", bold, right);
    let steps: [&[(&str, Style)]; 3] = [
        &[("In the floon app, open ", Style::new()), ("Settings", bold)],
        &[
            ("Tap ", Style::new()),
            ("Add machine", bold),
            (" › ", ctx.theme.muted),
            ("Scan the code", bold),
        ],
        &[("Point the camera at this code", Style::new())],
    ];
    for (row, parts) in (area.y + 2..).zip(steps) {
        let digit = char::from(b'1' + u8::try_from(row - area.y - 2).unwrap_or(0));
        let mut at = put(buf, x, row, &digit.to_string(), number, right).right() + 2;
        for (text, style) in parts {
            at = put(buf, at, row, text, *style, right).right();
        }
    }
    let status = area.y + 6;
    if state != RelayState::Connected {
        put(buf, x, status, &format!("Connecting to {}…", host(relay)), ctx.theme.muted, right);
        return;
    }
    let expires = format!("Expires in {} · single use", minutes(left));
    put(buf, x, status, &expires, ctx.theme.muted, right);
    // What is left of the code's time, as a bar that empties.
    let width = area.width.min(STEPS);
    let full = remote::INVITE_FOR.as_secs().max(1);
    let filled = u16::try_from(u64::from(width) * left.as_secs().min(full) / full).unwrap_or(width);
    let bar = "━".repeat(usize::from(filled));
    let rest = "━".repeat(usize::from(width - filled));
    let drawn = put(buf, x, status + 1, &bar, Style::new().fg(ctx.theme.accent), right);
    put(buf, drawn.right(), status + 1, &rest, ctx.theme.muted.add_modifier(Modifier::DIM), right);
}

fn render_phones(
    dialog: &PhoneDialog,
    remote: &RemoteState,
    relay: &str,
    inner: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Vec<DialogButton> {
    let (right, bold) = (inner.right(), Style::new().add_modifier(Modifier::BOLD));
    let mut y = inner.y;
    put(buf, inner.x, y, "Your agents, on your phone.", Style::new(), right);
    y += 2;
    let paired = if remote.devices.is_empty() {
        "PAIRED".to_owned()
    } else {
        format!("PAIRED · {}", remote.devices.len())
    };
    put(buf, inner.x, y, &paired, ctx.theme.muted.add_modifier(Modifier::BOLD), right);
    y += 1;
    if remote.devices.is_empty() {
        put(buf, inner.x + 1, y, "No phones yet", ctx.theme.muted, right);
        y += 1;
    }
    let outside = ctx.theme.surface_color();
    for (index, device) in remote.devices.iter().enumerate() {
        let row = Rect::new(inner.x, y, inner.width, 1);
        let lit = index == dialog.selected;
        let select = Hit::Phone(PhoneHit::Select(index));
        let buttons = [
            (PhoneHit::Pause(index), if device.paused { "Connect" } else { "Disconnect" }),
            (PhoneHit::Remove(index), "Remove"),
        ];
        let pointed =
            ctx.hovered(select) || buttons.iter().any(|&(hit, _)| ctx.hovered(Hit::Phone(hit)));
        if lit {
            fill_rounded(buf, row, ctx.theme.highlight, outside);
        } else if pointed {
            fill_rounded(buf, row, ctx.theme.hover, outside);
        }
        hits.add(row, select);
        let (dot, dot_style) = if device.connected {
            ("●", Style::new().fg(ctx.theme.accent))
        } else {
            ("○", ctx.theme.muted)
        };
        let x = inner.x + 1;
        put(buf, x, y, dot, dot_style, right);
        // The buttons show on the row lit or pointed at, in place of its
        // state.
        let shown = lit || pointed;
        let (state, state_style) = match (device.paused, device.connected, device.seen) {
            (true, _, _) => ("Disconnected".to_owned(), ctx.theme.muted),
            (false, true, _) => ("Online".to_owned(), Style::new().fg(ctx.theme.accent)),
            (false, false, Some(seen)) => (format!("Seen {}", ago(ctx.now, seen)), ctx.theme.muted),
            (false, false, None) => ("Never connected".to_owned(), ctx.theme.muted),
        };
        let buttons_width: u16 = buttons.iter().map(|&(_, label)| text_width(label) + 2).sum();
        let end = right.saturating_sub(1);
        let tail = if shown { buttons_width } else { text_width(&state) };
        let name_right = end.saturating_sub(tail + 2);
        let name = truncate(&device.name, usize::from(name_right.saturating_sub(x + 2)));
        put(buf, x + 2, y, &name, bold, name_right);
        if !shown {
            put(buf, end.saturating_sub(text_width(&state)), y, &state, state_style, right);
        }
        if lit {
            lift_text(buf, row, ctx.theme.highlight);
        }
        if shown {
            // Words at the row's end, the one pointed at filled.
            let words = if lit { ctx.theme.highlight } else { ctx.theme.button };
            let mut x = end;
            for &(hit, label) in buttons.iter().rev() {
                let label = format!(" {label} ");
                x = x.saturating_sub(text_width(&label));
                let hit = Hit::Phone(hit);
                let style = match (hit, ctx.hovered(hit)) {
                    (Hit::Phone(PhoneHit::Remove(_)), true) => {
                        ctx.theme.filled_hover(ctx.theme.danger)
                    }
                    (_, true) => ctx.theme.filled_hover(ctx.theme.accent),
                    (_, false) => words,
                };
                hits.add(put(buf, x, y, &label, style, right), hit);
            }
        }
        y += 1;
    }
    let (status, style) = match (&remote.problem, remote.relay) {
        (Some(problem), _) => (problem.clone(), Style::new().fg(ctx.theme.danger)),
        (None, RelayState::Connected) => {
            (format!("End-to-end encrypted · via {}", host(relay)), ctx.theme.muted)
        }
        (None, RelayState::Connecting) => {
            (format!("Connecting to {}…", host(relay)), ctx.theme.muted)
        }
        (None, RelayState::Off) => {
            ("Offline · nothing leaves this computer".into(), ctx.theme.muted)
        }
    };
    put(buf, inner.x, y + 1, &truncate(&status, usize::from(inner.width)), style, right);
    vec![(PhoneHit::Close, "Close", false), (PhoneHit::Pair, "Pair a phone", true)]
}

/// `4:32`.
pub(super) fn minutes(left: Duration) -> String {
    let seconds = left.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// The relay's host, for people: `relay.floon.dev`.
pub(super) fn host(relay: &str) -> &str {
    let host = relay.split_once("://").map_or(relay, |(_, rest)| rest);
    host.split('/').next().unwrap_or(host)
}

#[test]
fn hosts_are_shown_without_scheme_or_path() {
    assert_eq!(host("wss://relay.floon.dev"), "relay.floon.dev");
    assert_eq!(host("ws://127.0.0.1:8080/"), "127.0.0.1:8080");
    assert_eq!(minutes(Duration::from_secs(272)), "4:32");
}
