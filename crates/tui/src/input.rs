//! Translation of crossterm input into toolkit-independent terminal input.

use crossterm::event::{
    KeyCode as CtKey, KeyEvent, KeyEventKind, KeyModifiers, MouseButton as CtButton,
};
use screen::{KeyCode, KeyInput, Modifiers, MouseButton};

/// Converts a key press for delivery to a terminal; `None` for releases and
/// keys a terminal program cannot receive.
pub fn key_input(event: KeyEvent) -> Option<KeyInput> {
    if event.kind == KeyEventKind::Release {
        return None;
    }
    let mut modifiers = modifiers(event.modifiers);
    let code = match event.code {
        CtKey::Char(c) => KeyCode::Char(c),
        CtKey::Enter => KeyCode::Enter,
        CtKey::Tab => KeyCode::Tab,
        CtKey::BackTab => {
            modifiers |= Modifiers::SHIFT;
            KeyCode::Tab
        }
        CtKey::Backspace => KeyCode::Backspace,
        CtKey::Esc => KeyCode::Escape,
        CtKey::Up => KeyCode::Up,
        CtKey::Down => KeyCode::Down,
        CtKey::Left => KeyCode::Left,
        CtKey::Right => KeyCode::Right,
        CtKey::Home => KeyCode::Home,
        CtKey::End => KeyCode::End,
        CtKey::PageUp => KeyCode::PageUp,
        CtKey::PageDown => KeyCode::PageDown,
        CtKey::Insert => KeyCode::Insert,
        CtKey::Delete => KeyCode::Delete,
        CtKey::F(n) => KeyCode::F(n),
        _ => return None,
    };
    Some(KeyInput::new(code, modifiers))
}

pub fn modifiers(mods: KeyModifiers) -> Modifiers {
    let mut result = Modifiers::empty();
    result.set(Modifiers::SHIFT, mods.contains(KeyModifiers::SHIFT));
    result.set(Modifiers::ALT, mods.contains(KeyModifiers::ALT));
    result.set(Modifiers::CTRL, mods.contains(KeyModifiers::CONTROL));
    result.set(Modifiers::SUPER, mods.contains(KeyModifiers::SUPER));
    result
}

pub fn mouse_button(button: CtButton) -> MouseButton {
    match button {
        CtButton::Left => MouseButton::Left,
        CtButton::Right => MouseButton::Right,
        CtButton::Middle => MouseButton::Middle,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_tab_becomes_shift_tab() {
        let input = key_input(KeyEvent::new(CtKey::BackTab, KeyModifiers::SHIFT));
        assert_eq!(input, Some(KeyInput::new(KeyCode::Tab, Modifiers::SHIFT)));
    }

    #[test]
    fn releases_are_ignored() {
        let mut event = KeyEvent::new(CtKey::Char('a'), KeyModifiers::NONE);
        event.kind = KeyEventKind::Release;
        assert_eq!(key_input(event), None);
    }
}
