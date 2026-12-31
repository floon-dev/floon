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
    /// What it is about and does not cover: it opens below that, else above,
    /// else beside.
    pub about: Option<Rect>,
    /// What it is for, above its entries, if that is not clear.
    pub title: Option<String>,
    pub entries: Vec<MenuEntry>,
    /// Item highlighted by the keyboard.
    pub selected: Option<usize>,
}

impl Menu {
    #[must_use]
    pub fn new(at: Position, entries: Vec<MenuEntry>) -> Self {
        Self { at, about: None, title: None, entries, selected: None }
    }

    /// One about what is in `about`, opened at `at` in there, with its first
    /// entry selected.
    #[must_use]
    pub fn about(about: Rect, at: Position, title: String, entries: Vec<MenuEntry>) -> Self {
        let (about, title, selected) = (Some(about), Some(title), Some(0));
        Self { about, title, selected, ..Self::new(at, entries) }
    }

    /// How high it is, with its frame.
    fn rows(&self) -> u16 {
        let dividers = self.entries.iter().skip(1).filter(|entry| entry.divided).count();
        let rows = self.entries.len() + dividers + usize::from(self.title.is_some()) + 2;
        u16::try_from(rows).unwrap_or(u16::MAX)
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
        let title = self.title.as_deref().map_or(0, text_width);
        let width = entries.iter().map(entry_width).max().unwrap_or(0).max(title);
        let width = width.saturating_add(4).min(screen.width);
        let height = self.rows().min(screen.height);
        let (mut x, mut y) = (self.at.x, self.at.y);
        if let Some(about) = self.about {
            // Within its columns, where it fits.
            x = x.min(about.right().saturating_sub(width)).max(about.x);
            if about.bottom() + height <= screen.bottom() {
                y = about.bottom();
            } else if screen.y + height <= about.y {
                y = about.y - height;
            } else if screen.x + width <= about.x {
                x = about.x - width;
            } else if about.right() + width <= screen.right() {
                x = about.right();
            }
        }
        let x = x.min(screen.right().saturating_sub(width));
        let y = y.min(screen.bottom().saturating_sub(height));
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
    if let Some(title) = &menu.title {
        put(buf, inner.x + 1, y, title, ctx.theme.muted, inner.right());
        y += 1;
    }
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
    fn does_not_cover_what_it_is_about() {
        let screen = Rect::new(0, 0, 60, 20);
        let place = |about: Rect, at: (u16, u16)| {
            let entries = menu(Position::ORIGIN).entries;
            let area = Menu::about(about, at.into(), "To".into(), entries).area(screen);
            assert!(!area.intersects(about), "{area} over {about}");
            (area.x, area.y)
        };
        assert_eq!(place(Rect::new(30, 4, 30, 3), (35, 5)), (35, 7), "below");
        assert_eq!(place(Rect::new(20, 4, 30, 3), (48, 5)), (39, 7), "within its columns");
        assert_eq!(place(Rect::new(30, 15, 30, 1), (35, 15)), (35, 16 - 6), "above");
        assert_eq!(place(Rect::new(30, 1, 30, 18), (35, 9)), (19, 9), "to its left");
        assert_eq!(place(Rect::new(0, 1, 30, 18), (5, 19)), (30, 15), "to its right");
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
