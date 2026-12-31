//! The text of an editor: its lines, the cursor, a selection by Shift and
//! the mouse, undo, and the keys that every editor has. How it is laid out
//! and drawn is for the editor to say.
//!
//! Places in the text are lines and chars; to others they are bytes of the
//! whole text, its lines joined by `\n`.

use std::ops::Range;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Most steps kept to undo.
const UNDO: usize = 200;

/// A place in the text: a line, and a char of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Point {
    pub line: usize,
    pub column: usize,
}

/// What an edit was, to undo typing a word at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Edit {
    Typing,
    Deleting,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Snapshot {
    lines: Vec<String>,
    cursor: Point,
    anchor: Option<Point>,
}

/// What a key asks of whoever holds the editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditorOutcome {
    /// Not an editing key.
    Ignored,
    Handled,
    /// To copy, as Ctrl+C or Ctrl+X asked.
    Copy(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextBuffer {
    /// Never none: an empty text has one empty line.
    pub(super) lines: Vec<String>,
    pub(super) cursor: Point,
    /// Where the selection started, while there is one.
    pub(super) anchor: Option<Point>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    last: Edit,
    /// Raised by every change of the text.
    version: u64,
    /// Tabs and control characters stay in the text, as in a value of a
    /// database; else tabs become spaces, as in code.
    exact: bool,
}

impl Default for TextBuffer {
    fn default() -> Self {
        Self {
            lines: vec![String::new()],
            cursor: Point::default(),
            anchor: None,
            undo: Vec::new(),
            redo: Vec::new(),
            last: Edit::Other,
            version: 0,
            exact: false,
        }
    }
}

impl TextBuffer {
    /// One of `text` to the last character: untouched, it gives
    /// back the same.
    #[must_use]
    pub fn exact(text: &str) -> Self {
        let mut buffer = Self { exact: true, ..Self::default() };
        buffer.set_text(text);
        buffer
    }

    #[must_use]
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    fn split_lines(&self, text: &str) -> Vec<String> {
        if self.exact {
            return text.split('\n').map(str::to_owned).collect();
        }
        let text = text.replace("\r\n", "\n").replace('\t', "    ");
        text.split('\n').map(str::to_owned).collect()
    }

    /// Replaces the text, the cursor at its end; undo forgets.
    pub fn set_text(&mut self, text: &str) {
        let version = self.version;
        *self = Self { exact: self.exact, ..Self::default() };
        self.lines = self.split_lines(text);
        self.cursor = self.end();
        self.version = version + 1;
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lines.iter().all(|line| line.trim().is_empty())
    }

    /// Raised by every change of the text.
    #[must_use]
    pub fn version(&self) -> u64 {
        self.version
    }

    /// The cursor, in bytes of the text.
    #[must_use]
    pub fn cursor(&self) -> usize {
        self.offset(self.cursor)
    }

    /// The selection, in bytes of the text, if any.
    #[must_use]
    pub fn selection(&self) -> Option<Range<usize>> {
        let (start, end) = self.selected()?;
        Some(self.offset(start)..self.offset(end))
    }

    /// Selects the range of bytes, the cursor at its end.
    #[cfg(test)]
    pub fn select(&mut self, range: Range<usize>) {
        self.anchor = Some(self.point(range.start));
        self.cursor = self.point(range.end);
    }

    /// Puts the cursor at a byte of the text.
    pub fn place_at(&mut self, offset: usize) {
        self.anchor = None;
        self.cursor = self.point(offset);
    }

    /// The selected text, if any.
    #[must_use]
    pub fn selected_text(&self) -> Option<String> {
        let range = self.selection()?;
        Some(self.text()[range].to_owned())
    }

    pub(super) fn selected(&self) -> Option<(Point, Point)> {
        let anchor = self.anchor.filter(|anchor| *anchor != self.cursor)?;
        Some((anchor.min(self.cursor), anchor.max(self.cursor)))
    }

    pub(super) fn end(&self) -> Point {
        let line = self.lines.len() - 1;
        Point { line, column: self.chars(line) }
    }

    pub(super) fn chars(&self, line: usize) -> usize {
        self.lines[line].chars().count()
    }

    /// The byte of a char of a line.
    pub(super) fn byte(&self, point: Point) -> usize {
        let line = &self.lines[point.line];
        line.char_indices().nth(point.column).map_or(line.len(), |(at, _)| at)
    }

    fn offset(&self, point: Point) -> usize {
        let before: usize = self.lines[..point.line].iter().map(|line| line.len() + 1).sum();
        before + self.byte(point)
    }

    pub(super) fn point(&self, offset: usize) -> Point {
        let mut rest = offset;
        for (index, line) in self.lines.iter().enumerate() {
            if rest <= line.len() {
                let rest = (0..=rest).rev().find(|at| line.is_char_boundary(*at)).unwrap_or(0);
                return Point { line: index, column: line[..rest].chars().count() };
            }
            rest -= line.len() + 1;
        }
        self.end()
    }

    /// Keeps what is, to undo to, unless it continues the last edit.
    pub(super) fn remember(&mut self, edit: Edit) {
        if edit == Edit::Other || edit != self.last {
            self.undo.push(self.snapshot());
            if self.undo.len() > UNDO {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.last = edit;
        self.version += 1;
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot { lines: self.lines.clone(), cursor: self.cursor, anchor: self.anchor }
    }

    fn restore(&mut self, snapshot: Snapshot) {
        self.lines = snapshot.lines;
        self.cursor = snapshot.cursor;
        self.anchor = snapshot.anchor;
        self.last = Edit::Other;
        self.version += 1;
    }

    fn undo(&mut self) {
        if let Some(snapshot) = self.undo.pop() {
            self.redo.push(self.snapshot());
            self.restore(snapshot);
        }
    }

    fn redo(&mut self) {
        if let Some(snapshot) = self.redo.pop() {
            self.undo.push(self.snapshot());
            self.restore(snapshot);
        }
    }

    /// Takes the selected text out; returns whether there was some.
    pub(super) fn delete_selection(&mut self) -> bool {
        let Some((start, end)) = self.selected() else {
            self.anchor = None;
            return false;
        };
        let tail = self.lines[end.line][self.byte(end)..].to_owned();
        let at = self.byte(start);
        self.lines[start.line].replace_range(at.., &tail);
        self.lines.drain(start.line + 1..=end.line);
        self.cursor = start;
        self.anchor = None;
        true
    }

    /// Inserts text at the cursor, in place of the selection: typed or
    /// pasted. Tabs become spaces, other control characters go, unless
    /// the text is kept exact.
    pub fn insert(&mut self, text: &str) {
        let typed = text.chars().count() == 1 && !text.contains(char::is_whitespace);
        self.remember(if typed && self.selected().is_none() { Edit::Typing } else { Edit::Other });
        self.put(text);
    }

    pub(super) fn put(&mut self, text: &str) {
        self.delete_selection();
        let mut text = text.replace("\r\n", "\n").replace('\r', "\n");
        if !self.exact {
            text = text.replace('\t', "    ");
        }
        text.retain(|c| matches!(c, '\n' | '\t') || !c.is_control());
        let at = self.byte(self.cursor);
        let tail = self.lines[self.cursor.line].split_off(at);
        let mut pieces = text.split('\n');
        self.lines[self.cursor.line].push_str(pieces.next().unwrap_or_default());
        let mut line = self.cursor.line;
        for piece in pieces {
            line += 1;
            self.lines.insert(line, piece.to_owned());
        }
        self.cursor = Point { line, column: self.chars(line) };
        self.lines[line].push_str(&tail);
    }

    /// Deletes up to `to`, or what is selected.
    pub(super) fn delete_to(&mut self, to: Point) {
        self.remember(Edit::Deleting);
        if self.delete_selection() {
            return;
        }
        self.anchor = Some(to);
        self.delete_selection();
    }

    /// Moves the cursor; with `select`, the selection grows with it.
    pub(super) fn go(&mut self, to: Point, select: bool) {
        if select {
            self.anchor.get_or_insert(self.cursor);
        } else {
            self.anchor = None;
        }
        self.cursor = to;
        self.last = Edit::Other;
    }

    /// One char back, to the end of the line before at a line's start.
    pub(super) fn before(&self, at: Point) -> Point {
        if at.column > 0 {
            Point { column: at.column - 1, ..at }
        } else if at.line > 0 {
            Point { line: at.line - 1, column: self.chars(at.line - 1) }
        } else {
            at
        }
    }

    pub(super) fn after(&self, at: Point) -> Point {
        if at.column < self.chars(at.line) {
            Point { column: at.column + 1, ..at }
        } else if at.line + 1 < self.lines.len() {
            Point { line: at.line + 1, column: 0 }
        } else {
            at
        }
    }

    /// The lines the selection touches, or the cursor's.
    pub(super) fn touched(&self) -> Range<usize> {
        match self.selected() {
            // A selection ending at a line's start leaves that line out.
            Some((start, end)) if end.column == 0 && end.line > start.line => start.line..end.line,
            Some((start, end)) => start.line..end.line + 1,
            None => self.cursor.line..self.cursor.line + 1,
        }
    }

    /// Moves the cursor and the anchor by `by` chars where they are on `line`
    /// at `from` or behind it, but no further back than that.
    pub(super) fn shift(&mut self, line: usize, from: usize, by: isize) {
        for point in [Some(&mut self.cursor), self.anchor.as_mut()].into_iter().flatten() {
            if point.line == line && point.column >= from {
                point.column = point.column.saturating_add_signed(by).max(from);
            }
        }
    }

    /// Changes the text, and what can be undone and redone, for someone else
    /// changed it: with each text the places in it are changed. The user has
    /// nothing to undo in that.
    pub(super) fn rework(&mut self, mut change: impl FnMut(&mut Vec<String>, Vec<&mut Point>)) {
        let now = (&mut self.lines, &mut self.cursor, &mut self.anchor);
        let others = self.undo.iter_mut().chain(&mut self.redo);
        let others = others.map(|one| (&mut one.lines, &mut one.cursor, &mut one.anchor));
        for (lines, cursor, anchor) in [now].into_iter().chain(others) {
            change(lines, [Some(cursor), anchor.as_mut()].into_iter().flatten().collect());
        }
        self.last = Edit::Other;
        self.version += 1;
    }

    /// Selects the word at `at`.
    pub(super) fn select_word(&mut self, at: Point) {
        let chars: Vec<char> = self.lines[at.line].chars().collect();
        let mut start = at.column.min(chars.len());
        let mut end = start;
        while start > 0 && is_word(chars[start - 1]) {
            start -= 1;
        }
        while end < chars.len() && is_word(chars[end]) {
            end += 1;
        }
        self.anchor = Some(Point { column: start, ..at });
        self.cursor = Point { column: end, ..at };
    }

    /// Applies a key that does the same in every editor.
    pub fn key(&mut self, key: KeyEvent) -> EditorOutcome {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            KeyCode::Char('z' | 'Z') if ctrl && shift => self.redo(),
            KeyCode::Char('z') if ctrl => self.undo(),
            KeyCode::Char('y') if ctrl => self.redo(),
            KeyCode::Char('a') if ctrl => {
                self.anchor = Some(Point::default());
                self.cursor = self.end();
            }
            KeyCode::Char('c') if ctrl => {
                return self.selected_text().map_or(EditorOutcome::Handled, EditorOutcome::Copy);
            }
            KeyCode::Char('x') if ctrl => {
                let Some(text) = self.selected_text() else { return EditorOutcome::Handled };
                self.remember(Edit::Other);
                self.delete_selection();
                return EditorOutcome::Copy(text);
            }
            KeyCode::Char(c) if !ctrl && !alt => self.insert(&c.to_string()),
            KeyCode::Backspace if ctrl || alt => self.delete_to(self.word_left(self.cursor)),
            KeyCode::Backspace => self.delete_to(self.before(self.cursor)),
            KeyCode::Delete if ctrl => self.delete_to(self.word_right(self.cursor)),
            KeyCode::Delete => self.delete_to(self.after(self.cursor)),
            KeyCode::Left if ctrl => self.go(self.word_left(self.cursor), shift),
            KeyCode::Right if ctrl => self.go(self.word_right(self.cursor), shift),
            // Without Shift, a selection is left at the end the arrow points to.
            KeyCode::Left => match self.selected().filter(|_| !shift) {
                Some((start, _)) => self.go(start, false),
                None => self.go(self.before(self.cursor), shift),
            },
            KeyCode::Right => match self.selected().filter(|_| !shift) {
                Some((_, end)) => self.go(end, false),
                None => self.go(self.after(self.cursor), shift),
            },
            KeyCode::Home if ctrl => self.go(Point::default(), shift),
            KeyCode::End if ctrl => self.go(self.end(), shift),
            _ => return EditorOutcome::Ignored,
        }
        EditorOutcome::Handled
    }

    pub(super) fn word_left(&self, from: Point) -> Point {
        if from.column == 0 {
            return if from.line == 0 {
                from
            } else {
                Point { line: from.line - 1, column: self.chars(from.line - 1) }
            };
        }
        let chars: Vec<char> = self.lines[from.line].chars().collect();
        let mut at = from.column;
        while at > 0 && chars[at - 1] == ' ' {
            at -= 1;
        }
        let word = at > 0 && is_word(chars[at - 1]);
        while at > 0 && chars[at - 1] != ' ' && is_word(chars[at - 1]) == word {
            at -= 1;
        }
        Point { column: at, ..from }
    }

    pub(super) fn word_right(&self, from: Point) -> Point {
        let chars: Vec<char> = self.lines[from.line].chars().collect();
        if from.column >= chars.len() {
            return if from.line + 1 < self.lines.len() {
                Point { line: from.line + 1, column: 0 }
            } else {
                from
            };
        }
        let mut at = from.column;
        let word = is_word(chars[at]);
        while at < chars.len() && chars[at] != ' ' && is_word(chars[at]) == word {
            at += 1;
        }
        while at < chars.len() && chars[at] == ' ' {
            at += 1;
        }
        Point { column: at, ..from }
    }
}

pub(super) fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}
