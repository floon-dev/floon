//! Context menus: a list of entries.

use ratatui::{
    buffer::Buffer,
    layout::{Margin, Position, Rect},
    style::Style,
};

use super::{ViewContext, floating_card, put, round_ends, text_width};
use crate::{
    actions::{Action, MenuEntry},
    hit::{Hit, HitMap},
};

/// An open context menu.
#[derive(Debug, Clone, PartialEq)]
pub struct Menu {
    /// Where it was opened (top-left corner if space allows).
    pub at: Position,
    pub entries: Vec<MenuEntry>,
    /// Item highlighted by the keyboard.
    pub selected: Option<usize>,
}

impl Menu {
    #[must_use]
    pub fn new(at: Position, entries: Vec<MenuEntry>) -> Self {
        Self { at, entries, selected: None }
    }

    /// Whether every project, tab and pane the menu acts on still exists.
    #[must_use]
    pub fn is_valid(&self, workspace: &model::Workspace) -> bool {
        self.entries
            .iter()
            .filter_map(|entry| entry.action.target())
            .all(|target| workspace.contains(target))
    }

    /// What choosing item `index` does.
    #[must_use]
    pub fn action(&self, index: usize) -> Option<Action> {
        self.entries.get(index).map(|entry| entry.action.clone())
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
    pub fn navigate(&mut self, hover: Option<Hit>, delta: isize) {
        self.selected = self.lit(hover);
        self.move_selection(delta);
    }

    /// Area of the menu, kept inside `screen`.
    #[must_use]
    pub fn area(&self, screen: Rect) -> Rect {
        let entries = &self.entries;
        let width = entries.iter().map(entry_width).max().unwrap_or(0);
        let dividers = entries.iter().skip(1).filter(|entry| entry.divided).count();
        let (width, height) = (usize::from(width) + 4, entries.len() + dividers + 2);
        let width = u16::try_from(width).unwrap_or(u16::MAX).min(screen.width);
        let height = u16::try_from(height).unwrap_or(u16::MAX).min(screen.height);
        let x = self.at.x.min(screen.right().saturating_sub(width));
        let y = self.at.y.min(screen.bottom().saturating_sub(height));
        Rect::new(x, y, width, height)
    }

    /// Moves the keyboard highlight by `delta` items, wrapping around.
    pub fn move_selection(&mut self, delta: isize) {
        let len = self.entries.len().cast_signed();
        if len == 0 {
            return;
        }
        let current = self.selected.map_or(if delta > 0 { -1 } else { len }, usize::cast_signed);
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
    let title = ("", area.x, ctx.theme.heading);
    floating_card(buf, area, title, ctx.theme.float_border, ctx.theme.surface);
    hits.add(area, Hit::Overlay);
    render_entries(menu, &menu.entries, area.inner(Margin::new(1, 1)), buf, ctx, hits);
}

fn highlighted(menu: &Menu, index: usize, ctx: &ViewContext<'_>) -> bool {
    menu.lit(ctx.hover) == Some(index)
}

/// Columns an entry needs: its label, and its shortcut after a gap.
fn entry_width(entry: &MenuEntry) -> u16 {
    let shortcut = entry.shortcut.as_deref().map_or(0, |key| text_width(key) + SHORTCUT_GAP);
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
        if let Some(key) = &entry.shortcut {
            let x = row.right().saturating_sub(text_width(key) + 1);
            let quiet = if highlighted(menu, index, ctx) { style } else { ctx.theme.muted };
            put(buf, x, row.y, key, quiet, row.right());
        }
        round_ends(buf, row, ctx.theme.surface_color());
        hits.add(row, Hit::MenuItem(index));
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
}
