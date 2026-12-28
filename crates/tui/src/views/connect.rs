//! The Connect dialog: the user's own phones and computers, the ways to
//! add one, and a field for a link from elsewhere. A phone pairs with the
//! code it scans and runs the user's agents from anywhere; a computer
//! pairs with a link and continues the user's synced sessions. A device
//! that paired asks to be allowed. The field takes the link of a session
//! someone shares, and that of the user's other computer.

use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use e2e::link::Purpose;
use protocol::{Devices, INVITE_FOR, PairedDevice, PairingAsk, PairingInvite, RelayState};
use qrcode::QrCode;
use ratatui::{
    buffer::Buffer,
    layout::{Margin, Position, Rect},
    style::{Modifier, Style},
};

use super::{
    ViewContext, ago, buttons_ending, centered, dialog_buttons, fill_rounded, floating_card,
    lift_text,
    linked::{LinkedRow, host, minutes, relay_status, render_row, render_time_left},
    put,
    qr::{code, code_size, draw_code},
    text_width, truncate,
};
use crate::{
    hit::{ConnectHit, Hit, HitMap},
    widgets::TextInput,
};

/// Columns and rows between the frame and the content.
const PAD: (u16, u16) = (4, 2);

/// Width of the dialog without a code to scan.
const WIDTH: u16 = 72;

/// Columns between the code and the steps beside it.
const GAP: u16 = 4;

const ADD_PHONE: &str = "Add a phone";
const ADD_COMPUTER: &str = "Add a computer";

/// Columns of the steps beside the code.
const STEPS: u16 = 36;

/// The open Connect dialog.
#[derive(Debug, Default)]
pub struct ConnectDialog {
    /// Where the keys are.
    pub focus: Focus,
    /// What is being added, while its link is shown.
    pub adding: Option<Adding>,
    /// A link from elsewhere, pasted to join or pair with.
    pub link: TextInput,
    /// What is wrong with the link pasted.
    pub error: Option<String>,
    /// Whether the link shown was copied.
    pub copied: bool,
}

/// The kind of device being added.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Adding {
    Phone,
    Computer,
}

/// What the keys can be on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Focus {
    /// A paired device, an index into the devices.
    Device(usize),
    #[default]
    AddPhone,
    AddComputer,
    /// The field for a link.
    Link,
}

impl ConnectDialog {
    /// Goes `by` places down, or up; from the last to the first only if it
    /// goes `round`.
    pub fn step(&mut self, by: isize, round: bool, devices: &[PairedDevice]) {
        let stops: Vec<Focus> = listed(devices)
            .into_iter()
            .map(Focus::Device)
            .chain([Focus::AddPhone, Focus::AddComputer, Focus::Link])
            .collect();
        let at = stops.iter().position(|stop| *stop == self.focus).unwrap_or(0);
        let to = match at.checked_add_signed(by) {
            Some(to) if to < stops.len() => to,
            _ if !round => at,
            Some(_) => 0,
            None => stops.len() - 1,
        };
        self.focus = stops[to];
    }

    /// Keeps to the devices there are.
    pub fn keep_focus(&mut self, devices: &[PairedDevice]) {
        if let Focus::Device(index) = self.focus
            && index >= devices.len()
        {
            self.focus = devices.len().checked_sub(1).map_or(Focus::AddPhone, Focus::Device);
        }
    }

    /// Edits the link; what is typed elsewhere in the dialog goes there too.
    pub fn type_key(&mut self, key: KeyEvent) {
        let types = matches!(key.code, KeyCode::Char(c) if !c.is_whitespace())
            && !key.modifiers.contains(KeyModifiers::CONTROL);
        if key.modifiers.contains(KeyModifiers::ALT) || self.focus != Focus::Link && !types {
            return;
        }
        if self.link.handle_key(key) {
            self.focus = Focus::Link;
            self.error = None;
        }
    }

    /// Takes pasted text: a whole link in place of what is there.
    pub fn paste(&mut self, text: &str) {
        let text = text.trim();
        if Purpose::of(text).is_some() {
            self.link = TextInput::new(text);
        } else {
            self.link.insert(text);
        }
        self.focus = Focus::Link;
        self.error = None;
    }
}

/// The devices in the order listed: phones, then computers; indexes into
/// `devices`.
fn listed(devices: &[PairedDevice]) -> Vec<usize> {
    let (computers, phones): (Vec<usize>, Vec<usize>) =
        (0..devices.len()).partition(|index| devices[*index].is_computer());
    phones.into_iter().chain(computers).collect()
}

/// What the dialog shows, which depends on where pairing is.
enum Stage<'a> {
    /// A device paired and waits for the user's decision.
    Asking(&'a PairingAsk),
    /// The code a phone scans.
    Phone(Option<&'a PairingInvite>, Option<QrCode>),
    /// The link to give the other computer.
    Computer(Option<&'a PairingInvite>),
    /// The devices paired, and what can be connected.
    Start,
}

fn stage<'a>(dialog: &ConnectDialog, state: &'a Devices) -> Stage<'a> {
    if let Some(asking) = &state.asking {
        return Stage::Asking(asking);
    }
    let invite = state.invite.as_ref();
    match dialog.adding {
        Some(Adding::Phone) => Stage::Phone(invite, invite.and_then(|shown| code(&shown.link))),
        Some(Adding::Computer) => Stage::Computer(invite),
        None => Stage::Start,
    }
}

/// A button of the dialog: what it does, its label, and whether Enter
/// presses it.
type DialogButton = (ConnectHit, &'static str, bool);

/// Draws the dialog; returns its area, and where the cursor is while a
/// link is typed.
pub fn render(
    dialog: &ConnectDialog,
    devices: &Devices,
    screen: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> (Rect, Option<Position>) {
    hits.add(screen, Hit::Backdrop);
    let relay = devices.address.as_str();
    let shown = stage(dialog, devices);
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
        Stage::Start => (start_rows(devices.devices.len()), WIDTH),
    };
    let height = lines + 2 + 2 * PAD.1;
    let area = centered(screen, width.min(screen.width), height.min(screen.height));
    let inner = area.inner(Margin::new(PAD.0, PAD.1));
    let bold = Style::new().add_modifier(Modifier::BOLD);
    let title = match shown {
        Stage::Phone(..) => ADD_PHONE,
        Stage::Computer(_) => ADD_COMPUTER,
        Stage::Asking(_) | Stage::Start => "Connect",
    };
    floating_card(buf, area, (title, inner.x, bold), ctx.theme.float_border, ctx.theme.surface);
    hits.add(area, Hit::Overlay);
    let mut cursor = None;
    let buttons = match shown {
        Stage::Asking(asking) => render_asking(asking, inner, buf, ctx),
        Stage::Phone(invite, code) => {
            let view = (dialog.copied, devices.relay, relay);
            render_phone(invite, code.as_ref(), screen, view, inner, buf, ctx, hits)
        }
        Stage::Computer(invite) => {
            let view = (dialog.copied, devices.relay, relay);
            render_computer(invite, view, inner, buf, ctx, hits)
        }
        Stage::Start => {
            let (buttons, at) = render_start(dialog, devices, inner, buf, ctx, hits);
            cursor = at;
            buttons
        }
    };
    let buttons: Vec<_> = buttons
        .into_iter()
        .map(|(hit, label, primary)| (Hit::Connect(hit), label, primary))
        .collect();
    dialog_buttons(&buttons, inner, buf, ctx, hits);
    (area, cursor)
}

fn render_asking(
    asking: &PairingAsk,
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
    vec![(ConnectHit::Deny, "Deny", false), (ConnectHit::Allow, "Allow", true)]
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
    invite: Option<&PairingInvite>,
    code: Option<&QrCode>,
    screen: Rect,
    (copied, state, relay): (bool, RelayState, &str),
    inner: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Vec<DialogButton> {
    let mut buttons = vec![(ConnectHit::StopPairing, "Cancel", false)];
    let right = inner.right();
    let (Some(invite), Some(code)) = (invite, code) else {
        let connecting = format!("Connecting to {}…", host(relay));
        put(buf, inner.x, inner.y, &connecting, ctx.theme.muted, right);
        return buttons;
    };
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
        let row = Rect { y: y + 1, height: 1, ..inner };
        render_link(&invite.link, copied, row, buf, ctx, hits);
        return buttons;
    }
    buttons.insert(0, (ConnectHit::CopyLink, "Copy link", false));
    let left = time_left(invite, ctx);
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

/// How long `invite` can still be used.
fn time_left(invite: &PairingInvite, ctx: &ViewContext<'_>) -> Duration {
    Duration::from_secs(invite.until.saturating_sub(ctx.now))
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
    render_time_left(&expires, left, INVITE_FOR, (x, y, width), right, buf, ctx);
}

/// Rows adding a computer takes: what it is for, what to do, this
/// computer's link, and how long it holds.
const COMPUTER_ROWS: u16 = 7;

/// A link and, right behind it, the button that copies it, as a click on
/// the link does. The button says once it was.
fn render_link(
    link: &str,
    copied: bool,
    row: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let hit = Hit::Connect(ConnectHit::CopyLink);
    let label = if copied { "✓ Copied" } else { "Copy link" };
    // As wide either way, so that the link stays as it is.
    let end = row.right().saturating_sub(text_width(" Copy link ") + 1);
    let link = truncate(link, usize::from(end.saturating_sub(row.x)));
    let link = put(buf, row.x, row.y, &link, ctx.theme.muted, end);
    hits.add(link, hit);
    let start = (row.right(), row.y);
    buttons_ending(&[(hit, label, !copied)], start, 0, buf, ctx, hits);
}

/// This computer's link, to paste on the other one.
fn render_computer(
    invite: Option<&PairingInvite>,
    (copied, state, relay): (bool, RelayState, &str),
    inner: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Vec<DialogButton> {
    let (x, y, right) = (inner.x, inner.y, inner.right());
    let bold = Style::new().add_modifier(Modifier::BOLD);
    put(buf, x, y, "Continue your synced sessions on another computer.", bold, right);
    let cancel = (ConnectHit::StopPairing, "Cancel", false);
    let Some(invite) = invite.filter(|_| state == RelayState::Connected) else {
        put(buf, x, y + 2, &format!("Connecting to {}…", host(relay)), ctx.theme.muted, right);
        return vec![cancel];
    };
    let there = "On the other computer, open Connect and paste this link:";
    put(buf, x, y + 2, there, Style::new(), right);
    render_link(&invite.link, copied, Rect { y: y + 3, height: 1, ..inner }, buf, ctx, hits);
    let left = time_left(invite, ctx);
    render_expiry(x, y + 5, inner.width, left, state, relay, buf, ctx);
    vec![cancel]
}

/// Rows of the start but for the devices, and the blank one after them:
/// the devices' heading and the two ways to add one; a blank row; the
/// link's heading, what it is for, its field and what is said of it; a
/// blank row, and how all is reached.
const START_ROWS: u16 = 10;

fn start_rows(devices: usize) -> u16 {
    let devices = u16::try_from(devices).unwrap_or(u16::MAX);
    START_ROWS.saturating_add(devices).saturating_add(u16::from(devices > 0))
}

/// The devices, the ways to add one, and the field for a link. Returns the
/// buttons, and where the cursor is while the field has the keys.
fn render_start(
    dialog: &ConnectDialog,
    devices: &Devices,
    inner: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> (Vec<DialogButton>, Option<Position>) {
    let right = inner.right();
    let heading = ctx.theme.muted.add_modifier(Modifier::BOLD);
    let mut y = inner.y;
    let order = listed(&devices.devices);
    // As many as there is room for, the one the keys are on among them.
    let room = usize::from(inner.height.saturating_sub(START_ROWS + 3)).max(1);
    let title = if order.len() > room {
        format!("YOUR DEVICES · {}", order.len())
    } else {
        "YOUR DEVICES".to_owned()
    };
    put(buf, inner.x, y, &title, heading, right);
    y += 1;
    let at = order.iter().position(|index| dialog.focus == Focus::Device(*index)).unwrap_or(0);
    for &index in order.iter().skip((at + 1).saturating_sub(room)).take(room) {
        let row = Rect { y, height: 1, ..inner };
        render_device(dialog, &devices.devices[index], index, row, buf, ctx, hits);
        y += 1;
    }
    // A blank row after them.
    y += u16::from(!order.is_empty());
    for (focus, hit, label, what) in [
        (Focus::AddPhone, ConnectHit::AddPhone, ADD_PHONE, "Run your agents from anywhere"),
        (
            Focus::AddComputer,
            ConnectHit::AddComputer,
            ADD_COMPUTER,
            "Continue your synced sessions there",
        ),
    ] {
        let row = Rect { y, height: 1, ..inner };
        render_way(label, what, Hit::Connect(hit), dialog.focus == focus, row, buf, ctx, hits);
        y += 1;
    }

    y += 1;
    put(buf, inner.x, y, "GOT A LINK?", heading, right);
    y += 1;
    let what = "Paste it to join a session or pair your other computer.";
    put(buf, inner.x, y, what, Style::new(), right);
    y += 1;
    let field = Rect { y, height: 1, ..inner };
    let underlined = Style::new().add_modifier(Modifier::UNDERLINED);
    buf.set_style(field, underlined);
    let cursor = dialog.link.render(field, buf, underlined);
    hits.add(field, Hit::Connect(ConnectHit::Link));
    y += 1;
    let link = dialog.link.value().trim();
    let (says, follow) = match Purpose::of(link) {
        Some(Purpose::Join) => ("A session someone shares with you", "Join"),
        Some(Purpose::Pair) => ("Your other computer", "Pair"),
        None => ("", "Continue"),
    };
    let (says, style) = match &dialog.error {
        Some(error) => (error.as_str(), Style::new().fg(ctx.theme.danger)),
        None => (says, ctx.theme.muted),
    };
    put(buf, inner.x, y, &truncate(says, usize::from(inner.width)), style, right);
    y += 2;
    let (status, style) =
        relay_status(devices.problem.as_deref(), devices.relay, &devices.address, ctx);
    put(buf, inner.x, y, &truncate(&status, usize::from(inner.width)), style, right);

    let types = dialog.focus == Focus::Link;
    let mut buttons = vec![(ConnectHit::Close, "Close", false)];
    if !link.is_empty() {
        buttons.push((ConnectHit::FollowLink, follow, types));
    }
    (buttons, types.then_some(cursor))
}

/// A way to connect, as a row: its name, and what it is for.
#[expect(clippy::too_many_arguments, reason = "a row of the dialog, drawn in place")]
fn render_way(
    label: &str,
    what: &str,
    hit: Hit,
    lit: bool,
    row: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let outside = ctx.theme.surface_color();
    if lit {
        fill_rounded(buf, row, ctx.theme.highlight, outside);
    } else if ctx.hovered(hit) {
        fill_rounded(buf, row, ctx.theme.hover, outside);
    }
    hits.add(row, hit);
    let right = row.right().saturating_sub(1);
    put(buf, row.x + 1, row.y, "+", Style::new().fg(ctx.theme.accent), right);
    put(buf, row.x + 3, row.y, label, Style::new().add_modifier(Modifier::BOLD), right);
    // Both start below each other.
    let x = row.x + 3 + text_width(ADD_COMPUTER) + 3;
    put(buf, x, row.y, what, ctx.theme.muted, right);
    if lit {
        lift_text(buf, row, ctx.theme.highlight);
    }
}

/// A device's row: whether it is connected, and its buttons.
fn render_device(
    dialog: &ConnectDialog,
    device: &PairedDevice,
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
    let kind = if device.is_computer() { "Computer" } else { "Phone" };
    // A device kept out can be let in again; otherwise only removed.
    let remove = (Hit::Connect(ConnectHit::Remove(index)), "Remove");
    let let_in = (Hit::Connect(ConnectHit::Pause(index)), "Let in");
    let buttons: &[(Hit, &str)] = if device.paused { &[let_in, remove] } else { &[remove] };
    let row = LinkedRow {
        name: &device.name,
        online: device.connected,
        state: (&format!("{kind} · {}", state.0), state.1),
        lit: dialog.focus == Focus::Device(index),
        select: Hit::Connect(ConnectHit::Select(index)),
        buttons,
    };
    render_row(&row, area, buf, ctx, hits);
}
