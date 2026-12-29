//! What a heading of a plugin's view names, where that opens and closes: a
//! line with its name, which becomes the top of a frame once it is open. Lines
//! within part it further.
//!
//! ```text
//! › DEC 26 ───────── 2 prompts · $2.73
//!
//! ╭─ DEC 27 ──────── 3 prompts · $4.10 ╮
//! │  18:25 ─────────────────────────── │
//! │  Shorter checkout            $0.60 │
//! │  20:35 ─────────────────────────── │
//! │  Nicer buttons               $3.50 │
//! ╰────────────────────────────────────╯
//! ```

use ratatui::{buffer::Buffer, layout::Rect, style::Style};

use super::put;

/// Columns of the frame at each side.
pub(super) const FRAME: u16 = 1;

/// The room within the frame.
pub(super) fn inside(row: Rect) -> Rect {
    Rect { x: row.x + FRAME, width: row.width.saturating_sub(2 * FRAME), ..row }
}

/// The corners beside the name.
pub(super) fn top(row: Rect, style: Style, buf: &mut Buffer) {
    ends(row, ("╭", "╮"), style, buf);
}

pub(super) fn sides(row: Rect, style: Style, buf: &mut Buffer) {
    ends(row, ("│", "│"), style, buf);
}

pub(super) fn bottom(row: Rect, style: Style, buf: &mut Buffer) {
    ends(row, ("╰", "╯"), style, buf);
    let inside = inside(row);
    line(inside.x, inside.right(), row.y, style, buf);
}

fn ends(row: Rect, (left, right): (&str, &str), style: Style, buf: &mut Buffer) {
    if row.width >= 2 * FRAME {
        put(buf, row.x, row.y, left, style, row.right());
        put(buf, row.right() - FRAME, row.y, right, style, row.right());
    }
}

/// A line from the column `x` up to `end`.
pub(super) fn line(x: u16, end: u16, y: u16, style: Style, buf: &mut Buffer) {
    put(buf, x, y, &"─".repeat(end.saturating_sub(x).into()), style, end);
}
