//! A single-line text field.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::Style,
};
use unicode_width::UnicodeWidthStr;

/// Editable text with a cursor (a char index).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextInput {
    value: String,
    cursor: usize,
}

impl TextInput {
    /// A field containing `value`, with the cursor at the end.
    #[must_use]
    pub fn new(value: &str) -> Self {
        Self { value: value.to_owned(), cursor: value.chars().count() }
    }

    #[must_use]
    pub fn value(&self) -> &str {
        &self.value
    }

    /// Applies an editing key; returns whether it was handled.
    pub fn handle_key(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('u') if ctrl => {
                self.value = self.value.chars().skip(self.cursor).collect();
                self.cursor = 0;
            }
            KeyCode::Char('a') if ctrl => self.cursor = 0,
            KeyCode::Char('e') if ctrl => self.cursor = self.len(),
            KeyCode::Char(c) if !ctrl => self.insert(&c.to_string()),
            KeyCode::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                self.remove_at(self.cursor);
            }
            KeyCode::Delete if self.cursor < self.len() => self.remove_at(self.cursor),
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(self.len()),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.len(),
            _ => return false,
        }
        true
    }

    /// Inserts text (typed or pasted) at the cursor; line breaks become spaces.
    pub fn insert(&mut self, text: &str) {
        let text: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        let at = self.byte_index(self.cursor);
        self.value.insert_str(at, &text);
        self.cursor += text.chars().count();
    }

    /// Draws the field; returns the cursor position. Long text scrolls so
    /// that the cursor stays visible.
    pub fn render(&self, area: Rect, buf: &mut Buffer, style: Style) -> Position {
        let before: String = self.value.chars().take(self.cursor).collect();
        let width = usize::from(area.width.saturating_sub(1));
        let mut skip = 0;
        while before.chars().skip(skip).collect::<String>().width() > width {
            skip += 1;
        }
        let visible: String = self.value.chars().skip(skip).collect();
        buf.set_stringn(area.x, area.y, &visible, usize::from(area.width), style);
        let offset: String = before.chars().skip(skip).collect();
        let x = area.x + u16::try_from(offset.width()).unwrap_or(area.width);
        Position::new(x.min(area.right().saturating_sub(1)), area.y)
    }

    fn len(&self) -> usize {
        self.value.chars().count()
    }

    fn byte_index(&self, chars: usize) -> usize {
        self.value.char_indices().nth(chars).map_or(self.value.len(), |(i, _)| i)
    }

    fn remove_at(&mut self, chars: usize) {
        let at = self.byte_index(chars);
        self.value.remove(at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn edits_at_the_cursor() {
        let mut input = TextInput::new("héllo");
        input.handle_key(key(KeyCode::Left));
        input.handle_key(key(KeyCode::Backspace));
        input.handle_key(key(KeyCode::Char('L')));
        assert_eq!(input.value(), "hélLo");
        input.handle_key(key(KeyCode::Home));
        input.insert("a\nb ");
        assert_eq!(input.value(), "a b hélLo");
    }

    #[test]
    fn ctrl_u_deletes_to_start() {
        let mut input = TextInput::new("abc");
        input.handle_key(key(KeyCode::Left));
        input.handle_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        assert_eq!(input.value(), "c");
    }
}
