//! The tools panel: a card whose top border holds a tab per tool, and the
//! active tool inside it. Files is the first tool; more follow.

use model::Tool;
use ratatui::{buffer::Buffer, layout::Rect};

use super::{Button, ViewContext, buttons_before, card, files, panel_title, pill, pill_width};
use crate::{
    geometry::{PanelArea, panel_content},
    hit::{Hit, HitMap},
};

/// The name of a tool, as its tab shows it.
#[must_use]
pub fn tool_name(tool: Tool) -> &'static str {
    match tool {
        Tool::Files => "Files",
    }
}

pub fn render(
    panel: &PanelArea,
    browser: &mut files::FileBrowser,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let active = ctx.state.view.tool();
    let content = panel_content(panel.card);
    card(buf, panel.card, "", content.x, ctx.theme.border, ctx.theme.heading);
    // The tabs, on the top border where other cards have their title: the
    // active one a tinted pill, the others text that lights up on hover.
    let right = content.right().saturating_sub(super::ICON_BUTTON);
    let mut x = content.x.saturating_sub(1).max(panel.card.x + 1);
    for tool in Tool::ALL {
        let label = format!(" {} ", tool_name(tool).to_uppercase());
        if x + pill_width(&label) > right {
            break;
        }
        let hit = Hit::Tool(tool);
        let style = if tool == active {
            panel_title(ctx).patch(ctx.theme.highlight)
        } else if ctx.hovered(hit) {
            ctx.theme.heading.patch(ctx.theme.hover)
        } else {
            ctx.theme.heading
        };
        let area = pill(buf, x, panel.card.y, &label, style, right);
        hits.add(area, hit);
        x = area.right() + 1;
    }
    match active {
        Tool::Files => {
            if panel.card.width > 16 {
                let button = Button::new(ctx.theme.icons.collapse_all, Hit::ResetFolders, ctx);
                button.draw(buf, buttons_before(content.right(), 1), panel.card.y, ctx, hits);
            }
            // The scrollbar lies on the card's right border, like the
            // terminals' one beside them.
            let track = Rect { x: panel.card.right().saturating_sub(1), width: 1, ..panel.inner };
            files::render(browser, panel.inner, track, buf, ctx, hits);
        }
    }
}
