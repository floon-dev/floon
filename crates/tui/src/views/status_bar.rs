//! The status bar at the bottom: the version, how the check for a new one
//! goes, what plugins say, and the buttons to connect, for plugins,
//! screenshots, shortcuts and quitting.

use protocol::{Managed, PluginState, PluginTone, UpdateProgress as Progress, Updates};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
};

use super::{
    Button, ICON_BUTTON, ViewContext, buttons_before, fill_row,
    plugin_view::{sign, tone_style},
    put,
    screenshots::Shelf,
    text::text_width,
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
    // Before it the others, each as long as there is room.
    let accent = Style::new().fg(ctx.theme.accent);
    let mut x = quit_x;
    let mut before = |label: &str, note: Option<(&str, Style)>, idle: Option<Style>, button| {
        let hit = Hit::Shell(button);
        let whole = note.map_or(label.to_owned(), |(note, _)| format!("{label} {note}"));
        let mut button = Button::new(&whole, hit, ctx);
        if let Some(idle) = idle {
            button = button.idle(idle);
        }
        let Some(at) = x.checked_sub(button.width() + 2) else {
            // Nor do those that would come before it.
            x = 0;
            return;
        };
        x = at;
        button.draw(buf, x, area.y, ctx, hits);
        if let Some((note, style)) = note.filter(|_| !ctx.hovered(hit)) {
            let at = x + 2 + text_width(label);
            put(buf, at, area.y, note, style, at + text_width(note));
        }
    };
    before("Shortcuts", None, None, ShellButton::Shortcuts);
    // The screenshots, lit while they show; with how many were taken
    // since they last showed.
    let unseen = screenshots.unseen().to_string();
    let unseen = (unseen != "0").then_some((unseen.as_str(), accent.add_modifier(Modifier::BOLD)));
    before("Screenshots", unseen, screenshots.shown().then_some(accent), ShellButton::Screenshots);
    // The plugins, with a dot while one waits for the user or does not run.
    let waits = ctx.plugins.plugins.iter().find_map(|plugin| match plugin.state {
        PluginState::Asks => Some(PluginTone::Warning),
        PluginState::Failed { .. } => Some(PluginTone::Bad),
        _ => None,
    });
    let waits = waits.map(|tone| ("●", tone_style(tone, ctx)));
    before("Plugins", waits, None, ShellButton::Plugins);
    // The user's devices and others' sessions, with a dot while a device is
    // connected.
    before("Connect", phone_connected.then_some(("●", accent)), None, ShellButton::Connect);
    let end = x.saturating_sub(1);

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
    // The most important of what plugins say about nothing in particular:
    // one, however many there are. The list of plugins has the others.
    x = link.right();
    let says = ctx.plugins.marks(None).min_by_key(|(_, mark)| by_weight(mark.tone));
    if let Some((index, mark)) = says {
        let text = if mark.sign { sign(mark.tone, ctx) } else { &mark.text };
        if x + 5 + text_width(text) <= end {
            x = put(buf, x, area.y, "  ·  ", ctx.theme.muted, end).right();
            let drawn = put(buf, x, area.y, text, ctx.mark_style(index, mark), end);
            if mark.sign || mark.panel.is_some() {
                hits.add(drawn, Hit::PluginMark(index));
            }
        }
    }
}

/// Where what is said in `tone` comes among others: what needs the user
/// first.
#[must_use]
pub fn by_weight(tone: PluginTone) -> u8 {
    match tone {
        PluginTone::Bad => 0,
        PluginTone::Warning => 1,
        PluginTone::Busy => 2,
        PluginTone::New => 3,
        PluginTone::Good => 4,
        PluginTone::Plain => 5,
        PluginTone::Quiet => 6,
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
