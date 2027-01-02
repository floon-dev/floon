//! Puts the outer terminal into UI mode and reliably restores it,
//! also when the application panics.

use std::{
    cell::RefCell,
    io::{Write, stdout},
    rc::Rc,
};

use crate::theme::Depth;
use crossterm::{
    cursor::{Hide, SetCursorStyle, Show},
    event::{
        DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
        EnableFocusChange, EnableMouseCapture,
    },
    execute, queue,
    terminal::{BeginSynchronizedUpdate, EndSynchronizedUpdate},
};
use ratatui::{Frame, Terminal, backend::CrosstermBackend, layout::Size};

/// Owns the outer terminal while the UI runs; restores it on drop.
#[derive(Debug)]
pub struct ScreenGuard {
    terminal: Terminal<CrosstermBackend<Output>>,
    output: Output,
    colors: Depth,
}

impl ScreenGuard {
    pub fn enter() -> std::io::Result<Self> {
        install_panic_hook();
        // Its terminal writes to the screen as it draws; ours a frame at once.
        drop(ratatui::try_init()?);
        let output = Output::default();
        let terminal = Terminal::new(CrosstermBackend::new(output.clone()))?;
        execute!(stdout(), EnableBracketedPaste, EnableMouseCapture, EnableFocusChange)?;
        crate::desktop::save_title();
        Ok(Self { terminal, output, colors: Depth::of_terminal() })
    }

    /// The size of the screen.
    pub fn size(&self) -> std::io::Result<Size> {
        self.terminal.size()
    }

    /// Draws a frame, and shows it as a whole.
    pub fn draw(&mut self, render: impl FnOnce(&mut Frame)) -> std::io::Result<()> {
        let colors = self.colors;
        self.terminal.draw(|frame| {
            render(frame);
            colors.fit(frame.buffer_mut());
        })?;
        self.output.show(&mut stdout().lock())
    }
}

/// What the terminal writes, kept until the frame is complete. Written as
/// it comes, the screen could be painted halfway: with the cursor beside
/// what was drawn last, a working icon say, before it is back in its place.
#[derive(Debug, Clone, Default)]
struct Output(Rc<RefCell<Vec<u8>>>);

impl Output {
    /// Writes the frame kept to `screen`, in one piece. Terminals that know
    /// synchronized updates paint it whole; in others the cursor is hidden
    /// until the frame's end shows it in its place.
    fn show(&self, screen: &mut impl Write) -> std::io::Result<()> {
        let mut kept = self.0.borrow_mut();
        if kept.is_empty() {
            return Ok(());
        }
        let mut frame = Vec::with_capacity(kept.len() + 32);
        queue!(frame, BeginSynchronizedUpdate, Hide)?;
        frame.append(&mut kept);
        queue!(frame, EndSynchronizedUpdate)?;
        screen.write_all(&frame)?;
        screen.flush()
    }
}

impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().write(bytes)
    }

    /// Nothing yet: [`Output::show`] does.
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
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
        SetCursorStyle::DefaultUserShape,
        Show
    );
    let _ = crate::pointer::Pointer::Default.apply();
    crate::desktop::restore_title();
    crate::desktop::color_cursor(None);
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

#[cfg(test)]
mod tests {
    use ratatui::{TerminalOptions, Viewport, layout::Rect};

    use super::*;

    /// Counts the writes that reach the screen.
    #[derive(Default)]
    struct Screen(Vec<Vec<u8>>);

    impl Write for Screen {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.push(bytes.to_vec());
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_frame_is_written_at_once_and_ends_with_the_cursor_in_its_place() {
        let output = Output::default();
        let viewport = Viewport::Fixed(Rect::new(0, 0, 20, 5));
        let backend = CrosstermBackend::new(output.clone());
        let mut terminal = Terminal::with_options(backend, TerminalOptions { viewport }).unwrap();
        let mut screen = Screen::default();
        for icon in ["a", "b"] {
            terminal
                .draw(|frame| {
                    frame.buffer_mut().set_string(2, 1, icon, ratatui::style::Style::new());
                    frame.set_cursor_position((9, 4));
                })
                .unwrap();
            output.show(&mut screen).unwrap();
        }
        assert_eq!(screen.0.len(), 2, "a write per frame");
        let frame = String::from_utf8(screen.0.pop().unwrap()).unwrap();
        assert!(frame.starts_with("\x1b[?2026h\x1b[?25l"), "{frame:?}");
        assert!(frame.ends_with("\x1b[?25h\x1b[5;10H\x1b[?2026l"), "{frame:?}");
    }
}
