//! What an agent's edit changed, as a conversation shows it: from the
//! lines of its patch, however the agent kept them, to a [`FileChange`].

use protocol::{DiffLine, FileChange, Hunk, LineKind};

/// The most lines of a change shown, and the longest line.
pub(crate) const CHANGE_LINES: usize = 400;
const CHANGE_LINE_CHARS: usize = 400;

/// A part of a patch: where it starts in the file before and after, and
/// its lines, each behind its mark (`+`, `-` or a space).
pub(crate) type Patch = (u32, u32, Vec<String>);

/// The patch of a file created with `content`.
pub(crate) fn created(content: &str) -> Vec<Patch> {
    let lines = content.strip_suffix('\n').unwrap_or(content).split('\n');
    vec![(0, 1, lines.map(|line| format!("+{line}")).collect())]
}

/// The parts of a unified diff, each behind its `@@` line.
pub(crate) fn unified(diff: &str) -> Vec<Patch> {
    let mut patches: Vec<Patch> = Vec::new();
    for line in diff.lines() {
        if let Some(header) = line.strip_prefix("@@ ") {
            let mut ranges = header.split(' ');
            let start = |range: Option<&str>| {
                range.and_then(|range| range.get(1..)?.split(',').next()?.parse().ok()).unwrap_or(0)
            };
            patches.push((start(ranges.next()), start(ranges.next()), Vec::new()));
        } else if let Some((.., lines)) = patches.last_mut()
            && line.starts_with(['+', '-', ' '])
        {
            lines.push(line.to_owned());
        }
    }
    patches
}

/// The change `patches` make, shown up to [`CHANGE_LINES`]; `None` when
/// they change no line.
pub(crate) fn file_change(created: bool, patches: Vec<Patch>) -> Option<FileChange> {
    let count = |mark: char| {
        let lines = patches
            .iter()
            .flat_map(|(.., lines)| lines)
            .filter(|line| line.starts_with(mark))
            .count();
        u32::try_from(lines).unwrap_or(u32::MAX)
    };
    let (added, removed) = (count('+'), count('-'));
    if added == 0 && removed == 0 {
        return None;
    }
    let mut room = CHANGE_LINES;
    let mut cut = false;
    let mut kept = Vec::new();
    for (old_start, new_start, lines) in patches {
        if room == 0 {
            cut = true;
            break;
        }
        cut |= lines.len() > room;
        let (mut old, mut new) = (old_start, new_start);
        let mut diff: Vec<DiffLine> = lines
            .into_iter()
            .take(room)
            .map(|line| {
                let (mark, text) = line.split_at(line.chars().next().map_or(0, char::len_utf8));
                let (kind, old_no, new_no) = match mark {
                    "+" => (LineKind::Added, None, Some(new)),
                    "-" => (LineKind::Removed, Some(old), None),
                    _ => (LineKind::Context, Some(old), Some(new)),
                };
                old += u32::from(old_no.is_some());
                new += u32::from(new_no.is_some());
                DiffLine {
                    kind,
                    old: old_no,
                    new: new_no,
                    text: shortened(text, CHANGE_LINE_CHARS),
                    changed: Vec::new(),
                }
            })
            .collect();
        room -= diff.len();
        crate::git::words::mark(&mut diff);
        kept.push(Hunk { old_start, new_start, context: String::new(), lines: diff });
    }
    Some(FileChange { created, added, removed, hunks: kept, cut })
}

/// `line`, at most `chars` characters long.
fn shortened(line: &str, chars: usize) -> String {
    match line.char_indices().nth(chars) {
        Some((at, _)) => format!("{}…", &line[..at]),
        None => line.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_unified_diff_is_read_part_by_part() {
        let diff = "--- a/greet.py\n+++ b/greet.py\n@@ -1,2 +1,3 @@\n def greet():\n+    \"\"\"Hi.\"\"\"\n     return 1\n@@ -9 +10 @@ tail\n-old\n+new\n\\ No newline at end of file\n";
        let patches = unified(diff);
        assert_eq!(patches.len(), 2);
        assert_eq!(patches[0].0, 1);
        assert_eq!(patches[1], (9, 10, vec!["-old".to_owned(), "+new".to_owned()]));
        let change = file_change(false, patches).unwrap();
        assert_eq!((change.added, change.removed, change.created), (2, 1, false));
        assert_eq!(change.hunks[0].lines[1].new, Some(2));
    }

    #[test]
    fn a_created_file_is_all_added() {
        let change = file_change(true, created("a\nb\n")).unwrap();
        assert_eq!((change.added, change.removed, change.created), (2, 0, true));
        assert_eq!(file_change(false, unified("no patch")), None);
    }
}
