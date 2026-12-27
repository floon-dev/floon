//! What the tools panel can show, floon's own and the plugins', to choose
//! from: the checked ones have a tab, any other opens all the same. So the
//! user decides what the tabs are, however many plugins there are.

use model::{PluginView, Tool, ToolTab};
use protocol::{PluginPlace, ViewCommand};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};

use super::{
    Row, ViewContext,
    picker::{Entry, matches_all},
    put,
    tools::{shown_tab, tool_name},
};
use crate::{
    actions::Action,
    hit::{Hit, HitMap},
};

/// Columns of the mark that says whether it has a tab, with the space around.
const CHECK: u16 = 4;

/// The rows while `query` is searched.
pub(super) fn entries<'a>(query: &str, ctx: &ViewContext<'a>) -> Vec<Entry<'a>> {
    let own = Tool::ALL.into_iter().filter(|tool| matches_all(tool_name(*tool, false), query));
    let panels = ctx.plugins.views(PluginPlace::Panel).filter(|(plugin, info)| {
        matches_all(&format!("{} {}", info.title, plugin.about.name), query)
    });
    let panels = panels.map(|(plugin, info)| Entry::PluginPanel(plugin, info));
    own.map(Entry::Panel).chain(panels).collect()
}

/// The tab `entry` is about.
pub(super) fn tab_of(entry: &Entry<'_>) -> Option<ToolTab> {
    match entry {
        Entry::Panel(Tool::Git) => Some(ToolTab::Git),
        Entry::Panel(Tool::Database) => Some(ToolTab::Database),
        Entry::Panel(_) => Some(ToolTab::Files),
        Entry::PluginPanel(plugin, info) => {
            Some(ToolTab::Plugin(PluginView { plugin: plugin.id.clone(), view: info.id.clone() }))
        }
        _ => None,
    }
}

/// What shows the panel of `tab`.
#[must_use]
pub fn show(tab: ToolTab) -> Action {
    match tab {
        ToolTab::Plugin(view) => Action::OpenPluginView { view, project: None },
        own => Action::Command(ViewCommand::SelectTool { tool: own.tool() }.into()),
    }
}

/// Draws `entry` in `row`, the one at `index`.
pub(super) fn row(
    row: Rect,
    (index, entry): (usize, &Entry<'_>),
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let Some(tab) = tab_of(entry) else { return };
    let kept = ctx.state.view.tool_tabs().contains(&tab);
    let hit = Hit::PickerCheck(index);
    // Whether it has a tab, or what gives it one.
    let (mark, style) =
        if kept { ("✓", Style::new().fg(ctx.theme.accent)) } else { ("+", ctx.theme.muted) };
    let style = if ctx.hovered(hit) { style.add_modifier(Modifier::BOLD) } else { style };
    put(buf, row.x + 2, row.y, mark, style, row.right());
    hits.add(Rect { width: 1 + CHECK, ..row }, hit);
    let mut text = Row::new(row, row.x + 1 + CHECK, row.right().saturating_sub(2));
    let title = match entry {
        Entry::PluginPanel(plugin, info) => {
            if plugin.about.name != info.title {
                text.detail_shortened(buf, &plugin.about.name, ctx.theme.muted, 18);
            }
            info.title.as_str()
        }
        Entry::Panel(tool) => tool_name(*tool, false),
        _ => "",
    };
    // The one that shows stands out.
    let shows = shown_tab(ctx.state.view, ctx.plugins) == tab;
    let style = if shows { Style::new().add_modifier(Modifier::BOLD) } else { Style::new() };
    text.label(buf, title, style);
}
