//! Configurable key bindings such as `"ctrl+q"`.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

/// A key combination parsed from the configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyBinding {
    code: KeyCode,
    modifiers: KeyModifiers,
}

impl KeyBinding {
    /// Parses `"ctrl+shift+q"`, `"alt+enter"`, `"f12"`, … Returns `Ok(None)`
    /// for an empty string (binding disabled).
    pub fn parse(text: &str) -> Result<Option<Self>, String> {
        let text = text.trim().to_ascii_lowercase();
        if text.is_empty() {
            return Ok(None);
        }
        let mut modifiers = KeyModifiers::NONE;
        // "+" itself is a key: "ctrl++".
        let (rest, key) = match text.strip_suffix("++") {
            Some(rest) => (rest, "+"),
            None if text == "+" => ("", "+"),
            None => text.rsplit_once('+').unwrap_or(("", text.as_str())),
        };
        if key.is_empty() {
            return Err(format!("no key in {text:?}"));
        }
        let parts = if rest.is_empty() { Vec::new() } else { rest.split('+').collect() };
        for part in parts {
            modifiers |= match part {
                "ctrl" | "control" => KeyModifiers::CONTROL,
                "alt" | "option" => KeyModifiers::ALT,
                "shift" => KeyModifiers::SHIFT,
                "super" | "cmd" => KeyModifiers::SUPER,
                other => return Err(format!("unknown modifier {other:?} in {text:?}")),
            };
        }
        let code = match key {
            "enter" => KeyCode::Enter,
            "esc" | "escape" => KeyCode::Esc,
            "tab" => KeyCode::Tab,
            "space" => KeyCode::Char(' '),
            "backspace" => KeyCode::Backspace,
            "delete" | "del" => KeyCode::Delete,
            "insert" | "ins" => KeyCode::Insert,
            "up" => KeyCode::Up,
            "down" => KeyCode::Down,
            "left" => KeyCode::Left,
            "right" => KeyCode::Right,
            "home" => KeyCode::Home,
            "end" => KeyCode::End,
            "pageup" | "pgup" => KeyCode::PageUp,
            "pagedown" | "pgdn" => KeyCode::PageDown,
            f if f.starts_with('f') && f.len() > 1 => {
                KeyCode::F(f[1..].parse().map_err(|_| format!("unknown key {key:?}"))?)
            }
            single if single.chars().count() == 1 => {
                KeyCode::Char(single.chars().next().unwrap_or(' '))
            }
            other => return Err(format!("unknown key {other:?}")),
        };
        Ok(Some(Self { code, modifiers }))
    }

    /// Whether a key press matches this binding.
    #[must_use]
    pub fn matches(self, event: &KeyEvent) -> bool {
        if event.kind == KeyEventKind::Release {
            return false;
        }
        let code = match event.code {
            KeyCode::Char(c) => KeyCode::Char(c.to_ascii_lowercase()),
            code => code,
        };
        // A character can imply Shift: it counts only if bound. Arrows and
        // the like tell it apart: Ctrl+Shift+Up is not Ctrl+Up.
        let shift = match self.code {
            KeyCode::Char(_) => self.modifiers & KeyModifiers::SHIFT,
            _ => KeyModifiers::SHIFT,
        };
        let relevant = event.modifiers
            & (KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER | shift);
        // Most terminals send Ctrl+Shift+T as Ctrl+T: they cannot tell
        // Shift with Ctrl and a letter. Such a binding takes both.
        let control_letter = matches!(self.code, KeyCode::Char(c) if c.is_ascii_alphabetic())
            && self.modifiers.contains(KeyModifiers::CONTROL);
        let ignored = if control_letter { KeyModifiers::SHIFT } else { KeyModifiers::NONE };
        code == self.code && relevant.difference(ignored) == self.modifiers.difference(ignored)
    }
}

/// A binding as written in the configuration, for people: `"ctrl+space"`
/// shows as `Ctrl+Space`.
#[must_use]
pub fn label(text: &str) -> String {
    let words = text.trim().split('+').map(|word| {
        let mut chars = word.chars();
        chars.next().map_or_else(String::new, |first| {
            first.to_uppercase().chain(chars.flat_map(char::to_lowercase)).collect()
        })
    });
    words.collect::<Vec<_>>().join("+")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bindings_read_well() {
        assert_eq!(label("ctrl+space"), "Ctrl+Space");
        assert_eq!(label(" ALT+F6 "), "Alt+F6");
    }

    #[test]
    fn parses_and_matches_combinations() {
        let quit = KeyBinding::parse("Ctrl+Q").unwrap().unwrap();
        assert!(quit.matches(&KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL)));
        assert!(!quit.matches(&KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE)));
        assert!(!quit.matches(&KeyEvent::new(
            KeyCode::Char('q'),
            KeyModifiers::CONTROL | KeyModifiers::ALT
        )));
    }

    #[test]
    fn control_shift_letters_take_what_terminals_send_without_shift() {
        let new_tab = KeyBinding::parse("ctrl+shift+t").unwrap().unwrap();
        let ctrl = KeyModifiers::CONTROL;
        assert!(new_tab.matches(&KeyEvent::new(KeyCode::Char('t'), ctrl)));
        assert!(new_tab.matches(&KeyEvent::new(KeyCode::Char('T'), ctrl | KeyModifiers::SHIFT)));
        assert!(!new_tab.matches(&KeyEvent::new(KeyCode::Char('t'), KeyModifiers::ALT)));
        // Arrows tell Shift apart.
        let left = KeyBinding::parse("ctrl+shift+left").unwrap().unwrap();
        assert!(left.matches(&KeyEvent::new(KeyCode::Left, ctrl | KeyModifiers::SHIFT)));
        assert!(!left.matches(&KeyEvent::new(KeyCode::Left, ctrl)));
        let up = KeyBinding::parse("ctrl+up").unwrap().unwrap();
        assert!(up.matches(&KeyEvent::new(KeyCode::Up, ctrl)));
        assert!(!up.matches(&KeyEvent::new(KeyCode::Up, ctrl | KeyModifiers::SHIFT)));
    }

    #[test]
    fn no_two_shortcuts_take_the_same_key() {
        let keys = serde_json::to_value(config::KeyConfig::default()).unwrap();
        let bound: Vec<_> = keys
            .as_object()
            .unwrap()
            .iter()
            .filter_map(|(name, key)| Some((name, KeyBinding::parse(key.as_str()?).unwrap()?)))
            .collect();
        for (name, key) in &bound {
            let pressed = KeyEvent::new(key.code, key.modifiers);
            let taken: Vec<_> = bound
                .iter()
                .filter(|(_, key)| key.matches(&pressed))
                .map(|(name, _)| name)
                .collect();
            assert_eq!(taken, [name]);
        }
    }

    #[test]
    fn empty_disables_and_garbage_is_reported() {
        assert_eq!(KeyBinding::parse(""), Ok(None));
        assert!(KeyBinding::parse("hyper+q").is_err());
        assert!(KeyBinding::parse("ctrl+").is_err());
        assert_eq!(KeyBinding::parse("f12").unwrap().unwrap().code, KeyCode::F(12));
        let plus = KeyBinding::parse("ctrl++").unwrap().unwrap();
        assert_eq!((plus.code, plus.modifiers), (KeyCode::Char('+'), KeyModifiers::CONTROL));
        assert_eq!(KeyBinding::parse("PgDn").unwrap().unwrap().code, KeyCode::PageDown);
        assert!(KeyBinding::parse("ctrl+shift+").is_err());
    }
}
