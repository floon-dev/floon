//! The sidebars, and the edges that resize them.

use model::{PanelKind, Side};
use ratatui::{buffer::Buffer, layout::Rect, style::Style};

use super::{Button, ViewContext, card, lines, put, sidebar, tools};
use crate::{
    geometry::{PanelRail, ScreenLayout},
    hit::{Hit, HitMap, ShellButton},
};

/// The button in a sidebar's header that hides it: a chevron towards
/// the side it goes to.
#[must_use]
pub fn hide_button<'a>(side: Side, kind: PanelKind, ctx: &ViewContext<'_>) -> Button<'a> {
    let icons = ctx.theme.icons;
    let icon = if side == Side::Right { icons.scroll_forward } else { icons.scroll_back };
    Button::new(icon, Hit::Shell(ShellButton::TogglePanel(kind)), ctx)
}

/// Draws the rail of a hidden panel: a slim card with a sign half way down.
/// It is `lit` while it is pointed at, and its sign in colour also where it
/// `waits` for something.
pub(super) fn render_rail(
    rail: &PanelRail,
    (sign, lit, waits): (&str, bool, bool),
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    let area = rail.area;
    let border = if lit { ctx.theme.border_active } else { ctx.theme.border };
    card(buf, area, "", area.x, border, ctx.theme.heading);
    let style = if lit || waits { Style::new().fg(ctx.theme.accent) } else { ctx.theme.button };
    // In the middle of the strip, half way down.
    let middle = area.y + area.height / 2;
    put(buf, area.x + 1, middle, sign, style, area.right().saturating_sub(1));
}

/// Draws the panels of `layout`. A panel's border towards the main area,
/// and the gap beside it, resize it; the border lights up like the line
/// between panes.
pub fn render(
    layout: &ScreenLayout,
    projects: &mut sidebar::ProjectList,
    tool_views: &mut tools::ToolViews,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    for rail in &layout.rails {
        // All of it shows the panel; the chevron points to where that comes.
        // It is the text font's: icon fonts set theirs off the middle of the
        // cell, which shows in so narrow a card.
        let hit = Hit::Shell(ShellButton::TogglePanel(rail.kind));
        let sign = if rail.side == Side::Right { "‹" } else { "›" };
        render_rail(rail, (sign, ctx.hovered(hit), false), buf, ctx);
        hits.add(rail.area, hit);
    }
    for panel in &layout.panels {
        tools::render(panel, projects, tool_views, buf, ctx, hits);
        let hit = Hit::PanelEdge(panel.kind);
        let card = panel.card;
        let border = match panel.side {
            Side::Left => Rect { x: card.right().saturating_sub(1), width: 1, ..card },
            Side::Right => Rect { width: 1, ..card },
            Side::Top => Rect { y: card.bottom().saturating_sub(1), height: 1, ..card },
            Side::Bottom => Rect { height: 1, ..card },
        };
        if ctx.hovered(hit) {
            lines::tint(buf, border, ctx.theme.border_active);
        }
        hits.add(border.union(panel.edge), hit);
    }
}
