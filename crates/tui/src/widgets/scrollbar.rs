//! Scrollbar geometry: where the thumb is, and which history row a thumb
//! position stands for.

use screen::ScrollPosition;

/// The thumb within a track, in rows from the top of the track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Thumb {
    pub start: u16,
    pub len: u16,
}

impl Thumb {
    #[must_use]
    pub fn contains(self, row: u16) -> bool {
        (self.start..self.start + self.len).contains(&row)
    }
}

/// The thumb for a track of `track` rows; `None` when there is nothing to scroll.
#[must_use]
pub fn thumb(track: u16, position: ScrollPosition) -> Option<Thumb> {
    if track == 0 || !position.scrollable() {
        return None;
    }
    let len = scale(u64::from(track), position.visible, position.total).clamp(1, track);
    let travel = track - len;
    let max_offset = position.total - position.visible;
    let start = scale(position.offset.min(max_offset), u64::from(travel), max_offset);
    Some(Thumb { start, len })
}

/// The history row to show when the thumb's top is at `top` (may be out of range).
#[must_use]
pub fn offset_at(track: u16, position: ScrollPosition, top: i32) -> u64 {
    let Some(thumb) = thumb(track, position) else { return 0 };
    let travel = track - thumb.len;
    if travel == 0 {
        return 0;
    }
    let top = u64::try_from(top.clamp(0, i32::from(travel))).unwrap_or(0);
    let max_offset = position.total - position.visible;
    (top * max_offset + u64::from(travel) / 2) / u64::from(travel)
}

/// `value * numerator / denominator`, rounded, as rows.
fn scale(value: u64, numerator: u64, denominator: u64) -> u16 {
    let scaled = (value * numerator + denominator / 2) / denominator.max(1);
    u16::try_from(scaled).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn position(total: u64, offset: u64) -> ScrollPosition {
        ScrollPosition { total, offset, visible: 10 }
    }

    #[test]
    fn thumb_shows_size_and_position() {
        assert_eq!(thumb(10, position(10, 0)), None);
        assert_eq!(thumb(10, position(100, 90)), Some(Thumb { start: 9, len: 1 }));
        assert_eq!(thumb(10, position(20, 0)), Some(Thumb { start: 0, len: 5 }));
        assert_eq!(thumb(10, position(20, 10)), Some(Thumb { start: 5, len: 5 }));
    }

    #[test]
    fn thumb_positions_map_back_to_rows() {
        let at = position(20, 0);
        assert_eq!(offset_at(10, at, 0), 0);
        assert_eq!(offset_at(10, at, 5), 10);
        assert_eq!(offset_at(10, at, 99), 10);
        assert_eq!(offset_at(10, at, -3), 0);
    }
}
