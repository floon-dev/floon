//! The tools panel: a card whose top border holds the tabs the user keeps,
//! and what the active one shows inside it: Files, Git, Database, or a
//! plugin's panel. All there are are listed behind the tabs.

use model::{PanelKind, PluginView, Tool, ToolTab, View};
use protocol::{Plugin, PluginPlace, PluginState, Plugins};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::Style,
};

use super::{
    Button, ViewContext, buttons_before, card, changes, database, files, panel_title,
    plugin_view::{self, PluginArea},
    put, text_width, truncate,
};
use crate::{
    geometry::{PanelArea, panel_content},
    hit::{DatabaseHit, GitButton, Hit, HitMap, PluginSpot},
    plugin_views::PluginViews,
    widgets::ListScroll,
};

/// The state of each tool in this interface.
#[derive(Debug, Default)]
pub struct ToolViews {
    pub files: files::FileBrowser,
    pub changes: changes::ChangesView,
    pub database: database::DatabaseView,
    /// Those of plugins, also the one shown in a tab.
    pub plugins: PluginViews,
}

impl ToolViews {
    /// Whether a tool has the keys instead of the terminal.
    #[must_use]
    pub fn focused(&self) -> bool {
        self.files.focused || self.changes.focused || self.database.focused || self.plugins.focused
    }

    /// Gives the keys to `tool`, or back to the terminal.
    pub fn focus(&mut self, tool: Option<Tool>) {
        self.files.focused = tool == Some(Tool::Files);
        self.changes.focused = tool == Some(Tool::Git);
        self.database.focused = tool == Some(Tool::Database);
        self.plugins.focused = tool == Some(Tool::Plugin);
        if !self.changes.focused {
            self.changes.part = changes::Part::List;
        }
        if !self.files.focused {
            self.files.search.active = false;
        }
        if !self.database.focused {
            self.database.filtering = false;
        }
    }

    /// The list `tool` shows: how it is scrolled, and how many rows it has.
    pub fn list(&mut self, tool: Tool) -> (&mut ListScroll, usize) {
        match tool {
            Tool::Files => self.files.list(),
            Tool::Git => (&mut self.changes.scroll, self.changes.list.rows.len()),
            Tool::Database => {
                let rows = self.database.len();
                (&mut self.database.scroll, rows)
            }
            Tool::Plugin => match self.plugins.viewer(PluginSpot::Panel) {
                Some(viewer) => viewer.list(),
                None => (&mut self.changes.scroll, 0),
            },
        }
    }

    /// Where a text cursor shows, while a tool's field has the keys.
    #[must_use]
    pub fn cursor(&self) -> Option<Position> {
        let database = self.database.cursor.filter(|_| self.database.focused);
        self.files
            .search
            .cursor
            .filter(|_| self.files.focused)
            .or(database)
            .or(self.plugins.cursor(PluginSpot::Panel).filter(|_| self.plugins.focused))
            .or(self.changes.text_cursor())
    }
}

/// The name of a tool, as its tab shows it; `short` where the tabs have
/// little room.
#[must_use]
pub fn tool_name(tool: Tool, short: bool) -> &'static str {
    match tool {
        Tool::Files => "Files",
        Tool::Git => "Git",
        Tool::Database if short => "DB",
        Tool::Database => "Database",
        Tool::Plugin => "Plugins",
    }
}

/// The tool the panel shows: a plugin's panel only while there is that one.
#[must_use]
pub fn shown_tool(view: &View, plugins: &Plugins) -> Tool {
    match view.tool() {
        Tool::Plugin if plugin_panel(view, plugins).is_none() => Tool::Files,
        tool => tool,
    }
}

/// The plugin's panel that shows, or showed last.
fn plugin_panel<'a>(view: &View, plugins: &'a Plugins) -> Option<(&'a Plugin, &'a str)> {
    let PluginView { plugin, view: id } = view.plugin_panel()?;
    let mut panels = plugins.views(PluginPlace::Panel);
    panels
        .find(|(known, info)| known.id == *plugin && info.id == *id)
        .map(|(plugin, info)| (plugin, info.title.as_str()))
}

/// Why a view of `plugin` has nothing to show, where that is up to how the
/// plugin is.
#[must_use]
pub fn waits(plugin: Option<&Plugin>) -> Option<String> {
    let Some(plugin) = plugin else { return Some("The plugin is not there any more.".into()) };
    let (name, app) = (&plugin.about.name, meta::APP_NAME);
    match &plugin.state {
        PluginState::Off => Some(format!("{name} is turned off.")),
        PluginState::Asks => Some(format!(
            "{name} asks for your permission: run `{app} plugin allow {}`.",
            plugin.id
        )),
        PluginState::Preparing => Some(format!("Getting what {name} needs to run…")),
        PluginState::Ended => Some(format!("{name} ended.")),
        PluginState::Failed { message } => Some(format!("{name} does not run: {message}")),
        PluginState::Waiting | PluginState::Starting | PluginState::Running => None,
    }
}

/// The tab of what shows.
#[must_use]
pub fn shown_tab(view: &View, plugins: &Plugins) -> ToolTab {
    match view.tool_tab() {
        ToolTab::Plugin(_) if plugin_panel(view, plugins).is_none() => ToolTab::Files,
        tab => tab,
    }
}

/// The tabs, in order: those the user keeps, and behind them the plugin's
/// panel opened last and what shows, where they have none. A plugin's only
/// while there is its panel.
#[must_use]
pub fn tabs(view: &View, plugins: &Plugins) -> Vec<ToolTab> {
    let there = |tab: &&ToolTab| match tab {
        ToolTab::Plugin(panel) => {
            let is_it = |(plugin, info): (&Plugin, &protocol::PluginViewInfo)| {
                plugin.id == panel.plugin && info.id == panel.view
            };
            plugins.views(PluginPlace::Panel).any(is_it)
        }
        _ => true,
    };
    let mut tabs: Vec<_> = view.tool_tabs().iter().filter(there).cloned().collect();
    let opened = view.plugin_panel().cloned().map(ToolTab::Plugin).filter(|tab| there(&tab));
    for tab in opened.into_iter().chain([shown_tab(view, plugins)]) {
        if !tabs.contains(&tab) {
            tabs.push(tab);
        }
    }
    tabs
}

/// What the tab says.
fn tab_name(tab: &ToolTab, short: bool, plugins: &Plugins) -> String {
    let name = match tab {
        ToolTab::Plugin(panel) => plugins.view(panel).map_or("", |(_, info)| info.title.as_str()),
        own => tool_name(own.tool(), short),
    };
    name.to_uppercase()
}

/// How the tabs make do with the room there is.
#[derive(Debug, Clone, PartialEq)]
struct TabsFit {
    /// The short names of the tools.
    short: bool,
    /// Without the space between them.
    tight: bool,
    /// With the commits to sync behind Git.
    counts: bool,
    /// Those with room, in order; the others are in the list behind them.
    shown: Vec<usize>,
}

impl TabsFit {
    /// The best that fits `room`: `names` are the columns of the tabs' names,
    /// whole and short, `counts` those of the commits to sync. The `active`
    /// one always shows.
    fn of(room: u16, names: &[(u16, u16)], counts: u16, active: usize) -> Self {
        let every: Vec<_> = (0..names.len()).collect();
        let width = |fit: &Self, at: usize| {
            let (whole, short) = names[at];
            (if fit.short { short } else { whole }) + if fit.tight { 1 } else { 3 }
        };
        let fits = |fit: &Self| {
            let counts = if fit.counts { counts } else { 0 };
            every.iter().map(|at| width(fit, *at)).sum::<u16>() + counts <= room
        };
        let roomy = Self { short: false, tight: false, counts: true, shown: every.clone() };
        let short = Self { short: true, ..roomy.clone() };
        let tight = Self { tight: true, ..short.clone() };
        let bare = Self { counts: false, ..tight.clone() };
        let fit = [roomy, short, tight].into_iter().find(&fits);
        let mut fit = fit.unwrap_or(bare);
        if !fits(&fit) {
            let mut left = room.saturating_sub(width(&fit, active));
            let others = every.iter().filter(|at| **at != active);
            let others = others.take_while(|at| {
                let rest = left.checked_sub(width(&fit, **at));
                left = rest.unwrap_or(left);
                rest.is_some()
            });
            let mut shown: Vec<_> = others.copied().chain([active]).collect();
            shown.sort_unstable();
            fit.shown = shown;
        }
        fit
    }
}

/// The commits to update with and to push, as the Git tool's branch shows
/// them.
fn sync_counts(changes: &changes::ChangesView, ctx: &ViewContext<'_>) -> Vec<(String, Style)> {
    let (behind, ahead) = changes.commits_to_sync();
    [(behind, '↓', ctx.theme.accent), (ahead, '↑', ctx.theme.busy)]
        .into_iter()
        .filter(|(count, ..)| *count > 0)
        .map(|(count, arrow, color)| (format!("{arrow}{count} "), Style::new().fg(color)))
        .collect()
}

/// The tabs, and behind them the button that lists all there are, to choose
/// from.
fn tabs_row(
    row: Rect,
    views: &ToolViews,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let tabs = tabs(ctx.state.view, ctx.plugins);
    let shown = shown_tab(ctx.state.view, ctx.plugins);
    let active = tabs.iter().position(|tab| *tab == shown).unwrap_or(0);
    // Behind the Git tab, while another one is open.
    let git = tabs.contains(&ToolTab::Git) && shown != ToolTab::Git;
    let counts = if git { sync_counts(&views.changes, ctx) } else { Vec::new() };
    let counted = counts.iter().map(|(text, _)| text_width(text)).sum();
    let name = |tab: &ToolTab, short: bool| tab_name(tab, short, ctx.plugins);
    let widths = |tab: &ToolTab| (text_width(&name(tab, false)), text_width(&name(tab, true)));
    let widths: Vec<_> = tabs.iter().map(widths).collect();
    let list = format!(" {} ", ctx.theme.icons.expanded);
    let right = row.right().saturating_sub(text_width(&list) - 1);
    // The space after the last one is the list's.
    let fit = TabsFit::of((right + 1).saturating_sub(row.x), &widths, counted, active);
    let look = |hit: Hit, active: bool| {
        if active {
            panel_title(ctx)
        } else if ctx.hovered(hit) {
            ctx.theme.heading.patch(ctx.theme.secondary)
        } else {
            ctx.theme.heading
        }
    };
    let mut x = row.x;
    for index in fit.shown {
        let tab = &tabs[index];
        // The counts follow after a column of their own.
        let counts = if *tab == ToolTab::Git && fit.counts { &counts[..] } else { &[] };
        let end = if fit.tight && counts.is_empty() { "" } else { " " };
        let room = usize::from(right.saturating_sub(x + 1));
        let label = format!(" {}{end}", truncate(&name(tab, fit.short), room));
        let hit = Hit::ToolTab(index);
        let mut area = put(buf, x, row.y, &label, look(hit, index == active), right);
        for (text, style) in counts {
            // The next tab brings the column after it itself.
            let text = if fit.tight { text.trim_end() } else { text };
            let drawn = put(buf, area.right(), row.y, text, *style, right);
            area.width = drawn.right().saturating_sub(area.x);
        }
        hits.add(area, hit);
        x = area.right() + u16::from(!fit.tight);
    }
    let x = if fit.tight { x } else { x.saturating_sub(1) };
    let drawn = put(buf, x, row.y, &list, look(Hit::Panels, false), row.right() + 1);
    hits.add(drawn, Hit::Panels);
}

pub fn render(
    panel: &PanelArea,
    views: &mut ToolViews,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let active = shown_tool(ctx.state.view, ctx.plugins);
    let content = panel_content(panel.card);
    card(buf, panel.card, "", content.x, ctx.theme.border, ctx.theme.heading);
    // The tabs, on the top border where other cards have their title: the
    // active one like those titles, the others quieter, lighting up on
    // hover.
    // The git panel's history button, where there is a repository and
    // room for it.
    let history =
        active == Tool::Git && panel.card.width > 22 && views.changes.repository().is_some();
    let icons_after = match active {
        Tool::Git if history => 4,
        Tool::Git | Tool::Database => 3,
        Tool::Plugin => 1,
        Tool::Files => 2,
    };
    let right = content.right().saturating_sub(icons_after * super::ICON_BUTTON);
    let x = content.x.saturating_sub(1).max(panel.card.x + 1);
    tabs_row(Rect::new(x, panel.card.y, right.saturating_sub(x), 1), views, buf, ctx, hits);
    // The scrollbar lies on the card's right border, like the terminals'
    // one beside them.
    let track = Rect { x: panel.card.right().saturating_sub(1), width: 1, ..panel.inner };
    let hide = super::panels::hide_button(panel.side, PanelKind::Tools, ctx);
    hide.draw(buf, buttons_before(content.right(), 1), panel.card.y, ctx, hits);
    // The tool's own button before it.
    let before_hide = content.right().saturating_sub(super::ICON_BUTTON);
    match active {
        Tool::Files => {
            if panel.card.width > 16 {
                let button = Button::new(ctx.theme.icons.collapse_all, Hit::ResetFolders, ctx);
                button.draw(buf, buttons_before(before_hide, 1), panel.card.y, ctx, hits);
            }
            files::render(&mut views.files, panel.inner, track, buf, ctx, hits);
        }
        Tool::Git => {
            // Folding every group: folds while any is open, else unfolds.
            if panel.card.width > 16 {
                let icons = ctx.theme.icons;
                let button = if views.changes.any_expanded() {
                    Button::new(icons.collapse_all, Hit::ExpandChanges(false), ctx)
                } else {
                    Button::new(icons.expand_all, Hit::ExpandChanges(true), ctx)
                };
                button.draw(buf, buttons_before(before_hide, 1), panel.card.y, ctx, hits);
                // Grouping by folder: lit while on.
                let by_folder = views.changes.by_folder();
                let mut button = Button::new(icons.folders, Hit::GroupChanges(!by_folder), ctx);
                if by_folder {
                    button = button.idle(Style::new().fg(ctx.theme.accent));
                }
                button.draw(buf, buttons_before(before_hide, 2), panel.card.y, ctx, hits);
            }
            if history {
                let button =
                    Button::new(ctx.theme.icons.history, Hit::GitButton(GitButton::History), ctx);
                button.draw(buf, buttons_before(before_hide, 3), panel.card.y, ctx, hits);
            }
            changes::render(&mut views.changes, panel.inner, track, buf, ctx, hits);
        }
        Tool::Database => {
            if panel.card.width > 16 {
                let icons = ctx.theme.icons;
                let add = Button::new(icons.add, Hit::Database(DatabaseHit::Add), ctx);
                add.draw(buf, buttons_before(before_hide, 1), panel.card.y, ctx, hits);
                let refresh = Button::new(icons.sync, Hit::Database(DatabaseHit::Refresh), ctx);
                refresh.draw(buf, buttons_before(before_hide, 2), panel.card.y, ctx, hits);
            }
            database::render(&mut views.database, panel.inner, track, buf, ctx, hits);
        }
        Tool::Plugin => {
            let waits = waits(plugin_panel(ctx.state.view, ctx.plugins).map(|(plugin, _)| plugin));
            let focused = views.plugins.focused;
            if let Some(viewer) = views.plugins.viewer(PluginSpot::Panel) {
                let (spot, area) = (PluginSpot::Panel, panel.inner);
                let at = PluginArea { spot, area, track, focused };
                plugin_view::render(viewer, at, waits.as_deref(), buf, ctx, hits);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tabs_make_do_with_the_room_there_is() {
        // FILES, GIT, DATABASE or DB, and a plugin's.
        let names = [(5, 5), (3, 3), (8, 2), (2, 2)];
        let fit = |room, tabs: usize, counts| {
            let fit = TabsFit::of(room, &names[..tabs], counts, 0);
            (fit.short, fit.tight, fit.counts, fit.shown.len())
        };
        assert_eq!(fit(25, 3, 0), (false, false, true, 3));
        assert_eq!(fit(24, 3, 3), (true, false, true, 3));
        assert_eq!(fit(21, 4, 3), (true, true, true, 4));
        assert_eq!(fit(18, 4, 3), (true, true, false, 4));
    }

    #[test]
    fn the_tab_that_shows_is_never_left_out() {
        let names = [(5, 5), (3, 3), (8, 2), (9, 9), (7, 7)];
        let shown = |room, active| TabsFit::of(room, &names, 0, active).shown;
        assert_eq!(shown(22, 0), [0, 1, 2]);
        assert_eq!(shown(22, 4), [0, 1, 2, 4]);
        assert_eq!(shown(20, 4), [0, 1, 4]);
        // Cut short where even it alone has no room.
        assert_eq!(shown(6, 3), [3]);
    }

    #[test]
    fn what_shows_without_a_tab_has_one_behind_the_others() {
        let (mut view, plugins) = (View::default(), Plugins::default());
        view.keep_tool_tab(ToolTab::Database, false);
        assert_eq!(tabs(&view, &plugins), [ToolTab::Files, ToolTab::Git]);
        view.select_tool(Tool::Database);
        assert_eq!(tabs(&view, &plugins), [ToolTab::Files, ToolTab::Git, ToolTab::Database]);
        // A plugin's that is gone has none, but is remembered.
        let gone = PluginView { plugin: protocol::PluginId("gone".into()), view: "p".into() };
        view.keep_tool_tab(ToolTab::Plugin(gone), true);
        view.select_tool(Tool::Git);
        assert_eq!(tabs(&view, &plugins), [ToolTab::Files, ToolTab::Git]);
    }
}
