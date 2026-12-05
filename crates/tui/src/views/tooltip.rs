//! A small hint floating next to the mouse pointer.

use super::{ViewContext, put, text_width};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    widgets::{Clear, Widget},
};

/// Draws `text` just below and right of `pointer`, kept on screen.
pub fn render(
    text: &str,
    pointer: Position,
    screen: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) -> Rect {
    let label = format!(" {text} ");
    let width = text_width(&label).min(screen.width);
    let x = (pointer.x + 1).min(screen.right().saturating_sub(width));
    // Below the pointer, or above it near the bottom edge.
    let y =
        if pointer.y + 1 < screen.bottom() { pointer.y + 1 } else { pointer.y.saturating_sub(1) };
    let area = Rect::new(x, y, width, 1);
    Clear.render(area, buf);
    put(buf, x, y, &label, ctx.theme.tooltip, area.right());
    area
}
