//! Text selection inside a pane, made with the mouse.

use model::PaneId;
use screen::Screen;

/// A selection between two cells of a pane, in reading order once normalized.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    pub pane: PaneId,
    /// Where the drag started.
    pub anchor: (u16, u16),
    /// Where the mouse is now.
    pub head: (u16, u16),
}

impl Selection {
    #[must_use]
    pub fn new(pane: PaneId, at: (u16, u16)) -> Self {
        Self { pane, anchor: at, head: at }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    fn ordered(&self) -> ((u16, u16), (u16, u16)) {
        let key = |(x, y): (u16, u16)| (y, x);
        if key(self.anchor) <= key(self.head) {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }

    /// Whether a cell lies inside the selection (lines in between are full).
    #[must_use]
    pub fn contains(&self, x: u16, y: u16) -> bool {
        let ((sx, sy), (ex, ey)) = self.ordered();
        if y < sy || y > ey {
            return false;
        }
        (y > sy || x >= sx) && (y < ey || x <= ex)
    }

    #[must_use]
    pub fn text(&self, screen: &Screen) -> String {
        screen.text_between(self.anchor, self.head)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contains_follows_reading_order() {
        let selection = Selection { pane: PaneId::new(), anchor: (5, 2), head: (3, 1) };
        assert!(selection.contains(3, 1));
        assert!(selection.contains(79, 1));
        assert!(selection.contains(0, 2));
        assert!(selection.contains(5, 2));
        assert!(!selection.contains(6, 2));
        assert!(!selection.contains(2, 1));
    }
}
