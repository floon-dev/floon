//! A tab of a sidebar while the user drags it: where it would go, and how
//! that looks. Nothing moves before it is let go.

use model::{PanelKind, PanelTab, Side, View};
use protocol::Plugins;
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Modifier, Style},
};

use super::{ViewContext, fill_row, floating_card, lines, put, text_width, tools, wrap};
use crate::{
    geometry::{MARGIN, ScreenLayout},
    hit::{Hit, HitMap},
};

/// Columns of the place a sidebar that is not there would have, at most.
const PLACE_WIDTH: u16 = 24;

/// Where a dragged tab goes if it is let go now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Landing {
    pub panel: PanelKind,
    /// Its place among the other tabs there.
    pub index: usize,
    /// The column between two tabs where it goes; none in a sidebar that is
    /// not there yet.
    mark: Option<Position>,
}

/// Where a sidebar without a card would be: one that has no tab, is hidden
/// or has no room.
fn place(panel: PanelKind, layout: &ScreenLayout, view: &View) -> Option<Rect> {
    if layout.panel(panel).is_some() {
        return None;
    }
    let (left, right) = (layout.top_bar.x + MARGIN, layout.top_bar.right().saturating_sub(MARGIN));
    let docked = view.panel(panel)?;
    let width = docked.size.min(PLACE_WIDTH).min((right.saturating_sub(left)) / 3);
    let x = if docked.side == Side::Left { left } else { right.saturating_sub(width) };
    let y = layout.top_bar.bottom();
    Some(Rect::new(x, y, width, layout.status_bar.y.saturating_sub(y)))
}

/// Where `tab` goes when it is let go at `at`; `None` where that changes
/// nothing.
#[must_use]
pub fn drop_at(
    at: Position,
    tab: &PanelTab,
    layout: &ScreenLayout,
    hits: &HitMap,
    (view, plugins): (&View, &Plugins),
) -> Option<Landing> {
    let over = |panel: &PanelKind| {
        let area = layout.panel(*panel).map(|area| area.card);
        area.or_else(|| place(*panel, layout, view)).is_some_and(|area| area.contains(at))
    };
    let panel = PanelKind::ALL.into_iter().find(over)?;
    let tabs = tools::tabs(view, plugins, panel);
    let mut before = None;
    let mut mark = None;
    // Tabs without room have no place on screen: it goes among those shown.
    for (index, other) in tabs.iter().enumerate().filter(|(_, other)| *other != tab) {
        let Some(area) = hits.area_of(Hit::ToolTab(panel, index)) else { continue };
        if at.x < area.x + area.width / 2 {
            before = Some(other);
            mark = Some(Position::new(area.x, area.y));
            break;
        }
        before = tabs[index + 1..].iter().find(|next| *next != tab);
        mark = Some(Position::new(area.right().saturating_sub(1), area.y));
    }
    let index = tools::index_before(view, panel, tab, before);
    let stays = view.keeps(tab)
        && view.tabs_in(panel).position(|known| known == tab).is_some_and(|now| now == index);
    (!stays).then_some(Landing { panel, index, mark })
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
    let drop = drop_at(at, tab, layout, hits, (ctx.state.view, ctx.plugins));
    let goes_to = drop.map(|drop| drop.panel);
    for panel in PanelKind::ALL {
        let lit = goes_to == Some(panel);
        let border = if lit { ctx.theme.border_active } else { ctx.theme.border };
        if let Some(area) = place(panel, layout, ctx.state.view) {
            floating_card(buf, area, ("", area.x, Style::new()), border, ctx.theme.surface);
            let text = match panel {
                PanelKind::Left => "Drop it here for the left sidebar",
                PanelKind::Right => "Drop it here for the right sidebar",
            };
            let style = if lit { Style::new().fg(ctx.theme.accent) } else { ctx.theme.muted };
            let rows = wrap(text, usize::from(area.width.saturating_sub(4)));
            let half = u16::try_from(rows.len() / 2).unwrap_or(0);
            let top = (area.y + area.height / 2).saturating_sub(half);
            for (y, row) in (top..area.bottom().saturating_sub(1)).zip(&rows) {
                let x = area.x + area.width.saturating_sub(text_width(row)) / 2;
                put(buf, x, y, row, style, area.right().saturating_sub(1));
            }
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
    let label = format!(" {} ", tools::tab_name(tab, ctx.plugins));
    let width = text_width(&label);
    let screen = buf.area;
    let x = (at.x + 2).min(screen.right().saturating_sub(width));
    let y = (at.y + 1).min(screen.bottom().saturating_sub(1));
    let style = ctx.theme.filled_hover(ctx.theme.accent);
    let chip = Rect::new(x, y, width.min(screen.width), 1);
    fill_row(buf, chip, style);
    put(buf, x, y, &label, style, chip.right());
}
