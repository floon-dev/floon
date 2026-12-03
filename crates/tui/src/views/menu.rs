//! Context menus: a list of entries, or a grid of color swatches.

use model::{ProjectColor, ProjectId, Target};
use protocol::Command;
use ratatui::{
    buffer::Buffer,
    layout::{Margin, Position, Rect},
    style::{Modifier, Style},
};

use super::{ViewContext, floating_card, put, round_ends, text_width};
use crate::{
    actions::{Action, MenuEntry},
    hit::{Hit, HitMap},
};

/// Swatches per row of the color grid.
const SWATCH_COLUMNS: usize = 8;
/// A swatch and the gap after it.
const SWATCH_SLOT: u16 = 4;
/// Cells a swatch is wide.
const SWATCH_WIDTH_CELLS: usize = 3;
/// Columns and rows between the picker's frame and its content: a frame
/// line runs through the middle of its cell, and a row is about as tall as
/// two columns are wide, so this leaves the same space on every side.
const PICKER_PAD: (u16, u16) = (4, 2);

/// What a menu offers.
#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    Entries(Vec<MenuEntry>),
    /// Colors for a project; `current` is checked.
    Colors {
        project: ProjectId,
        current: ProjectColor,
    },
}

/// An open context menu.
#[derive(Debug, Clone, PartialEq)]
pub struct Menu {
    /// Where it was opened (top-left corner if space allows).
    pub at: Position,
    pub content: Content,
    /// Item highlighted by the keyboard.
    pub selected: Option<usize>,
}

impl Menu {
    #[must_use]
    pub fn new(at: Position, entries: Vec<MenuEntry>) -> Self {
        Self { at, content: Content::Entries(entries), selected: None }
    }

    #[must_use]
    pub fn colors(at: Position, project: ProjectId, current: ProjectColor) -> Self {
        Self { at, content: Content::Colors { project, current }, selected: None }
    }

    /// Whether every project, tab and pane the menu acts on still exists.
    #[must_use]
    pub fn is_valid(&self, workspace: &model::Workspace) -> bool {
        match &self.content {
            Content::Entries(entries) => entries
                .iter()
                .filter_map(|entry| entry.action.target())
                .all(|target| workspace.contains(target)),
            Content::Colors { project, .. } => workspace.contains(Target::Project(*project)),
        }
    }

    fn len(&self) -> usize {
        match &self.content {
            Content::Entries(entries) => entries.len(),
            Content::Colors { .. } => ProjectColor::ALL.len(),
        }
    }

    /// Where keyboard navigation starts: the current color of a grid.
    fn start(&self) -> Option<usize> {
        match self.content {
            Content::Entries(_) => None,
            Content::Colors { current, .. } => ProjectColor::ALL.iter().position(|&c| c == current),
        }
    }

    /// Items per row: a list has one, the color grid several.
    fn columns(&self) -> usize {
        match self.content {
            Content::Entries(_) => 1,
            Content::Colors { .. } => SWATCH_COLUMNS,
        }
    }

    /// What choosing item `index` does.
    #[must_use]
    pub fn action(&self, index: usize) -> Option<Action> {
        match &self.content {
            Content::Entries(entries) => entries.get(index).map(|entry| entry.action.clone()),
            Content::Colors { project, .. } => ProjectColor::ALL.get(index).map(|&color| {
                Action::Command(Command::SetProjectColor { project: *project, color })
            }),
        }
    }

    /// The item that is lit, and that Enter chooses: the one under the
    /// pointer, else the keyboard's. Never two at once.
    #[must_use]
    pub fn lit(&self, hover: Option<Hit>) -> Option<usize> {
        match hover {
            Some(Hit::MenuItem(index)) => Some(index),
            _ => self.selected,
        }
    }

    /// Moves the keyboard highlight from the lit item.
    pub fn navigate(&mut self, hover: Option<Hit>, vertical: bool, delta: isize) {
        self.selected = self.lit(hover);
        if vertical {
            self.move_vertically(delta);
        } else {
            self.move_selection(delta);
        }
    }

    /// Area of the menu, kept inside `screen`.
    #[must_use]
    pub fn area(&self, screen: Rect) -> Rect {
        let (width, height) = match &self.content {
            Content::Entries(entries) => {
                let width = entries.iter().map(entry_width).max().unwrap_or(0);
                let dividers = entries.iter().skip(1).filter(|entry| entry.divided).count();
                (usize::from(width) + 4, entries.len() + dividers + 2)
            }
            // Rows of swatches with a blank row after each, then the name
            // of the color; padding around it all.
            Content::Colors { .. } => {
                let rows = ProjectColor::ALL.len().div_ceil(SWATCH_COLUMNS);
                let swatches = SWATCH_COLUMNS * usize::from(SWATCH_SLOT) - 1;
                let (pad_x, pad_y) = (usize::from(PICKER_PAD.0), usize::from(PICKER_PAD.1));
                (swatches + 2 * pad_x, rows * 2 + 1 + 2 * pad_y)
            }
        };
        let width = u16::try_from(width).unwrap_or(u16::MAX).min(screen.width);
        let height = u16::try_from(height).unwrap_or(u16::MAX).min(screen.height);
        let x = self.at.x.min(screen.right().saturating_sub(width));
        let y = self.at.y.min(screen.bottom().saturating_sub(height));
        Rect::new(x, y, width, height)
    }

    /// Moves the keyboard highlight up or down a row, wrapping around.
    pub fn move_vertically(&mut self, rows: isize) {
        self.move_selection(rows * self.columns().cast_signed());
    }

    /// Moves the keyboard highlight by `delta` items, wrapping around.
    pub fn move_selection(&mut self, delta: isize) {
        let len = self.len().cast_signed();
        if len == 0 {
            return;
        }
        let current = self
            .selected
            .or_else(|| self.start())
            .map_or(if delta > 0 { -1 } else { len }, usize::cast_signed);
        self.selected = Some((current + delta).rem_euclid(len).cast_unsigned());
    }
}

pub fn render(
    menu: &Menu,
    screen: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    hits.add(screen, Hit::Backdrop);
    let area = menu.area(screen);
    let (title, title_x) = match menu.content {
        Content::Colors { .. } => ("COLOR", area.x + PICKER_PAD.0),
        Content::Entries(_) => ("", area.x),
    };
    let title = (title, title_x, ctx.theme.heading);
    floating_card(buf, area, title, ctx.theme.float_border, ctx.theme.surface);
    hits.add(area, Hit::Overlay);

    match &menu.content {
        Content::Entries(entries) => {
            render_entries(menu, entries, area.inner(Margin::new(1, 1)), buf, ctx, hits);
        }
        Content::Colors { current, .. } => {
            let content = area.inner(Margin::new(PICKER_PAD.0, PICKER_PAD.1));
            render_colors(menu, *current, content, buf, ctx, hits);
        }
    }
}

fn highlighted(menu: &Menu, index: usize, ctx: &ViewContext<'_>) -> bool {
    menu.lit(ctx.hover) == Some(index)
}

/// Columns an entry needs: its label, and its shortcut after a gap.
fn entry_width(entry: &MenuEntry) -> u16 {
    let shortcut = entry.shortcut.map_or(0, |key| text_width(key) + SHORTCUT_GAP);
    text_width(&entry.label) + shortcut
}

/// Columns at least between a label and its shortcut.
const SHORTCUT_GAP: u16 = 3;

fn render_entries(
    menu: &Menu,
    entries: &[MenuEntry],
    inner: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let mut y = inner.y;
    for (index, entry) in entries.iter().enumerate() {
        if entry.divided && index > 0 {
            let line = "─".repeat(usize::from(inner.width.saturating_sub(2)));
            put(buf, inner.x + 1, y, &line, ctx.theme.border, inner.right());
            y += 1;
        }
        if y >= inner.bottom() {
            break;
        }
        let row = Rect::new(inner.x, y, inner.width, 1);
        y += 1;
        let style = match (highlighted(menu, index, ctx), entry.danger) {
            (true, true) => ctx.theme.tint(ctx.theme.danger),
            (true, false) => ctx.theme.highlight,
            (false, true) => Style::new().fg(ctx.theme.danger),
            (false, false) => Style::new(),
        };
        buf.set_style(row, style);
        put(buf, row.x + 1, row.y, &entry.label, style, row.right());
        if let Some(key) = entry.shortcut {
            let x = row.right().saturating_sub(text_width(key) + 1);
            let quiet = if highlighted(menu, index, ctx) { style } else { ctx.theme.muted };
            put(buf, x, row.y, key, quiet, row.right());
        }
        round_ends(buf, row, ctx.theme.surface_color());
        hits.add(row, Hit::MenuItem(index));
    }
}

/// Swatches in rows. The current color carries a check mark; the
/// highlighted swatch lifts: half-blocks in its color grow it by half a row
/// above and below. Its name shows at the bottom.
fn render_colors(
    menu: &Menu,
    current: ProjectColor,
    content: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let right = content.right();
    let mut shown = current;
    for (index, &color) in ProjectColor::ALL.iter().enumerate() {
        let (row, column) = (index / SWATCH_COLUMNS, index % SWATCH_COLUMNS);
        let x = content.x + u16::try_from(column).unwrap_or(0) * SWATCH_SLOT;
        let y = content.y + u16::try_from(row * 2).unwrap_or(0);
        if y >= content.bottom() {
            break;
        }
        let paint = ctx.theme.project_color(color);
        let mark = if color == current { " ✓ " } else { "   " };
        let fill = Style::new().bg(paint).fg(ctx.theme.ink()).add_modifier(Modifier::BOLD);
        put(buf, x, y, mark, fill, right);
        if highlighted(menu, index, ctx) {
            shown = color;
            let grow = Style::new().fg(paint);
            let edge = SWATCH_WIDTH_CELLS;
            put(buf, x, y - 1, &"▄".repeat(edge), grow, right);
            put(buf, x, y + 1, &"▀".repeat(edge), grow, right);
        }
        // The gap after a swatch belongs to it, so the grid has no dead spots.
        hits.add(Rect::new(x, y, SWATCH_SLOT, 1).intersection(content), Hit::MenuItem(index));
    }

    // The color's dot and name; "✓ current" on the right.
    let y = content.bottom().saturating_sub(1);
    let dot = put(buf, content.x, y, "●", Style::new().fg(ctx.theme.project_color(shown)), right);
    put(buf, dot.right() + 1, y, shown.name(), Style::new().add_modifier(Modifier::BOLD), right);
    if shown == current {
        let hint = "✓ current";
        let x = right.saturating_sub(text_width(hint));
        put(buf, x, y, hint, ctx.theme.muted, right);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu(at: Position) -> Menu {
        let entry = MenuEntry::new("Rename…", Action::Quit);
        Menu::new(at, vec![entry.clone(), entry])
    }

    #[test]
    fn stays_inside_the_screen() {
        let screen = Rect::new(0, 0, 40, 10);
        let area = menu(Position::new(39, 9)).area(screen);
        assert_eq!(area, Rect::new(29, 6, 11, 4));
    }

    #[test]
    fn keyboard_selection_wraps() {
        let mut menu = menu(Position::ORIGIN);
        menu.move_selection(1);
        assert_eq!(menu.selected, Some(0));
        menu.move_selection(-1);
        assert_eq!(menu.selected, Some(1));
    }

    #[test]
    fn color_grid_moves_by_rows_and_picks_colors() {
        let project = ProjectId::new();
        let mut menu = Menu::colors(Position::ORIGIN, project, ProjectColor::Amber);
        assert_eq!(menu.selected, None);
        // Navigation starts from the current color.
        menu.move_vertically(1);
        assert_eq!(menu.selected, Some(2 + SWATCH_COLUMNS));
        // The pointer's item wins over the keyboard's.
        assert_eq!(menu.lit(Some(Hit::MenuItem(0))), Some(0));
        assert_eq!(
            menu.lit(None).and_then(|index| menu.action(index)),
            Some(Action::Command(Command::SetProjectColor {
                project,
                color: ProjectColor::ALL[2 + SWATCH_COLUMNS],
            }))
        );
    }
}
