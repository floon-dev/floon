//! Views: each draws one part of the screen and registers its interactive
//! areas. They read a [`ViewContext`] and draw with the primitives of
//! [`draw`] and [`text`].

mod context;
pub mod dialog;
pub mod draw;
pub mod empty;
pub mod file_icons;
pub mod files;
pub mod lines;
pub mod menu;
pub mod new_tab;
pub mod panels;
pub mod panes;
pub mod sessions;
pub mod sidebar;
pub mod text;
pub mod toast;
pub mod tools;
pub mod tooltip;
pub mod top_bar;
pub mod wording;

pub use context::{ViewContext, unix_now};
pub use draw::{
    Align, Button, ICON_BUTTON, Row, buttons_before, card, centered, fill_rounded, fill_row,
    floating_card, panel_card, panel_title, pill, pill_width, put, round_ends, slot, widen,
};
/// Text of the pills and headings for agents asking the user something.
pub const NEEDS_YOU: &str = "Needs you";

pub use text::{ago, display_path, file_size, text_width, truncate};
