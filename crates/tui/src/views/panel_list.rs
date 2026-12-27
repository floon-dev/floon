//! What the tools panel can show, floon's own and the plugins', to choose
//! from: the checked ones have a tab, any other opens all the same. The lit
//! row has a button that gives it one or takes it. So the user decides what
//! the tabs are, however many plugins there are.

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
    put, text_width,
    tools::{shown_tab, tabs, tool_name},
    truncate,
};
use crate::{
    actions::Action,
    hit::{Hit, HitMap},
};

/// Columns of the button: a label with a space around.
const BUTTON_WIDTH: u16 = 10;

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

/// What its tab can do: what the button of the lit row says, and what the
/// hint below the list calls it. `None` for the last one, which stays.
fn change(tab: &ToolTab, ctx: &ViewContext<'_>) -> Option<(&'static str, &'static str)> {
    let kept = ctx.state.view.tool_tabs();
    if kept.contains(tab) {
        (kept.len() > 1).then_some(("Hide tab", "hides its tab"))
    } else if tabs(ctx.state.view, ctx.plugins).contains(tab) {
        // There only until another one is opened.
        Some(("Keep tab", "keeps its tab"))
    } else {
        Some(("Show tab", "gives it a tab"))
    }
}

/// What the keys do for the lit `entry`. While searching, Space is typed.
pub(super) fn footer(entry: Option<&Entry<'_>>, searches: bool, ctx: &ViewContext<'_>) -> String {
    let change = entry.and_then(tab_of).and_then(|tab| change(&tab, ctx));
    match (entry, change) {
        (None, _) => String::new(),
        (Some(_), Some((_, does))) if !searches => format!("Enter opens · Space {does}"),
        (Some(_), _) => "Enter opens".to_owned(),
    }
}

/// Draws `entry` in `row`: whether it has a tab, its name and the plugin it
/// is of; and at the end whether it shows. A `lit` row leaves room for its
/// button.
pub(super) fn row(
    row: Rect,
    entry: &Entry<'_>,
    lit: bool,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    let Some(tab) = tab_of(entry) else { return };
    if ctx.state.view.tool_tabs().contains(&tab) {
        put(buf, row.x + 2, row.y, "✓", Style::new().fg(ctx.theme.accent), row.right());
    }
    let button = if lit && change(&tab, ctx).is_some() { BUTTON_WIDTH } else { 0 };
    let end = row.right().saturating_sub(2 + button);
    let mut text = Row::new(row, row.x + 5, end);
    let shows = shown_tab(ctx.state.view, ctx.plugins) == tab;
    if shows {
        text.detail(buf, "open", Style::new().fg(ctx.theme.accent));
    }
    let (title, plugin) = match entry {
        Entry::PluginPanel(plugin, info) => {
            let name = plugin.about.name.as_str();
            (info.title.as_str(), (name != info.title).then_some(name))
        }
        Entry::Panel(tool) => (tool_name(*tool, false), None),
        _ => return,
    };
    let style = if shows { Style::new().add_modifier(Modifier::BOLD) } else { Style::new() };
    let end = text.label_end();
    text.label(buf, title, style);
    let after = row.x + 5 + text_width(title) + 2;
    if let Some(plugin) = plugin
        && after + Row::MIN_LABEL <= end
    {
        let room = usize::from(end - after);
        put(buf, after, row.y, &truncate(plugin, room), ctx.theme.muted, end);
    }
}

/// The button of the lit row, over its end: gives the panel a tab, or takes
/// it.
pub(super) fn button(
    row: Rect,
    (index, entry): (usize, &Entry<'_>),
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let Some((label, _)) = tab_of(entry).and_then(|tab| change(&tab, ctx)) else { return };
    let hit = Hit::PanelTab(index);
    let style = if ctx.hovered(hit) {
        ctx.theme.filled_hover(ctx.theme.accent)
    } else {
        Style::new().add_modifier(Modifier::BOLD)
    };
    let end = row.right().saturating_sub(1);
    let x = end.saturating_sub(BUTTON_WIDTH);
    hits.add(put(buf, x, row.y, &format!(" {label} "), style, end), hit);
}
