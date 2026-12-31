//! Views: each draws one part of the screen and registers its interactive
//! areas. They read a [`ViewContext`] and draw with the primitives of
//! [`draw`] and [`text`].

pub mod branches;
pub mod changes;
pub mod commit_box;
pub mod commits_dialog;
pub mod connect;
pub mod connection_dialog;
pub mod console_output;
pub mod console_view;
mod context;
pub mod database;
pub mod dialog;
pub mod diff_lines;
pub mod diff_rows;
pub mod diff_view;
pub mod draw;
pub mod empty;
pub mod file_icons;
pub mod file_search;
pub mod files;
mod folder_list;
pub mod form;
pub mod grid;
pub mod inbox;
pub mod join;
pub mod lines;
pub mod linked;
pub mod menu;
pub mod new_tab;
pub mod panels;
pub mod panes;
pub mod picker;
pub mod placement;
mod plugin_card;
mod plugin_chart;
mod plugin_filters;
mod plugin_keys;
pub mod plugin_list;
mod plugin_section;
pub mod plugin_text;
pub mod plugin_view;
pub mod plugins_dialog;
pub mod project_settings;
pub mod qr;
pub mod question_dialog;
pub mod running;
pub mod screenshots;
pub mod share;
pub mod sheet;
pub mod shortcuts;
pub mod sidebar;
pub mod status_bar;
pub mod sync;
pub mod tab_switcher;
pub mod table_info;
pub mod table_view;
pub mod text;
pub mod toast;
pub mod tools;
pub mod tooltip;
pub mod top_bar;
pub mod value_view;
pub mod visit;
pub mod wording;

pub use context::{ViewContext, unix_now};
pub use draw::{
    Align, Button, ICON_BUTTON, Row, buttons_before, buttons_ending, card, centered,
    dialog_buttons, fill_rounded, fill_row, floating_card, letter_tile, lift_text, list_scrollbar,
    panel_title, pill, pill_width, put, round_ends, slot, widen,
};
/// Text of the pills and the list of agents asking the user something.
pub const NEEDS_YOU: &str = "Needs you";

pub use text::{ago, display_path, file_size, fit, grouped, text_width, took, truncate, wrap};
