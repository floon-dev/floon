//! The rows a diff shows: diffs come with the whole file, and long runs of
//! unchanged lines fold into one row, "⋯ 124 unchanged lines · mod tests",
//! that opens a step at a time from either end, or whole. The changes are
//! found here too, to jump between them.

use std::ops::Range;

use protocol::{DiffLine, FileDiff, LineKind};

pub use crate::hit::Unfold;

/// Unchanged lines kept around each change.
const CONTEXT: usize = 3;

/// Fewer unchanged lines than this stay unfolded: a row that hides one or
/// two lines saves nothing.
const MIN_FOLD: usize = 4;

/// Lines a fold opens by from one end.
pub const STEP: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    /// The line at an index of the diff's lines.
    Line(usize),
    /// `count` unchanged lines folded, from the one at index `first`;
    /// `scope` is the line that heads the code they end in, e.g. a
    /// function's, as git names hunks.
    Fold { first: usize, count: usize, scope: Option<usize> },
    /// The diff was too long: the rest is left out.
    Truncated,
}

/// Which ways the fold of `count` lines from `first`, of `total` lines,
/// opens in steps, as (down, up): not past the start or end of the file,
/// and not when a step would open most of it anyway.
#[must_use]
pub fn steps(first: usize, count: usize, total: usize) -> (bool, bool) {
    if count <= STEP + MIN_FOLD {
        return (false, false);
    }
    (first > 0, first + count < total)
}

/// The lines that opening a fold shows.
#[must_use]
pub fn unfolding(first: usize, count: usize, how: Unfold) -> Range<usize> {
    let end = first + count;
    let step = if count <= STEP + MIN_FOLD { count } else { STEP };
    match how {
        Unfold::Down => first..first + step,
        Unfold::Up => end - step..end,
        Unfold::All => first..end,
    }
}

/// The lines of `diff`, in order.
pub fn lines(diff: &FileDiff) -> Vec<&DiffLine> {
    diff.hunks.iter().flat_map(|hunk| &hunk.lines).collect()
}

/// Whether a line heads a block of code, by git's default rule for naming
/// hunks: it starts with a letter, `_` or `$`, not indented.
fn heads_scope(line: &DiffLine) -> bool {
    line.text.starts_with(|c: char| c.is_alphabetic() || c == '_' || c == '$')
}

/// The rows of `lines`: unchanged runs fold, except the lines `revealed`,
/// or all of them with `whole`.
pub fn fold(
    lines: &[&DiffLine],
    truncated: bool,
    revealed: &[Range<usize>],
    whole: bool,
) -> Vec<Row> {
    let changed = |index: usize| lines[index].kind != LineKind::Context;
    // Lines within reach of a change stay, and those opened; a file
    // without changes shows whole.
    let mut near = vec![whole || !(0..lines.len()).any(changed); lines.len()];
    for index in (0..lines.len()).filter(|index| changed(*index)) {
        let end = (index + CONTEXT + 1).min(lines.len());
        near[index.saturating_sub(CONTEXT)..end].fill(true);
    }
    for range in revealed {
        near[range.start.min(lines.len())..range.end.min(lines.len())].fill(true);
    }
    let mut rows = Vec::with_capacity(lines.len());
    let mut scope = None;
    let mut index = 0;
    while index < lines.len() {
        if near[index] {
            if heads_scope(lines[index]) {
                scope = Some(index);
            }
            rows.push(Row::Line(index));
            index += 1;
            continue;
        }
        let count = near[index..].iter().take_while(|near| !**near).count();
        if let Some(last) = (index..index + count).rev().find(|at| heads_scope(lines[*at])) {
            scope = Some(last);
        }
        if count < MIN_FOLD {
            rows.extend((index..index + count).map(Row::Line));
        } else {
            rows.push(Row::Fold { first: index, count, scope });
        }
        index += count;
    }
    if truncated {
        rows.push(Row::Truncated);
    }
    rows
}

/// The rows where a run of changed lines starts.
pub fn changes(rows: &[Row], lines: &[&DiffLine]) -> Vec<usize> {
    let changed =
        |row: &Row| matches!(row, Row::Line(index) if lines[*index].kind != LineKind::Context);
    (0..rows.len())
        .filter(|at| changed(&rows[*at]) && (*at == 0 || !changed(&rows[*at - 1])))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(kind: LineKind, text: &str) -> DiffLine {
        DiffLine { kind, old: None, new: None, text: text.to_owned(), changed: Vec::new() }
    }

    #[test]
    fn long_unchanged_runs_fold_and_open() {
        use LineKind::{Added, Context, Removed};
        // 10 unchanged, a change, 2 unchanged, a change, 10 unchanged; the
        // fourth line heads a block.
        let kinds = [vec![Context; 10], vec![Removed, Added], vec![Context; 2], vec![Added]]
            .concat()
            .into_iter()
            .chain([Context; 10]);
        let owned: Vec<DiffLine> = kinds
            .enumerate()
            .map(|(at, kind)| line(kind, if at == 3 { "mod tests {" } else { "    x" }))
            .collect();
        let lines: Vec<&DiffLine> = owned.iter().collect();
        let rows = fold(&lines, false, &[], false);
        assert_eq!(rows[0], Row::Fold { first: 0, count: 7, scope: Some(3) });
        assert_eq!(rows[1], Row::Line(7));
        // The two unchanged lines between the changes stay.
        assert_eq!(rows.iter().filter(|row| matches!(row, Row::Fold { .. })).count(), 2);
        assert_eq!(rows.last(), Some(&Row::Fold { first: 18, count: 7, scope: Some(3) }));
        assert_eq!(changes(&rows, &lines), [4, 8]);
        let all = vec![0..7, 30..30];
        assert_eq!(fold(&lines, false, &all, false)[0], Row::Line(0));
        // A rest too short to fold opens along.
        let last = vec![3..7, 30..30];
        assert_eq!(fold(&lines, false, &last, false)[0], Row::Line(0));
        assert_eq!(fold(&lines, true, &[], true).len(), lines.len() + 1);
    }

    #[test]
    fn long_folds_open_in_steps_from_either_end() {
        assert_eq!(steps(0, 100, 200), (false, true));
        assert_eq!(steps(10, 100, 200), (true, true));
        assert_eq!(steps(100, 100, 200), (true, false));
        assert_eq!(steps(10, 20, 200), (false, false));
        assert_eq!(unfolding(10, 100, Unfold::Down), 10..30);
        assert_eq!(unfolding(10, 100, Unfold::Up), 90..110);
        assert_eq!(unfolding(10, 20, Unfold::Up), 10..30);
    }
}
