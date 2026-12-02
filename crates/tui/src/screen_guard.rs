//! Puts the outer terminal into UI mode and reliably restores it,
//! also when the application panics.

use std::io::stdout;

use crossterm::{
    cursor::SetCursorStyle,
    event::{
        DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
        EnableFocusChange, EnableMouseCapture,
    },
    execute,
};
use ratatui::DefaultTerminal;

/// Owns the outer terminal while the UI runs; restores it on drop.
#[derive(Debug)]
pub struct ScreenGuard {
    terminal: DefaultTerminal,
}

impl ScreenGuard {
    pub fn enter() -> std::io::Result<Self> {
        install_panic_hook();
        let terminal = ratatui::try_init()?;
        execute!(stdout(), EnableBracketedPaste, EnableMouseCapture, EnableFocusChange)?;
        crate::desktop::save_title();
        Ok(Self { terminal })
    }

    pub fn terminal(&mut self) -> &mut DefaultTerminal {
        &mut self.terminal
    }
}

impl Drop for ScreenGuard {
    fn drop(&mut self) {
        restore();
    }
}

fn restore() {
    // Best effort: there is nothing sensible to do if restoring fails.
    let _ = execute!(
        stdout(),
        DisableMouseCapture,
        DisableBracketedPaste,
        DisableFocusChange,
        SetCursorStyle::DefaultUserShape
    );
    let _ = crate::pointer::Pointer::Default.apply();
    crate::desktop::restore_title();
    ratatui::restore();
}

/// Restores the terminal before the default panic output is printed,
/// so the message is readable and the user's shell keeps working.
fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore();
        previous(info);
    }));
}
