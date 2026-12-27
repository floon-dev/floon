//! Draws the Plugins dialog.

use protocol::{
    Plugin, PluginAbout, PluginAccess, PluginFound, PluginSettingKind, PluginSource, PluginState,
    PluginTone,
};
use ratatui::{
    buffer::Buffer,
    layout::{Margin, Position, Rect},
    style::{Modifier, Style},
};

use super::{Focus, Page, PluginsDialog, Setting, Side, Start, has, new_command};
use crate::{
    hit::{Hit, HitMap, PluginsButton, PluginsHit},
    theme::symbols,
    views::{
        ViewContext, centered, display_path, fill_rounded, floating_card,
        form::{FieldAt, fields_from, label_style, section, switch_ending, text_box},
        lines::rule,
        list_scrollbar, pill, pill_width,
        plugin_view::{plugin_tile, tone_style},
        put, text_width, truncate, wrap,
    },
};

const WIDTH: u16 = 108;
const HEIGHT: u16 = 34;
/// Columns of the cards over it.
const CARD: u16 = 64;
/// Columns between a frame and the content.
const PAD: u16 = 3;
/// Columns of the list, with the frame before and the line after it.
const LIST: u16 = 36;
/// Columns that "Agents use plugins" and its switch take in one row.
const AGENTS: u16 = 31;
/// Rows of a plugin in the list, with the blank one after it.
const ITEM: usize = 3;
/// Columns of a letter tile and the space after it.
const TILE: u16 = 4;
/// Widest the titles of settings get.
const MAX_LABEL: u16 = 22;
/// Columns the button that uses a plugin has at least.
const MIN_USE: u16 = 12;
/// Columns kept for the button that resets a setting.
const RESET: u16 = 8;

/// Draws the dialog; returns where the cursor is, in a text field.
pub fn render(
    dialog: &mut PluginsDialog,
    screen: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Position> {
    let mut cursor = None;
    let plugin = dialog.plugin(ctx.plugins);
    let discovers = dialog.side == Side::Discover;
    if plugin.is_some() || discovers {
        cursor = render_plugins(dialog, plugin, screen, buf, ctx, hits);
    }
    match (&dialog.page, plugin) {
        (Page::Add(_), _) => add_card(dialog, screen, buf, ctx, hits),
        (Page::Agents, _) => {
            agents_card(dialog, screen, buf, ctx, hits);
            None
        }
        (Page::Remove, Some(plugin)) => {
            remove_card(dialog, plugin, screen, buf, ctx, hits);
            None
        }
        (_, None) if !discovers => {
            dialog.area = start_card(dialog, screen, buf, ctx, hits);
            None
        }
        _ => cursor,
    }
}

fn bold() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}

fn hit_of(button: PluginsButton) -> Hit {
    Hit::PluginsDialog(PluginsHit::Button(button))
}

/// How a plugin is, in a word or two, and in which tone.
fn state_of(plugin: &Plugin) -> (&'static str, PluginTone) {
    match plugin.state {
        PluginState::Running => ("Running", PluginTone::Good),
        // Nothing runs yet: not green, which is for what does.
        PluginState::Waiting => ("Starts when used", PluginTone::Quiet),
        PluginState::Preparing => ("Getting ready", PluginTone::Quiet),
        PluginState::Starting => ("Starting", PluginTone::Quiet),
        PluginState::Asks => ("Needs your OK", PluginTone::Warning),
        PluginState::Failed { .. } => ("Failed", PluginTone::Bad),
        PluginState::Ended => ("Ended", PluginTone::Quiet),
        PluginState::Off => ("Off", PluginTone::Quiet),
    }
}

/// A pill in `tone`.
fn tone_pill(tone: PluginTone, ctx: &ViewContext<'_>) -> Style {
    match tone_style(tone, ctx).fg {
        Some(color) if tone != PluginTone::Quiet => ctx.theme.tint(color),
        _ => ctx.theme.hover.patch(ctx.theme.secondary),
    }
}

/// Rows of the list of plugins.
pub(super) fn list_lines(plugins: usize) -> usize {
    (plugins * ITEM).saturating_sub(1)
}

// The buttons.

/// The buttons at the end of what shows, the last of them ending at `end`;
/// returns where the first starts. What a plugin calls its own is cut short
/// for all of them to have room after `from`.
fn render_answers(
    dialog: &PluginsDialog,
    (from, end, y): (u16, u16, u16),
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> u16 {
    let focused = |button| dialog.focus == Focus::Button(button);
    let answers = dialog.answers(ctx.plugins);
    let elsewhere = answers.iter().any(|(button, ..)| focused(*button));
    let own = |button: PluginsButton| button == PluginsButton::Use;
    let others = answers.iter().filter(|(button, ..)| !own(*button));
    let others: u16 = others.map(|(_, label, _)| text_width(label) + 4).sum();
    let room = end.saturating_sub(from + others + 2).max(MIN_USE);
    let mut x = end;
    for (button, label, primary) in answers.into_iter().rev() {
        let waits = dialog.waits_for(button);
        let label = match waits {
            Some(says) => format!("{} {says}", ctx.spinner).into(),
            None if own(button) => truncate(&label, room.into()).into(),
            None => label,
        };
        let width = text_width(&label) + 2;
        x = x.saturating_sub(width);
        if waits.is_some() {
            // Nothing to press until floon is done.
            put(buf, x, y, &format!(" {label} "), Style::new().fg(ctx.theme.accent), end);
        } else {
            let pressed = focused(button) || primary && !elsewhere;
            render_button(button, &label, pressed, (x, y), buf, ctx, hits);
        }
        x = x.saturating_sub(2);
    }
    x + 2
}

/// A button; returns its area.
fn render_button(
    button: PluginsButton,
    label: &str,
    pressed: bool,
    (x, y): (u16, u16),
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Rect {
    let (theme, hit) = (ctx.theme, hit_of(button));
    let removes = button == PluginsButton::Remove;
    let color = if removes { theme.danger } else { theme.accent };
    let style = match (pressed, ctx.hovered(hit)) {
        (true, true) => theme.filled_hover(color),
        (true, false) => theme.selected.bg(color),
        (false, true) if removes => theme.filled_hover(color),
        (false, false) if removes => theme.tint(color),
        (false, true) if button == PluginsButton::AskRemove => theme.hover.fg(theme.danger),
        (false, true) => theme.hover,
        (false, false) => theme.button,
    };
    let area = put(buf, x, y, &format!(" {label} "), style, buf.area.right());
    hits.add(area, hit);
    area
}

// The cards.

/// A card in the middle of the screen with `rows` rows of content and the
/// buttons below; returns where the content goes.
fn open_card(
    dialog: &PluginsDialog,
    (title, rows): (&str, usize),
    screen: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Rect {
    hits.add(screen, Hit::Backdrop);
    // The frame, a blank row on either side of the content, the buttons.
    let height = u16::try_from(rows).unwrap_or(u16::MAX).saturating_add(5);
    let area = centered(screen, card_width(screen), height.min(screen.height));
    let inner = area.inner(Margin::new(PAD, 1));
    floating_card(buf, area, (title, inner.x, bold()), ctx.theme.float_border, ctx.theme.surface);
    hits.add(area, Hit::PluginsDialog(PluginsHit::Pane));
    let last = inner.bottom().saturating_sub(1);
    render_answers(dialog, (inner.x, inner.right(), last), buf, ctx, hits);
    Rect { y: inner.y + 1, height: inner.height.saturating_sub(3), ..inner }
}

fn card_width(screen: Rect) -> u16 {
    CARD.min(screen.width.saturating_sub(2))
}

/// Columns of what a card says.
fn card_room(screen: Rect) -> usize {
    usize::from(card_width(screen).saturating_sub(2 * PAD))
}

/// Text of a card, a row for each line.
fn put_lines(buf: &mut Buffer, area: Rect, lines: &[String], style: Style) {
    for (line, y) in lines.iter().zip(area.y..area.bottom()) {
        put(buf, area.x, y, line, style, area.right());
    }
}

/// What to do where there are no plugins yet; returns the card's area.
fn start_card(
    dialog: &PluginsDialog,
    screen: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Rect {
    let (theme, icons) = (ctx.theme, ctx.theme.icons);
    let area = open_card(dialog, ("Plugins", 11), screen, buf, ctx, hits);
    put_lines(buf, area, &["No plugins yet".to_owned()], bold());
    let about = "They add commands, panels and pages of their own.".to_owned();
    put_lines(buf, below(area, 1), &[about], theme.secondary);
    let command = new_command();
    let accent = Style::new().fg(theme.accent);
    let ways = [
        (
            PluginsButton::Discover,
            icons.search,
            "Find one",
            "",
            "Search the plugins others made",
            theme.muted,
        ),
        (PluginsButton::CopyNew, icons.add, "Make one with your agent", "Copy", &*command, accent),
        (
            PluginsButton::Add,
            icons.folder,
            "Add one",
            "",
            "From its git address, or a folder you have",
            theme.muted,
        ),
    ];
    for ((button, icon, title, note, about, style), at) in ways.into_iter().zip([3, 6, 9]) {
        let entry = Rect { height: 2, ..below(area, at) }.intersection(area);
        // As far out as the frame allows, the text in line with the rest.
        let entry = Rect { x: entry.x.saturating_sub(2), width: entry.width + 4, ..entry };
        let hit = hit_of(button);
        hits.add(entry, hit);
        let lit = dialog.focus == Focus::Button(button);
        let fill = match (lit, ctx.hovered(hit)) {
            (true, _) => Some(theme.highlight),
            (false, true) => Some(theme.hover),
            (false, false) => None,
        };
        let right = entry.right().saturating_sub(2);
        for (y, second) in (entry.y..entry.bottom()).zip([false, true]) {
            let row = Rect { y, height: 1, ..entry };
            if let Some(fill) = fill {
                fill_rounded(buf, row, fill, theme.surface_color());
            }
            if second {
                put(buf, area.x + 3, y, about, style, right);
            } else {
                put(buf, area.x, y, icon, accent, right);
                put(buf, area.x + 3, y, title, bold(), right);
                put(buf, right.saturating_sub(text_width(note)), y, note, theme.secondary, right);
            }
        }
    }
    area.outer(Margin::new(PAD, 2)).intersection(screen)
}

/// `area` without its first `rows`.
fn below(area: Rect, rows: u16) -> Rect {
    let rows = rows.min(area.height);
    Rect { y: area.y + rows, height: area.height - rows, ..area }
}

/// Asks where a plugin is; returns where the cursor is.
fn add_card(
    dialog: &PluginsDialog,
    screen: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Position> {
    const LABEL: u16 = 6;
    let Page::Add(typed) = &dialog.page else { return None };
    let (says, style) = match &dialog.error {
        Some(error) => (error.as_str(), Style::new().fg(ctx.theme.danger)),
        None => {
            ("The address of its git repository, or its folder on this computer.", ctx.theme.muted)
        }
    };
    let says = wrap(says, card_room(screen).saturating_sub(usize::from(LABEL) + 1).max(1));
    let area = open_card(dialog, ("Add a plugin", 1 + says.len()), screen, buf, ctx, hits);
    if area.is_empty() {
        return None;
    }
    put(buf, area.x, area.y, "From", label_style(true, ctx), area.right());
    let from = Rect { x: area.x + LABEL, width: area.width.saturating_sub(LABEL), ..area };
    // In line with what is typed.
    let text = Rect { x: from.x + 1, width: from.width.saturating_sub(1), ..from };
    put_lines(buf, below(text, 1), &says, style);
    let field = Rect { height: 1, ..from };
    text_box(typed, (true, false), Some("github.com/someone/their-plugin"), field, buf, ctx)
}

/// Asks whether the user's agents may use the plugins, and says what that is.
fn agents_card(
    dialog: &PluginsDialog,
    screen: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let app = meta::APP_DISPLAY_NAME;
    let room = card_room(screen);
    let asks = wrap("Let your agents use your plugins?", room);
    let usable = ctx.plugins.plugins.iter().filter(|plugin| plugin.is_for_agents());
    let names: Vec<&str> = usable.map(|plugin| plugin.about.name.as_str()).collect();
    let of = if names.is_empty() { String::new() } else { format!(": {}", either(&names)) };
    let about = format!(
        "When you ask an agent for something a plugin can do, it then uses that plugin for you{of}."
    );
    let mut about = wrap(&about, room);
    about.push(String::new());
    let how = format!(
        "{app} saves a short guide for this in your home folder, where agents find it. Your \
         projects stay as they are. Agents that run already need a restart. You can turn this \
         off again at any time."
    );
    about.extend(wrap(&how, room));
    let rows = asks.len() + about.len() + 1;
    let area = open_card(dialog, ("Plugins", rows), screen, buf, ctx, hits);
    put_lines(buf, area, &asks, bold());
    let after = u16::try_from(asks.len() + 1).unwrap_or(u16::MAX);
    put_lines(buf, below(area, after), &about, ctx.theme.secondary);
}

/// The first of `names` as a sentence has them, and how many more there are.
fn either(names: &[&str]) -> String {
    let more = names.len().saturating_sub(3);
    let more = (more > 0).then(|| format!("one of {more} more"));
    let mut all: Vec<&str> = names.iter().take(3).copied().chain(more.as_deref()).collect();
    match all.pop() {
        Some(last) if !all.is_empty() => format!("{} or {last}", all.join(", ")),
        last => last.unwrap_or_default().to_owned(),
    }
}

/// Asks whether to remove `plugin`.
fn remove_card(
    dialog: &PluginsDialog,
    plugin: &Plugin,
    screen: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let room = card_room(screen).max(1);
    let title = format!("Remove {}?", truncate(&plugin.about.name, room.saturating_sub(12)));
    let mut lines = wrap("Its settings and what it kept are deleted.", room);
    if matches!(plugin.source, PluginSource::Folder(_)) {
        lines.extend(wrap("Its folder stays as it is.", room));
    }
    let area = open_card(dialog, (&title, lines.len()), screen, buf, ctx, hits);
    put_lines(buf, area, &lines, ctx.theme.secondary);
}

// The plugins.

/// The list on the left, the one that shows on the right: `plugin` among
/// the user's, else what was found.
fn render_plugins(
    dialog: &mut PluginsDialog,
    plugin: Option<&Plugin>,
    screen: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Position> {
    hits.add(screen, Hit::Backdrop);
    let room = |size: u16| size.saturating_sub(2);
    let area = centered(screen, WIDTH.min(room(screen.width)), HEIGHT.min(room(screen.height)));
    let border = ctx.theme.float_border;
    floating_card(buf, area, ("Plugins", area.x + PAD, bold()), border, ctx.theme.surface);
    dialog.area = area;
    hits.add(area, Hit::PluginsDialog(PluginsHit::Pane));
    if area.height < 4 || area.width < 12 {
        return None;
    }
    let line = area.x + LIST.min(area.width / 3);
    let bottom = area.bottom() - 1;
    rule(buf, Position::new(line, area.y), Position::new(line, bottom), ctx.theme.border);
    // A blank row above, the buttons last, with a blank row before them.
    let (top, end) = (area.y + 2, bottom.saturating_sub(2));
    let height = end.saturating_sub(top);
    let list = Rect::new(area.x + 1, top, line - area.x - 1, height);
    render_sides(dialog, Rect { height: height.min(1), ..list }, buf, ctx, hits);
    render_add(dialog, Rect { y: bottom - 1, height: 1, ..list }, buf, ctx, hits);
    let mut list = below(list, 2);
    // Where it is narrow, the switch has a row of its own below what it is.
    let rows = if list.width < AGENTS { 2 } else { 1 };
    if list.height > 3 + rows {
        // Right above that, with a blank row before it.
        list.height -= rows;
        let area = Rect { y: bottom - 1 - rows, height: rows, ..list };
        render_agents(dialog, area, buf, ctx, hits);
    }
    let mut cursor = None;
    if dialog.side == Side::Discover {
        cursor = render_search(dialog, list, buf, ctx, hits);
        render_list(dialog, below(list, 2), buf, ctx, hits);
    } else {
        render_list(dialog, list, buf, ctx, hits);
    }

    let x = line + PAD;
    let right = Rect::new(x, top, area.right().saturating_sub(PAD + x), height);
    let body = below(right, 3);
    match (dialog.side, plugin) {
        (Side::Discover, _) => render_found(dialog, right, buf, ctx, hits),
        (Side::Installed, Some(plugin)) => {
            render_header(dialog, plugin, right, buf, ctx, hits);
            if let Page::Log(text) = &dialog.page {
                let text = text.clone();
                render_log(dialog, text.as_deref(), body, buf, ctx, hits);
            } else {
                cursor = render_details(dialog, plugin, body, buf, ctx, hits);
            }
        }
        (Side::Installed, None) => {}
    }
    if matches!(dialog.page, Page::Add(_) | Page::Remove | Page::Agents) {
        // It stands back behind the card over it, which has the buttons.
        for at in area.positions() {
            ctx.theme.fade(&mut buf[at]);
        }
    } else {
        render_footer(dialog, Rect { y: bottom - 1, height: 1, ..right }, buf, ctx, hits);
    }
    cursor
}

/// Which plugins the list has, and the way to the others.
fn render_sides(
    dialog: &PluginsDialog,
    row: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    if row.is_empty() {
        return;
    }
    let theme = ctx.theme;
    let half = row.width / 2;
    let sides = [
        (Side::Installed, PluginsButton::Installed, "Installed"),
        (Side::Discover, PluginsButton::Discover, "Discover"),
    ];
    for ((side, button, label), x) in sides.into_iter().zip([row.x, row.x + half]) {
        let area = Rect { x, width: half, ..row };
        let hit = hit_of(button);
        hits.add(area, hit);
        let shown = dialog.side == side;
        let fill = match (dialog.focus == Focus::Button(button), shown) {
            (true, _) => Some(theme.highlight),
            (false, true) => Some(theme.highlight_dim),
            (false, false) => ctx.hovered(hit).then_some(theme.hover),
        };
        if let Some(fill) = fill {
            fill_rounded(buf, area, fill, theme.surface_color());
        }
        let style = if shown { bold() } else { theme.secondary };
        let from = x + half.saturating_sub(text_width(label)) / 2;
        put(buf, from, row.y, label, style, area.right());
    }
}

/// What is searched; returns where the cursor is.
fn render_search(
    dialog: &PluginsDialog,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Position> {
    if area.is_empty() || area.width < 8 {
        return None;
    }
    let field = Rect { height: 1, ..area };
    let hint = match dialog.discover.all {
        Some(1) => "Search 1 plugin".to_owned(),
        Some(all) if all > 1 => format!("Search {all} plugins"),
        _ => "Search plugins".to_owned(),
    };
    hits.add(field, Hit::PluginsDialog(PluginsHit::Search));
    let focused = dialog.focus == Focus::Search;
    text_box(&dialog.discover.search, (focused, false), Some(&hint), field, buf, ctx)
}

/// A plugin in the list.
struct Item {
    tile: (String, Style),
    name: String,
    /// At the end of the first row.
    mark: Option<(&'static str, Style)>,
    /// Before the second row.
    dot: Option<Style>,
    about: String,
}

/// The plugin at `index` of the list, as it is listed.
fn item(dialog: &PluginsDialog, index: usize, ctx: &ViewContext<'_>) -> Option<Item> {
    let theme = ctx.theme;
    if dialog.side == Side::Discover {
        let PluginFound { id, about, .. } = dialog.discover.plugins().get(index)?;
        let mark = has(ctx.plugins, id).then(|| ("✓", Style::new().fg(theme.busy)));
        return Some(Item {
            tile: plugin_tile(id, &about.name, ctx),
            name: about.name.clone(),
            mark,
            dot: None,
            about: about.description.clone(),
        });
    }
    let plugin = ctx.plugins.plugins.get(index)?;
    let (state, tone) = state_of(plugin);
    Some(Item {
        tile: plugin_tile(&plugin.id, &plugin.about.name, ctx),
        name: plugin.about.name.clone(),
        mark: plugin.update.is_some().then(|| ("↑", Style::new().fg(theme.accent))),
        dot: Some(tone_style(tone, ctx)),
        about: state.to_owned(),
    })
}

fn render_list(
    dialog: &mut PluginsDialog,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let theme = ctx.theme;
    let at = dialog.chosen_at(ctx.plugins);
    let track = Rect { x: area.right(), width: 1, ..area };
    let total = dialog.list_lines(ctx.plugins);
    let selected = at.map(|at| at * ITEM..at * ITEM + 2);
    let first = dialog.shown_list().layout_lines(area.height, track, total, selected);
    let has_keys = matches!(dialog.focus, Focus::List | Focus::Search);
    for (line, y) in (first..total).zip(area.y..area.bottom()) {
        let index = line / ITEM;
        let Some(item) = item(dialog, index, ctx).filter(|_| line % ITEM < 2) else { continue };
        let row = Rect { y, height: 1, ..area };
        let hit = Hit::PluginsDialog(PluginsHit::Row(index));
        hits.add(row, hit);
        let fill = match (at == Some(index), has_keys) {
            (true, true) => Some(theme.highlight),
            (true, false) => Some(theme.highlight_dim),
            _ => ctx.hovered(hit).then_some(theme.hover),
        };
        if let Some(fill) = fill {
            fill_rounded(buf, row, fill, theme.surface_color());
        }
        let (mut x, right) = (row.x + 1 + TILE, row.right().saturating_sub(1));
        let room = usize::from(right.saturating_sub(x));
        if line % ITEM == 0 {
            put(buf, row.x + 1, y, &item.tile.0, item.tile.1, right);
            let kept = if item.mark.is_some() { 2 } else { 0 };
            let name = truncate(&item.name, room.saturating_sub(kept));
            put(buf, x, y, &name, bold(), right);
            if let Some((mark, style)) = item.mark {
                put(buf, right.saturating_sub(1), y, mark, style, right);
            }
        } else {
            if let Some(dot) = item.dot {
                x = put(buf, x, y, symbols::DOT, dot, right).right() + 1;
            }
            let about = truncate(&item.about, usize::from(right.saturating_sub(x)));
            put(buf, x, y, &about, theme.secondary, right);
        }
    }
    let scrollbar = Hit::PluginsDialog(PluginsHit::ListScrollbar);
    list_scrollbar(dialog.shown_list(), total, scrollbar, buf, ctx, hits);
}

/// The button below the list that adds one.
fn render_add(
    dialog: &PluginsDialog,
    row: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let add = PluginsButton::Add;
    let hit = hit_of(add);
    hits.add(row, hit);
    let focused = dialog.focus == Focus::Button(add);
    let fill = if focused { Some(ctx.theme.highlight) } else { None };
    if let Some(fill) = fill.or(ctx.hovered(hit).then_some(ctx.theme.hover)) {
        fill_rounded(buf, row, fill, ctx.theme.surface_color());
    }
    let (icon, right) = (Style::new().fg(ctx.theme.accent), row.right().saturating_sub(1));
    put(buf, row.x + 2, row.y, ctx.theme.icons.add, icon, right);
    put(buf, row.x + 1 + TILE, row.y, "Add a plugin", ctx.theme.secondary, right);
}

/// Whether the user's agents use the plugins, with its switch.
fn render_agents(
    dialog: &PluginsDialog,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let button = PluginsDialog::agents(ctx.plugins);
    let hit = hit_of(button);
    hits.add(area, hit);
    let focused = dialog.focus == Focus::Button(button);
    let fill = if focused { Some(ctx.theme.highlight) } else { None };
    if let Some(fill) = fill.or(ctx.hovered(hit).then_some(ctx.theme.hover)) {
        for y in area.y..area.bottom() {
            fill_rounded(buf, Rect { y, height: 1, ..area }, fill, ctx.theme.surface_color());
        }
    }
    let on = ctx.plugins.agents == Some(true);
    let (icon, right) = (Style::new().fg(ctx.theme.accent), area.right().saturating_sub(1));
    put(buf, area.x + 2, area.y, ctx.theme.icons.terminal, icon, right);
    put(buf, area.x + 1 + TILE, area.y, "Agents use plugins", ctx.theme.secondary, right);
    let lit = focused || ctx.hovered(hit);
    switch_ending(on, lit, (right, area.bottom() - 1), buf, ctx);
}

/// What the plugin is, how it is, and its switch.
fn render_header(
    dialog: &PluginsDialog,
    plugin: &Plugin,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    if area.height < 2 {
        return;
    }
    let on = plugin.enabled;
    let button = if on { PluginsButton::TurnOff } else { PluginsButton::TurnOn };
    let focused = dialog.focus == Focus::Button(button) || ctx.hovered(hit_of(button));
    let drawn = switch_ending(on, focused, (area.right(), area.y), buf, ctx);
    hits.add(drawn, hit_of(button));
    let right = drawn.x.saturating_sub(2);
    let tile = plugin_tile(&plugin.id, &plugin.about.name, ctx);
    let (state, tone) = state_of(plugin);
    render_title(tile, &plugin.about, Some((state, tone)), (area, right), buf, ctx);
}

/// What a plugin is called and how it is, up to `right`; below, its version
/// and who made it.
fn render_title(
    (tile, style): (String, Style),
    about: &PluginAbout,
    state: Option<(&str, PluginTone)>,
    (area, right): (Rect, u16),
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    put(buf, area.x, area.y, &tile, style, right);
    let x = area.x + TILE;
    let name = truncate(&about.name, usize::from(right.saturating_sub(x)));
    let end = put(buf, x, area.y, &name, bold(), right).right() + 1;
    if let Some((state, tone)) = state.filter(|(state, _)| end + pill_width(state) <= right) {
        pill(buf, end, area.y, state, tone_pill(tone, ctx), right);
    }
    let of = [Some(&about.version), about.author.as_ref(), about.license.as_ref()];
    let of: Vec<&str> = of.into_iter().flatten().map(String::as_str).collect();
    put(buf, x, area.y + 1, &of.join(" · "), ctx.theme.muted, area.right());
}

/// What can be done, what went wrong with it above, and the buttons at the
/// end.
fn render_footer(
    dialog: &PluginsDialog,
    row: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let actions = dialog.actions(ctx.plugins);
    let others: u16 = actions.iter().map(|(_, label)| text_width(label) + 3).sum();
    let from = row.x + others;
    let answers = render_answers(dialog, (from, row.right(), row.y), buf, ctx, hits);
    let mut x = row.x.saturating_sub(1);
    for (button, label) in actions {
        if x + text_width(label) + 2 > answers {
            break;
        }
        let pressed = dialog.focus == Focus::Button(button);
        x = render_button(button, label, pressed, (x, row.y), buf, ctx, hits).right() + 1;
    }
    if let Some(error) = &dialog.error {
        let says = truncate(error, usize::from(row.width));
        let style = Style::new().fg(ctx.theme.danger);
        put(buf, row.x, row.y.saturating_sub(1), &says, style, row.right());
    }
}

/// The end of its log, on the terminal's own background.
fn render_log(
    dialog: &mut PluginsDialog,
    text: Option<&str>,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let well = Style::new().bg(ctx.theme.terminal_color());
    for y in area.y..area.bottom() {
        fill_rounded(buf, Rect { y, height: 1, ..area }, well, ctx.theme.surface_color());
    }
    let inner = area.inner(Margin::new(2, 0));
    let shown = match text {
        None => "Reading…",
        Some(text) if text.trim().is_empty() => "Nothing yet",
        Some(text) => text.trim_end(),
    };
    let own = format!("[{}]", meta::APP_NAME);
    let width = usize::from(inner.width).max(1);
    // What floon itself says there stands back.
    let lines: Vec<(String, bool)> = shown
        .lines()
        .flat_map(|line| {
            let quiet = text.is_none_or(|text| text.trim().is_empty()) || line.contains(&own);
            wrap(line, width).into_iter().map(move |line| (line, quiet))
        })
        .collect();
    dialog.lines = lines.len();
    let track = Rect { x: area.right(), width: 1, ..area };
    let first = dialog.details.layout_lines(area.height, track, lines.len(), None);
    for ((line, quiet), y) in lines.iter().skip(first).zip(inner.y..inner.bottom()) {
        let style = if *quiet { ctx.theme.muted } else { Style::new() };
        put(buf, inner.x, y, line, style, inner.right());
    }
    let scrollbar = Hit::PluginsDialog(PluginsHit::Scrollbar);
    list_scrollbar(&dialog.details, lines.len(), scrollbar, buf, ctx, hits);
}

/// A line of what is told about a plugin.
enum Line {
    /// Texts at their columns, on a fill where they are in a box.
    Texts(Vec<(u16, String, Style)>, Option<Style>),
    Section(&'static str),
    /// By its place among the settings.
    Setting(usize),
    /// Something of the plugin to open or run: its place among them, what it is
    /// called, and its key.
    Start(usize, String, String),
    /// Of the plugin found: from which of them, and what they are called.
    Categories(usize, Vec<&'static str>),
}

/// Lays out the lines about a plugin, `width` columns wide.
struct Lines<'a, 'c> {
    all: Vec<Line>,
    width: u16,
    /// Where what is filled in starts, which what is said of it is below.
    from: u16,
    ctx: &'a ViewContext<'c>,
}

impl Lines<'_, '_> {
    fn blank(&mut self) {
        self.all.push(Line::Texts(Vec::new(), None));
    }

    fn section(&mut self, title: &'static str) {
        self.blank();
        self.all.push(Line::Section(title));
    }

    /// `text` from column `x`, in a box where there is a fill.
    fn text(&mut self, x: u16, text: &str, style: Style, fill: Option<Style>) {
        let room = self.width.saturating_sub(x + if fill.is_some() { 2 } else { 0 });
        let lines = wrap(text, usize::from(room.max(1)));
        self.all.extend(lines.into_iter().map(|line| Line::Texts(vec![(x, line, style)], fill)));
    }

    /// As [`Self::text`], after `mark` in the first line.
    fn marked(&mut self, mark: (&str, Style), text: (&str, Style), x: u16, fill: Option<Style>) {
        let at = self.all.len();
        self.text(x + 2, text.0, text.1, fill);
        if let Some(Line::Texts(texts, _)) = self.all.get_mut(at) {
            texts.push((x, mark.0.to_owned(), mark.1));
        }
    }

    fn details(&mut self, dialog: &PluginsDialog, plugin: &Plugin) {
        let theme = self.ctx.theme;
        let about = &plugin.about;
        self.text(0, &about.description, Style::new(), None);
        if let PluginState::Failed { message } = &plugin.state {
            let danger = Style::new().fg(theme.danger).add_modifier(Modifier::BOLD);
            let fill = theme.wash(theme.danger, 0.14);
            self.blank();
            self.all.push(Line::Texts(Vec::new(), Some(fill)));
            self.marked((theme.icons.alert, danger), ("It does not run", danger), 2, Some(fill));
            self.text(4, message, Style::new(), Some(fill));
            self.all.push(Line::Texts(Vec::new(), Some(fill)));
        }
        if let Some(newer) = plugin.update.as_ref().filter(|_| plugin.state != PluginState::Asks) {
            let accent = Style::new().fg(theme.accent).add_modifier(Modifier::BOLD);
            let fill = Some(theme.wash(theme.accent, 0.14));
            self.blank();
            self.all.push(Line::Texts(Vec::new(), fill));
            let (mark, says) = match dialog.waits_for(PluginsButton::Update) {
                Some(_) => (self.ctx.spinner, format!("Updating to {newer}…")),
                None => ("↑", format!("Version {newer} is out")),
            };
            self.marked((mark, accent), (&says, accent), 2, fill);
            self.all.push(Line::Texts(Vec::new(), fill));
        }
        self.starts(plugin);
        if plugin.state == PluginState::Asks {
            let wants = format!("{} wants to", about.name);
            let trust = "So it could do all you can. Only allow it if you trust it.";
            self.asks(&wants, &plugin.access, plugin.full_access.then_some(trust));
        } else {
            self.access(plugin);
        }
        if !dialog.settings.is_empty() {
            self.section("Settings");
            for (index, setting) in dialog.settings.iter().enumerate() {
                if index > 0 {
                    self.blank();
                }
                self.all.push(Line::Setting(index));
                if let Some(about) = &setting.told.description {
                    // Below what is filled in: fields have a space before it.
                    let is_switch = setting.told.kind == PluginSettingKind::Switch;
                    self.text(self.from + u16::from(!is_switch), about, theme.muted, None);
                }
            }
        }
        let from = plugin.source.for_people(display_path);
        let label = match plugin.source {
            PluginSource::Folder(_) => "Folder",
            PluginSource::Repository(_) | PluginSource::Listed(_) => "From",
        };
        self.about(&[
            (label, Some(&from)),
            ("Website", about.homepage.as_ref()),
            ("Code", about.repository.as_ref()),
        ]);
    }

    /// What the plugin can be used for, to do it from here; what it could be
    /// used for if it ran is only told.
    fn starts(&mut self, plugin: &Plugin) {
        let theme = self.ctx.theme;
        let starts = PluginsDialog::starts(plugin);
        if starts.is_empty() {
            if !plugin.commands.is_empty() {
                self.section("Commands");
                for command in &plugin.commands {
                    self.text(0, &command.title, theme.muted, None);
                }
            }
            return;
        }
        self.section("Use it");
        for (index, (title, start)) in starts.into_iter().enumerate() {
            let key = match &start {
                Start::Command { plugin, command } => {
                    self.ctx.plugin_keys.label_of(plugin, command)
                }
                Start::View(_) => None,
            };
            let key = key.unwrap_or_default().to_owned();
            self.all.push(Line::Start(index, title.into_owned(), key));
        }
        if let Some(list) = &self.ctx.plugin_keys.list {
            self.text(
                2,
                &format!("Press {list} to find these anywhere in {}", meta::APP_DISPLAY_NAME),
                theme.muted,
                None,
            );
        }
    }

    /// What there is to know about one found, before it is installed.
    fn found(&mut self, found: &PluginFound, is_installed: bool) {
        let about = &found.about;
        self.text(0, &about.description, Style::new(), None);
        self.categories(about);
        if is_installed {
            // What it may do is told where it is installed.
        } else if found.full_access {
            let wants = format!("{} wants to", about.name);
            let trust = "So it could do all you can. Only install it if you trust it.";
            self.asks(&wants, &found.access, Some(trust));
        } else {
            self.section("Installing allows it to");
            self.permissions(&found.access);
        }
        self.about(&[("Website", about.homepage.as_ref()), ("Code", Some(&found.repository))]);
    }

    /// What kinds of plugin it is, in as many rows as they need.
    fn categories(&mut self, about: &PluginAbout) {
        let (mut row, mut first, mut x) = (Vec::new(), 0, 0);
        for (index, category) in about.categories.iter().enumerate() {
            let label = category.for_people();
            let width = pill_width(label) + 1;
            if x + width > self.width && !row.is_empty() {
                self.blank_before_categories(first);
                self.all.push(Line::Categories(first, std::mem::take(&mut row)));
                (first, x) = (index, 0);
            }
            row.push(label);
            x += width;
        }
        if !row.is_empty() {
            self.blank_before_categories(first);
            self.all.push(Line::Categories(first, row));
        }
    }

    fn blank_before_categories(&mut self, first: usize) {
        if first == 0 {
            self.blank();
        }
    }

    fn about(&mut self, of: &[(&str, Option<&String>)]) {
        let theme = self.ctx.theme;
        self.section("About");
        for (label, value) in of {
            let Some(value) = value else { continue };
            let at = self.all.len();
            self.text(9, value, Style::new(), None);
            if let Some(Line::Texts(texts, _)) = self.all.get_mut(at) {
                texts.push((0, (*label).to_owned(), theme.secondary));
            }
        }
    }

    /// What it asks for, boxed, as it needs a look; `trust` if that is all
    /// there is.
    fn asks(&mut self, wants: &str, access: &PluginAccess, trust: Option<&str>) {
        let theme = self.ctx.theme;
        let color = Style::new().fg(theme.attention).add_modifier(Modifier::BOLD);
        let fill = Some(theme.wash(theme.attention, 0.14));
        self.blank();
        self.all.push(Line::Texts(Vec::new(), fill));
        self.marked((theme.icons.alert, color), (wants, color), 2, fill);
        for line in access.for_people(display_path) {
            self.marked(("·", color), (&line, Style::new()), 4, fill);
        }
        if let Some(trust) = trust {
            self.all.push(Line::Texts(Vec::new(), fill));
            self.text(4, trust, color, fill);
        }
        self.all.push(Line::Texts(Vec::new(), fill));
        self.cannot_limit(access);
    }

    /// What it may do.
    fn access(&mut self, plugin: &Plugin) {
        let theme = self.ctx.theme;
        self.section("Permissions");
        self.permissions(&plugin.access);
        if plugin.full_access {
            let color = Style::new().fg(theme.attention);
            self.marked((theme.icons.alert, color), ("So it could do all you can", color), 0, None);
        }
        self.cannot_limit(&plugin.access);
    }

    fn permissions(&mut self, access: &PluginAccess) {
        for line in access.for_people(display_path) {
            let mark = ("✓", Style::new().fg(self.ctx.theme.busy));
            self.marked(mark, (&line, Style::new()), 0, None);
        }
    }

    fn cannot_limit(&mut self, access: &PluginAccess) {
        let why = self.ctx.plugins.cannot_limit.as_ref().filter(|_| access.unlimited);
        if let Some(why) = why {
            let text = format!("{why}, so plugins cannot be limited here.");
            self.text(0, &text, self.ctx.theme.muted, None);
        }
    }
}

/// The plugin found that shows, or why there is none.
fn render_found(
    dialog: &mut PluginsDialog,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    dialog.lines = 0;
    let Some(found) = dialog.discover.plugin().filter(|_| dialog.discover.failed.is_none()) else {
        render_none_found(dialog, area, buf, ctx);
        return;
    };
    let is_installed = has(ctx.plugins, &found.id);
    let state = is_installed.then_some(("Installed", PluginTone::Good));
    if area.height > 1 {
        let tile = plugin_tile(&found.id, &found.about.name, ctx);
        render_title(tile, &found.about, state, (area, area.right()), buf, ctx);
    }
    let mut lines = Lines { all: Vec::new(), width: area.width, from: 0, ctx };
    lines.found(found, is_installed);
    let lines = lines.all;
    render_lines(dialog, (&lines, 0), below(area, 3), None, buf, ctx, hits);
}

/// Why no plugin shows, and what to do about it.
fn render_none_found(dialog: &PluginsDialog, area: Rect, buf: &mut Buffer, ctx: &ViewContext<'_>) {
    let theme = ctx.theme;
    let discover = &dialog.discover;
    let room = usize::from(area.width).max(1);
    if let Some(why) = &discover.failed {
        put_lines(buf, area, &["The plugin list is not there".to_owned()], bold());
        put_lines(buf, below(area, 2), &wrap(why, room), theme.secondary);
        return;
    }
    if discover.found.is_none() {
        let text = format!("{} Fetching the plugin list…", ctx.spinner);
        put_lines(buf, area, &[text], theme.secondary);
        return;
    }
    let typed = discover.search.value().trim();
    let (title, about) = match typed {
        "" => (
            "No plugins listed yet".to_owned(),
            "Your agent can make the first. Copy this, and tell it what you want:",
        ),
        typed => (
            truncate(&format!("Nothing found for \u{201c}{typed}\u{201d}"), room),
            "Your agent can make it. Copy this, and tell it what you want:",
        ),
    };
    put_lines(buf, area, &[title], bold());
    let about = wrap(about, room);
    let command = u16::try_from(about.len()).unwrap_or(u16::MAX).saturating_add(3);
    put_lines(buf, below(area, 2), &about, theme.secondary);
    put_lines(buf, below(area, command), &[new_command()], Style::new().fg(theme.accent));
}

/// What there is to know about `plugin`, and its settings; returns where the
/// cursor is, in a text field.
fn render_details(
    dialog: &mut PluginsDialog,
    plugin: &Plugin,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Position> {
    let from = fields_from(dialog.settings.iter().map(|one| &one.field), 0, MAX_LABEL);
    let mut lines = Lines { all: Vec::new(), width: area.width, from, ctx };
    lines.details(dialog, plugin);
    let lines = lines.all;
    let focus = dialog.focus;
    let selected = lines.iter().position(|line| match (line, focus) {
        (Line::Setting(index), Focus::Field(at) | Focus::Reset(at))
        | (Line::Start(index, ..), Focus::Button(PluginsButton::Start(at))) => *index == at,
        _ => false,
    });
    render_lines(dialog, (&lines, from), area, selected, buf, ctx, hits)
}

/// The lines about a plugin, scrolled so that the one at `selected` shows with
/// the next; what is filled in starts at `from`. Returns where the cursor is.
fn render_lines(
    dialog: &mut PluginsDialog,
    (lines, from): (&[Line], u16),
    area: Rect,
    selected: Option<usize>,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Position> {
    dialog.lines = lines.len();
    let selected = selected.map(|at| at..at + 2);
    let track = Rect { x: area.right() + 1, width: 1, ..area };
    let first = dialog.details.layout_lines(area.height, track, lines.len(), selected);
    let mut cursor = None;
    for (line, y) in lines.iter().skip(first).zip(area.y..area.bottom()) {
        let row = Rect { y, height: 1, ..area };
        match line {
            Line::Texts(texts, fill) => {
                if let Some(fill) = fill {
                    fill_rounded(buf, row, *fill, ctx.theme.surface_color());
                }
                for (x, text, style) in texts {
                    put(buf, area.x + x, y, text, *style, area.right());
                }
            }
            Line::Start(index, title, key) => {
                let button = PluginsButton::Start(*index);
                let hit = hit_of(button);
                // Its text lines up with the others, so the row reaches out.
                let whole = Rect { x: row.x.saturating_sub(1), width: row.width + 1, ..row };
                hits.add(whole, hit);
                let pressed = dialog.focus == Focus::Button(button);
                let fill = pressed.then_some(ctx.theme.highlight);
                if let Some(fill) = fill.or(ctx.hovered(hit).then_some(ctx.theme.hover)) {
                    fill_rounded(buf, whole, fill, ctx.theme.surface_color());
                }
                let end = area.right().saturating_sub(text_width(key) + 1);
                let accent = Style::new().fg(ctx.theme.accent);
                put(buf, area.x, y, ctx.theme.icons.collapsed, accent, end);
                let room = usize::from(end.saturating_sub(area.x + 3));
                put(buf, area.x + 2, y, &truncate(title, room), Style::new(), end);
                put(buf, end, y, key, ctx.theme.secondary, area.right());
            }
            Line::Section(title) => section(row, None, title, "", buf, ctx),
            Line::Setting(index) => {
                cursor = render_setting(dialog, *index, (row, from), buf, ctx, hits).or(cursor);
            }
            Line::Categories(first, labels) => {
                let mut x = area.x;
                for (label, index) in labels.iter().zip(*first..) {
                    let hit = Hit::PluginsDialog(PluginsHit::Category(index));
                    let quiet = ctx.theme.hover.patch(ctx.theme.secondary);
                    let style = if ctx.hovered(hit) { ctx.theme.highlight } else { quiet };
                    let drawn = pill(buf, x, y, label, style, area.right());
                    hits.add(drawn, hit);
                    x = drawn.right() + 1;
                }
            }
        }
    }
    let scrollbar = Hit::PluginsDialog(PluginsHit::Scrollbar);
    list_scrollbar(&dialog.details, lines.len(), scrollbar, buf, ctx, hits);
    cursor
}

/// The setting at `index`, what is filled in `from` columns into `row`.
fn render_setting(
    dialog: &PluginsDialog,
    index: usize,
    (row, from): (Rect, u16),
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Position> {
    let setting = dialog.settings.get(index)?;
    let mut field = row;
    // The same width for all of them, so that they line up.
    if dialog.settings.iter().any(|setting| setting.told.is_set) {
        field.width = row.width.saturating_sub(RESET);
    }
    if setting.told.is_set {
        let hit = Hit::PluginsDialog(PluginsHit::Reset(index));
        let style = match (dialog.focus == Focus::Reset(index), ctx.hovered(hit)) {
            (true, _) => ctx.theme.selected,
            (false, true) => ctx.theme.hover,
            (false, false) => ctx.theme.muted,
        };
        let x = row.right().saturating_sub(RESET - 1);
        hits.add(put(buf, x, row.y, " Reset ", style, row.right()), hit);
    }
    let at = FieldAt {
        row: field,
        from: row.x + from,
        focused: dialog.focus == Focus::Field(index),
        hit: Hit::PluginsDialog(PluginsHit::Field(index)),
        option: |option| Hit::PluginsDialog(PluginsHit::Choice(index, option)),
    };
    setting.field.render(&at, Setting::hint(setting), buf, ctx, hits)
}
