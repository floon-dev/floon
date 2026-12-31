//! An editor of code, as an IDE has: lines that don't wrap, numbered in
//! a gutter, coloured by the caller, a selection by Shift and the mouse,
//! undo, and the editing keys of IDEs.

use std::ops::Range;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::Style,
};
use unicode_width::UnicodeWidthChar;

use super::{
    ListScroll,
    text_buffer::{Edit, EditorOutcome, Point, TextBuffer},
};

/// Spaces an indent is.
const INDENT: usize = 4;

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

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CodeEditor {
    buffer: TextBuffer,
    /// The column on screen up and down keep to.
    goal: Option<usize>,
    /// The first line shown, and the first column of text.
    top: usize,
    left: usize,
    /// Its scrollbar, where the caller draws one.
    bar: ListScroll,
    /// The text's area as last drawn, past the gutter.
    area: Rect,
    /// Scrolled by the wheel: the cursor need not show.
    scrolled: bool,
}

impl CodeEditor {
    /// An editor of `text` to the last character: untouched, it gives
    /// back the same.
    #[must_use]
    pub fn exact(text: &str) -> Self {
        Self { buffer: TextBuffer::exact(text), ..Self::default() }
    }

    #[must_use]
    pub fn text(&self) -> String {
        self.buffer.text()
    }

    /// Replaces the text, the cursor at its end; undo forgets.
    pub fn set_text(&mut self, text: &str) {
        let mut buffer = std::mem::take(&mut self.buffer);
        buffer.set_text(text);
        *self = Self { buffer, ..Self::default() };
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.buffer.is_empty()
    }

    /// Raised by every change of the text.
    #[must_use]
    pub fn version(&self) -> u64 {
        self.buffer.version()
    }

    /// The cursor, in bytes of the text.
    #[must_use]
    pub fn cursor(&self) -> usize {
        self.buffer.cursor()
    }

    /// The selection, in bytes of the text, if any.
    #[must_use]
    pub fn selection(&self) -> Option<Range<usize>> {
        self.buffer.selection()
    }

    /// Selects the range of bytes, the cursor at its end.
    #[cfg(test)]
    pub fn select(&mut self, range: Range<usize>) {
        self.buffer.select(range);
        self.show_cursor();
    }

    /// Puts the cursor at a byte of the text.
    pub fn place_at(&mut self, offset: usize) {
        self.buffer.place_at(offset);
        self.show_cursor();
    }

    /// The selected text, if any.
    #[cfg(test)]
    pub fn selected_text(&self) -> Option<String> {
        self.buffer.selected_text()
    }

    /// Inserts text at the cursor, in place of the selection: typed or
    /// pasted.
    pub fn insert(&mut self, text: &str) {
        self.buffer.insert(text);
        self.show_cursor();
    }

    /// A new line, as indented as the one it breaks.
    fn new_line(&mut self) {
        self.buffer.remember(Edit::Other);
        let line = &self.buffer.lines[self.buffer.cursor.line];
        let indent: String = line.chars().take_while(|c| *c == ' ').collect();
        let indent = &indent[..indent.len().min(self.buffer.byte(self.buffer.cursor))];
        self.buffer.put(&format!("\n{indent}"));
    }

    /// Back to the indent before, through spaces of one.
    fn unindent(&mut self) -> bool {
        let before =
            &self.buffer.lines[self.buffer.cursor.line][..self.buffer.byte(self.buffer.cursor)];
        if before.is_empty() || !before.bytes().all(|byte| byte == b' ') {
            return false;
        }
        let back = (before.len() - 1) % INDENT + 1;
        let cursor = self.buffer.cursor;
        self.buffer.delete_to(Point { column: cursor.column - back, ..cursor });
        true
    }

    /// Indents the selected lines, or the cursor to the next stop.
    fn indent(&mut self) {
        self.buffer.remember(Edit::Other);
        if self.buffer.selected().is_none() {
            let spaces = INDENT - self.column_x(self.buffer.cursor) % INDENT;
            self.buffer.put(&" ".repeat(spaces));
            return;
        }
        for line in self.buffer.touched() {
            self.buffer.lines[line].insert_str(0, &" ".repeat(INDENT));
            self.buffer.shift(line, 0, INDENT.cast_signed());
        }
    }

    fn outdent(&mut self) {
        self.buffer.remember(Edit::Other);
        for line in self.buffer.touched() {
            let spaces =
                self.buffer.lines[line].chars().take(INDENT).take_while(|c| *c == ' ').count();
            self.buffer.lines[line].drain(..spaces);
            self.buffer.shift(line, 0, -spaces.cast_signed());
        }
    }

    /// Comments the lines out with `--`, or in again if all are.
    fn toggle_comment(&mut self) {
        self.buffer.remember(Edit::Other);
        let lines = self.buffer.touched();
        let commented = |line: &String| line.trim_start().starts_with("--");
        let all =
            self.buffer.lines[lines.clone()].iter().filter(|l| !l.trim().is_empty()).all(commented);
        // At the least indent of them, as IDEs do.
        let indent = self.buffer.lines[lines.clone()]
            .iter()
            .filter(|line| !line.trim().is_empty())
            .map(|line| line.len() - line.trim_start().len())
            .min()
            .unwrap_or(0);
        for line in lines.clone() {
            let text = &mut self.buffer.lines[line];
            if all {
                let at = text.len() - text.trim_start().len();
                let width = if text[at..].starts_with("-- ") { 3 } else { 2 };
                if text[at..].starts_with("--") {
                    text.replace_range(at..at + width, "");
                    self.buffer.shift(line, at, -width.cast_signed());
                }
            } else if !text.trim().is_empty() {
                text.insert_str(indent, "-- ");
                self.buffer.shift(line, indent, 3);
            }
        }
        // Alone on a line, the cursor goes down one, to comment the next.
        if self.buffer.selected().is_none() && self.buffer.cursor.line + 1 < self.buffer.lines.len()
        {
            self.buffer.cursor.line += 1;
            self.buffer.cursor.column =
                self.buffer.cursor.column.min(self.buffer.chars(self.buffer.cursor.line));
        }
    }

    /// Duplicates the selection, or the cursor's line below it.
    fn duplicate(&mut self) {
        self.buffer.remember(Edit::Other);
        if let Some((text, (_, end))) = self.buffer.selected_text().zip(self.buffer.selected()) {
            // After it, selected in turn.
            self.buffer.cursor = end;
            self.buffer.anchor = None;
            self.buffer.put(&text);
            self.buffer.anchor = Some(end);
            return;
        }
        let line = self.buffer.lines[self.buffer.cursor.line].clone();
        self.buffer.lines.insert(self.buffer.cursor.line + 1, line);
        self.buffer.cursor.line += 1;
    }

    /// The column on screen of a point, past wide chars.
    fn column_x(&self, point: Point) -> usize {
        self.buffer.lines[point.line].chars().take(point.column).map(width).sum()
    }

    /// The char of `line` at column `x` on screen.
    fn column_at(&self, line: usize, x: usize) -> usize {
        let mut column = 0;
        let mut seen = 0;
        for c in self.buffer.lines[line].chars() {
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
        if !keep_goal {
            self.goal = None;
        }
        self.buffer.go(to, select);
        self.scrolled = false;
    }

    fn vertical(&mut self, lines: isize, select: bool) {
        let goal = *self.goal.get_or_insert(self.column_x(self.buffer.cursor));
        let last = self.buffer.lines.len() - 1;
        let to = match self.buffer.cursor.line.checked_add_signed(lines) {
            Some(line) if line <= last => Point { line, column: self.column_at(line, goal) },
            // Past the first or the last line: to its start or end.
            _ if lines < 0 => Point::default(),
            _ => self.buffer.end(),
        };
        self.go(to, select, true);
    }

    /// Home: to the first char that is not a space, then the line's start.
    fn home(&self) -> Point {
        let first =
            self.buffer.lines[self.buffer.cursor.line].chars().take_while(|c| *c == ' ').count();
        let column = if self.buffer.cursor.column == first { 0 } else { first };
        Point { column, ..self.buffer.cursor }
    }

    /// Applies a key; says what came of it.
    pub fn key(&mut self, key: KeyEvent) -> EditorOutcome {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let page = isize::try_from(self.area.height.max(2)).unwrap_or(2) - 1;
        match key.code {
            KeyCode::Up if ctrl => self.scroll(-1),
            KeyCode::Down if ctrl => self.scroll(1),
            KeyCode::Up => self.vertical(-1, shift),
            KeyCode::Down => self.vertical(1, shift),
            KeyCode::PageUp => self.vertical(-page, shift),
            KeyCode::PageDown => self.vertical(page, shift),
            KeyCode::Home if !ctrl => self.go(self.home(), shift, false),
            KeyCode::End if !ctrl => {
                let end = Point {
                    column: self.buffer.chars(self.buffer.cursor.line),
                    ..self.buffer.cursor
                };
                self.go(end, shift, false);
            }
            _ => {
                let outcome = self.edit(key);
                if outcome != EditorOutcome::Ignored {
                    self.show_cursor();
                }
                return outcome;
            }
        }
        EditorOutcome::Handled
    }

    /// Applies a key that changes the text or goes sideways.
    fn edit(&mut self, key: KeyEvent) -> EditorOutcome {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            KeyCode::Char('d') if ctrl => self.duplicate(),
            // Ctrl+/ arrives as Ctrl+7 from most terminals.
            KeyCode::Char('/' | '7') if ctrl => self.toggle_comment(),
            KeyCode::Enter if key.modifiers.is_empty() => self.new_line(),
            KeyCode::Tab => self.indent(),
            KeyCode::BackTab => self.outdent(),
            KeyCode::Backspace
                if !ctrl && !alt && self.buffer.selected().is_none() && self.unindent() => {}
            _ => return self.buffer.key(key),
        }
        EditorOutcome::Handled
    }

    /// The cursor moved: it comes into view, and up and down start from it.
    fn show_cursor(&mut self) {
        self.goal = None;
        self.scrolled = false;
    }

    /// The wheel turned: the lines scroll, the cursor stays.
    pub fn scroll(&mut self, lines: isize) {
        let last = self.buffer.lines.len().saturating_sub(usize::from(self.area.height.max(1)));
        self.top = self.top.saturating_add_signed(lines).min(last);
        self.scrolled = true;
    }

    /// Its scrollbar in `track`, to draw once the text is, and how many
    /// lines it is of.
    pub fn scrollbar(&mut self, track: Rect) -> (&ListScroll, usize) {
        let lines = self.buffer.lines.len();
        self.bar.offset = self.top;
        self.bar.layout(self.area.height, track, lines, None);
        (&self.bar, lines)
    }

    /// A press on its scrollbar at screen row `row`: how far below the
    /// thumb's top it is held, if there is one.
    pub fn grab(&mut self, row: u16) -> Option<u16> {
        let grab = self.bar.grab(row, self.buffer.lines.len())?;
        self.follow_bar();
        Some(grab)
    }

    /// Drags the scrollbar's thumb, held `grab` rows below its top, to
    /// screen row `row`.
    pub fn drag_bar(&mut self, row: u16, grab: u16) {
        self.bar.drag(row, grab, self.buffer.lines.len());
        self.follow_bar();
    }

    /// The lines scroll to where the scrollbar is; the cursor stays.
    fn follow_bar(&mut self) {
        self.top = self.bar.offset;
        self.scrolled = true;
    }

    /// The place on screen `(x, y)` points at, in the area last drawn.
    fn at(&self, x: u16, y: u16) -> Point {
        let line = (self.top + usize::from(y.saturating_sub(self.area.y)))
            .min(self.buffer.lines.len() - 1);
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
        self.buffer.select_word(at);
    }

    /// Scrolls a text of `room` by `height` so that the cursor shows.
    fn reveal_cursor(&mut self, room: usize, height: usize) {
        let line = self.buffer.cursor.line;
        if !self.scrolled {
            if line < self.top {
                self.top = line;
            } else if line >= self.top + height {
                self.top = line + 1 - height;
            }
        }
        self.top = self.top.min(self.buffer.lines.len().saturating_sub(1));
        let x = self.column_x(self.buffer.cursor);
        if x < self.left {
            self.left = x;
        } else if x >= self.left + room {
            self.left = x + 1 - room;
        }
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
        let digits = self.buffer.lines.len().to_string().len().max(2);
        // The numbers, a mark and a space before the text.
        let gutter = u16::try_from(digits + 3).unwrap_or(u16::MAX);
        if area.width <= gutter + 2 || area.height == 0 {
            return None;
        }
        let text = Rect { x: area.x + gutter, width: area.width - gutter, ..area };
        self.area = text;
        let room = usize::from(text.width);
        self.reveal_cursor(room, text.height.into());

        let selection = self.buffer.selected();
        let marked = decoration.marked.as_ref().map(|(range, style)| {
            (self.buffer.point(range.start).line..=self.buffer.point(range.end).line, *style)
        });
        let mut line_start: usize =
            self.buffer.lines[..self.top].iter().map(|line| line.len() + 1).sum();
        let mut styles = decoration.styles.iter().peekable();
        for (y, index) in (text.y..text.bottom()).zip(self.top..self.buffer.lines.len()) {
            let line = &self.buffer.lines[index];
            let line_end = line_start + line.len();
            // The gutter: the number, then the mark.
            let number = (index + 1).to_string();
            let number_style =
                if index == self.buffer.cursor.line { style.current_number } else { style.gutter };
            let number_x = area.x + u16::try_from(digits - number.len()).unwrap_or(0);
            buf.set_string(number_x, y, &number, number_style);
            if let Some((lines, mark)) = &marked
                && lines.contains(&index)
            {
                buf.set_string(area.x + u16::try_from(digits).unwrap_or(0) + 1, y, "▎", *mark);
            }
            if index == self.buffer.cursor.line && selection.is_none() {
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
        let rows = usize::from(text.height);
        let row = self.buffer.cursor.line.checked_sub(self.top).filter(|row| *row < rows)?;
        let column = self.column_x(self.buffer.cursor).checked_sub(self.left)?;
        Some(Position::new(text.x + u16::try_from(column).ok()?, text.y + u16::try_from(row).ok()?))
    }
}

/// Columns `c` takes: a tab four, wherever it is; a control character
/// none.
pub(super) fn width(c: char) -> usize {
    if c == '\t' { 4 } else { c.width().unwrap_or(0) }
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
        assert_eq!(editor.buffer.cursor, Point { line: 0, column: 1 });
        editor.place_at(4);
        assert_eq!(editor.buffer.cursor, Point { line: 1, column: 0 });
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
