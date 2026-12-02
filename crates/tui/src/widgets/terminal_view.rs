//! Draws a terminal [`Screen`] snapshot.

use ratatui::{
    buffer::{Buffer, CellDiffOption},
    layout::{Position, Rect},
    style::{Color, Modifier, Style},
    widgets::Widget,
};
use screen::{Attrs, CellWidth, Screen};

/// Renders a screen snapshot cell by cell. Character widths come from the
/// emulator, not from ratatui, so wide characters line up with the program's
/// idea of the grid.
#[derive(Debug, Clone, Copy)]
pub struct TerminalView<'a> {
    screen: &'a Screen,
}

impl<'a> TerminalView<'a> {
    #[must_use]
    pub fn new(screen: &'a Screen) -> Self {
        Self { screen }
    }

    /// Cursor position inside `area`, if visible.
    #[must_use]
    pub fn cursor_position(self, area: Rect) -> Option<Position> {
        let cursor = self.screen.cursor()?;
        (cursor.x < area.width && cursor.y < area.height)
            .then(|| Position::new(area.x + cursor.x, area.y + cursor.y))
    }
}

impl Widget for TerminalView<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        for (row, y) in self.screen.rows().zip(area.top()..area.bottom()) {
            for (cell, x) in row.iter().zip(area.left()..area.right()) {
                let target = &mut buf[(x, y)];
                if cell.width == CellWidth::Spacer {
                    // Covered by the preceding wide character.
                    target.set_diff_option(CellDiffOption::Skip);
                    continue;
                }
                target.set_diff_option(CellDiffOption::None);
                target.set_symbol(if cell.symbol.is_empty() { " " } else { &cell.symbol });
                target.set_style(
                    Style::new()
                        .fg(color(cell.fg))
                        .bg(color(cell.bg))
                        .add_modifier(modifier(cell.attrs)),
                );
            }
        }
    }
}

fn color(color: screen::Color) -> Color {
    match color {
        screen::Color::Default => Color::Reset,
        screen::Color::Indexed(index) => Color::Indexed(index),
        screen::Color::Rgb(r, g, b) => Color::Rgb(r, g, b),
    }
}

fn modifier(attrs: Attrs) -> Modifier {
    const MAPPING: [(Attrs, Modifier); 8] = [
        (Attrs::BOLD, Modifier::BOLD),
        (Attrs::FAINT, Modifier::DIM),
        (Attrs::ITALIC, Modifier::ITALIC),
        (Attrs::UNDERLINE, Modifier::UNDERLINED),
        (Attrs::BLINK, Modifier::SLOW_BLINK),
        (Attrs::INVERSE, Modifier::REVERSED),
        (Attrs::INVISIBLE, Modifier::HIDDEN),
        (Attrs::STRIKETHROUGH, Modifier::CROSSED_OUT),
    ];
    MAPPING
        .iter()
        .filter(|(attr, _)| attrs.contains(*attr))
        .fold(Modifier::empty(), |acc, (_, modifier)| acc | *modifier)
}

#[cfg(test)]
mod tests {
    use screen::{Cell, GridSize, ScreenInfo};

    use super::*;

    fn cell(symbol: &str, width: CellWidth) -> Cell {
        Cell { symbol: symbol.into(), width, ..Cell::default() }
    }

    #[test]
    fn wide_characters_skip_their_spacer() {
        let screen = Screen::new(
            GridSize::new(3, 1),
            vec![
                cell("界", CellWidth::Wide),
                cell("", CellWidth::Spacer),
                cell("a", CellWidth::Narrow),
            ],
            None,
            ScreenInfo::default(),
        );
        let area = Rect::new(0, 0, 3, 1);
        let mut buf = Buffer::empty(area);
        TerminalView::new(&screen).render(area, &mut buf);

        assert_eq!(buf[(0, 0)].symbol(), "界");
        assert_eq!(buf[(1, 0)].diff_option, CellDiffOption::Skip);
        assert_eq!(buf[(2, 0)].symbol(), "a");
    }

    #[test]
    fn attributes_map_to_modifiers() {
        assert_eq!(modifier(Attrs::BOLD | Attrs::INVERSE), Modifier::BOLD | Modifier::REVERSED);
    }
}
