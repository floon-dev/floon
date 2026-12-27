//! All tabs the sidebars can have, floon's own and the plugins': those there
//! are, and below them the hidden ones. A click opens one, and it stays; the
//! cross of an open one hides it. Dragging them changes where they are.

use model::{PanelKind, PanelTab, PluginView};
use protocol::PluginPlace;
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Modifier, Style},
};

use super::{
    ViewContext,
    form::section,
    picker::{Entry, matches_all},
    plugin_list::TILE,
    plugin_view::plugin_tile,
    put, truncate,
};
use crate::{
    hit::{Hit, HitMap},
    theme::Icons,
};

/// Columns of the sign at the end of a row, with a space around it.
const SIGN_WIDTH: u16 = 3;

/// floon's own, to refer to.
static OWN: [PanelTab; 4] = PanelTab::OWN;

/// The space between what is open and what is hidden.
const SPACE: Entry<'static> = Entry::Heading("");

/// The open list.
#[derive(Debug, Clone, PartialEq)]
pub struct PanelChoice {
    /// The list is below this.
    pub at: Position,
    /// The sidebar it was opened from, where a hidden tab comes back.
    pub panel: PanelKind,
}

/// The rows while `query` is searched.
pub(super) fn entries<'a>(query: &str, ctx: &ViewContext<'a>) -> Vec<Entry<'a>> {
    let seen = ctx.seen_tabs();
    let own = OWN.iter().map(Entry::Panel);
    let panels = ctx.plugins.views(PluginPlace::Panel);
    let every: Vec<_> =
        own.chain(panels.map(|(plugin, info)| Entry::PluginPanel(plugin, info))).collect();
    let matches = |entry: &&Entry<'_>| {
        let plugin = entry.plugin().map_or("", |plugin| plugin.about.name.as_str());
        let tab = tab_of(entry);
        let title = tab.as_ref().map_or("", |tab| seen.title(tab));
        matches_all(&format!("{title} {plugin}"), query)
    };
    let there: Vec<_> = PanelKind::ALL.into_iter().flat_map(|panel| seen.of(panel)).collect();
    let of = |tab: &PanelTab| every.iter().find(|entry| tab_of(entry).as_ref() == Some(tab));
    let mut rows = Vec::new();
    let mut open = there.iter().filter_map(of).filter(matches).copied().peekable();
    if open.peek().is_some() {
        rows.push(Entry::Heading("Open"));
    }
    rows.extend(open);
    let is_hidden = |entry: &&Entry<'_>| tab_of(entry).is_some_and(|tab| !there.contains(&tab));
    let mut hidden = every.iter().filter(is_hidden).filter(matches).copied().peekable();
    if hidden.peek().is_some() {
        rows.extend((!rows.is_empty()).then_some(SPACE));
        rows.push(Entry::Heading("Hidden"));
    }
    rows.extend(hidden);
    rows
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

impl PanelChoice {
    /// How tabs are arranged, and which sidebar waits for one.
    pub(super) fn footer(&self, ctx: &ViewContext<'_>) -> &'static str {
        let is_empty = |panel| ctx.state.view.sidebars().tabs_in(panel).is_empty();
        if is_empty(self.panel) {
            "Choose one for this sidebar"
        } else if is_empty(PanelKind::Left) {
            "Left sidebar empty · drag a tab there"
        } else if is_empty(PanelKind::Right) {
            "Right sidebar empty · drag a tab there"
        } else {
            "Drag tabs to arrange them"
        }
    }
}

/// The icon of one of floon's own.
fn icon_of(tab: &PanelTab, icons: &Icons) -> &'static str {
    match tab {
        PanelTab::Projects => icons.terminal,
        PanelTab::Files => icons.folder,
        PanelTab::Git => icons.branch,
        PanelTab::Database => icons.database,
        PanelTab::Plugin(_) => icons.plugin,
    }
}

/// Draws `entry` in `row`: its icon or its plugin's badge, in colour while it
/// has a tab; its name, bold while it shows, and the plugin it is of. The
/// sign at the end says what is done with it.
pub(super) fn row(row: Rect, entry: &Entry<'_>, buf: &mut Buffer, ctx: &ViewContext<'_>) {
    if let Entry::Heading(title) = entry {
        if !title.is_empty() {
            let line = Rect { x: row.x + 1, width: row.width.saturating_sub(2), ..row };
            section(line, None, title, "", buf, ctx);
        }
        return;
    }
    let Some(tab) = tab_of(entry) else { return };
    let (view, seen) = (ctx.state.view, ctx.seen_tabs());
    let sidebar = view.sidebars().sidebar_of(&tab);
    let sign_at = row.right().saturating_sub(SIGN_WIDTH);
    put(buf, sign_at, row.y, sign(sidebar.is_some(), ctx), ctx.theme.muted, row.right());

    let accent = Style::new().fg(ctx.theme.accent);
    if let Some(plugin) = entry.plugin() {
        let (badge, style) = plugin_tile(&plugin.id, &plugin.about.name, ctx);
        put(buf, row.x + 1, row.y, &badge, style, row.right());
    } else {
        let style = if sidebar.is_some() { accent } else { ctx.theme.muted };
        put(buf, row.x + 2, row.y, icon_of(&tab, ctx.theme.icons), style, row.right());
    }
    let shows = sidebar.is_some_and(|panel| {
        view.panel(panel).is_some_and(|panel| panel.visible)
            && seen.shown(panel).as_ref() == Some(&tab)
    });
    let style = match (sidebar, shows) {
        (None, _) => ctx.theme.secondary,
        (_, true) => Style::new().add_modifier(Modifier::BOLD),
        (_, false) => Style::new(),
    };
    let (x, end) = (row.x + 1 + TILE, sign_at.saturating_sub(2));
    let title = seen.title(&tab);
    let name = truncate(title, usize::from(end.saturating_sub(x)));
    let after = put(buf, x, row.y, &name, style, end).right() + 2;
    let plugin = entry.plugin().map(|plugin| plugin.about.name.as_str());
    if let Some(plugin) = plugin.filter(|name| *name != title && after < end) {
        let plugin = truncate(plugin, usize::from(end - after));
        put(buf, after, row.y, &plugin, ctx.theme.muted, end);
    }
}

/// What a click does: hides an open one, opens a hidden one.
fn sign(is_open: bool, ctx: &ViewContext<'_>) -> &'static str {
    if is_open { ctx.theme.icons.close } else { ctx.theme.icons.add }
}

/// The sign of the lit row. Of an open one it is a button.
pub(super) fn lit_sign(
    row: Rect,
    (index, entry): (usize, &Entry<'_>),
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let Some(tab) = tab_of(entry) else { return };
    let is_open = ctx.state.view.sidebars().sidebar_of(&tab).is_some();
    let hit = Hit::PanelRowHide(index);
    let style = if is_open && ctx.hovered(hit) {
        ctx.theme.filled_hover(ctx.theme.accent)
    } else {
        Style::new().add_modifier(Modifier::BOLD)
    };
    let label = format!(" {} ", sign(is_open, ctx));
    let area =
        put(buf, row.right().saturating_sub(SIGN_WIDTH + 1), row.y, &label, style, row.right());
    if is_open {
        hits.add(area, hit);
    }
}
