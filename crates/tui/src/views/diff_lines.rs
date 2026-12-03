//! The lines of the diff viewer's file: numbered in a gutter, added lines
//! green and removed ones red, the words that changed within them lit up
//! more strongly; long unchanged runs folded; scrolled down and sideways,
//! with the changes marked on the scrollbar and keys to jump between them.

use std::{ops::Range, sync::Arc};

use protocol::{DiffLine, FileDiff, LineKind};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};
use unicode_width::UnicodeWidthChar;

use super::{
    ViewContext,
    diff_rows::{self, Row, Unfold},
    list_scrollbar, put, text_width,
};
use crate::{
    hit::{DiffPane, Hit, HitMap},
    widgets::{ListScroll, scrollbar},
};

/// Rows kept above a change jumped to.
const LEAD: usize = 3;

/// How strongly changed lines are tinted: the text, the gutter beside it,
/// and the words that changed.
const LINE_TINT: f32 = 0.14;
const GUTTER_TINT: f32 = 0.24;
const WORD_TINT: f32 = 0.42;

/// What is shown of one file's diff, and how it is scrolled.
#[derive(Debug, Default)]
pub struct DiffLines {
    pub scroll: ListScroll,
    /// The text scrolled sideways, by columns. Its scrollbar runs across,
    /// so its track is kept turned: `y` and `height` are the columns it
    /// spans.
    pub columns: ListScroll,
    /// Folds opened, by their first line; or every line shown.
    revealed: Vec<Range<usize>>,
    whole: bool,
    /// The diff laid out, and what was worked out from it.
    shown: Option<Arc<FileDiff>>,
    stale: bool,
    rows: Vec<Row>,
    changes: Vec<usize>,
    widest: usize,
    digits: usize,
    /// The change jumped to last, until scrolled by other means.
    current: Option<usize>,
    /// The change to jump to once the diff is there; `usize::MAX` for the
    /// last.
    land: Option<usize>,
    /// The line to keep at the top once laid out again, where no change
    /// was jumped to.
    anchor: Option<usize>,
}

/// Where a jump to the next or previous change went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Jump {
    Done,
    /// There is none further in this file.
    Beyond,
}

impl DiffLines {
    /// For a file just shown: at its first change, or its last.
    pub fn arrive(&mut self, last: bool) {
        *self = Self { land: Some(if last { usize::MAX } else { 0 }), ..Self::default() };
    }

    pub fn total(&self) -> usize {
        self.rows.len()
    }

    pub fn widest(&self) -> usize {
        self.widest
    }

    /// Which change of how many was jumped to last.
    pub fn position(&self) -> Option<(usize, usize)> {
        self.current.map(|current| (current + 1, self.changes.len()))
    }

    /// Scrolls by other means than jumps: the change jumped to is left.
    pub fn scrolled(&mut self) {
        self.current = None;
    }

    pub fn toggle_whole(&mut self) {
        self.whole = !self.whole;
        self.stale = true;
        // The change looked at stays in view, else the line at the top.
        self.land = self.current;
        if self.current.is_none() {
            self.anchor = self.rows.get(self.scroll.offset).map(|row| match *row {
                Row::Line(index) | Row::Fold { first: index, .. } => index,
                Row::Truncated => usize::MAX,
            });
        }
    }

    pub fn is_whole(&self) -> bool {
        self.whole
    }

    /// Opens some or all of the fold from line `first`.
    pub fn unfold(&mut self, first: usize, how: Unfold) {
        let fold = self.rows.iter().find_map(|row| match *row {
            Row::Fold { first: at, count, .. } if at == first => Some(count),
            _ => None,
        });
        if let Some(count) = fold {
            self.revealed.push(diff_rows::unfolding(first, count, how));
            self.stale = true;
        }
    }

    fn go(&mut self, change: usize) {
        let Some(row) = self.changes.get(change) else { return };
        self.current = Some(change);
        self.scroll.offset = row.saturating_sub(LEAD);
    }

    /// Whether the file's diff was not laid out yet: a jump then waits for
    /// it rather than passing on to another file.
    fn pending(&self) -> bool {
        self.shown.is_none()
    }

    pub fn next_change(&mut self) -> Jump {
        if self.pending() {
            return Jump::Done;
        }
        // Where a jump to each change would scroll to, against where it is.
        let at = self.scroll.offset;
        let next = match self.current {
            Some(current) => current + 1,
            None => self
                .changes
                .iter()
                .position(|row| row.saturating_sub(LEAD) >= at)
                .unwrap_or(usize::MAX),
        };
        if next >= self.changes.len() {
            return Jump::Beyond;
        }
        self.go(next);
        Jump::Done
    }

    pub fn previous_change(&mut self) -> Jump {
        if self.pending() {
            return Jump::Done;
        }
        let at = self.scroll.offset;
        let previous = match self.current {
            Some(current) => current.checked_sub(1),
            None => self.changes.iter().rposition(|row| row.saturating_sub(LEAD) < at),
        };
        let Some(previous) = previous else { return Jump::Beyond };
        self.go(previous);
        Jump::Done
    }

    /// Works the rows out again where the diff or the folds changed.
    fn lay_out(&mut self, diff: &Arc<FileDiff>) {
        if !self.stale && self.shown.as_ref().is_some_and(|shown| Arc::ptr_eq(shown, diff)) {
            return;
        }
        let lines = diff_rows::lines(diff);
        self.rows = diff_rows::fold(&lines, diff.truncated, &self.revealed, self.whole);
        self.changes = diff_rows::changes(&self.rows, &lines);
        self.widest = lines.iter().map(|line| expanded_width(&line.text) + 1).max().unwrap_or(0);
        let largest = lines.iter().filter_map(|line| line.new.max(line.old)).max();
        self.digits = largest.map_or(1, |n| n.to_string().len());
        self.shown = Some(Arc::clone(diff));
        self.stale = false;
        // The diff may have come again with fewer changes.
        self.current = self.current.filter(|current| *current < self.changes.len());
        if let Some(anchor) = self.anchor.take() {
            let row = self.rows.iter().position(|row| match *row {
                Row::Line(index) => index >= anchor,
                Row::Fold { first, count, .. } => first + count > anchor,
                Row::Truncated => true,
            });
            self.scroll.offset = row.unwrap_or(0);
        }
        if let Some(land) = self.land.take()
            && !self.changes.is_empty()
        {
            self.go(land.min(self.changes.len() - 1));
        }
    }

    /// Draws the rows of `diff` in `area`, the scrollbar down on the
    /// column right of it and the one across on the row below it.
    pub fn render(
        &mut self,
        diff: &Arc<FileDiff>,
        area: Rect,
        buf: &mut Buffer,
        ctx: &ViewContext<'_>,
        hits: &mut HitMap,
    ) {
        self.lay_out(diff);
        let track = Rect { x: area.right(), width: 1, ..area };
        let first = self.scroll.layout(area.height, track, self.rows.len(), None);
        let lines = diff_rows::lines(diff);
        // A gutter with both numbers, then a marker column.
        let gutter = u16::try_from(self.digits * 2 + 3).unwrap_or(9);
        let text_x = area.x + gutter + 2;
        let visible = area.right().saturating_sub(text_x);
        let across = Rect::new(area.bottom(), text_x, 1, visible);
        let skip = self.columns.layout(visible, across, self.widest, None);
        let current = self.current_rows(&lines);
        for (at, (y, row)) in (area.y..area.bottom()).zip(self.rows.iter().skip(first)).enumerate()
        {
            let line = Rect::new(area.x, y, area.width, 1);
            match *row {
                Row::Line(index) => {
                    draw_line(lines[index], (self.digits, gutter), skip, line, buf, ctx);
                    // A bar beside the change jumped to.
                    if current.contains(&(first + at)) {
                        put(buf, line.x, y, "▌", Style::new().fg(ctx.theme.accent), line.right());
                    }
                }
                Row::Fold { first, count, scope } => {
                    let scope = scope.map(|at| lines[at].text.as_str());
                    let fold = Fold { first, count, scope, total: lines.len() };
                    draw_fold(&fold, gutter, line, buf, ctx, hits);
                }
                Row::Truncated => {
                    let text = "… too long to show the rest";
                    put(buf, line.x + 1, y, text, ctx.theme.muted, line.right());
                }
            }
        }
        let total = self.rows.len();
        list_scrollbar(&self.scroll, total, Hit::DiffScrollbar(DiffPane::Lines), buf, ctx, hits);
        self.mark_changes(&lines, buf, ctx);
        self.sideways_scrollbar(buf, ctx, hits);
    }

    /// The rows of the change jumped to.
    fn current_rows(&self, lines: &[&DiffLine]) -> std::ops::Range<usize> {
        let Some(start) = self.current.and_then(|current| self.changes.get(current).copied())
        else {
            return 0..0;
        };
        let changed =
            |row: &Row| matches!(row, Row::Line(index) if lines[*index].kind != LineKind::Context);
        let len = self.rows[start..].iter().take_while(|row| changed(row)).count();
        start..start + len
    }

    /// Marks where the changes are on the scrollbar, so that they show in
    /// a long file: green for added lines, red for removed, the accent
    /// colour where both fall on one cell.
    fn mark_changes(&self, lines: &[&DiffLine], buf: &mut Buffer, ctx: &ViewContext<'_>) {
        let track = self.scroll.track;
        let total = self.rows.len();
        let position = self.scroll.position(total);
        // Only while there is a scrollbar; otherwise all is in view.
        let Some(thumb) = scrollbar::thumb(track.height, position) else { return };
        // A file changed throughout, e.g. added or deleted, would mark the
        // whole track, which tells nothing.
        if lines.iter().all(|line| line.kind != LineKind::Context) {
            return;
        }
        let height = usize::from(track.height);
        let mut marks: Vec<(bool, bool)> = vec![(false, false); height];
        for (at, row) in self.rows.iter().enumerate() {
            let Row::Line(index) = row else { continue };
            let cell = (at * height / total).min(height - 1);
            match lines[*index].kind {
                LineKind::Added => marks[cell].0 = true,
                LineKind::Removed => marks[cell].1 = true,
                LineKind::Context => {}
            }
        }
        for (offset, mark) in (0..track.height).zip(marks) {
            let color = match mark {
                (true, true) => ctx.theme.accent,
                (true, false) => ctx.theme.busy,
                (false, true) => ctx.theme.danger,
                (false, false) => continue,
            };
            // A tick across the track, or across the thumb.
            let symbol = if thumb.contains(offset) { "╋" } else { "━" };
            buf[(track.x, track.y + offset)].set_symbol(symbol).set_fg(color);
        }
    }

    /// The scrollbar of the text, on the line below it, while some lines
    /// are too wide to show whole.
    fn sideways_scrollbar(&self, buf: &mut Buffer, ctx: &ViewContext<'_>, hits: &mut HitMap) {
        let turned = self.columns.track;
        let position = self.columns.position(self.widest);
        let Some(thumb) = scrollbar::thumb(turned.height, position) else { return };
        let track = Rect::new(turned.y, turned.x, turned.height, 1);
        let hit = Hit::DiffScrollbar(DiffPane::Columns);
        let style = if ctx.hovered(hit) { ctx.theme.border_active } else { ctx.theme.border };
        for x in track.x + thumb.start..track.x + thumb.start + thumb.len {
            buf[(x, track.y)].set_symbol("━").set_style(style);
        }
        hits.add(track, hit);
    }
}

/// Width of a line's text with its tabs as four spaces.
fn expanded_width(text: &str) -> usize {
    usize::from(text_width(&text.replace('\t', "    ")))
}

/// `text` without its first `skip` columns; a wide char cut in half
/// becomes a space.
fn skip_columns(text: &str, skip: usize) -> String {
    let mut column = 0;
    let mut out = String::new();
    for c in text.chars() {
        let width = UnicodeWidthChar::width(c).unwrap_or(0);
        if column >= skip {
            out.push(c);
        } else if column + width > skip {
            out.extend(std::iter::repeat_n(' ', column + width - skip));
        }
        column += width;
    }
    out
}

/// A fold to draw: `count` unchanged lines from `first`, of `total`, in
/// the code `scope` heads.
struct Fold<'a> {
    first: usize,
    count: usize,
    scope: Option<&'a str>,
    total: usize,
}

/// Draws a fold, tinted like a link, with buttons in the gutter as on
/// GitHub: ↓ shows more lines below the code above, ↑ more above the code
/// below, ↕ (or a click elsewhere on the row) all of them.
fn draw_fold(
    fold: &Fold<'_>,
    gutter: u16,
    row: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let all = Hit::DiffFold(fold.first, Unfold::All);
    let row_style = if ctx.hovered(all) {
        ctx.theme.wash(ctx.theme.accent, 0.22)
    } else {
        ctx.theme.wash(ctx.theme.accent, 0.10)
    };
    buf.set_style(row, row_style);
    hits.add(row, all);
    let gutter_area = Rect { width: gutter.min(row.width), ..row };
    buf.set_style(gutter_area, ctx.theme.wash(ctx.theme.accent, 0.18));
    let (down, up) = diff_rows::steps(fold.first, fold.count, fold.total);
    let mut buttons = Vec::new();
    if down {
        buttons.push(("↓", Unfold::Down));
    }
    if up {
        buttons.push(("↑", Unfold::Up));
    }
    if buttons.is_empty() {
        buttons.push(("↕", Unfold::All));
    }
    let mut x = row.x;
    for (icon, how) in buttons {
        let hit = Hit::DiffFold(fold.first, how);
        let button = Rect::new(x, row.y, 3.min(row.right().saturating_sub(x)), 1);
        let style = if ctx.hovered(hit) {
            ctx.theme.highlight
        } else {
            Style::new().fg(ctx.theme.accent).add_modifier(Modifier::BOLD)
        };
        buf.set_style(button, style);
        put(buf, x + 1, row.y, icon, style, row.right());
        hits.add(button, hit);
        x += 3;
    }
    let text_x = row.x + gutter + 2;
    let label = format!("{} unchanged lines", fold.count);
    let style = Style::new().fg(ctx.theme.accent);
    let drawn = put(buf, text_x, row.y, &label, style, row.right());
    if let Some(scope) = fold.scope {
        let scope = format!("·  {}", scope.trim());
        put(buf, drawn.right() + 2, row.y, &scope, ctx.theme.muted, row.right());
    }
}

/// Draws a line of the diff: its numbers in a gutter of `gutter` columns,
/// wide enough for `digits` each, a marker, then its text without the
/// first `skip` columns.
fn draw_line(
    line: &DiffLine,
    (digits, gutter): (usize, u16),
    skip: usize,
    row: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    let color = match line.kind {
        LineKind::Added => Some(ctx.theme.busy),
        LineKind::Removed => Some(ctx.theme.danger),
        LineKind::Context => None,
    };
    let gutter_area = Rect { width: gutter.min(row.width), ..row };
    match color {
        Some(color) => {
            buf.set_style(row, ctx.theme.wash(color, LINE_TINT));
            buf.set_style(gutter_area, ctx.theme.wash(color, GUTTER_TINT));
        }
        None => buf.set_style(gutter_area, ctx.theme.group),
    }
    let number = |n: Option<u32>| n.map_or_else(|| " ".repeat(digits), |n| format!("{n:>digits$}"));
    let numbers = format!("{} {}", number(line.old), number(line.new));
    let number_style = color.map_or(ctx.theme.muted, |color| Style::new().fg(color));
    put(buf, row.x + 1, row.y, &numbers, number_style, row.right());
    let marker = match line.kind {
        LineKind::Added => "+",
        LineKind::Removed => "-",
        LineKind::Context => " ",
    };
    let marker_style = number_style.add_modifier(Modifier::BOLD);
    put(buf, row.x + gutter, row.y, marker, marker_style, row.right());
    let text_x = row.x + gutter + 2;
    let text = skip_columns(&line.text.replace('\t', "    "), skip);
    put(buf, text_x, row.y, &text, Style::new(), row.right());
    if let Some(color) = color {
        emphasize(line, skip, text_x, row, buf, ctx.theme.strong_wash(color, WORD_TINT));
    }
}

/// Lights up the words that changed within `line`, drawn from `text_x`
/// without its first `skip` columns.
fn emphasize(line: &DiffLine, skip: usize, text_x: u16, row: Rect, buf: &mut Buffer, style: Style) {
    let column = |byte: u32| {
        let byte = usize::try_from(byte).unwrap_or(usize::MAX).min(line.text.len());
        line.text.get(..byte).map_or(0, expanded_width)
    };
    for &(start, end) in &line.changed {
        let (start, end) = (column(start).saturating_sub(skip), column(end).saturating_sub(skip));
        let to_x = |column: usize| {
            text_x.saturating_add(u16::try_from(column).unwrap_or(u16::MAX)).min(row.right())
        };
        let (from, to) = (to_x(start), to_x(end));
        if from < to {
            buf.set_style(Rect::new(from, row.y, to - from, 1), style);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A diff of `lines` lines, changed at the lines given.
    fn diff(lines: u32, changed: &[u32]) -> Arc<FileDiff> {
        let lines = (1..=lines)
            .map(|n| DiffLine {
                kind: if changed.contains(&n) { LineKind::Added } else { LineKind::Context },
                old: None,
                new: Some(n),
                text: format!("line {n}"),
                changed: Vec::new(),
            })
            .collect();
        let hunk = protocol::Hunk { old_start: 1, new_start: 1, context: String::new(), lines };
        Arc::new(FileDiff { hunks: vec![hunk], ..FileDiff::default() })
    }

    #[test]
    fn jumps_wait_for_the_diff_and_find_changes_at_the_top() {
        let mut lines = DiffLines::default();
        lines.arrive(false);
        // Not there yet: the jump waits rather than leaving the file.
        assert_eq!(lines.next_change(), Jump::Done);
        lines.lay_out(&diff(40, &[1, 30]));
        assert_eq!(lines.position(), Some((1, 2)));
        // Scrolled back to the top by hand, the first change is next.
        lines.scrolled();
        lines.scroll.offset = 0;
        assert_eq!(lines.next_change(), Jump::Done);
        assert_eq!(lines.position(), Some((1, 2)));
        assert_eq!(lines.next_change(), Jump::Done);
        assert_eq!(lines.position(), Some((2, 2)));
    }

    #[test]
    fn a_diff_with_fewer_changes_coming_again_does_not_go_out_of_range() {
        let mut lines = DiffLines::default();
        lines.arrive(true);
        lines.lay_out(&diff(60, &[5, 20, 40]));
        assert_eq!(lines.position(), Some((3, 3)));
        lines.lay_out(&diff(60, &[5]));
        assert_eq!(lines.position(), None);
        assert_eq!(lines.previous_change(), Jump::Done);
        assert_eq!(lines.position(), Some((1, 1)));
    }

    #[test]
    fn columns_are_skipped_by_width() {
        assert_eq!(skip_columns("ab界cd", 3), " cd");
        assert_eq!(skip_columns("abc", 1), "bc");
    }
}
