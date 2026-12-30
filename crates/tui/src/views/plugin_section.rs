//! What a heading of a plugin's view names, where that opens and closes: a
//! line with its name, which becomes the top of a frame once it is open. Names
//! within part it further, without a line of their own.
//!
//! ```text
//! › Yesterday ────── 2 prompts · $2.73
//!
//! ╭ Today ────────── 3 prompts · $4.10 ╮
//! │ 18:25                              │
//! │ Shorter checkout             $0.60 │
//! │ 20:35                              │
//! │ Nicer buttons                $3.50 │
//! ╰────────────────────────────────────╯
//! ```

use ratatui::{buffer::Buffer, layout::Rect, style::Style};

use super::put;

/// Columns beside the frame, which keep it apart from that of the panel.
const MARGIN: u16 = 1;
/// Columns that it takes at each side of what is in it.
pub(super) const AROUND: u16 = MARGIN + 1;

/// The room within the frame.
pub(super) fn inside(row: Rect) -> Rect {
    inset(row, AROUND)
}

/// The column of the line at its left.
pub(super) fn left(row: Rect) -> u16 {
    row.x + MARGIN
}

fn inset(row: Rect, by: u16) -> Rect {
    Rect { x: row.x + by, width: row.width.saturating_sub(2 * by), ..row }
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
    let row = inset(row, MARGIN);
    if row.width >= 2 {
        put(buf, row.x, row.y, left, style, row.right());
        put(buf, row.right() - 1, row.y, right, style, row.right());
    }
}

/// A line from the column `x` up to `end`.
pub(super) fn line(x: u16, end: u16, y: u16, style: Style, buf: &mut Buffer) {
    put(buf, x, y, &"─".repeat(end.saturating_sub(x).into()), style, end);
}
