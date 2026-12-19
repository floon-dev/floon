//! A single-line text field.

use std::ops::Range;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Modifier, Style},
};
use unicode_width::UnicodeWidthStr;

/// Editable text with a cursor (a char index), and maybe a selection
/// from `anchor` to the cursor, which typing replaces.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextInput {
    value: String,
    cursor: usize,
    anchor: Option<usize>,
}

impl TextInput {
    /// A field containing `value`, with the cursor at the end.
    #[must_use]
    pub fn new(value: &str) -> Self {
        Self { value: value.to_owned(), cursor: value.chars().count(), anchor: None }
    }

    /// A field containing `value` with the chars in `selected` selected,
    /// e.g. a file's name without its extension.
    #[must_use]
    pub fn with_selection(value: &str, selected: Range<usize>) -> Self {
        let len = value.chars().count();
        let (start, end) = (selected.start.min(len), selected.end.min(len));
        Self { value: value.to_owned(), cursor: end, anchor: (start != end).then_some(start) }
    }

    /// The chars selected, if any.
    fn selection(&self) -> Option<Range<usize>> {
        let anchor = self.anchor.filter(|anchor| *anchor != self.cursor)?;
        Some(anchor.min(self.cursor)..anchor.max(self.cursor))
    }

    /// Removes the selected text; returns whether there was some.
    fn delete_selection(&mut self) -> bool {
        let Some(range) = self.selection() else {
            self.anchor = None;
            return false;
        };
        let (start, end) = (self.byte_index(range.start), self.byte_index(range.end));
        self.value.replace_range(start..end, "");
        self.cursor = range.start;
        self.anchor = None;
        true
    }

    /// Moves the cursor to `to`; with Shift the selection follows it,
    /// without, it ends.
    fn move_to(&mut self, to: usize, select: bool) {
        if select {
            self.anchor.get_or_insert(self.cursor);
        } else {
            self.anchor = None;
        }
        self.cursor = to.min(self.len());
    }

    /// The same field with a dot for each character, to show a password.
    #[must_use]
    pub fn masked(&self) -> Self {
        let value = "•".repeat(self.len());
        Self { value, cursor: self.cursor, anchor: self.anchor }
    }

    #[must_use]
    pub fn value(&self) -> &str {
        &self.value
    }

    /// Applies an editing key; returns whether it was handled.
    pub fn handle_key(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let selection = self.selection();
        match key.code {
            KeyCode::Char('u') if ctrl => {
                self.anchor = None;
                self.value = self.value.chars().skip(self.cursor).collect();
                self.cursor = 0;
            }
            KeyCode::Char('a') if ctrl => self.move_to(0, false),
            KeyCode::Char('e') if ctrl => self.move_to(self.len(), false),
            KeyCode::Char(c) if !ctrl => self.insert(&c.to_string()),
            KeyCode::Backspace | KeyCode::Delete if self.delete_selection() => {}
            KeyCode::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                self.remove_at(self.cursor);
            }
            KeyCode::Delete if self.cursor < self.len() => self.remove_at(self.cursor),
            // Without Shift, an arrow ends the selection at its side.
            KeyCode::Left => match selection {
                Some(range) if !shift => self.move_to(range.start, false),
                _ => self.move_to(self.cursor.saturating_sub(1), shift),
            },
            KeyCode::Right => match selection {
                Some(range) if !shift => self.move_to(range.end, false),
                _ => self.move_to(self.cursor + 1, shift),
            },
            KeyCode::Home => self.move_to(0, shift),
            KeyCode::End => self.move_to(self.len(), shift),
            _ => return false,
        }
        true
    }

    /// Inserts text (typed or pasted) at the cursor, in place of the
    /// selection; line breaks become spaces.
    pub fn insert(&mut self, text: &str) {
        self.delete_selection();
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
        if let Some(range) = self.selection() {
            let width_of = |chars: usize| {
                let text: String =
                    self.value.chars().skip(skip).take(chars.saturating_sub(skip)).collect();
                u16::try_from(text.width()).unwrap_or(u16::MAX)
            };
            let (start, end) = (width_of(range.start), width_of(range.end));
            let selected = Rect::new(area.x + start, area.y, end - start, 1).intersection(area);
            buf.set_style(selected, Style::new().add_modifier(Modifier::REVERSED));
        }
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
    fn typing_replaces_the_selection() {
        let mut input = TextInput::with_selection("main.rs", 0..4);
        input.handle_key(key(KeyCode::Char('l')));
        input.insert("ib");
        assert_eq!(input.value(), "lib.rs");
        // An arrow ends a selection at its side; Shift extends one.
        let mut input = TextInput::with_selection("main.rs", 0..4);
        input.handle_key(key(KeyCode::Left));
        input.handle_key(KeyEvent::new(KeyCode::End, KeyModifiers::SHIFT));
        input.handle_key(key(KeyCode::Backspace));
        assert_eq!(input.value(), "");
    }

    #[test]
    fn ctrl_u_deletes_to_start() {
        let mut input = TextInput::new("abc");
        input.handle_key(key(KeyCode::Left));
        input.handle_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        assert_eq!(input.value(), "c");
    }
}
