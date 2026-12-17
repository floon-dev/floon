//! Joining box-drawing lines: where a divider meets a frame or another
//! divider, the cell becomes the matching junction (`├`, `┬`, `┼`, …).

use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::Style,
};

/// Directions a box-drawing symbol connects to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arms(u8);

impl Arms {
    pub const UP: Self = Self(1);
    pub const DOWN: Self = Self(2);
    pub const LEFT: Self = Self(4);
    pub const RIGHT: Self = Self(8);

    const TABLE: [(u8, &'static str); 11] = [
        (1 | 2, "│"),
        (4 | 8, "─"),
        (1 | 2 | 8, "├"),
        (1 | 2 | 4, "┤"),
        (4 | 8 | 2, "┬"),
        (4 | 8 | 1, "┴"),
        (1 | 2 | 4 | 8, "┼"),
        (2 | 8, "╭"),
        (2 | 4, "╮"),
        (1 | 8, "╰"),
        (1 | 4, "╯"),
    ];

    /// The arms of a line symbol; `None` for any other cell.
    #[must_use]
    pub fn of(symbol: &str) -> Option<Self> {
        Self::TABLE.iter().find(|(_, s)| *s == symbol).map(|(arms, _)| Self(*arms))
    }

    /// These arms without `other`'s.
    #[must_use]
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// The line symbol with these arms, if there is one.
    #[must_use]
    pub fn symbol(self) -> Option<&'static str> {
        Self::TABLE.iter().find(|(arms, _)| *arms == self.0).map(|(_, s)| *s)
    }
}

/// Adds an arm to the line symbol at `position`, e.g. `│` + right → `├`.
/// Cells without a line symbol are left alone.
pub fn connect(buf: &mut Buffer, position: Position, arm: Arms) {
    if !buf.area.contains(position) {
        return;
    }
    let cell = &mut buf[position];
    if let Some(joined) = Arms::of(cell.symbol()).and_then(|arms| Arms(arms.0 | arm.0).symbol()) {
        cell.set_symbol(joined);
    }
}

/// Draws a line from `from` to `to` (inclusive), across or down, e.g. a
/// divider within a card's frame, joined to the lines it meets or crosses.
pub fn rule(buf: &mut Buffer, from: Position, to: Position, style: Style) {
    let across = from.y == to.y;
    let (symbol, arms) =
        if across { ("─", [Arms::LEFT, Arms::RIGHT]) } else { ("│", [Arms::UP, Arms::DOWN]) };
    let cells: Vec<Position> = if across {
        (from.x + 1..to.x).map(|x| Position::new(x, from.y)).collect()
    } else {
        (from.y + 1..to.y).map(|y| Position::new(from.x, y)).collect()
    };
    for at in cells {
        if !buf.area.contains(at) {
            continue;
        }
        if is_line(buf[at].symbol()) {
            for arm in arms {
                connect(buf, at, arm);
            }
        } else {
            buf[at].set_symbol(symbol).set_style(style);
        }
    }
    connect(buf, from, arms[1]);
    connect(buf, to, arms[0]);
}

/// Whether `symbol` is drawn with box-drawing lines only.
#[must_use]
pub fn is_line(symbol: &str) -> bool {
    !symbol.is_empty() && symbol.chars().all(|c| ('\u{2500}'..='\u{257F}').contains(&c))
}

/// Styles the lines within `area`, e.g. to light up a frame; other cells
/// are left alone.
pub fn tint(buf: &mut Buffer, area: Rect, style: Style) {
    for position in area.intersection(buf.area).positions() {
        let cell = &mut buf[position];
        if is_line(cell.symbol()) {
            cell.set_style(style);
        }
    }
}

#[cfg(test)]
mod tests {
    use ratatui::layout::Rect;

    use super::*;

    #[test]
    fn lines_become_junctions() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 3, 1));
        buf[(0, 0)].set_symbol("│");
        buf[(1, 0)].set_symbol("─");
        buf[(2, 0)].set_symbol("x");
        connect(&mut buf, Position::new(0, 0), Arms::RIGHT);
        connect(&mut buf, Position::new(1, 0), Arms::DOWN);
        connect(&mut buf, Position::new(2, 0), Arms::DOWN);
        assert_eq!(buf[(0, 0)].symbol(), "├");
        assert_eq!(buf[(1, 0)].symbol(), "┬");
        assert_eq!(buf[(2, 0)].symbol(), "x");
        connect(&mut buf, Position::new(1, 0), Arms::UP);
        assert_eq!(buf[(1, 0)].symbol(), "┼");
    }
}
