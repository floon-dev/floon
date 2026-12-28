//! The seam between sessions and a concrete terminal emulation backend.

use crate::{GridSize, KeyInput, MouseInput, Result, Screen, Scroll, TerminalColors};

/// A terminal emulator: parses program output, keeps the screen state and
/// encodes user input according to the modes the program requested.
///
/// Implementations may be `!Send`; a session creates and uses its emulator on
/// a single thread.
pub trait Emulator {
    /// Processes program output. Replies the program expects from the
    /// terminal (device reports, mode queries, …) are appended to `replies`
    /// and must be written back to the program.
    fn feed(&mut self, output: &[u8], replies: &mut Vec<u8>);

    /// Resizes the grid, reflowing content where supported.
    fn resize(&mut self, size: GridSize) -> Result<()>;

    /// Encodes a key press for the program, appending to `out`.
    fn encode_key(&mut self, key: KeyInput, out: &mut Vec<u8>) -> Result<()>;

    /// Encodes a mouse event if the program enabled mouse reporting.
    /// Returns whether anything was encoded.
    fn encode_mouse(&mut self, mouse: MouseInput, out: &mut Vec<u8>) -> Result<bool>;

    /// Encodes pasted text for the program (bracketed if requested), appending to `out`.
    fn encode_paste(&mut self, text: &str, out: &mut Vec<u8>) -> Result<()>;

    /// Encodes that the program got or lost the focus, if it asked to be told.
    fn encode_focus(&mut self, focused: bool, out: &mut Vec<u8>) -> Result<()>;

    /// Scrolls the viewport through the history.
    fn scroll(&mut self, scroll: Scroll);

    /// Sets the default colors programs see; `None` restores the built-in ones.
    fn set_colors(&mut self, colors: Option<&TerminalColors>) -> Result<()>;

    /// Returns a new snapshot if anything changed since the last call.
    fn snapshot(&mut self) -> Result<Option<Screen>>;
}

/// Creates an emulator on the session's thread.
pub type EmulatorFactory = Box<dyn FnOnce(GridSize) -> Result<Box<dyn Emulator>> + Send>;
