//! A tab of a sidebar while the user drags it: where it would go, and how
//! that looks. Nothing moves before it is let go.

use model::{PanelKind, PanelTab, Side};
use protocol::ViewCommand;
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Modifier, Style},
};

use super::{ViewContext, fill_row, lines, panels::render_rail, put, text_width, tools::tab_name};
use crate::{
    geometry::ScreenLayout,
    hit::{Hit, HitMap},
    sidebars::SeenTabs,
};

/// How far from the window's edge a tab can be let go for a hidden sidebar,
/// at most: its rail is narrow.
const REACH: u16 = 24;

/// Where a dragged tab goes if it is let go now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Landing {
    pub panel: PanelKind,
    /// The tab it goes before; behind all without one.
    pub before: Option<PanelTab>,
    /// The column between two tabs where it goes; none in a sidebar that
    /// shows none.
    mark: Option<Position>,
}

/// Where a tab is let go for a hidden sidebar, which it opens: its rail, and
/// some way beside it. `None` where the sidebar shows, or has no room.
fn reach(
    panel: PanelKind,
    tab: &PanelTab,
    layout: &ScreenLayout,
    seen: SeenTabs<'_>,
) -> Option<Rect> {
    let rail = layout.rail(panel)?;
    if !seen.has_room(tab, panel, layout.screen()) {
        return None;
    }
    let width = REACH.min(layout.screen().width / 3).max(rail.area.width);
    let x = match rail.side {
        Side::Right => rail.area.right().saturating_sub(width),
        _ => rail.area.x,
    };
    Some(Rect { x, width, ..rail.area })
}

/// Where `tab` goes when it is let go at `at`; `None` where that changes
/// nothing.
#[must_use]
pub fn drop_at(
    at: Position,
    tab: &PanelTab,
    layout: &ScreenLayout,
    hits: &HitMap,
    seen: SeenTabs<'_>,
) -> Option<Landing> {
    let over = |panel: &PanelKind| {
        let area = layout.panel(*panel).map(|area| area.card);
        area.or_else(|| reach(*panel, tab, layout, seen)).is_some_and(|area| area.contains(at))
    };
    let panel = PanelKind::ALL.into_iter().find(over)?;
    let tabs = seen.of(panel);
    let mut before = None;
    let mut mark = None;
    // Tabs without room have no place on screen: it goes among those shown.
    for (index, other) in tabs.iter().enumerate().filter(|(_, other)| *other != tab) {
        let Some(area) = hits.area_of(Hit::PanelTab(panel, index)) else { continue };
        if at.x < area.x + area.width / 2 {
            before = Some(other);
            mark = Some(Position::new(area.x, area.y));
            break;
        }
        before = tabs[index + 1..].iter().find(|next| *next != tab);
        mark = Some(Position::new(area.right().saturating_sub(1), area.y));
    }
    match seen.put(tab, panel, before.cloned())? {
        ViewCommand::MovePanelTab { before, .. } => Some(Landing { panel, before, mark }),
        _ => None,
    }
}

/// Draws where the dragged `tab` can go, where it goes now, and the tab
/// itself at the pointer.
pub fn render(
    tab: &PanelTab,
    at: Position,
    layout: &ScreenLayout,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &HitMap,
) {
    let drop = drop_at(at, tab, layout, hits, ctx.seen_tabs());
    let goes_to = drop.as_ref().map(|drop| drop.panel);
    for panel in PanelKind::ALL {
        let lit = goes_to == Some(panel);
        if let Some(rail) = layout.rail(panel)
            && reach(panel, tab, layout, ctx.seen_tabs()).is_some()
        {
            render_rail(rail, ("+", lit, true), buf, ctx);
        } else if lit && let Some(area) = layout.panel(panel) {
            let Rect { x, y, width, height } = area.card;
            // But for its top, which has the tabs.
            for edge in [
                Rect::new(x, y, 1, height),
                Rect::new((x + width).saturating_sub(1), y, 1, height),
                Rect::new(x, (y + height).saturating_sub(1), width, 1),
            ] {
                lines::tint(buf, edge, ctx.theme.border_active);
            }
        }
    }
    if let Some(mark) = drop.and_then(|drop| drop.mark) {
        let style = Style::new().fg(ctx.theme.accent).add_modifier(Modifier::BOLD);
        put(buf, mark.x, mark.y, "┃", style, mark.x + 1);
    }
    // Beside the pointer, which would hide it.
    let name = tab_name(tab, ctx.seen_tabs());
    // A rail does not say what it is.
    let label = match goes_to.filter(|panel| layout.rail(*panel).is_some()) {
        Some(PanelKind::Left) => format!(" {name} › left sidebar "),
        Some(PanelKind::Right) => format!(" {name} › right sidebar "),
        None => format!(" {name} "),
    };
    let width = text_width(&label);
    let screen = buf.area;
    let x = (at.x + 2).min(screen.right().saturating_sub(width));
    let y = (at.y + 1).min(screen.bottom().saturating_sub(1));
    let style = ctx.theme.filled_hover(ctx.theme.accent);
    let chip = Rect::new(x, y, width.min(screen.width), 1);
    fill_row(buf, chip, style);
    put(buf, x, y, &label, style, chip.right());
}
