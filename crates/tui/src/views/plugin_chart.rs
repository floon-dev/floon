//! The numbers a plugin shows: figures beside each other, and charts.
//!
//! ```text
//! ■ Agents  ■ You
//!         3h 10m
//!   ▂▂▂    ▆▆▆            Claude   ━━━━━━━━━━━━━━━  5h 10m
//!   ███    ███    ▃▃▃     Codex    ━━━━╸            1h 30m
//!   ███    ███    ███
//!  Mon 14 Tue 15 Wed 16
//! ```
//!
//! Colors follow the series, in a fixed order, so that one keeps its own
//! whatever else shows. Texts keep the colors of texts.

use std::ops::Range;

use protocol::{PluginFigure, PluginPoint};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};

use super::{Align, Row, ViewContext, put, text_width, truncate};

/// Lines of a chart's columns, and the steps in each: a block is drawn in
/// eighths.
pub(super) const PLOT: u16 = 7;
const STEPS: u16 = 8;
/// Widest a column gets with the gap after it, and without.
const MOST_SLOT: u16 = 12;
const MOST_COLUMN: u16 = 6;
/// Columns between a bar and the texts beside it, and between figures.
const GAP: u16 = 2;
/// A figure's narrowest and widest tile.
const TILE: Range<u16> = 14..28;
/// The fewest columns a bar is drawn in.
const MIN_BAR: u16 = 4;

/// How many figures stand beside each other in `width`.
pub(super) fn tiles(figures: &[PluginFigure], width: u16) -> u16 {
    let widest = |figure: &PluginFigure| {
        let detail = figure.detail.as_deref().map_or(0, text_width);
        text_width(&figure.title).max(text_width(&figure.value)).max(detail)
    };
    let needs = figures.iter().map(widest).max().unwrap_or(0).saturating_add(2);
    let needs = needs.clamp(TILE.start, TILE.end).min(width.max(1));
    let beside = ((width + GAP) / (needs + GAP)).max(1);
    let count = u16::try_from(figures.len()).unwrap_or(u16::MAX).max(1);
    // As many in each line: none stands alone in the last.
    count.div_ceil(count.div_ceil(beside))
}

/// The columns of tile `at` of `beside` in `width`. Together they fill it,
/// unless each is as wide as one gets.
fn tile(at: u16, beside: u16, width: u16) -> Range<u16> {
    let all = (width + GAP).min(beside * (TILE.end + GAP));
    let start = |at: u16| all * at / beside;
    start(at)..start(at + 1).saturating_sub(GAP)
}

/// Draws line `line` of figures, with room for `beside` next to each other:
/// what they are, how much and more about it.
pub(super) fn figures(
    figures: &[PluginFigure],
    line: u8,
    beside: u16,
    row: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    for (figure, at) in figures.iter().zip(0..) {
        let columns = tile(at, beside, row.width);
        let width = columns.end - columns.start;
        figure_line(figure, line, Rect { x: row.x + columns.start, width, ..row }, buf, ctx);
    }
}

fn figure_line(
    figure: &PluginFigure,
    line: u8,
    tile: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    buf.set_style(tile, ctx.theme.group);
    let (text, style) = match line {
        0 => (figure.title.as_str(), ctx.theme.muted),
        1 => (figure.value.as_str(), Style::new().add_modifier(Modifier::BOLD)),
        _ => (figure.detail.as_deref().unwrap_or_default(), ctx.theme.muted),
    };
    let text = truncate(text, usize::from(tile.width.saturating_sub(2)));
    put(buf, tile.x + 1, tile.y, &text, style, tile.right());
}

/// Where the names of a chart's series go in `width`: those of each line.
pub(super) fn legend(series: &[String], width: u16) -> Vec<Range<usize>> {
    // One says nothing the chart's heading does not.
    if series.len() < 2 {
        return Vec::new();
    }
    let mut lines = Vec::new();
    let (mut start, mut x) = (0, 0);
    for (at, name) in series.iter().enumerate() {
        let needs = GAP + text_width(name) + GAP;
        if at > start && x + needs > width {
            lines.push(start..at);
            (start, x) = (at, 0);
        }
        x += needs;
    }
    lines.push(start..series.len());
    lines
}

pub(super) fn legend_line(
    series: &[String],
    names: Range<usize>,
    row: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    let mut x = row.x + 1;
    for at in names {
        let sign = put(buf, x, row.y, "■", Style::new().fg(ctx.theme.series(at)), row.right());
        let name = put(buf, sign.right() + 1, row.y, &series[at], ctx.theme.muted, row.right());
        x = name.right() + GAP;
    }
}

/// The columns of a chart over time.
pub(super) struct Columns<'a> {
    points: &'a [PluginPoint],
    /// The place of the first of them among all.
    first: usize,
    /// Columns from one to the next, and those it is wide.
    slot: u16,
    width: u16,
    highest: f64,
}

impl<'a> Columns<'a> {
    pub(super) fn new(points: &'a [PluginPoint], width: u16) -> Self {
        // The latest, where not all have room.
        let first = points.len().saturating_sub(usize::from(width / 2).max(1));
        let points = &points[first..];
        let count = u16::try_from(points.len()).unwrap_or(u16::MAX).max(1);
        let slot = (width / count).clamp(2, MOST_SLOT);
        let highest = points.iter().map(total).fold(0.0, f64::max);
        Self { points, first, slot, width: (slot * 2 / 3).clamp(1, MOST_COLUMN), highest }
    }

    /// The columns with their places among all points, and where they start.
    fn each(&self, x: u16) -> impl DoubleEndedIterator<Item = (usize, &'a PluginPoint, u16)> {
        let (first, slot) = (self.first, self.slot);
        let starts = (0..self.points.len())
            .map(move |at| x + slot.saturating_mul(u16::try_from(at).unwrap_or(u16::MAX)));
        let starts: Vec<u16> = starts.collect();
        self.points
            .iter()
            .enumerate()
            .zip(starts)
            .map(move |((at, point), x)| (first + at, point, x))
    }

    /// The area of each point in `row`, with its place among all.
    pub(super) fn areas(&self, row: Rect) -> Vec<(usize, Rect)> {
        let area = |(at, _, x)| (at, Rect { x, width: self.slot, ..row }.intersection(row));
        self.each(row.x).map(area).collect()
    }

    /// Says how much the highest is, above it.
    pub(super) fn draw_highest(&self, row: Rect, buf: &mut Buffer, ctx: &ViewContext<'_>) {
        if self.highest <= 0.0 {
            return;
        }
        // The latest of those as high.
        let highest = self.each(row.x).rev().find(|(_, point, _)| total(point) >= self.highest);
        if let Some((_, PluginPoint { detail: Some(detail), .. }, x)) = highest {
            put(
                buf,
                self.centered(detail, x, row),
                row.y,
                detail,
                ctx.theme.secondary,
                row.right(),
            );
        }
    }

    /// Where `text` starts to stand in the middle of the column at `x`.
    fn centered(&self, text: &str, x: u16, row: Rect) -> u16 {
        let (width, middle) = (text_width(text), x + self.width / 2);
        let last = row.right().saturating_sub(width);
        middle.saturating_sub(width / 2).clamp(row.x, last.max(row.x))
    }

    /// Draws the line `line` of the columns, counted from the top.
    pub(super) fn draw(&self, line: u16, row: Rect, buf: &mut Buffer, ctx: &ViewContext<'_>) {
        let bottom = (PLOT - 1 - line) * STEPS;
        for (_, point, x) in self.each(row.x) {
            let ends = ends(point, self.highest, PLOT * STEPS);
            let (symbol, style) = match cell(&ends, bottom) {
                Some((symbol, series, above)) => {
                    let style = Style::new().fg(ctx.theme.series(series));
                    (symbol, above.map_or(style, |above| style.bg(ctx.theme.series(above))))
                }
                // Where one would stand.
                None if bottom == 0 => ("▁", ctx.theme.border),
                None => continue,
            };
            put(buf, x, row.y, &symbol.repeat(self.width.into()), style, row.right());
        }
    }

    /// Names the columns, as many as have room.
    pub(super) fn draw_titles(&self, row: Rect, buf: &mut Buffer, ctx: &ViewContext<'_>) {
        let widest = self.points.iter().map(|point| text_width(&point.title)).max().unwrap_or(0);
        let every = usize::from((widest + 1).div_ceil(self.slot)).max(1);
        let mut end = row.right() + 1;
        for (_, point, x) in self.each(row.x).rev().step_by(every) {
            let start = self.centered(&point.title, x, row);
            if start + text_width(&point.title) < end {
                put(buf, start, row.y, &point.title, ctx.theme.muted, end - 1);
                end = start;
            }
        }
    }
}

fn total(point: &PluginPoint) -> f64 {
    point.values.iter().sum()
}

/// Where the part of each series ends, in `steps` for the `highest`.
fn ends(point: &PluginPoint, highest: f64, steps: u16) -> Vec<u16> {
    let mut sum = 0.0;
    let end = |value: &f64| {
        sum += value;
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
        let end = (sum / highest * f64::from(steps)).round().clamp(0.0, f64::from(steps)) as u16;
        end
    };
    let mut ends: Vec<u16> = point.values.iter().map(end).collect();
    // A little is not nothing.
    if total(point) > 0.0 && ends.last() == Some(&0) {
        let most = (0..ends.len()).max_by(|a, b| point.values[*a].total_cmp(&point.values[*b]));
        ends[most.unwrap_or(0)..].fill(1);
    }
    ends
}

/// The cell of a column whose first step is `bottom`: its symbol, the
/// series that has it, and the one above in the same cell. A cell has two
/// colors only: at a column's end, the larger part has all of it.
fn cell(ends: &[u16], bottom: u16) -> Option<(&'static str, usize, Option<usize>)> {
    const BLOCKS: [&str; 8] = ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
    let top = bottom + STEPS;
    let end = ends.last().copied().filter(|end| *end > bottom)?;
    // How much of the cell each series has.
    let parts = ends.iter().enumerate().map(|(at, end)| {
        let start = if at == 0 { 0 } else { ends[at - 1] };
        (at, (*end).min(top).saturating_sub(start.max(bottom)))
    });
    let mut parts: Vec<(usize, u16)> = parts.filter(|(_, steps)| *steps > 0).collect();
    parts.sort_by_key(|(_, steps)| std::cmp::Reverse(*steps));
    let largest = parts.first()?.0;
    if end < top || parts.len() == 1 {
        let steps = end.min(top) - bottom;
        return Some((BLOCKS[usize::from(steps) - 1], largest, None));
    }
    let (below, above) = (largest.min(parts[1].0), largest.max(parts[1].0));
    let steps = ends[below].min(top) - bottom;
    Some((BLOCKS[usize::from(steps.clamp(1, STEPS)) - 1], below, Some(above)))
}

/// Draws a point as a bar, between its title and how much it is.
pub(super) fn bar(
    points: &[PluginPoint],
    at: usize,
    row: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    let Some(point) = points.get(at) else { return };
    let right = row.right().saturating_sub(1);
    let widest = |text: fn(&PluginPoint) -> &str| {
        points.iter().map(|point| text_width(text(point))).max().unwrap_or(0)
    };
    let details = widest(|point| point.detail.as_deref().unwrap_or_default());
    let titles = widest(|point| &point.title).min(row.width * 2 / 5);
    let mut text = Row::new(row, row.x + 1, right).min_label(0);
    if let Some(detail) = &point.detail {
        text.column(buf, details, detail, ctx.theme.secondary, Align::Right);
    }
    let x = row.x + 1 + titles + GAP;
    let room = right.saturating_sub(x + if details > 0 { details + GAP } else { 0 });
    if room < MIN_BAR {
        text.label(buf, &point.title, Style::new());
        return;
    }
    let title = truncate(&point.title, usize::from(titles));
    put(buf, row.x + 1, row.y, &title, Style::new(), right);
    let highest = points.iter().map(total).fold(0.0, f64::max);
    // In halves of a cell: a bar may end in the middle of one.
    let ends = ends(point, highest, room * 2);
    let mut from = 0;
    for (series, end) in ends.iter().enumerate() {
        let last = series + 1 == ends.len() || ends[series..].iter().all(|other| other == end);
        let to = if last { end / 2 } else { end.div_ceil(2) };
        let style = Style::new().fg(ctx.theme.series(series));
        if to > from {
            put(buf, x + from, row.y, &"━".repeat((to - from).into()), style, x + to);
            from = to;
        }
        if last {
            if end % 2 == 1 && *end / 2 >= from {
                put(buf, x + from, row.y, "╸", style, right);
            }
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(values: &[f64]) -> PluginPoint {
        PluginPoint { values: values.to_vec(), ..PluginPoint::default() }
    }

    fn figure(value: &str) -> PluginFigure {
        PluginFigure { title: "Agents".into(), value: value.into(), detail: None }
    }

    #[test]
    fn a_column_is_as_high_as_its_parts() {
        let column = ends(&point(&[2.0, 1.0]), 6.0, 24);
        assert_eq!(column, [8, 12]);
        assert_eq!(cell(&column, 0), Some(("█", 0, None)));
        assert_eq!(cell(&column, 8), Some(("▄", 1, None)));
        assert_eq!(cell(&column, 16), None);
        // Two in one cell; at the end, the larger one has it.
        assert_eq!(cell(&[3, 9], 0), Some(("▃", 0, Some(1))));
        assert_eq!(cell(&[3, 5], 0), Some(("▅", 0, None)));
        assert_eq!(cell(&[2, 3, 9], 0), Some(("▂", 0, Some(2))));
    }

    #[test]
    fn a_little_shows_and_nothing_does_not() {
        assert_eq!(ends(&point(&[0.0, 0.001]), 100.0, 56), [0, 1]);
        assert_eq!(ends(&point(&[0.0, 0.0]), 100.0, 56), [0, 0]);
        assert_eq!(ends(&point(&[0.0]), 0.0, 56), [0]);
    }

    #[test]
    fn the_latest_columns_stay_where_not_all_have_room() {
        let points = vec![point(&[1.0]); 40];
        let columns = Columns::new(&points, 20);
        assert_eq!((columns.first, columns.slot, columns.width), (30, 2, 1));
        let columns = Columns::new(&points[..7], 120);
        assert_eq!((columns.first, columns.slot, columns.width), (0, 12, 6));
    }

    #[test]
    fn figures_break_where_they_have_no_room() {
        let four = vec![figure("6h 40m"); 4];
        assert_eq!([118, 62, 48, 32, 10].map(|width| tiles(&four, width)), [4, 4, 2, 2, 1]);
    }

    #[test]
    fn figures_end_where_the_width_does() {
        let all = |beside, width| (0..beside).map(|at| tile(at, beside, width)).collect::<Vec<_>>();
        assert_eq!(all(4, 62), [0..14, 16..30, 32..46, 48..62]);
        assert_eq!(all(4, 112), [0..26, 28..55, 57..83, 85..112]);
        assert_eq!(all(2, 49), [0..23, 25..49]);
        assert_eq!(all(1, 10), std::slice::from_ref(&(0..10)));
        // No wider than one gets.
        assert_eq!(all(2, 200), [0..28, 30..58]);
    }

    #[test]
    fn a_legend_needs_two_names() {
        let names = |count: usize| vec!["Agents".to_owned(); count];
        assert_eq!(legend(&names(1), 80).len(), 0);
        assert_eq!(legend(&names(3), 80), std::slice::from_ref(&(0..3)));
        assert_eq!(legend(&names(3), 21), [0..2, 2..3]);
    }
}
