//! Drawing primitives shared by the views: text, buttons, cards, pills
//! and rows.

use super::{
    ViewContext,
    text::{text_width, truncate},
};
use crate::{
    hit::{Hit, HitMap, PaneButton},
    widgets::{ListScroll, scrollbar},
};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    widgets::{Block, BorderType, Clear, Widget},
};

/// Writes `text` at `(x, y)` without passing `max_x`; returns the area used.
pub fn put(buf: &mut Buffer, x: u16, y: u16, text: &str, style: Style, max_x: u16) -> Rect {
    // Nothing off the buffer: a layout that ran out of room draws less
    // rather than failing.
    let max_x = max_x.min(buf.area.right());
    if x >= max_x || y < buf.area.y || y >= buf.area.bottom() || x < buf.area.x {
        return Rect::new(x, y, 0, 0);
    }
    let available = usize::from(max_x - x);
    let (end_x, _) = buf.set_stringn(x, y, text, available, style);
    Rect::new(x, y, end_x - x, 1)
}

/// Width of an icon button: the icon with one cell of padding on each side.
/// The padding enlarges the click target and leaves room for icons that
/// fonts draw wider than one cell.
pub const ICON_BUTTON: u16 = 3;

/// Start of `count` adjacent icon buttons whose last icon is the last
/// column before `edge`, so it lines up with text ending there.
#[must_use]
pub fn buttons_before(edge: u16, count: u16) -> u16 {
    (edge + 1).saturating_sub(count * ICON_BUTTON)
}

/// A clickable label padded by a cell on each side; the whole slot is the
/// click target and lights up on hover.
#[derive(Debug, Clone, Copy)]
pub struct Button<'a> {
    text: &'a str,
    hit: Hit,
    idle: Style,
    hover_fg: Color,
}

impl<'a> Button<'a> {
    /// A button in the theme's quiet button style, accented on hover.
    #[must_use]
    pub fn new(text: &'a str, hit: Hit, ctx: &ViewContext<'_>) -> Self {
        Self { text, hit, idle: ctx.theme.button, hover_fg: ctx.theme.accent }
    }

    #[must_use]
    pub fn idle(self, idle: Style) -> Self {
        Self { idle, ..self }
    }

    #[must_use]
    pub fn hover_fg(self, hover_fg: Color) -> Self {
        Self { hover_fg, ..self }
    }

    /// The icon button of a pane or tab: share, split, or close in the
    /// danger color; quiet until hovered, but for a session shared or
    /// asked to join.
    #[must_use]
    pub fn icon(hit: Hit, ctx: &ViewContext<'_>) -> Self {
        let icons = ctx.theme.icons;
        let (text, hover_fg) = match hit {
            Hit::CloseTab(_) | Hit::PaneButton(_, PaneButton::Close) => {
                (icons.close, ctx.theme.danger)
            }
            Hit::PaneButton(_, PaneButton::Share) => (icons.share, ctx.theme.accent),
            Hit::PaneButton(pane, PaneButton::Sync) => {
                let failed = super::sync::pane_sync(&ctx.state, ctx.sync, pane)
                    .is_some_and(|session| session.problem.is_some());
                (if failed { icons.alert } else { icons.sync }, ctx.theme.accent)
            }
            _ => (icons.split, ctx.theme.accent),
        };
        let idle = match hit {
            Hit::PaneButton(pane, PaneButton::Sync) => {
                match super::sync::pane_sync(&ctx.state, ctx.sync, pane) {
                    Some(session) if session.problem.is_some() => {
                        Style::new().fg(ctx.theme.attention)
                    }
                    Some(session)
                        if session.newer.is_some()
                            || session.progress == protocol::SyncProgress::Syncing =>
                    {
                        Style::new().fg(ctx.theme.accent)
                    }
                    _ => ctx.theme.muted,
                }
            }
            Hit::PaneButton(pane, PaneButton::Share) if ctx.sharing.asks(pane).next().is_some() => {
                Style::new().fg(ctx.theme.attention)
            }
            Hit::PaneButton(pane, PaneButton::Share)
                if ctx
                    .state
                    .workspace
                    .find_pane(pane)
                    .is_some_and(|(_, _, p)| p.share.is_some()) =>
            {
                Style::new().fg(ctx.theme.accent)
            }
            _ => ctx.theme.muted,
        };
        Self { text, hit, idle, hover_fg }
    }

    #[must_use]
    pub fn width(&self) -> u16 {
        text_width(self.text).saturating_add(2)
    }

    /// Draws the button at `x`; returns its area.
    pub fn draw(
        &self,
        buf: &mut Buffer,
        x: u16,
        y: u16,
        ctx: &ViewContext<'_>,
        hits: &mut HitMap,
    ) -> Rect {
        let (area, hovered) = slot(buf, Rect::new(x, y, self.width(), 1), self.hit, ctx, hits);
        let style = if hovered { Style::new().fg(self.hover_fg) } else { self.idle };
        put(buf, x + 1, y, self.text, style, area.right().saturating_sub(1));
        area
    }
}

/// Makes `area` a click target for `hit`, lit while hovered; returns the
/// area within the buffer and whether it is hovered. For buttons whose
/// content is drawn by the caller.
pub fn slot(
    buf: &mut Buffer,
    area: Rect,
    hit: Hit,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> (Rect, bool) {
    let area = area.intersection(buf.area);
    let hovered = ctx.hovered(hit);
    if hovered {
        fill_row(buf, area, ctx.theme.hover);
    }
    hits.add(area, hit);
    (area, hovered)
}

/// A row of a list: a label from `start`, and details right-aligned before
/// `end`. Each detail takes its room from the label, as long as the label
/// keeps [`Row::MIN_LABEL`] columns.
#[derive(Debug, Clone, Copy)]
pub struct Row {
    pub area: Rect,
    start: u16,
    end: u16,
    /// Columns between the details, and before the label.
    gap: u16,
    /// Columns the label keeps.
    min_label: u16,
}

/// Where text sits in a fixed-width column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Right,
}

impl Row {
    /// Columns the label keeps.
    pub const MIN_LABEL: u16 = 6;

    /// A row whose label starts at `start` and whose details end before
    /// `end`, two columns apart.
    #[must_use]
    pub fn new(area: Rect, start: u16, end: u16) -> Self {
        Self { area, start, end, gap: 2, min_label: Self::MIN_LABEL }
    }

    #[must_use]
    pub fn gap(self, gap: u16) -> Self {
        Self { gap, ..self }
    }

    /// Keeps `min_label` columns for the label instead of
    /// [`Row::MIN_LABEL`].
    #[must_use]
    pub fn min_label(self, min_label: u16) -> Self {
        Self { min_label, ..self }
    }

    /// Where the label must end.
    #[must_use]
    pub fn label_end(&self) -> u16 {
        self.end
    }

    /// Takes `width` columns from the end for a detail, if the label keeps
    /// its room; returns where they start.
    pub fn reserve(&mut self, width: u16) -> Option<u16> {
        let x = self.end.checked_sub(width)?;
        if x < self.start + self.min_label {
            return None;
        }
        self.end = x.saturating_sub(self.gap);
        Some(x)
    }

    /// Draws `text` right-aligned as the next detail, if it fits.
    pub fn detail(&mut self, buf: &mut Buffer, text: &str, style: Style) -> Option<Rect> {
        let width = text_width(text);
        let x = self.reserve(width)?;
        Some(put(buf, x, self.area.y, text, style, x + width))
    }

    /// Like [`Row::detail`], but shortened to at most `max` columns and to
    /// the room left; nothing where only a few columns would be left.
    pub fn detail_shortened(
        &mut self,
        buf: &mut Buffer,
        text: &str,
        style: Style,
        max: u16,
    ) -> Option<Rect> {
        let room = self.end.saturating_sub(self.start + self.min_label + self.gap).min(max);
        let text = truncate(text, usize::from(room));
        if text_width(&text) <= 2 {
            return None;
        }
        self.detail(buf, &text, style)
    }

    /// Draws `text` in a column of `width` as the next detail, so that it
    /// lines up with the same column of other rows; `None` if it does not
    /// fit.
    pub fn column(
        &mut self,
        buf: &mut Buffer,
        width: u16,
        text: &str,
        style: Style,
        align: Align,
    ) -> Option<Rect> {
        let x = self.reserve(width)?;
        let text = truncate(text, usize::from(width));
        let offset = if align == Align::Right { width - text_width(&text) } else { 0 };
        Some(put(buf, x + offset, self.area.y, &text, style, x + width))
    }

    /// Draws the label, shortened to its room.
    pub fn label(&self, buf: &mut Buffer, text: &str, style: Style) -> Rect {
        let room = usize::from(self.end.saturating_sub(self.start));
        put(buf, self.start, self.area.y, &truncate(text, room), style, self.end)
    }
}

/// An area of `width` × `height` centered across `screen` and a third of
/// the way down, where the eye looks first.
#[must_use]
pub fn centered(screen: Rect, width: u16, height: u16) -> Rect {
    let (width, height) = (width.min(screen.width), height.min(screen.height));
    Rect::new(
        screen.x + (screen.width - width) / 2,
        screen.y + (screen.height - height) / 3,
        width,
        height,
    )
}

/// The scrollbar of a list of `total` rows, e.g. in the tools panel, on
/// its track while the list does not fit; `hit` grabs it.
pub fn list_scrollbar(
    list: &ListScroll,
    total: usize,
    hit: Hit,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let track = list.track;
    let Some(thumb) = scrollbar::thumb(track.height, list.position(total)) else { return };
    let hovered = ctx.hovered(hit);
    let style = if hovered { ctx.theme.border_active } else { ctx.theme.border };
    for y in track.y + thumb.start..track.y + thumb.start + thumb.len {
        if let Some(cell) = buf.cell_mut((track.x, y)) {
            cell.set_symbol("┃").set_style(style);
        }
    }
    hits.add(track, hit);
}

/// Fills a row and rounds off its ends over `outside`.
pub fn fill_rounded(buf: &mut Buffer, row: Rect, style: Style, outside: Color) {
    fill_row(buf, row, style);
    round_ends(buf, row, outside);
}

/// Draws a card's rounded frame with a title on its top border, its text
/// starting at column `title_x` so it lines up with the card's content;
/// returns the area of the title.
pub fn card(
    buf: &mut Buffer,
    area: Rect,
    title: &str,
    title_x: u16,
    border: Style,
    title_style: Style,
) -> Rect {
    if area.width < 2 || area.height < 2 {
        return Rect::new(area.x, area.y, 0, 0);
    }
    Block::bordered().border_type(BorderType::Rounded).border_style(border).render(area, buf);
    let x = title_x.saturating_sub(1).max(area.x + 1);
    if title.is_empty() {
        return Rect::new(x, area.y, 0, 1);
    }
    put(buf, x, area.y, &format!(" {title} "), title_style, area.right().saturating_sub(2))
}

/// Draws a card that floats over the screen, e.g. a menu or a dialog, on
/// a raised surface.
pub fn floating_card(
    buf: &mut Buffer,
    area: Rect,
    title: (&str, u16, Style),
    border: Style,
    surface: Style,
) {
    Clear.render(area, buf);
    buf.set_style(area, surface);
    widen(buf, area, surface.bg);
    let (title, title_x, title_style) = title;
    // On the frame, whose color a title without one would take.
    let title_style = Style::new().fg(Color::Reset).patch(title_style);
    card(buf, area, title, title_x, border, title_style);
}

/// Widens the background of a framed card by half a column on each side.
/// A frame line runs through the middle of its cells, so the background
/// reaches half a row beyond it above and below; with this it reaches as
/// far beside it, a column being about half as wide as a row is tall.
pub fn widen(buf: &mut Buffer, card: Rect, background: Option<Color>) {
    let Some(background) = background else { return };
    for y in card.top()..card.bottom() {
        let sides = [(card.x.checked_sub(1), "▐"), (Some(card.right()), "▌")];
        for (x, symbol) in sides {
            let Some(cell) = x.and_then(|x| buf.cell_mut((x, y))) else { continue };
            cell.set_symbol(symbol).set_fg(background);
            cell.modifier = Modifier::empty();
        }
    }
}

/// Draws the frame of a side panel with its heading on the top border,
/// lined up with the panel's content.
pub fn panel_card(buf: &mut Buffer, area: Rect, title: &str, ctx: &ViewContext<'_>) -> Rect {
    let content = crate::geometry::panel_content(area);
    card(buf, area, &title.to_uppercase(), content.x, ctx.theme.border, panel_title(ctx))
}

/// Style of a side panel's title, and of its active tab.
#[must_use]
pub fn panel_title(ctx: &ViewContext<'_>) -> Style {
    ctx.theme.heading.fg(ctx.theme.accent)
}

/// Draws a small tinted label, e.g. "Needs you"; returns its area.
/// The pill's ends are half blocks in its color, so its box reaches half a
/// cell beyond the text on either side.
pub fn pill(buf: &mut Buffer, x: u16, y: u16, text: &str, style: Style, max_x: u16) -> Rect {
    let label = put(buf, x.saturating_add(1), y, text, style, max_x);
    if let Some(color) = style.bg {
        for (cap_x, symbol) in [(x, "▐"), (label.right(), "▌")] {
            if cap_x < max_x
                && let Some(cell) = buf.cell_mut((cap_x, y))
            {
                // Keeps the cell's background: the row the pill sits on.
                cell.set_symbol(symbol).set_fg(color).modifier = Modifier::empty();
            }
        }
    }
    Rect::new(x, y, pill_width(text).min(max_x.saturating_sub(x)), 1)
}

/// Width of a pill with `text`.
#[must_use]
pub fn pill_width(text: &str) -> u16 {
    text_width(text).saturating_add(2)
}

/// What stands for something by its name, three cells wide: a rounded tile
/// of the icon font with its first letter, else the letter on a tint of
/// `color`.
#[must_use]
pub fn letter_tile(name: &str, color: Color, ctx: &ViewContext<'_>) -> (String, Style) {
    let letter = name.chars().next().map_or('?', |c| c.to_ascii_uppercase());
    match ctx.theme.icons.tile(letter) {
        Some(tile) => (format!(" {tile} "), Style::new().fg(color)),
        None => (format!(" {letter} "), ctx.theme.tint(color)),
    }
}

/// Highlights a whole row, e.g. the active or hovered entry of a list.
pub fn fill_row(buf: &mut Buffer, row: Rect, style: Style) {
    buf.set_style(row, style);
}

/// Gives the text of a row drawn on `highlight` the highlight's colour,
/// like the selected file of the diff viewer: status colours and muted
/// details read poorly on the accent. Guides and rounded ends keep theirs.
pub fn lift_text(buf: &mut Buffer, row: Rect, highlight: Style) {
    let Some(fg) = highlight.fg else { return };
    for x in row.x + 1..row.right().saturating_sub(1) {
        let Some(cell) = buf.cell_mut((x, row.y)) else { continue };
        if !matches!(cell.symbol(), " " | "│") {
            cell.set_fg(fg);
        }
    }
}

/// Rounds off a filled row inside a frame: its end cells become half
/// blocks in their fill over `outside`. A cell is about half as wide as it
/// is tall, so the row then keeps the same space to the frame at its sides
/// as to the frame line above it, which sits half a row away.
pub fn round_ends(buf: &mut Buffer, row: Rect, outside: Color) {
    if row.width < 2 {
        return;
    }
    for (x, symbol) in [(row.x, "▐"), (row.right() - 1, "▌")] {
        let Some(cell) = buf.cell_mut((x, row.y)) else { continue };
        if cell.bg == outside {
            continue;
        }
        let fill = cell.bg;
        cell.set_symbol(symbol).set_fg(fill).set_bg(outside);
    }
}

/// Columns between a dialog's buttons.
const DIALOG_BUTTONS_GAP: u16 = 2;

/// A dialog's buttons, right-aligned in the last row of `inner`: what
/// each does, its label, and whether Enter presses it.
pub fn dialog_buttons(
    buttons: &[(Hit, &str, bool)],
    inner: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let row = inner.bottom().saturating_sub(1);
    buttons_ending(buttons, (inner.right(), row), DIALOG_BUTTONS_GAP, buf, ctx, hits);
}

/// Buttons in a row, the last ending at `end`, `gap` columns apart: what
/// each does, its label, and whether it is the one to press. Returns
/// where the first starts.
pub fn buttons_ending(
    buttons: &[(Hit, &str, bool)],
    (end, row): (u16, u16),
    gap: u16,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> u16 {
    let mut x = end;
    for &(hit, label, primary) in buttons.iter().rev() {
        let label = format!(" {label} ");
        x = x.saturating_sub(text_width(&label));
        let style = match (primary, ctx.hovered(hit)) {
            (true, true) => ctx.theme.filled_hover(ctx.theme.accent),
            (true, false) => ctx.theme.selected,
            (false, true) => ctx.theme.hover,
            (false, false) => ctx.theme.button,
        };
        hits.add(put(buf, x, row, &label, style, end), hit);
        x = x.saturating_sub(gap);
    }
    x + gap
}
