//! The side panels, and the edges that resize them.

use model::{PanelKind, Side};
use ratatui::{buffer::Buffer, layout::Rect};

use super::{ViewContext, files, lines, sidebar, tools};
use crate::{
    geometry::ScreenLayout,
    hit::{Hit, HitMap},
};

/// Draws the panels of `layout`. A panel's border towards the main area,
/// and the gap beside it, resize it; the border lights up like the line
/// between panes.
pub fn render(
    layout: &ScreenLayout,
    projects: &mut sidebar::ProjectList,
    browser: &mut files::FileBrowser,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    for panel in &layout.panels {
        match panel.kind {
            PanelKind::Projects => sidebar::render(panel, projects, buf, ctx, hits),
            PanelKind::Tools => tools::render(panel, browser, buf, ctx, hits),
        }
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
