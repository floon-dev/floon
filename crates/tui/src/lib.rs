//! The terminal user interface.

mod actions;
mod animation;
mod app;
mod clipboard;
mod desktop;
mod error;
mod geometry;
mod hit;
mod input;
mod json;
mod keys;
mod outer_colors;
mod outer_input;
mod panels;
mod plugin_keys;
mod plugin_uses;
mod plugin_views;
mod pointer;
mod screen_guard;
mod selection;
mod sextants;
mod sharing;
mod sheets;
mod theme;
mod thumbnails;
mod views;
mod widgets;

pub use app::{Ended, Options, run};
pub use error::{Error, Result};
pub use views::qr::for_print as qr_code;
