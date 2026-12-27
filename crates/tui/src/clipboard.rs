//! Copying and pasting text.
//!
//! Uses the system clipboard where available. Over SSH, or without a
//! display, copying falls back to OSC 52, which asks the outer terminal to
//! set its clipboard.

use base64::Engine;

pub struct Clipboard {
    /// Kept alive: on X11 the clipboard content belongs to this instance.
    system: Option<arboard::Clipboard>,
}

impl std::fmt::Debug for Clipboard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Clipboard").field("system", &self.system.is_some()).finish()
    }
}

impl Clipboard {
    pub fn new() -> Self {
        // A test leaves the user's alone.
        let none = cfg!(test) || crate::desktop::over_ssh();
        let system = if none { None } else { arboard::Clipboard::new().ok() };
        Self { system }
    }

    pub fn copy(&mut self, text: &str) -> std::io::Result<()> {
        if let Some(system) = &mut self.system
            && system.set_text(text).is_ok()
        {
            return Ok(());
        }
        let encoded = base64::engine::general_purpose::STANDARD.encode(text);
        crate::desktop::write_outer(&format!("\x1b]52;c;{encoded}\x07"))
    }

    /// Text from the system clipboard; `None` if unavailable (the outer
    /// terminal's own paste shortcut still works in that case).
    pub fn paste(&mut self) -> Option<String> {
        self.system.as_mut()?.get_text().ok()
    }
}
