//! The phone dialog: pairing a phone with the code it scans, allowing it
//! once it asks, and the phones paired, to disconnect or remove.

use std::{sync::Arc, time::Duration};

use qrcode::{Color as Module, EcLevel, QrCode};
use ratatui::{
    buffer::Buffer,
    layout::{Margin, Rect},
    style::{Color, Modifier, Style},
};
use remote::{RelayState, RemoteState};

use super::{
    ViewContext, ago, centered, fill_rounded, floating_card, lift_text, put, text_width, truncate,
};
use crate::hit::{Hit, HitMap, PhoneHit};

/// Columns and rows between the frame and the content.
const PAD: (u16, u16) = (4, 2);

/// Width of the dialog without a code to scan.
const WIDTH: u16 = 72;

/// Modules of white around the code, which cameras need to find it.
const QUIET: usize = 2;

/// The code's colors: dark on light, as cameras expect, whatever the
/// terminal's theme.
const DARK: Color = Color::Rgb(0, 0, 0);
const LIGHT: Color = Color::Rgb(255, 255, 255);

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
        && let Ok(code) = QrCode::with_error_correction_level(invite.link.as_bytes(), EcLevel::L)
    {
        return Stage::Invite(invite, code);
    }
    Stage::Phones
}

/// Rows the code takes: two modules a row, with half blocks.
fn code_size(code: &QrCode) -> (u16, u16) {
    let modules = u16::try_from(code.width() + 2 * QUIET).unwrap_or(u16::MAX);
    (modules, modules.div_ceil(2))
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
            (height + 4, width.max(WIDTH - 2 * PAD.0) + 2 * PAD.0)
        }
        Stage::Phones => {
            let rows = u16::try_from(remote.devices.len().max(1)).unwrap_or(u16::MAX);
            (rows + 5, WIDTH)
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
            render_invite(invite, &code, remote.relay, relay, inner, buf, ctx)
        }
        Stage::Phones => render_phones(dialog, remote, relay, inner, buf, ctx, hits),
    };
    render_buttons(&buttons, inner, buf, ctx, hits);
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
    let asks = format!("{}{platform} wants to work with your agents.", asking.name);
    put(buf, inner.x, y, &asks, bold, right);
    y += 2;
    let shows = "The phone shows the code ";
    put(buf, inner.x, y, shows, Style::new(), right);
    let code = Style::new().fg(ctx.theme.accent).add_modifier(Modifier::BOLD);
    put(buf, inner.x + text_width(shows), y, &asking.code, code, right);
    y += 2;
    for line in
        ["Allow only if it shows the same: it can then do", "with your agents whatever you can."]
    {
        put(buf, inner.x, y, line, ctx.theme.muted, right);
        y += 1;
    }
    vec![(PhoneHit::Deny, "Deny", false), (PhoneHit::Allow, "Allow", true)]
}

fn render_invite(
    invite: &remote::Shown,
    code: &QrCode,
    state: RelayState,
    relay: &str,
    inner: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) -> Vec<DialogButton> {
    let (right, bold) = (inner.right(), Style::new().add_modifier(Modifier::BOLD));
    let mut y = inner.y;
    let (code_width, code_height) = code_size(code);
    if code_height + 4 > inner.height || code_width > inner.width {
        for line in [
            "The window is too small for the code.",
            "Make it larger, or open this link on the phone:",
        ] {
            put(buf, inner.x, y, line, Style::new(), right);
            y += 1;
        }
        put(
            buf,
            inner.x,
            y + 1,
            &truncate(&invite.link, usize::from(inner.width)),
            ctx.theme.muted,
            right,
        );
    } else {
        draw_code(buf, code, inner.x + inner.width.saturating_sub(code_width) / 2, y);
        y += code_height + 1;
        put(buf, inner.x, y, "Scan it with the floon app on your phone.", bold, right);
        let left = invite.until.saturating_duration_since(tokio::time::Instant::now());
        let status = match state {
            RelayState::Connected => format!("Valid for {}, once", minutes(left)),
            RelayState::Connecting | RelayState::Off => format!("Connecting to {}…", host(relay)),
        };
        put(buf, inner.x, y + 1, &status, ctx.theme.muted, right);
    }
    vec![(PhoneHit::CopyLink, "Copy link", false), (PhoneHit::StopPairing, "Cancel", false)]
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
    put(
        buf,
        inner.x,
        y,
        "See who needs you, answer agents and write prompts.",
        Style::new(),
        right,
    );
    y += 2;
    if remote.devices.is_empty() {
        put(buf, inner.x, y, "No phone paired yet.", ctx.theme.muted, right);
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
        // The buttons show on the row lit or pointed at; the text ends
        // before them.
        let shown = lit || pointed;
        let buttons_width: u16 = buttons.iter().map(|&(_, label)| text_width(label) + 2).sum();
        let text_right = if shown { right.saturating_sub(buttons_width + 2) } else { right };
        let (dot, dot_style) = if device.connected {
            ("●", Style::new().fg(ctx.theme.accent))
        } else {
            ("○", ctx.theme.muted)
        };
        let x = inner.x + 1;
        put(buf, x, y, dot, dot_style, text_right);
        put(buf, x + 2, y, &device.name, bold, text_right);
        let seen = match (device.paused, device.connected, device.seen) {
            (true, _, _) => "disconnected".to_owned(),
            (false, true, _) => "connected".to_owned(),
            (false, false, Some(seen)) => format!("seen {}", ago(ctx.now, seen)),
            (false, false, None) => "never connected".to_owned(),
        };
        let after_name = x + 3 + text_width(&device.name);
        put(buf, after_name, y, &format!("· {seen}"), ctx.theme.muted, text_right);
        if lit {
            lift_text(buf, row, ctx.theme.highlight);
        }
        if shown {
            // Words at the row's end, the one pointed at filled.
            let words = if lit { ctx.theme.highlight } else { ctx.theme.button };
            let mut x = right.saturating_sub(1);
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
            (format!("Through {} · encrypted end to end", host(relay)), ctx.theme.muted)
        }
        (None, RelayState::Connecting) => {
            (format!("Connecting to {}…", host(relay)), ctx.theme.muted)
        }
        (None, RelayState::Off) if remote.devices.is_empty() => {
            ("Nothing leaves this computer until a phone pairs.".into(), ctx.theme.muted)
        }
        (None, RelayState::Off) => (
            "Nothing leaves this computer while every phone is disconnected.".into(),
            ctx.theme.muted,
        ),
    };
    put(buf, inner.x, y + 1, &truncate(&status, usize::from(inner.width)), style, right);
    vec![(PhoneHit::Close, "Close", false), (PhoneHit::Pair, "Pair a phone", true)]
}

/// The buttons, right-aligned at the bottom.
fn render_buttons(
    buttons: &[DialogButton],
    inner: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let row = inner.bottom().saturating_sub(1);
    let mut x = inner.right();
    for &(button, label, primary) in buttons.iter().rev() {
        let label = format!(" {label} ");
        x = x.saturating_sub(text_width(&label));
        let hit = Hit::Phone(button);
        let style = match (primary, ctx.hovered(hit)) {
            (true, true) => ctx.theme.filled_hover(ctx.theme.accent),
            (true, false) => ctx.theme.selected,
            (false, true) => ctx.theme.hover,
            (false, false) => ctx.theme.button,
        };
        hits.add(put(buf, x, row, &label, style, inner.right()), hit);
        x = x.saturating_sub(2);
    }
}

/// Draws the code with half blocks: the upper half of each cell one
/// module, the lower half the one below.
fn draw_code(buf: &mut Buffer, code: &QrCode, x: u16, y: u16) {
    let width = code.width();
    let modules = code.to_colors();
    let at = |column: usize, row: usize| -> Color {
        let inside = |n: usize| n >= QUIET && n < width + QUIET;
        if inside(column)
            && inside(row)
            && modules[(row - QUIET) * width + column - QUIET] == Module::Dark
        {
            DARK
        } else {
            LIGHT
        }
    };
    let size = width + 2 * QUIET;
    for (cell_row, row) in (0..size).step_by(2).enumerate() {
        for column in 0..size {
            let (Ok(dx), Ok(dy)) = (u16::try_from(column), u16::try_from(cell_row)) else {
                continue;
            };
            if let Some(cell) = buf.cell_mut((x + dx, y + dy)) {
                cell.set_symbol("▀").set_fg(at(column, row)).set_bg(at(column, row + 1));
                cell.modifier = Modifier::empty();
            }
        }
    }
}

/// `4:32`.
fn minutes(left: Duration) -> String {
    let seconds = left.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// The relay's host, for people: `relay.floon.dev`.
fn host(relay: &str) -> &str {
    let host = relay.split_once("://").map_or(relay, |(_, rest)| rest);
    host.split('/').next().unwrap_or(host)
}

#[test]
fn the_code_drawn_holds_every_module() {
    let code =
        QrCode::with_error_correction_level(b"https://floon.dev/pair#1.abc", EcLevel::L).unwrap();
    let (width, height) = code_size(&code);
    let mut buf = Buffer::empty(Rect::new(0, 0, width + 2, height + 2));
    draw_code(&mut buf, &code, 1, 1);
    let modules = code.to_colors();
    let size = code.width();
    for row in 0..size {
        let y = row + QUIET;
        for column in 0..size {
            let x = 1 + u16::try_from(column + QUIET).unwrap();
            let cell = &buf[(x, 1 + u16::try_from(y / 2).unwrap())];
            // Even rows are a cell's upper half, its foreground.
            let drawn = if y.is_multiple_of(2) { cell.fg } else { cell.bg };
            let expected = if modules[row * size + column] == Module::Dark { DARK } else { LIGHT };
            assert_eq!(drawn, expected, "module {column}, {row}");
        }
    }
    // The quiet zone around it is light.
    assert_eq!(buf[(1, 1)].fg, LIGHT);
}

#[test]
fn hosts_are_shown_without_scheme_or_path() {
    assert_eq!(host("wss://relay.floon.dev"), "relay.floon.dev");
    assert_eq!(host("ws://127.0.0.1:8080/"), "127.0.0.1:8080");
    assert_eq!(minutes(Duration::from_secs(272)), "4:32");
}
