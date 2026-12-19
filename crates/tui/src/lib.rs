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
mod keys;
mod pointer;
mod screen_guard;
mod selection;
mod sextants;
mod sharing;
mod table_tabs;
mod theme;
mod thumbnails;
mod views;
mod widgets;

pub use app::{Options, run};
pub use error::{Error, Result};
