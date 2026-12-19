//! Views: each draws one part of the screen and registers its interactive
//! areas. They read a [`ViewContext`] and draw with the primitives of
//! [`draw`] and [`text`].

pub mod branches;
pub mod changes;
pub mod commit_box;
pub mod commits_dialog;
pub mod connection_dialog;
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
pub mod grid;
pub mod join;
pub mod lines;
pub mod linked;
pub mod menu;
pub mod new_tab;
pub mod panels;
pub mod panes;
pub mod phone;
pub mod picker;
pub mod placement;
pub mod project_settings;
pub mod qr;
pub mod screenshots;
pub mod share;
pub mod shortcuts;
pub mod sidebar;
pub mod status_bar;
pub mod sync;
pub mod tab_switcher;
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
    dialog_buttons, fill_rounded, fill_row, floating_card, lift_text, list_scrollbar, panel_card,
    panel_title, pill, pill_width, put, round_ends, slot, widen,
};
/// Text of the pills and headings for agents asking the user something.
pub const NEEDS_YOU: &str = "Needs you";

pub use text::{ago, display_path, file_size, text_width, truncate};

/// A table's or a console's tab whose database is not there to show:
/// `message` says why, in the middle of the card.
pub fn waiting_sheet(
    tab_card: ratatui::layout::Rect,
    message: &str,
    buf: &mut ratatui::buffer::Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut crate::hit::HitMap,
) {
    let Some(main) = tab_sheet(tab_card, buf, ctx, hits) else { return };
    let width = text_width(message).min(main.width);
    let x = main.x + (main.width - width) / 2;
    put(buf, x, main.y + main.height / 2, message, ctx.theme.muted, main.right());
}

/// Draws the frame of a sheet shown in a tab in place of the terminals,
/// as a table or a console, lit as a focused terminal's is; returns what
/// is inside, if there is room for a sheet.
pub fn tab_sheet(
    tab_card: ratatui::layout::Rect,
    buf: &mut ratatui::buffer::Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut crate::hit::HitMap,
) -> Option<ratatui::layout::Rect> {
    use ratatui::widgets::{Clear, Widget};
    // Over the terminals, drawn beneath.
    Clear.render(tab_card, buf);
    let background = ctx.theme.background();
    widen(buf, tab_card, background);
    if let Some(background) = background {
        buf.set_style(tab_card, ratatui::style::Style::new().bg(background));
    }
    card(buf, tab_card, "", 0, ctx.focus_frame(), ratatui::style::Style::new());
    hits.add(tab_card, crate::hit::Hit::Overlay);
    let main = crate::geometry::card_inner(tab_card);
    (main.height >= 8 && main.width >= 30).then_some(main)
}
