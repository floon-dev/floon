//! The status bar at the bottom: the version, how the check for a new one
//! goes, and the buttons for the phone, screenshots, shortcuts and
//! quitting.

use protocol::{Managed, UpdateProgress as Progress, Updates};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
};

use super::{
    Button, ICON_BUTTON, ViewContext, buttons_before, fill_row, plugin_view::tone_style, put,
    screenshots::Shelf, text::text_width,
};
use crate::{
    geometry::{INSET, bar_content},
    hit::{Hit, HitMap, ShellButton},
};

/// `just_checked`: the user asked, and the check just ended; "up to date"
/// then reads as an answer. `phone_connected`: a paired phone is
/// connected, which the phone button shows. `on_service`: floon runs on
/// without this window, and it is what an update waits for.
#[expect(clippy::too_many_arguments, reason = "what the bar shows, each on its own")]
pub fn render(
    area: Rect,
    updates: &Updates,
    just_checked: bool,
    on_service: bool,
    screenshots: &Shelf,
    phone_connected: bool,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    fill_row(buf, area, ctx.theme.bar);
    let content = bar_content(area);
    // The quit button, ending where the panel toggles above it end: its
    // icon right against the column of the cards' frame. Its shortcut is
    // in its tooltip.
    let quit = format!("{} Quit", ctx.theme.icons.quit);
    let button = Button::new(&quit, Hit::Shell(ShellButton::Quit), ctx).hover_fg(ctx.theme.danger);
    let right = buttons_before(content.right() + INSET - 1, 1) + ICON_BUTTON;
    let quit_x = right.saturating_sub(button.width());
    button.draw(buf, quit_x, area.y, ctx, hits);
    // The shortcuts, before it.
    let button = Button::new("Shortcuts", Hit::Shell(ShellButton::Shortcuts), ctx);
    let shortcuts_x = quit_x.saturating_sub(button.width() + 2);
    button.draw(buf, shortcuts_x, area.y, ctx, hits);
    // The screenshots, lit while they show; with how many were taken
    // since they last showed.
    let unseen = screenshots.unseen();
    let label = if unseen > 0 { format!("Screenshots {unseen}") } else { "Screenshots".to_owned() };
    let hit = Hit::Shell(ShellButton::Screenshots);
    let mut button = Button::new(&label, hit, ctx);
    if screenshots.shown() {
        button = button.idle(Style::new().fg(ctx.theme.accent));
    }
    let screenshots_x = shortcuts_x.saturating_sub(button.width() + 2);
    button.draw(buf, screenshots_x, area.y, ctx, hits);
    if unseen > 0 && !ctx.hovered(hit) {
        let count = unseen.to_string();
        let x = screenshots_x + 1 + text_width("Screenshots ");
        let style = Style::new().fg(ctx.theme.accent).add_modifier(Modifier::BOLD);
        put(buf, x, area.y, &count, style, x + text_width(&count));
    }
    // The devices paired, with a dot while one is connected.
    let label = if phone_connected { "Devices ●" } else { "Devices" };
    let hit = Hit::Shell(ShellButton::Phone);
    let button = Button::new(label, hit, ctx);
    let phone_x = screenshots_x.saturating_sub(button.width() + 2);
    button.draw(buf, phone_x, area.y, ctx, hits);
    if phone_connected && !ctx.hovered(hit) {
        let x = phone_x + 1 + text_width("Devices ");
        put(buf, x, area.y, "●", Style::new().fg(ctx.theme.accent), x + 1);
    }
    // Joining a session someone shares.
    let button = Button::new("Join", Hit::Shell(ShellButton::Join), ctx);
    let join_x = phone_x.saturating_sub(button.width() + 2);
    button.draw(buf, join_x, area.y, ctx, hits);
    let end = join_x.saturating_sub(1);

    let logo = Style::new().fg(LOGO_COLOR);
    let mut x = put(buf, content.x, area.y, LOGO, logo, end).right() + 1;
    let name = Style::new().add_modifier(Modifier::BOLD);
    x = put(buf, x, area.y, meta::APP_DISPLAY_NAME, name, end).right() + 1;
    x = put(buf, x, area.y, meta::VERSION, ctx.theme.muted, end).right();
    x = put(buf, x, area.y, "  ·  ", ctx.theme.muted, end).right();

    // How updates go, as a link: a click looks for one.
    let (symbol, text, style) = match &updates.progress {
        Some(Progress::UpToDate) if just_checked => {
            (None, "No update available".to_owned(), ctx.theme.muted)
        }
        Some(update) => describe(update, on_service, ctx),
        None => (None, "Check for updates".to_owned(), ctx.theme.muted),
    };
    let start = x;
    if let Some(symbol) = symbol {
        x = put(buf, x, area.y, symbol, style, end).right() + 1;
    }
    let link = put(buf, x, area.y, &text, style, end);
    hits.add(
        Rect { x: start, width: link.right().saturating_sub(start), ..area },
        Hit::UpdateStatus,
    );
    // What plugins say about nothing in particular.
    x = link.right();
    for mark in ctx.plugins.marks(None) {
        if x + 5 + text_width(&mark.text) > end {
            break;
        }
        x = put(buf, x, area.y, "  ·  ", ctx.theme.muted, end).right();
        x = put(buf, x, area.y, &mark.text, tone_style(mark.tone, ctx), end).right();
    }
}

/// The logo: floon's balloon, in its color.
const LOGO: &str = "●";
const LOGO_COLOR: Color = Color::Rgb(255, 122, 92);

/// What to say about the update: an optional symbol, the text and its
/// style.
fn describe(
    update: &Progress,
    on_service: bool,
    ctx: &ViewContext<'_>,
) -> (Option<&'static str>, String, Style) {
    let name = meta::APP_DISPLAY_NAME;
    let accent = Style::new().fg(ctx.theme.accent);
    let spinner = Some(ctx.spinner);
    match update {
        Progress::Checking => (spinner, "Checking for updates".to_owned(), ctx.theme.muted),
        Progress::UpToDate => (None, "Up to date".to_owned(), ctx.theme.muted),
        Progress::Available { version, why: None } => {
            (None, format!("{version} available · run `{} update`", meta::APP_NAME), accent)
        }
        Progress::Available { version, why: Some(Managed::Development) } => {
            (None, format!("{version} available · not for dev builds"), accent)
        }
        Progress::Available { version, why: Some(Managed::Disabled) } => {
            (None, format!("{version} available · self-update off"), accent)
        }
        Progress::Available { version, why: Some(Managed::PackageManager { name: manager }) } => {
            (None, format!("{version} available · update with {manager}"), accent)
        }
        Progress::Downloading { version, percent } => {
            let text = match percent {
                Some(percent) => format!("Downloading {name} {version} · {percent}%"),
                None => format!("Downloading {name} {version}"),
            };
            (spinner, text, accent)
        }
        Progress::Installing { version } => {
            (spinner, format!("Installing {name} {version}"), accent)
        }
        Progress::Installed { to, .. } => (
            None,
            format!("{to} installed · restart{}", if on_service { " the service" } else { "" }),
            Style::new().fg(ctx.theme.attention).add_modifier(Modifier::BOLD),
        ),
        Progress::Failed { installing: false, .. } => {
            (None, "Could not check for updates".to_owned(), ctx.theme.muted)
        }
        Progress::Failed { installing: true, error } => (
            None,
            format!("Could not install the update: {error}"),
            Style::new().fg(ctx.theme.danger),
        ),
    }
}
