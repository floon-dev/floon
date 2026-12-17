//! The Devices dialog: the user's own phones and computers. A phone
//! pairs with the code it scans and runs the user's agents from anywhere;
//! a computer pairs with a link, either way round, and continues the
//! user's synced sessions. A device that paired asks to be allowed; the
//! paired ones are listed by kind, to remove.

use std::{sync::Arc, time::Duration};

use qrcode::QrCode;
use ratatui::{
    buffer::Buffer,
    layout::{Margin, Position, Rect},
    style::{Modifier, Style},
};
use remote::{DeviceState, RelayState, RemoteState};

use super::{
    ViewContext, ago, centered, dialog_buttons, floating_card,
    linked::{LinkedRow, host, minutes, relay_status, render_row, render_time_left},
    put,
    qr::{code, code_size, draw_code},
    text_width, truncate,
};
use crate::{
    hit::{Hit, HitMap, PhoneHit},
    widgets::TextInput,
};

/// Columns and rows between the frame and the content.
const PAD: (u16, u16) = (4, 2);

/// Width of the dialog without a code to scan.
const WIDTH: u16 = 72;

/// Columns between the code and the steps beside it.
const GAP: u16 = 4;

/// Columns of the steps beside the code.
const STEPS: u16 = 36;

/// The open Devices dialog.
#[derive(Debug, Default)]
pub struct PhoneDialog {
    /// The paired device chosen with the keys, an index into the devices.
    pub selected: usize,
    /// What is being added, while its link is shown.
    pub adding: Option<Adding>,
    /// The link of the user's other computer, pasted to pair with it.
    pub link: TextInput,
    /// What is wrong with the link pasted.
    pub error: Option<String>,
}

/// The kind of device being added.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Adding {
    Phone,
    Computer,
}

/// Whether `device` is a computer, a floon: else a phone with the app.
#[must_use]
pub fn is_computer(device: &DeviceState) -> bool {
    device.platform == "floon"
}

/// The devices in the order listed: phones, then computers; indexes into
/// `devices`.
#[must_use]
pub fn listed(devices: &[DeviceState]) -> Vec<usize> {
    let (computers, phones): (Vec<usize>, Vec<usize>) =
        (0..devices.len()).partition(|index| is_computer(&devices[*index]));
    phones.into_iter().chain(computers).collect()
}

/// What the dialog shows, which depends on where pairing is.
enum Stage<'a> {
    /// A device paired and waits for the user's decision.
    Asking(&'a remote::Asking),
    /// The code a phone scans.
    Phone(Option<&'a remote::Shown>, Option<QrCode>),
    /// The link to give the other computer, and the field for its link.
    Computer(Option<&'a remote::Shown>),
    /// The devices paired.
    Devices,
}

fn stage<'a>(dialog: &PhoneDialog, state: &'a RemoteState) -> Stage<'a> {
    if let Some(asking) = &state.asking {
        return Stage::Asking(asking);
    }
    let invite = state.invite.as_ref();
    match dialog.adding {
        Some(Adding::Phone) => Stage::Phone(invite, invite.and_then(|shown| code(&shown.link))),
        Some(Adding::Computer) => Stage::Computer(invite),
        None => Stage::Devices,
    }
}

/// A button of the dialog: what it does, its label, and whether Enter
/// presses it.
type DialogButton = (PhoneHit, &'static str, bool);

/// Draws the dialog; returns its area, and where the cursor is while a
/// link is typed.
pub fn render(
    dialog: &PhoneDialog,
    remote: &Arc<RemoteState>,
    relay: &str,
    screen: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> (Rect, Option<Position>) {
    hits.add(screen, Hit::Backdrop);
    let shown = stage(dialog, remote);
    let (lines, width): (u16, u16) = match &shown {
        Stage::Asking(_) => (6, WIDTH),
        Stage::Phone(_, Some(code)) => {
            let (width, height) = code_size(code);
            if beside(code, screen) {
                (height, width + GAP + STEPS + 2 * PAD.0)
            } else {
                (height + STEPS_ROWS + 1, width.max(WIDTH - 2 * PAD.0) + 2 * PAD.0)
            }
        }
        Stage::Phone(_, None) => (STEPS_ROWS, WIDTH),
        Stage::Computer(_) => (COMPUTER_ROWS, WIDTH),
        Stage::Devices => (devices_rows(&remote.devices), WIDTH),
    };
    let height = lines + 2 + 2 * PAD.1;
    let area = centered(screen, width.min(screen.width), height.min(screen.height));
    let inner = area.inner(Margin::new(PAD.0, PAD.1));
    let bold = Style::new().add_modifier(Modifier::BOLD);
    let title = match shown {
        Stage::Phone(..) => "Add your phone",
        Stage::Computer(_) => "Add a computer",
        Stage::Asking(_) | Stage::Devices => "Devices",
    };
    floating_card(buf, area, (title, inner.x, bold), ctx.theme.float_border, ctx.theme.surface);
    hits.add(area, Hit::Overlay);
    let mut cursor = None;
    let buttons = match shown {
        Stage::Asking(asking) => render_asking(asking, inner, buf, ctx),
        Stage::Phone(invite, code) => {
            render_phone(invite, code.as_ref(), screen, remote.relay, relay, inner, buf, ctx)
        }
        Stage::Computer(invite) => {
            let (buttons, at) =
                render_computer(dialog, invite, remote.relay, relay, inner, buf, ctx, hits);
            cursor = Some(at);
            buttons
        }
        Stage::Devices => render_devices(dialog, remote, relay, inner, buf, ctx, hits),
    };
    let buttons: Vec<_> = buttons
        .into_iter()
        .map(|(hit, label, primary)| (Hit::Phone(hit), label, primary))
        .collect();
    dialog_buttons(&buttons, inner, buf, ctx, hits);
    (area, cursor)
}

fn render_asking(
    asking: &remote::Asking,
    inner: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) -> Vec<DialogButton> {
    let (right, bold) = (inner.right(), Style::new().add_modifier(Modifier::BOLD));
    let mut y = inner.y;
    let (asks, shows, can) = if asking.syncs {
        (
            format!("{} wants to pair as your computer", asking.name),
            "Code on that computer  ",
            "It can then continue your synced sessions, and run your agents.",
        )
    } else {
        (
            format!("{} wants to pair as your phone", asking.name),
            "Code on the phone  ",
            "It can then run your agents from anywhere.",
        )
    };
    put(buf, inner.x, y, &asks, bold, right);
    y += 2;
    put(buf, inner.x, y, shows, Style::new(), right);
    let code = Style::new().fg(ctx.theme.accent).add_modifier(Modifier::BOLD);
    put(buf, inner.x + text_width(shows), y, &asking.code, code, right);
    y += 2;
    for line in ["Allow only if it matches.", can] {
        put(buf, inner.x, y, line, ctx.theme.muted, right);
        y += 1;
    }
    vec![(PhoneHit::Deny, "Deny", false), (PhoneHit::Allow, "Allow", true)]
}

/// Whether the steps fit beside the code; otherwise they go below it.
fn beside(code: &QrCode, screen: Rect) -> bool {
    let (width, height) = code_size(code);
    width + GAP + STEPS + 2 * PAD.0 + 2 <= screen.width && height + 4 + 2 * PAD.1 <= screen.height
}

/// Rows the steps beside the code take.
const STEPS_ROWS: u16 = 8;

/// Where the steps say how long the code holds.
const TIME_ROW: u16 = 6;

#[expect(clippy::too_many_arguments, reason = "one stage of the dialog, drawn in place")]
fn render_phone(
    invite: Option<&remote::Shown>,
    code: Option<&QrCode>,
    screen: Rect,
    state: RelayState,
    relay: &str,
    inner: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) -> Vec<DialogButton> {
    let mut buttons = vec![(PhoneHit::StopPairing, "Cancel", false)];
    let right = inner.right();
    let (Some(invite), Some(code)) = (invite, code) else {
        let connecting = format!("Connecting to {}…", host(relay));
        put(buf, inner.x, inner.y, &connecting, ctx.theme.muted, right);
        return buttons;
    };
    buttons.insert(0, (PhoneHit::CopyLink, "Copy link", false));
    let (code_width, code_height) = code_size(code);
    let side = beside(code, screen);
    let rows = if side { code_height } else { code_height + STEPS_ROWS + 1 };
    if rows + 2 > inner.height || code_width > inner.width {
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
    render_phone_steps(steps, left, state, relay, buf, ctx);
    buttons
}

/// How a phone pairs, and how long the code holds.
fn render_phone_steps(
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
    put(buf, x, area.y, "Run your agents from your phone.", bold, right);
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
    render_expiry(x, area.y + TIME_ROW, area.width.min(STEPS), left, state, relay, buf, ctx);
}

/// How long the link holds, with a bar that empties; or that the relay
/// is still being reached.
#[expect(clippy::too_many_arguments, reason = "a row of the dialog, drawn in place")]
fn render_expiry(
    x: u16,
    y: u16,
    width: u16,
    left: Duration,
    state: RelayState,
    relay: &str,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    let right = x + width;
    if state != RelayState::Connected {
        put(buf, x, y, &format!("Connecting to {}…", host(relay)), ctx.theme.muted, right);
        return;
    }
    let expires = format!("Expires in {} · single use", minutes(left));
    render_time_left(&expires, left, remote::INVITE_FOR, (x, y, width), right, buf, ctx);
}

/// Rows adding a computer takes: what it is for; this computer's link
/// and how long it holds; a line that says "or"; the field for the
/// other's link, and what is wrong with it.
const COMPUTER_ROWS: u16 = 13;

/// This computer's link to paste on the other one, and a field for the
/// other's: whichever computer starts, the two pair. Returns the buttons
/// and where the cursor is.
#[expect(clippy::too_many_arguments, reason = "one stage of the dialog, drawn in place")]
fn render_computer(
    dialog: &PhoneDialog,
    invite: Option<&remote::Shown>,
    state: RelayState,
    relay: &str,
    inner: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> (Vec<DialogButton>, Position) {
    let (x, right) = (inner.x, inner.right());
    let bold = Style::new().add_modifier(Modifier::BOLD);
    let heading = ctx.theme.muted.add_modifier(Modifier::BOLD);
    let mut y = inner.y;
    put(buf, x, y, "Continue your synced sessions on another computer.", bold, right);
    y += 2;

    // Either way round: this computer's link to give…
    put(buf, x, y, "THIS COMPUTER'S LINK", heading, right);
    y += 1;
    let paste_there = "Paste it on the other computer, in Devices › Add a computer.";
    put(buf, x, y, paste_there, Style::new(), right);
    y += 1;
    match invite.filter(|_| state == RelayState::Connected) {
        Some(invite) => {
            let copy = (Hit::Phone(PhoneHit::CopyLink), "Copy link", false);
            let start = super::buttons_ending(&[copy], (right, y), 0, buf, ctx, hits);
            let room = usize::from(start.saturating_sub(x + 2));
            put(buf, x, y, &truncate(&invite.link, room), ctx.theme.muted, right);
            let left = invite.until.saturating_duration_since(tokio::time::Instant::now());
            let expires = format!("Expires in {} · single use", minutes(left));
            put(buf, x, y + 1, &expires, ctx.theme.muted, right);
        }
        None => {
            put(buf, x, y, &format!("Connecting to {}…", host(relay)), ctx.theme.muted, right);
        }
    }
    y += 3;

    // …or, apart, the other's to take.
    let or = " or ";
    let side = inner.width.saturating_sub(text_width(or)) / 2;
    let line = format!("{}{or}{}", "─".repeat(usize::from(side)), "─".repeat(usize::from(side)));
    put(buf, x, y, &line, ctx.theme.muted, right);
    y += 2;
    put(buf, x, y, "THE OTHER COMPUTER'S LINK", heading, right);
    y += 1;
    put(buf, x, y, "Got a link from your other computer? Paste it here:", Style::new(), right);
    y += 1;
    let field = Rect::new(x, y, inner.width, 1);
    let underlined = Style::new().add_modifier(Modifier::UNDERLINED);
    buf.set_style(field, underlined);
    let cursor = dialog.link.render(field, buf, underlined);
    y += 1;
    if let Some(error) = &dialog.error {
        let error = truncate(error, usize::from(inner.width));
        put(buf, x, y, &error, Style::new().fg(ctx.theme.danger), right);
    }
    let pair = !dialog.link.value().trim().is_empty();
    let buttons =
        vec![(PhoneHit::StopPairing, "Cancel", false), (PhoneHit::PairLink, "Pair", pair)];
    (buttons, cursor)
}

/// Rows the devices take: what they are for, each kind's heading and
/// rows, and how they are reached.
fn devices_rows(devices: &[DeviceState]) -> u16 {
    let computers = devices.iter().filter(|device| is_computer(device)).count();
    let phones = devices.len() - computers;
    let rows = |count: usize| u16::try_from(count.max(1)).unwrap_or(u16::MAX);
    3 + 1 + rows(phones) + 1 + 1 + rows(computers) + 2
}

fn render_devices(
    dialog: &PhoneDialog,
    remote: &RemoteState,
    relay: &str,
    inner: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Vec<DialogButton> {
    let right = inner.right();
    let mut y = inner.y;
    for line in [
        "Your phone runs your agents from anywhere.",
        "Your computers continue your synced sessions.",
    ] {
        put(buf, inner.x, y, line, Style::new(), right);
        y += 1;
    }
    y += 1;
    let heading = ctx.theme.muted.add_modifier(Modifier::BOLD);
    for computers in [false, true] {
        // A blank row between the kinds.
        y += u16::from(computers);
        let kind: Vec<usize> = (0..remote.devices.len())
            .filter(|index| is_computer(&remote.devices[*index]) == computers)
            .collect();
        let name = if computers { "COMPUTERS" } else { "PHONES" };
        let title =
            if kind.is_empty() { name.to_owned() } else { format!("{name} · {}", kind.len()) };
        put(buf, inner.x, y, &title, heading, right);
        y += 1;
        if kind.is_empty() {
            put(buf, inner.x + 1, y, "None yet", ctx.theme.muted, right);
            y += 1;
        }
        for index in kind {
            render_device(
                dialog,
                &remote.devices[index],
                index,
                Rect { y, height: 1, ..inner },
                buf,
                ctx,
                hits,
            );
            y += 1;
        }
    }
    let (status, style) = relay_status(remote.problem.as_deref(), remote.relay, relay, ctx);
    put(buf, inner.x, y + 1, &truncate(&status, usize::from(inner.width)), style, right);
    vec![
        (PhoneHit::Close, "Close", false),
        (PhoneHit::AddComputer, "Add a computer", false),
        (PhoneHit::AddPhone, "Add your phone", true),
    ]
}

/// A device's row: whether it is connected, and its buttons.
fn render_device(
    dialog: &PhoneDialog,
    device: &DeviceState,
    index: usize,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let state = match (device.paused, device.connected, device.seen) {
        (true, _, _) => ("Kept out".to_owned(), ctx.theme.muted),
        (false, true, _) => ("Connected".to_owned(), Style::new().fg(ctx.theme.accent)),
        (false, false, Some(seen)) => (format!("Seen {}", ago(ctx.now, seen)), ctx.theme.muted),
        (false, false, None) => ("Never connected".to_owned(), ctx.theme.muted),
    };
    // A device kept out can be let in again; otherwise only removed.
    let remove = (Hit::Phone(PhoneHit::Remove(index)), "Remove");
    let let_in = (Hit::Phone(PhoneHit::Pause(index)), "Let in");
    let buttons: &[(Hit, &str)] = if device.paused { &[let_in, remove] } else { &[remove] };
    let row = LinkedRow {
        name: &device.name,
        online: device.connected,
        state: (&state.0, state.1),
        lit: index == dialog.selected,
        select: Hit::Phone(PhoneHit::Select(index)),
        buttons,
    };
    render_row(&row, area, buf, ctx, hits);
}
