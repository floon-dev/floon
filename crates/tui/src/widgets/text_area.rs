//! A text field of several lines, e.g. for a commit message: lines wrap
//! at the field's width, Enter starts a new one.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::Style,
};
use unicode_width::UnicodeWidthChar;

/// Editable text with a cursor, a char index into it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextArea {
    chars: Vec<char>,
    cursor: usize,
    /// First row shown, of the rows the text wraps into.
    top: usize,
    /// Width the text was last wrapped at, for moving up and down.
    width: usize,
}

impl TextArea {
    #[must_use]
    pub fn value(&self) -> String {
        self.chars.iter().collect()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.chars.iter().all(|c| c.is_whitespace())
    }

    pub fn clear(&mut self) {
        *self = Self { width: self.width, ..Self::default() };
    }

    /// Inserts text (typed or pasted) at the cursor; tabs become spaces
    /// and other control characters go.
    pub fn insert(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\t', "    ");
        let chars: Vec<char> = text.chars().filter(|c| *c == '\n' || !c.is_control()).collect();
        let count = chars.len();
        self.chars.splice(self.cursor..self.cursor, chars);
        self.cursor += count;
    }

    /// Applies an editing key; returns whether it was handled.
    pub fn handle_key(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char(c) if !ctrl => self.insert(&c.to_string()),
            KeyCode::Enter if key.modifiers.is_empty() => self.insert("\n"),
            KeyCode::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                self.chars.remove(self.cursor);
            }
            KeyCode::Delete if self.cursor < self.chars.len() => {
                self.chars.remove(self.cursor);
            }
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(self.chars.len()),
            KeyCode::Up => self.vertical(-1),
            KeyCode::Down => self.vertical(1),
            KeyCode::Home => self.cursor = self.line_start(),
            KeyCode::End => self.cursor = self.line_end(),
            KeyCode::Char('a') if ctrl => self.cursor = self.line_start(),
            KeyCode::Char('e') if ctrl => self.cursor = self.line_end(),
            KeyCode::Char('u') if ctrl => {
                let start = self.line_start();
                self.chars.drain(start..self.cursor);
                self.cursor = start;
            }
            KeyCode::Backspace | KeyCode::Delete => {}
            _ => return false,
        }
        true
    }

    fn line_start(&self) -> usize {
        self.chars[..self.cursor].iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1)
    }

    fn line_end(&self) -> usize {
        self.chars[self.cursor..]
            .iter()
            .position(|c| *c == '\n')
            .map_or(self.chars.len(), |i| self.cursor + i)
    }

    /// Moves the cursor `delta` rows up or down, to the same column.
    fn vertical(&mut self, delta: isize) {
        let rows = self.rows(self.width.max(1));
        let (row, column) = locate(&self.chars, &rows, self.cursor);
        let Some(target) = row.checked_add_signed(delta).filter(|row| *row < rows.len()) else {
            // Past the first or last row: to its start or end.
            self.cursor = if delta < 0 { 0 } else { self.chars.len() };
            return;
        };
        let (start, end) = rows[target];
        let mut x = 0;
        let mut at = start;
        while at < end && x + char_width(self.chars[at]) <= column {
            x += char_width(self.chars[at]);
            at += 1;
        }
        self.cursor = at;
    }

    /// The rows the text wraps into at `width`, as char ranges without
    /// their line break. Words wrap where they can.
    fn rows(&self, width: usize) -> Vec<(usize, usize)> {
        let mut rows = Vec::new();
        let mut start = 0;
        loop {
            let end = self.chars[start..]
                .iter()
                .position(|c| *c == '\n')
                .map_or(self.chars.len(), |i| start + i);
            let mut row_start = start;
            loop {
                let mut x = 0;
                let mut at = row_start;
                while at < end && x + char_width(self.chars[at]) <= width {
                    x += char_width(self.chars[at]);
                    at += 1;
                }
                if at >= end {
                    rows.push((row_start, end));
                    break;
                }
                // Back to after the last space, if the row has one.
                let wrap = self.chars[row_start..at]
                    .iter()
                    .rposition(|c| *c == ' ')
                    .map_or(at, |space| row_start + space + 1)
                    .max(row_start + 1);
                rows.push((row_start, wrap));
                row_start = wrap;
            }
            if end == self.chars.len() {
                return rows;
            }
            start = end + 1;
        }
    }

    /// How many rows the text takes at `width`.
    #[must_use]
    pub fn height(&self, width: u16) -> usize {
        self.rows(usize::from(width.saturating_sub(1)).max(1)).len()
    }

    /// Draws the text in `area`, scrolled so that the cursor shows; returns
    /// where the cursor is.
    pub fn render(&mut self, area: Rect, buf: &mut Buffer, style: Style) -> Position {
        // A column stays free for the cursor at the end of a full row.
        self.width = usize::from(area.width.saturating_sub(1)).max(1);
        let rows = self.rows(self.width);
        let (row, column) = locate(&self.chars, &rows, self.cursor);
        let height = usize::from(area.height).max(1);
        if row < self.top {
            self.top = row;
        } else if row >= self.top + height {
            self.top = row + 1 - height;
        }
        for (y, (start, end)) in (area.y..area.bottom()).zip(rows.iter().skip(self.top)) {
            let text: String = self.chars[*start..*end].iter().collect();
            buf.set_stringn(area.x, y, &text, usize::from(area.width), style);
        }
        let x = u16::try_from(column).unwrap_or(u16::MAX);
        let y = u16::try_from(row - self.top).unwrap_or(0);
        Position::new((area.x + x).min(area.right().saturating_sub(1)), area.y + y)
    }
}

fn char_width(c: char) -> usize {
    c.width().unwrap_or(0)
}

/// The row of the char index `cursor` among `rows` of `chars`, and its
/// column on screen: wide chars take two.
fn locate(chars: &[char], rows: &[(usize, usize)], cursor: usize) -> (usize, usize) {
    // The last row that starts at or before the cursor; a cursor at the
    // end of a wrapped row shows at the start of the next.
    let row = rows.iter().rposition(|(start, _)| *start <= cursor).unwrap_or(0);
    let start = rows.get(row).map_or(0, |(start, _)| *start).min(cursor);
    let column = chars[start..cursor.min(chars.len())].iter().map(|c| char_width(*c)).sum();
    (row, column)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn lines_wrap_at_words_and_the_cursor_moves_between_them() {
        let mut area = TextArea::default();
        area.insert("Fix the bug\n\nIt crashed");
        // A word longer than the row is broken.
        assert_eq!(area.rows(6), [(0, 4), (4, 8), (8, 11), (12, 12), (13, 16), (16, 22), (22, 23)]);
        let mut buf = Buffer::empty(Rect::new(0, 0, 7, 3));
        let cursor = area.render(Rect::new(0, 0, 7, 3), &mut buf, Style::new());
        // The end of the text, scrolled into view on the last row.
        assert_eq!(cursor, Position::new(1, 2));
        area.handle_key(key(KeyCode::Up));
        area.handle_key(key(KeyCode::Up));
        area.handle_key(key(KeyCode::Home));
        area.insert("> ");
        assert_eq!(area.value(), "Fix the bug\n\n> It crashed");
        assert!(!area.is_empty());
        area.clear();
        assert!(area.is_empty());
    }

    #[test]
    fn enter_breaks_lines_and_backspace_joins_them() {
        let mut area = TextArea::default();
        area.insert("ab");
        area.handle_key(key(KeyCode::Left));
        area.handle_key(key(KeyCode::Enter));
        assert_eq!(area.value(), "a\nb");
        area.handle_key(key(KeyCode::Backspace));
        assert_eq!(area.value(), "ab");
        area.insert("\tc\u{7}");
        assert_eq!(area.value(), "a    cb");
    }

    #[test]
    fn the_cursor_goes_past_wide_chars_by_their_width() {
        let mut area = TextArea::default();
        area.insert("日本\nabcde");
        let mut buf = Buffer::empty(Rect::new(0, 0, 10, 3));
        area.render(Rect::new(0, 0, 10, 3), &mut buf, Style::new());
        area.handle_key(key(KeyCode::Up));
        area.handle_key(key(KeyCode::End));
        assert_eq!(
            area.render(Rect::new(0, 0, 10, 3), &mut buf, Style::new()),
            Position::new(4, 0)
        );
        // Down keeps the column on screen: after the fourth letter.
        area.handle_key(key(KeyCode::Down));
        area.insert("|");
        assert_eq!(area.value(), "日本\nabcd|e");
    }
}
