//! What an editor of notes knows of Markdown: tasks, points of a list, titles
//! and links. All else stays as it was typed.
//!
//! Places in a line are chars.

use std::ops::Range;

/// A task: `- [ ] open` or `- [x] done`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Task {
    /// Columns before its box.
    pub indent: usize,
    /// Where its text starts.
    pub start: usize,
    pub done: bool,
}

const OPEN: &str = "- [ ] ";

/// The spaces a line starts with, as they are, and the rest.
fn indented(line: &str) -> (&str, &str) {
    line.split_at(line.len() - line.trim_start_matches([' ', '\t']).len())
}

fn after_dash(text: &str) -> Option<&str> {
    ["- ", "* ", "+ "].iter().find_map(|dash| text.strip_prefix(dash))
}

pub(super) fn task(line: &str) -> Option<Task> {
    let (space, rest) = indented(line);
    let after = after_dash(rest)?;
    let done = match after.get(..4)? {
        "[ ] " => false,
        "[x] " | "[X] " => true,
        _ => return None,
    };
    let indent = space.chars().count();
    Some(Task { indent, start: indent + OPEN.len(), done })
}

/// Where the text of a point of a list starts, if the line is one.
pub(super) fn point(line: &str) -> Option<usize> {
    let (space, rest) = indented(line);
    after_dash(rest).map(|_| space.chars().count() + 2)
}

/// How many of these a new task has where none is above it: many fonts draw a
/// box into the next column, so one more keeps the text apart.
pub(super) const GAP: usize = 1;

/// How many spaces more than one stand before the text of a task or a point,
/// which starts at `start`.
pub(super) fn gap(line: &str, start: usize) -> usize {
    line.chars().skip(start).take_while(|c| *c == ' ').count()
}

/// Whether it is a title: `# Checkout`.
pub(super) fn is_title(line: &str) -> bool {
    let marks = line.len() - line.trim_start_matches('#').len();
    (1..=6).contains(&marks) && line[marks..].starts_with(' ')
}

/// The line as a task with this [`gap`]: one of a list loses its dash for that.
pub(super) fn as_task(line: &str, gap: usize) -> String {
    let (space, rest) = indented(line);
    let text = after_dash(rest).unwrap_or(rest).trim_start();
    format!("{space}{OPEN}{}{text}", " ".repeat(gap))
}

/// The task `line`, ticked off or not; another line as it is.
pub(super) fn ticked(line: &str, done: bool) -> String {
    let Some(task) = task(line) else { return line.to_owned() };
    let at = task.start - 3;
    // Before a box are only chars of one byte.
    format!("{}{}{}", &line[..at], if done { 'x' } else { ' ' }, &line[at + 1..])
}

/// What was typed before a space where a box is meant: `[]` and the like.
pub(super) fn is_short_box(before: &str) -> bool {
    let (_, rest) = indented(before);
    matches!(after_dash(rest).unwrap_or(rest), "[]" | "[ ]")
}

/// The addresses in a line.
pub(super) fn links(line: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(start) = ["https://", "http://"]
        .iter()
        .filter_map(|scheme| line[from..].find(scheme))
        .min()
        .map(|at| from + at)
    {
        let rest = &line[start..];
        let end = rest.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`'));
        let mut address = &rest[..end.unwrap_or(rest.len())];
        // What ends the sentence is not part of it, nor is a bracket around it.
        loop {
            let closes = address.ends_with(')')
                && address.matches(')').count() > address.matches('(').count();
            match address.strip_suffix(['.', ',', ';', ':', '!', '?', '\'', ']', '*']) {
                Some(shorter) => address = shorter,
                None if closes => address = &address[..address.len() - 1],
                None => break,
            }
        }
        from = start + address.len().max("http://".len());
        if address.split_once("://").is_some_and(|(_, host)| !host.is_empty()) {
            let first = line[..start].chars().count();
            found.push(first..first + address.chars().count());
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tasks_are_known_by_their_box() {
        assert_eq!(task("- [ ] a"), Some(Task { indent: 0, start: 6, done: false }));
        assert_eq!(task("  * [x] a"), Some(Task { indent: 2, start: 8, done: true }));
        for not in ["- [ ]", "[ ] a", "- [y] a", "- a", "", "- [ä] a"] {
            assert_eq!(task(not), None, "{not:?}");
        }
        assert_eq!(ticked("\t- [ ] ä", true), "\t- [x] ä");
        assert_eq!(ticked("- [X] a", false), "- [ ] a");
        assert_eq!(ticked("a", true), "a");
        assert_eq!(as_task("  -  a", 0), "  - [ ] a");
        assert_eq!(as_task("a", 2), "- [ ]   a");
        assert!(is_short_box("- []") && is_short_box("[ ]") && !is_short_box("a []"));
    }

    #[test]
    fn titles_and_points() {
        assert!(is_title("# a") && is_title("### a") && !is_title("#a") && !is_title("a # b"));
        assert_eq!((point("  - a"), point("-a")), (Some(4), None));
    }

    #[test]
    fn links_end_before_what_ends_the_sentence() {
        let found = |line: &str| -> Vec<String> {
            let of = |at: Range<usize>| line.chars().skip(at.start).take(at.len()).collect();
            links(line).into_iter().map(of).collect()
        };
        assert_eq!(found("ä https://a.b/c, and (http://d.e)."), ["https://a.b/c", "http://d.e"]);
        assert_eq!(found("[x](https://a.b/c_(d))"), ["https://a.b/c_(d)"]);
        assert_eq!(found("https:// and http://"), Vec::<String>::new());
    }
}
