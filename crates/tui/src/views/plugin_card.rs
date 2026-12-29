//! A row of a plugin's list that opens as a card: which rows belong to it,
//! and the ground it stands on.
//!
//! ```text
//!   Shorter checkout                 $0.60
//! ┃ Add discount codes to the page, and
//! ┃ show which one was used
//! ┃
//! ┃ ✓ Discount codes
//! ┃
//! ┃ 14:31 · 9 min                    $2.10
//!   Nicer buttons                    $0.40
//! ```

use std::ops::Range;

use protocol::PluginRow;
use ratatui::{buffer::Buffer, layout::Rect, style::Style};

use super::{ViewContext, draw::fill_row, put, text_width, wrap};

/// What joins the parts of a title or a detail.
const JOINT: &str = " · ";

/// The most lines of its text that show at first: enough to know it again.
pub(super) const MOST_LINES: usize = 6;
/// So many more show, too, rather than only what shows them.
pub(super) const SPARE: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Card {
    /// Its lines among all.
    pub lines: Range<usize>,
    /// What choosing it is.
    pub stop: usize,
}

/// Whether `row` is a card now.
pub(super) fn is_open(row: &PluginRow) -> bool {
    row.card && row.expanded != Some(false)
}

/// `rows` one by one, but a card with all that belong to it.
pub(super) fn groups(rows: &[PluginRow]) -> Vec<Range<usize>> {
    let mut groups = Vec::new();
    let mut at = 0;
    while let Some(row) = rows.get(at) {
        let within = |next: &&PluginRow| is_open(row) && next.level > row.level;
        let end = at + 1 + rows[at + 1..].iter().take_while(within).count();
        groups.push(at..end);
        at = end;
    }
    groups
}

/// Whether `row`, in a card, is no more than its title: there is nothing to
/// choose, so all of it shows, on as many lines as it takes.
pub(super) fn only_tells(row: &PluginRow) -> bool {
    row.action.is_none()
        && row.actions.is_empty()
        && row.status.is_none()
        && row.detail.is_none()
        && row.amount.is_none()
        && row.output.is_none()
        && row.expanded.is_none()
}

/// `title` in lines of `room` columns, rather broken between its parts, which
/// a ` · ` joins, than in one.
pub(super) fn told(title: &str, room: u16) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for part in title.split(JOINT) {
        match lines.last_mut() {
            Some(line) if text_width(line) + text_width(JOINT) + text_width(part) <= room => {
                line.push_str(JOINT);
                line.push_str(part);
            }
            _ => lines.extend(wrap(part, room.into())),
        }
    }
    lines
}

/// The ground on one of a card's lines, from the column `x` up to the end of
/// `inner`: a bar as beside the prompts in a terminal, and the background
/// `style`.
pub(super) fn ground(x: u16, inner: Rect, style: Style, buf: &mut Buffer, ctx: &ViewContext<'_>) {
    let filled = Rect { x: x + 1, width: inner.right().saturating_sub(x + 1), ..inner };
    fill_row(buf, filled, style);
    put(buf, x, inner.y, "┃", Style::new().fg(ctx.theme.accent), inner.right());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_told_breaks_between_its_parts() {
        let tokens = "opus-5-6 · 12k new · 1.0M reread · 4k out";
        assert_eq!(told(tokens, 41), [tokens]);
        assert_eq!(told(tokens, 32), ["opus-5-6 · 12k new · 1.0M reread", "4k out"]);
        assert_eq!(told(tokens, 21), ["opus-5-6 · 12k new", "1.0M reread · 4k out"]);
        assert_eq!(told("Not in the terminal", 12), ["Not in the", "terminal"]);
    }

    #[test]
    fn a_card_holds_the_rows_below_it() {
        let row = |level, card| PluginRow { level, card, ..PluginRow::default() };
        let closed = PluginRow { expanded: Some(false), ..row(0, true) };
        let rows = [
            row(0, false),
            row(1, false),
            row(0, true),
            row(1, false),
            row(2, false),
            closed,
            row(1, false),
        ];
        assert_eq!(groups(&rows), [0..1, 1..2, 2..5, 5..6, 6..7]);
    }
}
