//! The parts of a dialog the user fills in: labels, text fields, choices
//! and check boxes, which look the same wherever one asks for something.

use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Modifier, Style},
};

use super::{ViewContext, put, round_ends, text_width};
use crate::{
    hit::{Hit, HitMap},
    widgets::TextInput,
};

/// A field's label: in the accent while it has the keys.
#[must_use]
pub fn label_style(focused: bool, ctx: &ViewContext<'_>) -> Style {
    if focused {
        Style::new().fg(ctx.theme.accent).add_modifier(Modifier::BOLD)
    } else {
        ctx.theme.secondary
    }
}

/// A field's box: brighter while it has the keys.
fn field_style(focused: bool, ctx: &ViewContext<'_>) -> Style {
    if focused { ctx.theme.field_focus } else { ctx.theme.field }
}

/// Columns the choices take as a [`band`].
#[must_use]
pub fn band_width(names: &[&str]) -> u16 {
    names.iter().map(|name| text_width(name) + 2).sum::<u16>().saturating_add(2)
}

/// Choices, as one band with the chosen one filled: their names, the
/// chosen one's place, and the hit of each.
pub fn band(
    focused: bool,
    (names, chosen, hit_of): (&[&str], Option<usize>, impl Fn(usize) -> Hit),
    row: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let band = field_style(focused, ctx);
    let mut x = row.x + 1;
    for (index, name) in names.iter().enumerate() {
        let hit = hit_of(index);
        let style = if Some(index) == chosen {
            ctx.theme.selected
        } else if ctx.hovered(hit) {
            band.fg(ctx.theme.accent)
        } else {
            band
        };
        let drawn = put(buf, x, row.y, &format!(" {name} "), style, row.right());
        hits.add(drawn, hit);
        x = drawn.right();
    }
    // A column at either end, rounded off: of the type beside it, so a
    // chosen one at an end is rounded too.
    let edge = Rect::new(row.x, row.y, x + 1 - row.x, 1);
    for (at, beside) in [(edge.x, edge.x + 1), (edge.right() - 1, edge.right() - 2)] {
        let style = buf.cell((beside, row.y)).map_or(band, ratatui::buffer::Cell::style);
        if let Some(cell) = buf.cell_mut((at, row.y)) {
            cell.set_style(style);
        }
    }
    round_ends(buf, edge, ctx.theme.surface_color());
}

/// A text field as a filled box, a `secret` as dots, with `hint` while it is
/// empty; returns where the cursor is if it has the keys.
pub fn text_box(
    input: &TextInput,
    (focused, secret): (bool, bool),
    hint: Option<&str>,
    rect: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) -> Option<Position> {
    let style = field_style(focused, ctx);
    buf.set_style(rect, style);
    let text = Rect::new(rect.x + 1, rect.y, rect.width.saturating_sub(2), 1);
    let at = if secret {
        input.masked().render(text, buf, style)
    } else {
        input.render(text, buf, style)
    };
    if let Some(hint) = hint.filter(|_| input.value().is_empty()) {
        put(buf, text.x, text.y, hint, style.patch(ctx.theme.muted), text.right());
    }
    round_ends(buf, rect, ctx.theme.surface_color());
    focused.then_some(at)
}

/// A check box at `x`; returns where it was drawn.
pub fn check(
    on: bool,
    focused: bool,
    (x, y): (u16, u16),
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) -> Rect {
    let (mark, style) =
        if on { (" ✓ ", ctx.theme.selected) } else { ("   ", field_style(focused, ctx)) };
    let drawn = put(buf, x, y, mark, style, buf.area.right());
    round_ends(buf, drawn, ctx.theme.surface_color());
    drawn
}
