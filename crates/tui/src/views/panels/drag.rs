//! A panel while the user drags it: where it would go, and how that looks.
//! Nothing moves before it is let go.

use model::{Panel, SidebarSide};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Modifier, Style},
};

use super::super::{ViewContext, fill_row, floating_card, put, text_width};
use crate::{
    geometry::ScreenLayout,
    hit::HitMap,
    panels::drop::{Mark, landing, reach},
};

/// Draws where the dragged `panel` can go, where it goes now, and its name
/// at the pointer.
pub fn render(
    panel: &Panel,
    at: Position,
    layout: &ScreenLayout,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &HitMap,
) {
    let landing = landing(at, panel, layout, ctx.panels(), hits);
    let goes_to = landing.as_ref().map(|landing| landing.side);
    for rail in &layout.rails {
        if reach(rail.side, panel, layout, ctx.panels()).is_some() {
            super::render_rail(rail, "+", goes_to == Some(rail.side), buf, ctx);
        }
    }
    let name = ctx.panels().title(panel);
    match landing.filter(|landing| layout.rail(landing.side).is_none()).map(|to| to.mark) {
        Some(Mark::Room(area)) => {
            let title = ("", area.x, Style::new());
            floating_card(buf, area, title, ctx.theme.border_active, ctx.theme.highlight_dim);
        }
        Some(Mark::Between(at)) => {
            let style = Style::new().fg(ctx.theme.accent).add_modifier(Modifier::BOLD);
            put(buf, at.x, at.y, "┃", style, at.x + 1);
        }
        None => {}
    }
    // A rail does not say what it is.
    let label = match goes_to.filter(|side| layout.rail(*side).is_some()) {
        Some(SidebarSide::Left) => format!(" {name} › left sidebar "),
        Some(SidebarSide::Right) => format!(" {name} › right sidebar "),
        None => format!(" {name} "),
    };
    // Beside the pointer, which would hide it.
    let width = text_width(&label);
    let screen = buf.area;
    let x = (at.x + 2).min(screen.right().saturating_sub(width));
    let y = (at.y + 1).min(screen.bottom().saturating_sub(1));
    let style = ctx.theme.filled_hover(ctx.theme.accent);
    let chip = Rect::new(x, y, width.min(screen.width), 1);
    fill_row(buf, chip, style);
    put(buf, x, y, &label, style, chip.right());
}
