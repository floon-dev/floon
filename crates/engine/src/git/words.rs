//! The words that changed within a line: where removed lines are followed
//! by added ones, each pair is compared word by word, so that a viewer can
//! light up only what differs, e.g. `title="Open"` → `:title="$title"`.

use protocol::{DiffLine, LineKind};

/// Lines with more tokens than this are left whole: comparing them costs
/// too much for what it shows.
const MAX_TOKENS: usize = 400;

/// Share of a pair's text, without spaces, that must be the same for its
/// changes to be marked; below it the lines differ throughout.
const MIN_SAME: f32 = 0.4;

/// Marks the changed words of each removed line and the added line that
/// takes its place.
pub(crate) fn mark(lines: &mut [DiffLine]) {
    let mut at = 0;
    while at < lines.len() {
        let removed = run(lines, at, LineKind::Removed);
        let added = run(lines, at + removed, LineKind::Added);
        if removed == 0 || added == 0 {
            at += removed.max(1);
            continue;
        }
        for pair in 0..removed.min(added) {
            let (before, after) = lines.split_at_mut(at + removed);
            compare(&mut before[at + pair], &mut after[pair]);
        }
        at += removed + added;
    }
}

/// How many lines of `kind` follow one another from `start`.
fn run(lines: &[DiffLine], start: usize, kind: LineKind) -> usize {
    lines[start.min(lines.len())..].iter().take_while(|line| line.kind == kind).count()
}

fn compare(old: &mut DiffLine, new: &mut DiffLine) {
    let a = tokens(&old.text);
    let b = tokens(&new.text);
    if a.len() > MAX_TOKENS || b.len() > MAX_TOKENS {
        return;
    }
    let (same_a, same_b) = common(&old.text, &a, &new.text, &b);
    let solid = |text: &str| text.chars().filter(|c| !c.is_whitespace()).count();
    let kept = |text: &str, tokens: &[(usize, usize)], same: &[bool]| {
        tokens
            .iter()
            .zip(same)
            .filter(|(_, same)| **same)
            .map(|((s, e), _)| solid(&text[*s..*e]))
            .sum::<usize>()
    };
    let longest = solid(&old.text).max(solid(&new.text)).max(1);
    let shared = kept(&old.text, &a, &same_a).min(kept(&new.text, &b, &same_b));
    #[expect(clippy::cast_precision_loss, reason = "a ratio of line lengths")]
    let similar = shared as f32 / longest as f32 >= MIN_SAME;
    if similar {
        old.changed = ranges(&old.text, &a, &same_a);
        new.changed = ranges(&new.text, &b, &same_b);
    }
}

/// Byte ranges of words, runs of spaces, and single other characters.
fn tokens(text: &str) -> Vec<(usize, usize)> {
    let class = |c: char| {
        if c.is_alphanumeric() || c == '_' {
            1
        } else if c.is_whitespace() {
            2
        } else {
            0
        }
    };
    let mut tokens: Vec<(usize, usize)> = Vec::new();
    let mut last = None;
    for (at, c) in text.char_indices() {
        let kind = class(c);
        let end = at + c.len_utf8();
        match tokens.last_mut() {
            Some(token) if kind != 0 && last == Some(kind) => token.1 = end,
            _ => tokens.push((at, end)),
        }
        last = Some(kind);
    }
    tokens
}

/// Which tokens of each side are in their longest common sequence.
fn common(
    old_text: &str,
    old: &[(usize, usize)],
    new_text: &str,
    new: &[(usize, usize)],
) -> (Vec<bool>, Vec<bool>) {
    let old_word = |at: usize| &old_text[old[at].0..old[at].1];
    let new_word = |at: usize| &new_text[new[at].0..new[at].1];
    let width = new.len() + 1;
    // lengths[row * width + col]: the longest common sequence of old[row..]
    // and new[col..].
    let mut lengths = vec![0u16; (old.len() + 1) * width];
    let cell = |row: usize, col: usize| row * width + col;
    for row in (0..old.len()).rev() {
        for col in (0..new.len()).rev() {
            lengths[cell(row, col)] = if old_word(row) == new_word(col) {
                lengths[cell(row + 1, col + 1)] + 1
            } else {
                lengths[cell(row + 1, col)].max(lengths[cell(row, col + 1)])
            };
        }
    }
    let (mut same_old, mut same_new) = (vec![false; old.len()], vec![false; new.len()]);
    let (mut row, mut col) = (0, 0);
    while row < old.len() && col < new.len() {
        if old_word(row) == new_word(col) {
            same_old[row] = true;
            same_new[col] = true;
            row += 1;
            col += 1;
        } else if lengths[cell(row + 1, col)] >= lengths[cell(row, col + 1)] {
            row += 1;
        } else {
            col += 1;
        }
    }
    (same_old, same_new)
}

/// The byte ranges of the tokens not kept, joined where they touch or are
/// apart only by spaces, so that "a b" changed reads as one part.
fn ranges(text: &str, tokens: &[(usize, usize)], same: &[bool]) -> Vec<(u32, u32)> {
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for (&(start, end), &same) in tokens.iter().zip(same) {
        if same {
            continue;
        }
        match ranges.last_mut() {
            Some(last) if text[last.1..start].trim().is_empty() => last.1 = end,
            _ => ranges.push((start, end)),
        }
    }
    let to_u32 = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    // Spaces at either end are not worth marking.
    ranges
        .into_iter()
        .filter_map(|(start, end)| {
            let part = &text[start..end];
            let trimmed = part.trim();
            if trimmed.is_empty() {
                return None;
            }
            let start = start + (part.len() - part.trim_start().len());
            Some((to_u32(start), to_u32(start + trimmed.len())))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(kind: LineKind, text: &str) -> DiffLine {
        DiffLine { kind, old: None, new: None, text: text.to_owned(), changed: Vec::new() }
    }

    fn parts(line: &DiffLine) -> Vec<&str> {
        line.changed.iter().map(|(s, e)| &line.text[*s as usize..*e as usize]).collect()
    }

    #[test]
    fn marks_only_the_words_that_changed() {
        let mut lines = vec![
            line(LineKind::Context, "<a>"),
            line(LineKind::Removed, r#"<x-ui.section title="Open opportunities" :icon="Lead">"#),
            line(LineKind::Added, r#"<x-ui.section :title="$title" :icon="Lead">"#),
        ];
        mark(&mut lines);
        assert_eq!(lines[0].changed, []);
        assert_eq!(parts(&lines[1]), ["Open opportunities"]);
        assert_eq!(parts(&lines[2]), [":", "$title"]);
        let mut lines =
            vec![line(LineKind::Removed, "f(90);"), line(LineKind::Added, "f(90 * 2);")];
        mark(&mut lines);
        assert_eq!(parts(&lines[1]), ["* 2"]);
    }

    #[test]
    fn lines_that_differ_throughout_stay_whole() {
        let mut lines = vec![
            line(LineKind::Removed, "lead's contact when that contact is the record"),
            line(LineKind::Added, "gives the button its own attributes in $all"),
        ];
        mark(&mut lines);
        assert!(lines.iter().all(|line| line.changed.is_empty()));
    }
}
