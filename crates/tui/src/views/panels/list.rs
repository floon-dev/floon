//! The list of all panels, floon's own and the plugins', to open one from: as
//! a tab of the area it hangs from, or in an area of its own below that.

use model::{Panel, PanelPlace, PluginView, SidebarSide};
use protocol::PluginPlace;
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::Style,
};

use super::super::{
    ViewContext,
    picker::{Entry, matches_all},
    put, text_width, truncate,
};
use crate::{
    hit::{Hit, HitMap},
    panels::own_title,
};

/// The fewest columns of the list.
pub const MIN_WIDTH: u16 = 34;

/// Says before a panel's name that it is open.
const OPEN: &str = "✓";

/// Columns from the start of a row to its sign, and to its text: the search
/// field above has its own there too.
pub(in crate::views) const SIGN: u16 = 1;
pub(in crate::views) const TEXT: u16 = 3;

/// What gives every project the layout that shows.
const EVERYWHERE: &str = "Use layout in all projects";

/// floon's own, to refer to.
static OWN: [Panel; 4] = Panel::OWN;

/// The open list.
#[derive(Debug, Clone, PartialEq)]
pub struct PanelChoice {
    /// The list's top left corner.
    pub at: Position,
    /// The sidebar it was opened in.
    pub side: SidebarSide,
    /// The panel that shows in the area it hangs from; none in an empty
    /// sidebar.
    pub from: Option<Panel>,
    /// Whether another area fits that sidebar.
    pub has_room: bool,
    /// Whether there are other projects, to have the same layout.
    pub has_others: bool,
}

/// The panel `entry` is.
pub(in crate::views) fn panel_of(entry: &Entry<'_>) -> Option<Panel> {
    match entry {
        Entry::Panel(panel) => Some((*panel).clone()),
        Entry::PluginPanel(plugin, info) => {
            Some(Panel::Plugin(PluginView { plugin: plugin.id.clone(), view: info.id.clone() }))
        }
        _ => None,
    }
}

/// The rows while `query` is searched, by name: first those whose name begins
/// like it, then those only found by a later word or by their plugin.
pub(in crate::views) fn entries<'a>(query: &str, ctx: &ViewContext<'a>) -> Vec<Entry<'a>> {
    let own = OWN.iter().map(Entry::Panel);
    let panels = ctx.plugins.views(PluginPlace::Panel);
    let mut every: Vec<_> = own
        .chain(panels.map(|(plugin, info)| Entry::PluginPanel(plugin, info)))
        .map(|entry| (title(&entry), entry))
        .filter(|(title, entry)| {
            let plugin = entry.plugin().map_or("", |plugin| plugin.about.name.as_str());
            matches_all(&format!("{title} {plugin}"), query)
        })
        .collect();
    let query = query.trim().to_lowercase();
    every.sort_by_cached_key(|(title, _)| {
        let title = title.to_lowercase();
        (!title.starts_with(&query), title)
    });
    every.into_iter().map(|(_, entry)| entry).collect()
}

fn title<'a>(entry: &Entry<'a>) -> &'a str {
    match entry {
        Entry::Panel(panel) => own_title(panel).unwrap_or_default(),
        Entry::PluginPanel(_, info) => &info.title,
        _ => "",
    }
}

impl PanelChoice {
    /// Where `panel` opens when it is chosen: behind the tabs there are. One
    /// that is open shows where it is, unless an empty sidebar asks for it.
    #[must_use]
    pub fn place(&self, panel: &Panel, ctx: &ViewContext<'_>) -> Option<PanelPlace> {
        match &self.from {
            Some(_) if is_open(panel, ctx) => None,
            Some(from) => ctx.panels().last_tab(from),
            None => Some(ctx.panels().new_area(self.side, 0)),
        }
    }

    /// Where `panel` opens in an area of its own; `None` where it is open
    /// already, or without room for one.
    #[must_use]
    pub fn new_area(&self, panel: &Panel, ctx: &ViewContext<'_>) -> Option<PanelPlace> {
        let from = self.from.as_ref().filter(|_| self.has_room && !is_open(panel, ctx))?;
        ctx.panels().below(from)
    }

    /// Whether the last row gives every project this layout: while `query`
    /// is searched, only panels are listed.
    pub(in crate::views) fn offers_everywhere(&self, query: &str) -> bool {
        self.has_others && query.trim().is_empty()
    }
}

fn is_open(panel: &Panel, ctx: &ViewContext<'_>) -> bool {
    ctx.panels().area_of(panel).is_some()
}

/// Draws the row that gives every project this layout.
pub(in crate::views) fn everywhere_row(row: Rect, buf: &mut Buffer) {
    put(buf, row.x + TEXT, row.y, EVERYWHERE, Style::new(), row.right());
}

/// Draws `entry` in `row`: whether it is open, and its name. The plugin it is
/// of is only named where the name alone would not say why it is listed.
pub(in crate::views) fn row(
    row: Rect,
    (entry, is_lit): (&Entry<'_>, bool),
    (choice, query): (&PanelChoice, &str),
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    let Some(panel) = panel_of(entry) else { return };
    if is_open(&panel, ctx) {
        let accent = Style::new().fg(ctx.theme.accent);
        put(buf, row.x + SIGN, row.y, OPEN, accent, row.right());
    }
    let title = title(entry);
    // A name ends before the button instead of below it.
    let has_button = is_lit && choice.new_area(&panel, ctx).is_some();
    let button = if has_button { text_width(&button_label(ctx)) } else { 0 };
    let end = row.right().saturating_sub(button + 1);
    let x = row.x + TEXT;
    let name = truncate(title, usize::from(end.saturating_sub(x)));
    let after = put(buf, x, row.y, &name, Style::new(), end).right() + 2;
    let plugin = entry.plugin().map(|plugin| plugin.about.name.as_str());
    let explains = |name: &&str| {
        *name != title && (!matches_all(title, query) || is_shared(title, ctx)) && after < end
    };
    if let Some(plugin) = plugin.filter(explains) {
        let plugin = truncate(plugin, usize::from(end - after));
        put(buf, after, row.y, &plugin, ctx.theme.muted, end);
    }
}

/// Whether several panels are called `title`.
fn is_shared(title: &str, ctx: &ViewContext<'_>) -> bool {
    let own = OWN.iter().filter(|panel| own_title(panel) == Some(title));
    let plugins = ctx.plugins.views(PluginPlace::Panel).filter(|(_, info)| info.title == title);
    own.count() + plugins.count() > 1
}

/// The button of the lit row that opens it in an area of its own.
pub(in crate::views) fn row_button(
    row: Rect,
    (index, entry): (usize, &Entry<'_>),
    choice: &PanelChoice,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let has_place = panel_of(entry).and_then(|panel| choice.new_area(&panel, ctx)).is_some();
    if !has_place {
        return;
    }
    let hit = Hit::PanelRowAdd(index);
    let hovered = ctx.hovered(hit);
    let style = if hovered { ctx.theme.filled_hover(ctx.theme.accent) } else { Style::new() };
    let label = button_label(ctx);
    let x = row.right().saturating_sub(text_width(&label) + 1);
    hits.add(put(buf, x, row.y, &label, style, row.right()), hit);
}

/// Its sign is also its key.
fn button_label(ctx: &ViewContext<'_>) -> String {
    format!(" {} New area ", ctx.theme.icons.add)
}
