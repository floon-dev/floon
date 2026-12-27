//! The tools panel: a card whose top border holds a tab per tool, and the
//! active tool inside it: Files, Git, Database, or a plugin's panel.

use model::{PanelKind, PluginView, Tool, View};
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

/// What the tab of the plugins' panels says, and the columns of the sign
/// after it where there are several; none without a panel.
fn panels_label(ctx: &ViewContext<'_>) -> Option<(String, u16)> {
    let mut panels = ctx.plugins.views(PluginPlace::Panel);
    let (_, first) = panels.next()?;
    let title = plugin_panel(ctx.state.view, ctx.plugins).map_or(&*first.title, |(_, title)| title);
    let sign = text_width(ctx.theme.icons.expanded) + 1;
    Some((title.to_uppercase(), if panels.next().is_some() { sign } else { 0 }))
}

/// The tab of the plugins' panels behind the tools': the one that shows or
/// showed last, with a sign where there are others. Without the room for its
/// title, only the sign.
fn plugin_tab(
    (x, y, right): (u16, u16, u16),
    active: bool,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let Some((whole, more)) = panels_label(ctx) else { return };
    let hit = Hit::PluginPanel(more > 0);
    let style = if active {
        panel_title(ctx)
    } else if ctx.hovered(hit) {
        ctx.theme.heading.patch(ctx.theme.secondary)
    } else {
        ctx.theme.heading
    };
    let room = usize::from(right.saturating_sub(x + 2 + more));
    let more = if more > 0 { format!("{} ", ctx.theme.icons.expanded) } else { String::new() };
    // Cut short only where it names what shows.
    let label = if usize::from(text_width(&whole)) <= room {
        format!(" {whole} {more}")
    } else if active && room >= 4 {
        format!(" {} {more}", truncate(&whole, room))
    } else {
        format!(" {} ", ctx.theme.icons.expanded)
    };
    let area = put(buf, x, y, &label, style, right);
    hits.add(area, hit);
}

/// How the tabs make do with the room there is.
#[derive(Clone, Copy)]
struct TabsFit {
    /// The short names of the tools.
    short: bool,
    /// Without the line between them.
    tight: bool,
    /// With the commits to sync behind Git.
    counts: bool,
}

impl TabsFit {
    /// The best that fits `room`, where `counts` and the plugins' panels take
    /// that many columns. A plugin's tab goes before the counts: without it,
    /// nothing leads there.
    fn of(room: u16, counts: u16, plugins: u16) -> Self {
        let fits = |fit: &Self| {
            let names = Tool::ALL.iter().map(|tool| text_width(tool_name(*tool, fit.short)));
            let apart = if fit.tight { 1 } else { 3 };
            let counts = if fit.counts { counts } else { 0 };
            names.map(|name| name + apart).sum::<u16>() + counts + plugins <= room
        };
        let roomy = Self { short: false, tight: false, counts: true };
        let short = Self { short: true, ..roomy };
        if plugins == 0 {
            return if fits(&roomy) { roomy } else { short };
        }
        let tight = Self { tight: true, ..short };
        let bare = Self { counts: false, ..tight };
        [roomy, short, tight].into_iter().find(fits).unwrap_or(bare)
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
        Tool::Git if history => 3,
        Tool::Database => 3,
        Tool::Plugin => 1,
        _ => 2,
    };
    let right = content.right().saturating_sub(icons_after * super::ICON_BUTTON);
    let mut x = content.x.saturating_sub(1).max(panel.card.x + 1);
    let plugins = panels_label(ctx).map_or(0, |(title, more)| text_width(&title) + more + 3);
    // Behind the Git tab, while another tool is open.
    let counts = if active == Tool::Git { Vec::new() } else { sync_counts(&views.changes, ctx) };
    let counted = counts.iter().map(|(text, _)| text_width(text)).sum();
    let fit = TabsFit::of((right + 1).saturating_sub(x), counted, plugins);
    for tool in Tool::ALL {
        let name = tool_name(tool, fit.short).to_uppercase();
        // The counts follow after a column of their own.
        let counts = if tool == Tool::Git && fit.counts { &counts[..] } else { &[] };
        let end = if fit.tight && counts.is_empty() { "" } else { " " };
        let label = format!(" {name}{end}");
        if x + text_width(&label) > right {
            break;
        }
        let hit = Hit::Tool(tool);
        let style = if tool == active {
            panel_title(ctx)
        } else if ctx.hovered(hit) {
            ctx.theme.heading.patch(ctx.theme.secondary)
        } else {
            ctx.theme.heading
        };
        let mut area = put(buf, x, panel.card.y, &label, style, right);
        for (text, style) in counts {
            // The next tab brings the column after it itself.
            let text = if fit.tight { text.trim_end() } else { text };
            let drawn = put(buf, area.right(), panel.card.y, text, *style, right);
            area.width = drawn.right().saturating_sub(area.x);
        }
        hits.add(area, hit);
        x = area.right() + u16::from(!fit.tight);
    }
    plugin_tab((x, panel.card.y, right), active == Tool::Plugin, buf, ctx, hits);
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
    fn a_plugins_tab_keeps_its_place() {
        let fit = |room, counts, plugins| {
            let TabsFit { short, tight, counts } = TabsFit::of(room, counts, plugins);
            (short, tight, counts)
        };
        // " FILES ─ GIT ─ DATABASE ─", and "DB" in place of the last.
        assert_eq!(fit(25, 0, 0), (false, false, true));
        assert_eq!(fit(24, 3, 0), (true, false, true));
        // " CI ─" behind them.
        assert_eq!(fit(24, 0, 5), (true, false, true));
        assert_eq!(fit(21, 3, 5), (true, true, true));
        assert_eq!(fit(20, 3, 5), (true, true, false));
    }
}
