//! Terminal screens and input as plain data.
//!
//! What a user interface draws (a [`Screen`]) and sends to a terminal
//! (keys, mouse, scrolling, sizes), with no emulator or process behind it,
//! so interfaces and the protocol do not depend on the emulation backend.

mod input;
mod screen;

pub use input::{KeyCode, KeyInput, Modifiers, MouseAction, MouseButton, MouseInput};
pub use screen::{
    Attrs, Cell, CellWidth, Color, Cursor, CursorShape, GridSize, Rgb, Screen, ScreenInfo,
    ScrollPosition, TerminalColors,
};

/// Viewport scrolling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scroll {
    /// Scroll by a number of rows; negative scrolls up into the history.
    Lines(isize),
    /// Show the history from this row on (0 is the oldest row).
    To(u64),
    /// Back to the live screen.
    Bottom,
}
