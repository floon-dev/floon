//! An editor of code, as an IDE has: lines that don't wrap, numbered in
//! a gutter, coloured by the caller, a selection by Shift and the mouse,
//! undo, and the editing keys of IDEs.
//!
//! Places in the text are lines and chars; to the caller they are bytes
//! of the whole text, its lines joined by `\n`.

use std::ops::Range;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::Style,
};
use unicode_width::UnicodeWidthChar;

use super::ListScroll;

/// Spaces an indent is.
const INDENT: usize = 4;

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
enum Edit {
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

/// Drawn over the text by the caller: colours and marks, in bytes.
#[derive(Debug, Default)]
pub struct Decoration<'a> {
    /// Each a style over a range, in order.
    pub styles: &'a [(Range<usize>, Style)],
    /// Lines marked in the gutter, as the statement to run.
    pub marked: Option<(Range<usize>, Style)>,
    /// A note after the end of the line of a byte, as a result.
    pub note: Option<(usize, &'a str, Style)>,
}

/// How the editor looks: its styles.
#[derive(Debug, Clone, Copy, Default)]
pub struct EditorStyle {
    pub text: Style,
    pub gutter: Style,
    pub current_number: Style,
    pub selection: Style,
    pub current_line: Style,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeEditor {
    /// Never none: an empty text has one empty line.
    lines: Vec<String>,
    cursor: Point,
    /// Where the selection started, while there is one.
    anchor: Option<Point>,
    /// The column on screen up and down keep to.
    goal: Option<usize>,
    /// The first line shown, and the first column of text.
    top: usize,
    left: usize,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    last: Edit,
    /// Its scrollbar, where the caller draws one.
    bar: ListScroll,
    /// Raised by every change of the text.
    version: u64,
    /// The text's area as last drawn, past the gutter.
    area: Rect,
    /// Scrolled by the wheel: the cursor need not show.
    scrolled: bool,
    /// Tabs and control characters stay in the text, as in a value of a
    /// database; else tabs become spaces, as in code.
    exact: bool,
}

impl Default for CodeEditor {
    fn default() -> Self {
        Self {
            lines: vec![String::new()],
            cursor: Point::default(),
            anchor: None,
            goal: None,
            top: 0,
            left: 0,
            bar: ListScroll::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            last: Edit::Other,
            version: 0,
            area: Rect::default(),
            scrolled: false,
            exact: false,
        }
    }
}

impl CodeEditor {
    /// An editor of `text` to the last character: untouched, it gives
    /// back the same.
    #[must_use]
    pub fn exact(text: &str) -> Self {
        let mut editor = Self { exact: true, ..Self::default() };
        editor.set_text(text);
        editor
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
        self.scrolled = false;
    }

    /// Puts the cursor at a byte of the text.
    pub fn place_at(&mut self, offset: usize) {
        self.anchor = None;
        self.cursor = self.point(offset);
        self.scrolled = false;
    }

    /// The selected text, if any.
    #[must_use]
    pub fn selected_text(&self) -> Option<String> {
        let range = self.selection()?;
        Some(self.text()[range].to_owned())
    }

    fn selected(&self) -> Option<(Point, Point)> {
        let anchor = self.anchor.filter(|anchor| *anchor != self.cursor)?;
        Some((anchor.min(self.cursor), anchor.max(self.cursor)))
    }

    fn end(&self) -> Point {
        let line = self.lines.len() - 1;
        Point { line, column: self.chars(line) }
    }

    fn chars(&self, line: usize) -> usize {
        self.lines[line].chars().count()
    }

    /// The byte of a char of a line.
    fn byte(&self, point: Point) -> usize {
        let line = &self.lines[point.line];
        line.char_indices().nth(point.column).map_or(line.len(), |(at, _)| at)
    }

    fn offset(&self, point: Point) -> usize {
        let before: usize = self.lines[..point.line].iter().map(|line| line.len() + 1).sum();
        before + self.byte(point)
    }

    fn point(&self, offset: usize) -> Point {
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
    fn remember(&mut self, edit: Edit) {
        if edit == Edit::Other || edit != self.last {
            self.undo.push(self.snapshot());
            if self.undo.len() > UNDO {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.last = edit;
        self.version += 1;
        self.goal = None;
        self.scrolled = false;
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
        self.goal = None;
        self.scrolled = false;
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
    fn delete_selection(&mut self) -> bool {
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

    /// Empties the text; undo brings it back.
    pub fn clear(&mut self) {
        if self.lines.len() == 1 && self.lines[0].is_empty() {
            return;
        }
        self.remember(Edit::Other);
        self.lines = vec![String::new()];
        self.cursor = Point { line: 0, column: 0 };
        self.anchor = None;
    }

    /// Inserts text at the cursor, in place of the selection: typed or
    /// pasted. Tabs become spaces, other control characters go, unless
    /// the text is kept exact.
    pub fn insert(&mut self, text: &str) {
        let typed = text.chars().count() == 1 && !text.contains(char::is_whitespace);
        self.remember(if typed && self.selected().is_none() { Edit::Typing } else { Edit::Other });
        self.put(text);
    }

    fn put(&mut self, text: &str) {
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

    /// A new line, as indented as the one it breaks.
    fn new_line(&mut self) {
        self.remember(Edit::Other);
        let line = &self.lines[self.cursor.line];
        let indent: String = line.chars().take_while(|c| *c == ' ').collect();
        let indent = &indent[..indent.len().min(self.byte(self.cursor))];
        self.put(&format!("\n{indent}"));
    }

    fn backspace(&mut self, word: bool) {
        self.remember(Edit::Deleting);
        if self.delete_selection() {
            return;
        }
        let from = if word {
            self.word_left(self.cursor)
        } else if self.cursor.column > 0 {
            // Back to the indent before, through spaces of one.
            let before = &self.lines[self.cursor.line][..self.byte(self.cursor)];
            let spaces = before.len() - before.trim_end_matches(' ').len();
            if spaces == before.len() && spaces > 0 {
                let back = (spaces - 1) % INDENT + 1;
                Point { column: self.cursor.column - back, ..self.cursor }
            } else {
                Point { column: self.cursor.column - 1, ..self.cursor }
            }
        } else if self.cursor.line > 0 {
            Point { line: self.cursor.line - 1, column: self.chars(self.cursor.line - 1) }
        } else {
            return;
        };
        self.anchor = Some(from);
        self.delete_selection();
    }

    fn delete(&mut self, word: bool) {
        self.remember(Edit::Deleting);
        if self.delete_selection() {
            return;
        }
        let to = if word {
            self.word_right(self.cursor)
        } else if self.cursor.column < self.chars(self.cursor.line) {
            Point { column: self.cursor.column + 1, ..self.cursor }
        } else if self.cursor.line + 1 < self.lines.len() {
            Point { line: self.cursor.line + 1, column: 0 }
        } else {
            return;
        };
        self.anchor = Some(to);
        self.delete_selection();
    }

    /// The lines the selection touches, or the cursor's.
    fn touched(&self) -> Range<usize> {
        match self.selected() {
            // A selection ending at a line's start leaves that line out.
            Some((start, end)) if end.column == 0 && end.line > start.line => start.line..end.line,
            Some((start, end)) => start.line..end.line + 1,
            None => self.cursor.line..self.cursor.line + 1,
        }
    }

    /// Indents the selected lines, or the cursor to the next stop.
    fn indent(&mut self) {
        self.remember(Edit::Other);
        if self.selected().is_none() {
            let spaces = INDENT - self.column_x(self.cursor) % INDENT;
            self.put(&" ".repeat(spaces));
            return;
        }
        for line in self.touched() {
            self.lines[line].insert_str(0, &" ".repeat(INDENT));
        }
        self.shift(self.touched(), INDENT.cast_signed());
    }

    fn outdent(&mut self) {
        self.remember(Edit::Other);
        let lines = self.touched();
        for line in lines.clone() {
            let spaces = self.lines[line].chars().take(INDENT).take_while(|c| *c == ' ').count();
            self.lines[line].drain(..spaces);
            for point in [Some(&mut self.cursor), self.anchor.as_mut()].into_iter().flatten() {
                if point.line == line {
                    point.column = point.column.saturating_sub(spaces);
                }
            }
        }
    }

    /// Moves the cursor and the anchor on `lines` by `by` chars.
    fn shift(&mut self, lines: Range<usize>, by: isize) {
        for point in [Some(&mut self.cursor), self.anchor.as_mut()].into_iter().flatten() {
            if lines.contains(&point.line) {
                point.column = point.column.saturating_add_signed(by);
            }
        }
    }

    /// Comments the lines out with `--`, or in again if all are.
    fn toggle_comment(&mut self) {
        self.remember(Edit::Other);
        let lines = self.touched();
        let commented = |line: &String| line.trim_start().starts_with("--");
        let all = self.lines[lines.clone()].iter().filter(|l| !l.trim().is_empty()).all(commented);
        // At the least indent of them, as IDEs do.
        let indent = self.lines[lines.clone()]
            .iter()
            .filter(|line| !line.trim().is_empty())
            .map(|line| line.len() - line.trim_start().len())
            .min()
            .unwrap_or(0);
        for line in lines.clone() {
            let text = &mut self.lines[line];
            if all {
                let at = text.len() - text.trim_start().len();
                let width = if text[at..].starts_with("-- ") { 3 } else { 2 };
                if text[at..].starts_with("--") {
                    text.replace_range(at..at + width, "");
                    let by = -(width.cast_signed());
                    for point in
                        [Some(&mut self.cursor), self.anchor.as_mut()].into_iter().flatten()
                    {
                        if point.line == line && point.column > at {
                            point.column = point.column.saturating_add_signed(by).max(at);
                        }
                    }
                }
            } else if !text.trim().is_empty() {
                text.insert_str(indent, "-- ");
                for point in [Some(&mut self.cursor), self.anchor.as_mut()].into_iter().flatten() {
                    if point.line == line && point.column >= indent {
                        point.column += 3;
                    }
                }
            }
        }
        // Alone on a line, the cursor goes down one, to comment the next.
        if self.selected().is_none() && self.cursor.line + 1 < self.lines.len() {
            self.cursor.line += 1;
            self.cursor.column = self.cursor.column.min(self.chars(self.cursor.line));
        }
    }

    /// Duplicates the selection, or the cursor's line below it.
    fn duplicate(&mut self) {
        self.remember(Edit::Other);
        if let Some((text, (_, end))) = self.selected_text().zip(self.selected()) {
            // After it, selected in turn.
            self.cursor = end;
            self.anchor = None;
            self.put(&text);
            self.anchor = Some(end);
            return;
        }
        let line = self.lines[self.cursor.line].clone();
        self.lines.insert(self.cursor.line + 1, line);
        self.cursor.line += 1;
    }

    fn word_left(&self, from: Point) -> Point {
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

    fn word_right(&self, from: Point) -> Point {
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

    /// The column on screen of a point, past wide chars.
    fn column_x(&self, point: Point) -> usize {
        self.lines[point.line].chars().take(point.column).map(width).sum()
    }

    /// The char of `line` at column `x` on screen.
    fn column_at(&self, line: usize, x: usize) -> usize {
        let mut column = 0;
        let mut seen = 0;
        for c in self.lines[line].chars() {
            let w = width(c);
            // Past its middle, the cursor goes after it.
            if seen + w.div_ceil(2) > x {
                break;
            }
            seen += w;
            column += 1;
        }
        column
    }

    /// Moves the cursor; with `select`, the selection grows with it.
    fn go(&mut self, to: Point, select: bool, keep_goal: bool) {
        if select {
            self.anchor.get_or_insert(self.cursor);
        } else {
            self.anchor = None;
        }
        if !keep_goal {
            self.goal = None;
        }
        self.cursor = to;
        self.last = Edit::Other;
        self.scrolled = false;
    }

    fn vertical(&mut self, lines: isize, select: bool) {
        let goal = *self.goal.get_or_insert(self.column_x(self.cursor));
        let last = self.lines.len() - 1;
        let to = match self.cursor.line.checked_add_signed(lines) {
            Some(line) if line <= last => Point { line, column: self.column_at(line, goal) },
            // Past the first or the last line: to its start or end.
            _ if lines < 0 => Point::default(),
            _ => self.end(),
        };
        self.go(to, select, true);
    }

    /// Home: to the first char that is not a space, then the line's start.
    fn home(&self) -> Point {
        let first = self.lines[self.cursor.line].chars().take_while(|c| *c == ' ').count();
        let column = if self.cursor.column == first { 0 } else { first };
        Point { column, ..self.cursor }
    }

    /// Applies a key; says what came of it.
    pub fn key(&mut self, key: KeyEvent) -> EditorOutcome {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let page = isize::try_from(self.area.height.max(2)).unwrap_or(2) - 1;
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
            KeyCode::Char('d') if ctrl => self.duplicate(),
            // Ctrl+/ arrives as Ctrl+7 from most terminals.
            KeyCode::Char('/' | '7') if ctrl => self.toggle_comment(),
            KeyCode::Char(c) if !ctrl && !alt => self.insert(&c.to_string()),
            KeyCode::Enter if key.modifiers.is_empty() => self.new_line(),
            KeyCode::Tab => self.indent(),
            KeyCode::BackTab => self.outdent(),
            KeyCode::Backspace => self.backspace(ctrl || alt),
            KeyCode::Delete => self.delete(ctrl),
            KeyCode::Left if ctrl => self.go(self.word_left(self.cursor), shift, false),
            KeyCode::Right if ctrl => self.go(self.word_right(self.cursor), shift, false),
            KeyCode::Left => {
                let to = match self.selected() {
                    Some((start, _)) if !shift => start,
                    _ if self.cursor.column > 0 => {
                        Point { column: self.cursor.column - 1, ..self.cursor }
                    }
                    _ if self.cursor.line > 0 => Point {
                        line: self.cursor.line - 1,
                        column: self.chars(self.cursor.line - 1),
                    },
                    _ => self.cursor,
                };
                self.go(to, shift, false);
            }
            KeyCode::Right => {
                let to = match self.selected() {
                    Some((_, end)) if !shift => end,
                    _ if self.cursor.column < self.chars(self.cursor.line) => {
                        Point { column: self.cursor.column + 1, ..self.cursor }
                    }
                    _ if self.cursor.line + 1 < self.lines.len() => {
                        Point { line: self.cursor.line + 1, column: 0 }
                    }
                    _ => self.cursor,
                };
                self.go(to, shift, false);
            }
            KeyCode::Up if ctrl => self.scroll(-1),
            KeyCode::Down if ctrl => self.scroll(1),
            KeyCode::Up => self.vertical(-1, shift),
            KeyCode::Down => self.vertical(1, shift),
            KeyCode::PageUp => self.vertical(-page, shift),
            KeyCode::PageDown => self.vertical(page, shift),
            KeyCode::Home if ctrl => self.go(Point::default(), shift, false),
            KeyCode::End if ctrl => self.go(self.end(), shift, false),
            KeyCode::Home => self.go(self.home(), shift, false),
            KeyCode::End => {
                let end = Point { column: self.chars(self.cursor.line), ..self.cursor };
                self.go(end, shift, false);
            }
            _ => return EditorOutcome::Ignored,
        }
        EditorOutcome::Handled
    }

    /// The wheel turned: the lines scroll, the cursor stays.
    pub fn scroll(&mut self, lines: isize) {
        let last = self.lines.len().saturating_sub(usize::from(self.area.height.max(1)));
        self.top = self.top.saturating_add_signed(lines).min(last);
        self.scrolled = true;
    }

    /// Its scrollbar in `track`, to draw once the text is, and how many
    /// lines it is of.
    pub fn scrollbar(&mut self, track: Rect) -> (&ListScroll, usize) {
        let lines = self.lines.len();
        self.bar.offset = self.top;
        self.bar.layout(self.area.height, track, lines, None);
        (&self.bar, lines)
    }

    /// A press on its scrollbar at screen row `row`: how far below the
    /// thumb's top it is held, if there is one.
    pub fn grab(&mut self, row: u16) -> Option<u16> {
        let grab = self.bar.grab(row, self.lines.len())?;
        self.follow_bar();
        Some(grab)
    }

    /// Drags the scrollbar's thumb, held `grab` rows below its top, to
    /// screen row `row`.
    pub fn drag_bar(&mut self, row: u16, grab: u16) {
        self.bar.drag(row, grab, self.lines.len());
        self.follow_bar();
    }

    /// The lines scroll to where the scrollbar is; the cursor stays.
    fn follow_bar(&mut self) {
        self.top = self.bar.offset;
        self.scrolled = true;
    }

    /// The place on screen `(x, y)` points at, in the area last drawn.
    fn at(&self, x: u16, y: u16) -> Point {
        let line =
            (self.top + usize::from(y.saturating_sub(self.area.y))).min(self.lines.len() - 1);
        let x = self.left + usize::from(x.saturating_sub(self.area.x));
        Point { line, column: self.column_at(line, x) }
    }

    /// A press at `(x, y)`: the cursor goes there; with `extend`, the
    /// selection grows to it.
    pub fn press(&mut self, x: u16, y: u16, extend: bool) {
        let to = self.at(x, y);
        self.go(to, extend, false);
    }

    /// Dragged to `(x, y)`: the selection grows to it.
    pub fn drag(&mut self, x: u16, y: u16) {
        // Above or below the area, it scrolls.
        if y < self.area.y {
            self.scroll(-1);
        } else if y >= self.area.bottom() {
            self.scroll(1);
        }
        let to = self.at(x, y.clamp(self.area.y, self.area.bottom().saturating_sub(1)));
        self.go(to, true, false);
    }

    /// Selects the word at `(x, y)`.
    pub fn select_word(&mut self, x: u16, y: u16) {
        let at = self.at(x, y);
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

    /// Draws the gutter and the text in `area`, scrolled so that the
    /// cursor shows; returns where the cursor is.
    pub fn render(
        &mut self,
        area: Rect,
        buf: &mut Buffer,
        style: &EditorStyle,
        decoration: &Decoration<'_>,
    ) -> Option<Position> {
        let digits = self.lines.len().to_string().len().max(2);
        // The numbers, a mark and a space before the text.
        let gutter = u16::try_from(digits + 3).unwrap_or(u16::MAX);
        if area.width <= gutter + 2 || area.height == 0 {
            return None;
        }
        let text = Rect { x: area.x + gutter, width: area.width - gutter, ..area };
        self.area = text;
        let height = usize::from(text.height);
        let room = usize::from(text.width);
        if !self.scrolled {
            if self.cursor.line < self.top {
                self.top = self.cursor.line;
            } else if self.cursor.line >= self.top + height {
                self.top = self.cursor.line + 1 - height;
            }
        }
        self.top = self.top.min(self.lines.len().saturating_sub(1));
        let x = self.column_x(self.cursor);
        if x < self.left {
            self.left = x;
        } else if x >= self.left + room {
            self.left = x + 1 - room;
        }

        let selection = self.selected();
        let marked = decoration.marked.as_ref().map(|(range, style)| {
            (self.point(range.start).line..=self.point(range.end).line, *style)
        });
        let mut line_start: usize = self.lines[..self.top].iter().map(|line| line.len() + 1).sum();
        let mut styles = decoration.styles.iter().peekable();
        for (y, index) in (text.y..text.bottom()).zip(self.top..self.lines.len()) {
            let line = &self.lines[index];
            let line_end = line_start + line.len();
            // The gutter: the number, then the mark.
            let number = (index + 1).to_string();
            let number_style =
                if index == self.cursor.line { style.current_number } else { style.gutter };
            let number_x = area.x + u16::try_from(digits - number.len()).unwrap_or(0);
            buf.set_string(number_x, y, &number, number_style);
            if let Some((lines, mark)) = &marked
                && lines.contains(&index)
            {
                buf.set_string(area.x + u16::try_from(digits).unwrap_or(0) + 1, y, "▎", *mark);
            }
            if index == self.cursor.line && selection.is_none() {
                buf.set_style(Rect { y, height: 1, ..text }, style.current_line);
            }
            // The text, char by char from the first column shown.
            let mut column = 0;
            let mut x = text.x;
            for (at, c) in line.char_indices() {
                let w = width(c);
                let byte = line_start + at;
                if column + w > self.left {
                    if usize::from(x - text.x) + w > room {
                        break;
                    }
                    while styles.peek().is_some_and(|(range, _)| range.end <= byte) {
                        styles.next();
                    }
                    let mut cell_style = style.text;
                    if let Some((range, painted)) = styles.peek()
                        && range.contains(&byte)
                    {
                        cell_style = cell_style.patch(*painted);
                    }
                    let point = Point { line: index, column: line[..at].chars().count() };
                    if selection.is_some_and(|(start, end)| start <= point && point < end) {
                        cell_style = cell_style.patch(style.selection);
                    }
                    if c == '\t' {
                        // As the spaces it takes, those scrolled past not.
                        for _ in self.left.max(column)..column + w {
                            buf[(x, y)].set_char(' ').set_style(cell_style);
                            x += 1;
                        }
                    } else if column >= self.left && w > 0 {
                        buf[(x, y)].set_char(c).set_style(cell_style);
                        x += u16::try_from(w).unwrap_or(0);
                    }
                }
                column += w;
            }
            // A selection through the line's end shows past it.
            let through = selection.is_some_and(|(start, end)| {
                start <= Point { line: index, column: usize::MAX } && end.line > index
            });
            if through && x < text.right() {
                buf[(x, y)].set_style(style.selection);
                x += 1;
            }
            if let Some((byte, note, note_style)) = decoration.note
                && (line_start..=line_end).contains(&byte)
            {
                let room = usize::from(text.right().saturating_sub(x + 2));
                if room > 3 {
                    let shown: String = note.chars().take(room).collect();
                    buf.set_string(x + 2, y, shown, note_style);
                }
            }
            line_start = line_end + 1;
        }
        let row = self.cursor.line.checked_sub(self.top).filter(|row| *row < height)?;
        let column = x.checked_sub(self.left)?;
        Some(Position::new(text.x + u16::try_from(column).ok()?, text.y + u16::try_from(row).ok()?))
    }
}

/// Columns `c` takes: a tab four, wherever it is; a control character
/// none.
fn width(c: char) -> usize {
    if c == '\t' { 4 } else { c.width().unwrap_or(0) }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn with(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    fn typed(editor: &mut CodeEditor, text: &str) {
        for c in text.chars() {
            let code = if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) };
            editor.key(key(code));
        }
    }

    #[test]
    fn keeps_the_indent_and_undoes_a_word_at_a_time() {
        let mut editor = CodeEditor::default();
        typed(&mut editor, "select *\n");
        editor.key(key(KeyCode::Tab));
        typed(&mut editor, "from t\nwhere");
        assert_eq!(editor.text(), "select *\n    from t\n    where");
        editor.key(with(KeyCode::Char('z'), KeyModifiers::CONTROL));
        assert_eq!(editor.text(), "select *\n    from t\n    ");
        editor.key(with(KeyCode::Char('y'), KeyModifiers::CONTROL));
        assert_eq!(editor.text(), "select *\n    from t\n    where");
        // Backspace in an indent goes back to the stop before.
        editor.key(key(KeyCode::Home));
        editor.key(key(KeyCode::Backspace));
        assert_eq!(editor.text(), "select *\n    from t\nwhere");
    }

    #[test]
    fn selects_with_shift_and_types_over_it() {
        let mut editor = CodeEditor::default();
        editor.set_text("select id from users");
        editor.key(with(KeyCode::Left, KeyModifiers::CONTROL | KeyModifiers::SHIFT));
        assert_eq!(editor.selected_text().as_deref(), Some("users"));
        assert_eq!(editor.selection(), Some(15..20));
        typed(&mut editor, "t");
        assert_eq!(editor.text(), "select id from t");
        editor.key(with(KeyCode::Char('a'), KeyModifiers::CONTROL));
        let copied = editor.key(with(KeyCode::Char('x'), KeyModifiers::CONTROL));
        assert_eq!(copied, EditorOutcome::Copy("select id from t".into()));
        assert!(editor.is_empty());
    }

    #[test]
    fn comments_lines_out_and_in() {
        let mut editor = CodeEditor::default();
        editor.set_text("  select 1\n  from t");
        editor.key(with(KeyCode::Char('a'), KeyModifiers::CONTROL));
        editor.key(with(KeyCode::Char('/'), KeyModifiers::CONTROL));
        assert_eq!(editor.text(), "  -- select 1\n  -- from t");
        editor.key(with(KeyCode::Char('7'), KeyModifiers::CONTROL));
        assert_eq!(editor.text(), "  select 1\n  from t");
        editor.place_at(0);
        editor.key(with(KeyCode::Char('d'), KeyModifiers::CONTROL));
        assert_eq!(editor.text(), "  select 1\n  select 1\n  from t");
    }

    #[test]
    fn bytes_and_places_agree() {
        let mut editor = CodeEditor::default();
        editor.set_text("é1\nab");
        assert_eq!(editor.cursor(), 6);
        editor.place_at(2);
        assert_eq!(editor.cursor, Point { line: 0, column: 1 });
        editor.place_at(4);
        assert_eq!(editor.cursor, Point { line: 1, column: 0 });
        editor.insert("x\r\ny");
        assert_eq!(editor.text(), "é1\nx\nyab");
    }

    #[test]
    fn an_exact_text_keeps_its_tabs_and_line_ends() {
        let text = "a\tb\r\nc\u{1}\n";
        let mut editor = CodeEditor::exact(text);
        assert_eq!(editor.text(), text);
        editor.insert("x\ty");
        assert_eq!(editor.text(), format!("{text}x\ty"));
        let area = Rect::new(0, 0, 20, 4);
        let mut buf = Buffer::empty(area);
        editor.render(area, &mut buf, &EditorStyle::default(), &Decoration::default());
        let line: String = (5..12).map(|x| buf[(x, 0)].symbol().to_owned()).collect();
        assert_eq!(line, "a    b ");
    }

    #[test]
    fn draws_numbers_and_the_cursor() {
        let mut editor = CodeEditor::default();
        editor.set_text("select 1;\nselect 2;");
        let area = Rect::new(0, 0, 20, 3);
        let mut buf = Buffer::empty(area);
        let note =
            Decoration { note: Some((18, "✓ 3 ms", Style::new())), ..Decoration::default() };
        let cursor = editor.render(area, &mut buf, &EditorStyle::default(), &note);
        assert_eq!(cursor, Some(Position::new(14, 1)));
        let row: String = (0..20).map(|x| buf[(x, 1)].symbol().to_owned()).collect();
        assert_eq!(row.trim_end(), " 2   select 2;  ✓ 3");
        // A click on the first line, past its end.
        editor.press(19, 0, false);
        assert_eq!(editor.cursor(), 9);
    }
}
