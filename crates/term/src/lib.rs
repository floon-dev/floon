//! Terminal sessions.
//!
//! A [`TerminalSession`] runs one child process in a pseudo-terminal and
//! emulates its screen. Each session owns a dedicated thread, because the
//! emulator backend is not thread-safe (`!Send`). The rest of the application
//! talks to it only through the cloneable [`TerminalHandle`] and reads the
//! latest [`Screen`] snapshot, which is plain data independent of the backend.

mod emulator;
mod error;
mod ghostty;
mod pty;
mod session;
mod status;

pub use emulator::{Emulator, EmulatorFactory};
pub use error::{Error, Result};
pub use ghostty::GhosttyEmulator;
pub use pty::{SpawnSpec, capture};
// The plain data the sessions take and give, re-exported for their users.
pub use screen::{
    Attrs, Cell, CellWidth, Color, Cursor, CursorShape, GridSize, KeyCode, KeyInput, Modifiers,
    MouseAction, MouseButton, MouseInput, Rgb, Screen, ScreenInfo, Scroll, ScrollPosition,
    TerminalColors,
};
pub use session::{EventSink, TerminalEvent, TerminalHandle, TerminalSession};
pub use status::ProgramStatus;
