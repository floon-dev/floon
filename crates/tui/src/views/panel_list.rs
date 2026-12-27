//! What the sidebars can show, floon's own and the plugins', to arrange and
//! to open: the tabs of each sidebar in their order, and below them what has
//! no tab. The lit row has buttons that hide or show its tab and move it to
//! the other side; the keys do the same and change the order. So the user
//! decides what the tabs are, however many plugins there are.

use model::{PanelKind, PanelTab, PluginView};
use protocol::{PluginPlace, ViewCommand};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Modifier, Style},
};

use super::{
    Row, ViewContext,
    form::section,
    picker::{Entry, matches_all},
    put, text_width,
    tools::{index_before, shown_tab, tabs, title},
    truncate,
};
use crate::{
    actions::Action,
    hit::{Hit, HitMap},
};

/// Columns of the buttons: a label with a space around, the first with one
/// more before it.
const SIDE_WIDTH: u16 = 9;
const CHANGE_WIDTH: u16 = 10;

/// floon's own, to refer to.
static OWN: [PanelTab; 4] = PanelTab::OWN;

/// The open list.
#[derive(Debug, Clone, PartialEq)]
pub struct PanelChoice {
    /// The list is below this.
    pub at: Position,
    /// What was moved, to be the lit row again where it is now.
    pub moved: Option<PanelTab>,
}

/// The rows while `query` is searched.
pub(super) fn entries<'a>(query: &str, ctx: &ViewContext<'a>) -> Vec<Entry<'a>> {
    let own = OWN.iter().map(Entry::Panel);
    let panels = ctx.plugins.views(PluginPlace::Panel);
    let every: Vec<_> =
        own.chain(panels.map(|(plugin, info)| Entry::PluginPanel(plugin, info))).collect();
    let of = |tab: &PanelTab| every.iter().find(|entry| tab_of(entry).as_ref() == Some(tab));
    let matches = |entry: &Entry<'_>| {
        let plugin = entry.plugin().map_or("", |plugin| plugin.about.name.as_str());
        matches_all(&format!("{} {plugin}", name(entry)), query)
    };
    let mut rows = Vec::new();
    let mut listed = Vec::new();
    for panel in PanelKind::ALL {
        let tabs = tabs(ctx.state.view, ctx.plugins, panel);
        let of_panel: Vec<_> =
            tabs.iter().filter_map(of).copied().filter(|entry| matches(entry)).collect();
        // Also without any, it is a side to move something to.
        if !of_panel.is_empty() || query.trim().is_empty() {
            rows.push(Entry::Heading(side_name(panel)));
        }
        rows.extend(of_panel);
        listed.extend(tabs);
    }
    let rest = every.iter().filter(|entry| tab_of(entry).is_some_and(|tab| !listed.contains(&tab)));
    let mut rest = rest.copied().filter(|entry| matches(entry)).peekable();
    if rest.peek().is_some() {
        rows.push(Entry::Heading("Without a tab"));
    }
    rows.extend(rest);
    if rows.iter().any(Entry::is_choice) { rows } else { Vec::new() }
}

fn side_name(panel: PanelKind) -> &'static str {
    match panel {
        PanelKind::Left => "Left sidebar",
        PanelKind::Right => "Right sidebar",
    }
}

/// The name of what `entry` shows.
fn name<'a>(entry: &Entry<'a>) -> &'a str {
    match entry {
        Entry::PluginPanel(_, info) => info.title.as_str(),
        Entry::Panel(tab) => match tab {
            PanelTab::Projects => "Projects",
            PanelTab::Files => "Files",
            PanelTab::Git => "Git",
            _ => "DB",
        },
        _ => "",
    }
}

/// The tab `entry` is about.
pub(super) fn tab_of(entry: &Entry<'_>) -> Option<PanelTab> {
    match entry {
        Entry::Panel(tab) => Some((*tab).clone()),
        Entry::PluginPanel(plugin, info) => {
            Some(PanelTab::Plugin(PluginView { plugin: plugin.id.clone(), view: info.id.clone() }))
        }
        _ => None,
    }
}

/// What shows the panel of `tab`.
#[must_use]
pub fn show(tab: PanelTab) -> Action {
    match tab {
        PanelTab::Plugin(view) => Action::OpenPluginView { view, project: None },
        own => Action::Command(ViewCommand::ShowPanelTab { tab: own }.into()),
    }
}

/// Moves `tab` by `delta` places in its sidebar; `None` where it cannot go
/// further, or has no tab.
#[must_use]
pub fn reorder(tab: &PanelTab, delta: isize, ctx: &ViewContext<'_>) -> Option<ViewCommand> {
    let view = ctx.state.view;
    let panel = view.sidebar_of(tab)?;
    let tabs = tabs(view, ctx.plugins, panel);
    let to = tabs.iter().position(|known| known == tab)?.checked_add_signed(delta)?;
    if to >= tabs.len() {
        return None;
    }
    let before = tabs.iter().filter(|known| *known != tab).nth(to);
    let index = index_before(view, panel, tab, before);
    Some(ViewCommand::MovePanelTab { tab: tab.clone(), panel, index })
}

/// Moves `tab` to the sidebar `panel`, behind the others; `None` where it is
/// there.
#[must_use]
pub fn to_side(tab: &PanelTab, panel: PanelKind, ctx: &ViewContext<'_>) -> Option<ViewCommand> {
    let view = ctx.state.view;
    let index = index_before(view, panel, tab, None);
    (view.sidebar_of(tab) != Some(panel) || !view.keeps(tab)).then(|| ViewCommand::MovePanelTab {
        tab: tab.clone(),
        panel,
        index,
    })
}

/// What its tab can do: what the button of the lit row says, and the hint
/// below the list. `None` for the projects, which keep theirs.
fn change(tab: &PanelTab, ctx: &ViewContext<'_>) -> Option<(&'static str, &'static str)> {
    let view = ctx.state.view;
    if *tab == PanelTab::Projects {
        None
    } else if view.keeps(tab) {
        Some(("Hide tab", "hides it"))
    } else if view.sidebar_of(tab).is_some() {
        // There only until another one is opened.
        Some(("Keep tab", "keeps it"))
    } else {
        Some(("Show tab", "shows it"))
    }
}

/// What the keys do for the lit `entry`. While searching, Space is typed and
/// the arrows go through what is typed.
pub(super) fn footer(entry: Option<&Entry<'_>>, searches: bool, ctx: &ViewContext<'_>) -> String {
    let Some(tab) = entry.and_then(tab_of) else { return String::new() };
    if searches {
        return "Enter opens".to_owned();
    }
    let space = change(&tab, ctx).map(|(_, does)| format!(" · Space {does}")).unwrap_or_default();
    if ctx.state.view.sidebar_of(&tab).is_some() {
        format!("← → side · Shift+↑ ↓ order{space}")
    } else {
        format!("Enter opens · ← → side{space}")
    }
}

/// Draws `entry` in `row`: its name and the plugin it is of; and at the end
/// whether it shows. A `lit` row leaves room for its buttons.
pub(super) fn row(
    row: Rect,
    entry: &Entry<'_>,
    lit: bool,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    if let Entry::Heading(title) = entry {
        let line = Rect { x: row.x + 1, width: row.width.saturating_sub(2), ..row };
        section(line, None, title, "", buf, ctx);
        return;
    }
    let Some(tab) = tab_of(entry) else { return };
    let view = ctx.state.view;
    let sidebar = view.sidebar_of(&tab);
    let mut buttons = 0;
    if lit {
        buttons += if sidebar.is_some() { SIDE_WIDTH } else { 0 };
        buttons += if change(&tab, ctx).is_some() { CHANGE_WIDTH } else { 0 };
    }
    let end = row.right().saturating_sub(2 + buttons);
    let mut text = Row::new(row, row.x + 2, end);
    let shows = sidebar.is_some_and(|panel| {
        view.panel(panel).is_some_and(|panel| panel.visible)
            && shown_tab(view, ctx.plugins, panel).as_ref() == Some(&tab)
    });
    if shows {
        text.detail(buf, "open", Style::new().fg(ctx.theme.accent));
    }
    let title = title(&tab, ctx.plugins);
    let plugin = entry.plugin().map(|plugin| plugin.about.name.as_str());
    let style = if shows { Style::new().add_modifier(Modifier::BOLD) } else { Style::new() };
    let end = text.label_end();
    text.label(buf, title, style);
    let after = row.x + 2 + text_width(title) + 2;
    if let Some(plugin) = plugin.filter(|name| *name != title)
        && after + Row::MIN_LABEL <= end
    {
        let room = usize::from(end - after);
        put(buf, after, row.y, &truncate(plugin, room), ctx.theme.muted, end);
    }
}

/// The buttons of the lit row, over its end: to the other sidebar, and its
/// tab shown or hidden.
pub(super) fn buttons(
    row: Rect,
    (index, entry): (usize, &Entry<'_>),
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let Some(tab) = tab_of(entry) else { return };
    let mut end = row.right().saturating_sub(1);
    let mut button = |label: &str, hit: Hit, width: u16| {
        let style = if ctx.hovered(hit) {
            ctx.theme.filled_hover(ctx.theme.accent)
        } else {
            Style::new().add_modifier(Modifier::BOLD)
        };
        hits.add(put(buf, end.saturating_sub(width), row.y, label, style, end), hit);
        end = end.saturating_sub(width);
    };
    if let Some((label, _)) = change(&tab, ctx) {
        button(&format!(" {label} "), Hit::PanelTab(index), CHANGE_WIDTH);
    }
    let label = match ctx.state.view.sidebar_of(&tab) {
        Some(PanelKind::Left) => " Right → ",
        Some(PanelKind::Right) => " ← Left  ",
        None => return,
    };
    button(label.trim_end_matches("  "), Hit::PanelSide(index), SIDE_WIDTH);
}
