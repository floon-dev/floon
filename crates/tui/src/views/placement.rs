//! Where a dialog sits once dragged by its title: moved from its usual,
//! centred place, and kept on the screen.

use ratatui::layout::Rect;

/// How far a dialog was moved from its usual place, in cells.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Offset {
    pub x: i32,
    pub y: i32,
}

impl Offset {
    /// `area`, the dialog's usual place, moved by the offset but kept on
    /// `screen`, with a column free on either side for its widened edge.
    #[must_use]
    pub fn place(self, area: Rect, screen: Rect) -> Rect {
        let shift = |start: u16, len: u16, low: u16, room: u16, by: i32| {
            let low = i32::from(low);
            let high = (low + i32::from(room) - i32::from(len)).max(low);
            u16::try_from((i32::from(start) + by).clamp(low, high)).unwrap_or(start)
        };
        let x = shift(area.x, area.width, screen.x + 1, screen.width.saturating_sub(2), self.x);
        let y = shift(area.y, area.height, screen.y, screen.height, self.y);
        Rect { x, y, ..area }
    }

    /// The offset moved by `(x, y)` cells, as far as `screen` lets the
    /// dialog at `area` go, so that dragging back starts at once.
    #[must_use]
    pub fn moved(self, (x, y): (i32, i32), area: Rect, screen: Rect) -> Self {
        let placed = Self { x: self.x + x, y: self.y + y }.place(area, screen);
        Self {
            x: i32::from(placed.x) - i32::from(area.x),
            y: i32::from(placed.y) - i32::from(area.y),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialogs_move_but_stay_on_screen() {
        let screen = Rect::new(0, 0, 100, 40);
        let area = Rect::new(30, 10, 40, 20);
        let moved = Offset::default().moved((10, -5), area, screen);
        assert_eq!(moved.place(area, screen), Rect::new(40, 5, 40, 20));
        // Far past the edge stops at it, and moving back starts at once.
        let far = moved.moved((500, 500), area, screen);
        assert_eq!(far.place(area, screen), Rect::new(59, 20, 40, 20));
        assert_eq!(far.moved((-1, 0), area, screen).place(area, screen).x, 58);
    }
}
