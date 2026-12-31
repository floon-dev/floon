//! Scrolling of a list in a panel, such as the file tree: the first row
//! shown, how many fit, keeping the selected row in view, and the track
//! of its scrollbar.

use std::ops::Range;

use ratatui::layout::Rect;
use screen::ScrollPosition;

use super::scrollbar;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ListScroll {
    /// First row shown.
    pub offset: usize,
    /// Rows shown at once in the last frame, for paging.
    page: usize,
    /// Whether the selection moved and is to be scrolled into view.
    reveal: bool,
    /// Where the scrollbar was drawn in the last frame.
    pub track: Rect,
}

impl ListScroll {
    /// Rows shown at once in the last frame; at least one.
    #[must_use]
    pub fn page(&self) -> usize {
        self.page.max(1)
    }

    /// Scrolls the selected row into view in the next frame.
    pub fn reveal(&mut self) {
        self.reveal = true;
    }

    /// Back to the top.
    pub fn reset(&mut self) {
        self.offset = 0;
    }

    /// How far a list of `total` rows is scrolled, for its scrollbar.
    #[must_use]
    pub fn position(&self, total: usize) -> ScrollPosition {
        let as_rows = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
        ScrollPosition {
            total: as_rows(total),
            offset: as_rows(self.offset),
            visible: as_rows(self.page),
        }
    }

    /// Scrolls so that the thumb starts `top` rows into its track.
    pub fn thumb_to(&mut self, top: i32, total: usize) {
        let offset = scrollbar::offset_at(self.track.height, self.position(total), top);
        self.offset = usize::try_from(offset).unwrap_or(usize::MAX);
    }

    /// A press on the scrollbar at screen row `row`: grabs the thumb where
    /// pressed, or jumps it there by its middle. Returns how far below the
    /// thumb's top it is held, for dragging; `None` without a thumb.
    pub fn grab(&mut self, row: u16, total: usize) -> Option<u16> {
        let thumb = scrollbar::thumb(self.track.height, self.position(total))?;
        let at = row.saturating_sub(self.track.y);
        let grab = if thumb.contains(at) { at - thumb.start } else { thumb.len / 2 };
        self.drag(row, grab, total);
        Some(grab)
    }

    /// Drags the thumb, held `grab` rows below its top, to screen row `row`.
    pub fn drag(&mut self, row: u16, grab: u16, total: usize) {
        let top = i32::from(row) - i32::from(self.track.y) - i32::from(grab);
        self.thumb_to(top, total);
    }

    /// Scrolls by `delta` rows; the next frame keeps it in range.
    pub fn by(&mut self, delta: isize) {
        self.offset = self.offset.saturating_add_signed(delta);
    }

    /// As [`ListScroll::layout`], for a selection of several rows: all of
    /// them come into view where there is the room, else the first.
    pub fn layout_lines(
        &mut self,
        rows: u16,
        track: Rect,
        total: usize,
        selected: Option<Range<usize>>,
    ) -> usize {
        let reveal = self.reveal;
        let last = selected.as_ref().map(|lines| lines.end.saturating_sub(1));
        let first = self.layout(rows, track, total, last);
        if !reveal {
            return first;
        }
        self.reveal = true;
        self.layout(rows, track, total, selected.map(|lines| lines.start))
    }

    /// Brings these rows of `total` into view, in the frame last laid out.
    pub fn bring(&mut self, rows: Range<usize>, total: usize) {
        self.reveal();
        let page = u16::try_from(self.page).unwrap_or(u16::MAX);
        self.layout_lines(page, self.track, total, Some(rows));
    }

    /// Lays the list out for a frame of `rows` rows with its scrollbar in
    /// `track`: keeps `selected` in view where it moved, and the offset in
    /// range. Returns the first row to draw.
    pub fn layout(
        &mut self,
        rows: u16,
        track: Rect,
        total: usize,
        selected: Option<usize>,
    ) -> usize {
        let height = usize::from(rows);
        self.page = height;
        self.track = track;
        if std::mem::take(&mut self.reveal)
            && let Some(index) = selected
        {
            if index < self.offset {
                self.offset = index;
            } else if index >= self.offset + height {
                self.offset = index + 1 - height;
            }
        }
        self.offset = self.offset.min(total.saturating_sub(height));
        self.offset
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_selection_in_view_and_the_offset_in_range() {
        let mut list = ListScroll::default();
        let track = Rect::new(0, 0, 1, 5);
        assert_eq!(list.layout(5, track, 20, Some(0)), 0);
        list.reveal();
        assert_eq!(list.layout(5, track, 20, Some(9)), 5);
        list.by(100);
        assert_eq!(list.layout(5, track, 20, Some(9)), 15);
        list.thumb_to(0, 20);
        assert_eq!(list.offset, 0);
        assert_eq!(list.page(), 5);
    }
}
