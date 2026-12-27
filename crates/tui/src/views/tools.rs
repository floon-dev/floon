//! The sidebars: a card each, whose top border holds its tabs, and inside
//! it what the active one shows: the projects, Files, Git, DB, or a plugin's
//! panel. All there are are listed behind the tabs.

use model::{PanelKind, PanelTab, PluginView, Tool, View};
use protocol::{Plugin, PluginPlace, PluginState, Plugins, Status};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::Style,
};

use super::{
    Button, ViewContext, buttons_before, card, changes, database, files, panel_title,
    plugin_view::{self, PluginArea},
    put, sidebar, text_width, truncate,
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
        self.files.focused
            || self.changes.focused
            || self.database.focused
            || self.plugins.focused.is_some()
    }

    /// Gives the keys to `tool`, one of floon's own, or back to the terminal.
    pub fn focus(&mut self, tool: Option<Tool>) {
        self.files.focused = tool == Some(Tool::Files);
        self.changes.focused = tool == Some(Tool::Git);
        self.database.focused = tool == Some(Tool::Database);
        self.plugins.focused = None;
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

    /// Gives the keys to the plugin's panel in the sidebar `panel`.
    pub fn focus_plugin(&mut self, panel: PanelKind) {
        self.focus(None);
        self.plugins.focused = Some(panel);
    }

    /// The tab of the tool that has the keys, if it is one of floon's own.
    #[must_use]
    pub fn focused_tab(&self) -> Option<PanelTab> {
        let own = [
            (self.files.focused, PanelTab::Files),
            (self.changes.focused, PanelTab::Git),
            (self.database.focused, PanelTab::Database),
        ];
        own.into_iter().find(|(focused, _)| *focused).map(|(_, tab)| tab)
    }

    /// The list `tool` shows, one of floon's own: how it is scrolled, and how
    /// many rows it has.
    pub fn list(&mut self, tool: Tool) -> Option<(&mut ListScroll, usize)> {
        match tool {
            Tool::Files => Some(self.files.list()),
            Tool::Git => Some((&mut self.changes.scroll, self.changes.list.rows.len())),
            Tool::Database => {
                let rows = self.database.len();
                Some((&mut self.database.scroll, rows))
            }
            Tool::Plugin => None,
        }
    }

    /// Where a text cursor shows, while a tool's field has the keys.
    #[must_use]
    pub fn cursor(&self) -> Option<Position> {
        let plugin = self.plugins.focused.map(PluginSpot::Panel);
        let database = self.database.cursor.filter(|_| self.database.focused);
        self.files
            .search
            .cursor
            .filter(|_| self.files.focused)
            .or(database)
            .or(plugin.and_then(|spot| self.plugins.cursor(spot)))
            .or(self.changes.text_cursor())
    }
}

/// The plugin's panel `view`, while there is that one.
fn plugin_panel<'a>(view: &PluginView, plugins: &'a Plugins) -> Option<(&'a Plugin, &'a str)> {
    let mut panels = plugins.views(PluginPlace::Panel);
    panels
        .find(|(plugin, info)| plugin.id == view.plugin && info.id == view.view)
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

/// The tabs of a sidebar, in order. A plugin's only while there is its
/// panel, unless there would be none.
#[must_use]
pub fn tabs(view: &View, plugins: &Plugins, panel: PanelKind) -> Vec<PanelTab> {
    let there = |tab: &&PanelTab| match tab {
        PanelTab::Plugin(view) => plugin_panel(view, plugins).is_some(),
        _ => true,
    };
    let tabs: Vec<_> = view.tabs_in(panel).filter(there).cloned().collect();
    if tabs.is_empty() { view.tabs_in(panel).cloned().collect() } else { tabs }
}

/// The tab a sidebar shows.
#[must_use]
pub fn shown_tab(view: &View, plugins: &Plugins, panel: PanelKind) -> Option<PanelTab> {
    let tabs = tabs(view, plugins, panel);
    let shown = view.shown_in(panel).filter(|shown| tabs.contains(shown)).cloned();
    shown.or_else(|| tabs.into_iter().next())
}

/// The place of `tab` in a sidebar, among the others there, so that it is
/// right before `before`, or last.
#[must_use]
pub fn index_before(
    view: &View,
    panel: PanelKind,
    tab: &PanelTab,
    before: Option<&PanelTab>,
) -> usize {
    view.tabs_in(panel).filter(|known| *known != tab).take_while(|at| Some(*at) != before).count()
}

/// What a tab is called, everywhere.
#[must_use]
pub fn title<'a>(tab: &'a PanelTab, plugins: &'a Plugins) -> &'a str {
    match tab {
        PanelTab::Projects => "Projects",
        PanelTab::Files => "Files",
        PanelTab::Git => "Git",
        PanelTab::Database => "DB",
        PanelTab::Plugin(view) => {
            plugin_panel(view, plugins).map_or(view.plugin.0.as_str(), |(_, title)| title)
        }
    }
}

/// What the tab says.
pub(super) fn tab_name(tab: &PanelTab, plugins: &Plugins) -> String {
    title(tab, plugins).to_uppercase()
}

/// How the tabs make do with the room there is.
#[derive(Debug, Clone, PartialEq)]
struct TabsFit {
    /// Without the space between them.
    tight: bool,
    /// With the commits to sync behind Git.
    counts: bool,
    /// Those with room, in order; the others are in the list behind them.
    shown: Vec<usize>,
}

impl TabsFit {
    /// The best that fits `room`: `names` are the columns of the tabs' names,
    /// `counts` those of the commits to sync. The `active` one always shows.
    fn of(room: u16, names: &[u16], counts: u16, active: usize) -> Self {
        let every: Vec<_> = (0..names.len()).collect();
        let width = |fit: &Self, at: usize| names[at] + if fit.tight { 1 } else { 3 };
        let fits = |fit: &Self| {
            let counts = if fit.counts { counts } else { 0 };
            // Tight, the list brings the space before it itself.
            let list = u16::from(fit.tight);
            every.iter().map(|at| width(fit, *at)).sum::<u16>() + counts + list <= room
        };
        let roomy = Self { tight: false, counts: true, shown: every.clone() };
        let tight = Self { tight: true, ..roomy.clone() };
        let bare = Self { counts: false, ..tight.clone() };
        let fit = [roomy, tight].into_iter().find(&fits);
        let mut fit = fit.unwrap_or(bare);
        if !fits(&fit) {
            let mut left = room.saturating_sub(width(&fit, active) + 1);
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

/// How many agents wait for the user, as the projects show them.
fn waiting(ctx: &ViewContext<'_>) -> Option<(String, Style)> {
    let waiting = ctx.state.panes_with(Status::NeedsInput).len();
    let (symbol, style) = ctx.status_symbol(Status::NeedsInput);
    (waiting > 0).then(|| (format!("{symbol}{waiting} "), style))
}

/// The tabs of a sidebar, with what they say while another one is open.
struct Tabs {
    all: Vec<PanelTab>,
    active: usize,
    /// Behind Git.
    counts: Vec<(String, Style)>,
    /// Behind the projects.
    waiting: Option<(String, Style)>,
    /// The columns of each.
    widths: Vec<u16>,
}

impl Tabs {
    fn of(panel: PanelKind, shown: &PanelTab, views: &ToolViews, ctx: &ViewContext<'_>) -> Self {
        let tabs = tabs(ctx.state.view, ctx.plugins, panel);
        let behind = |tab: PanelTab| tabs.contains(&tab) && *shown != tab;
        let counts =
            if behind(PanelTab::Git) { sync_counts(&views.changes, ctx) } else { Vec::new() };
        let waiting = if behind(PanelTab::Projects) { waiting(ctx) } else { None };
        let width = |tab: &PanelTab| {
            let waiting = waiting.as_ref().filter(|_| *tab == PanelTab::Projects);
            text_width(&tab_name(tab, ctx.plugins))
                + waiting.map_or(0, |(text, _)| text_width(text))
        };
        let widths = tabs.iter().map(width).collect();
        let active = tabs.iter().position(|tab| tab == shown).unwrap_or(0);
        Self { all: tabs, active, counts, waiting, widths }
    }

    /// How they fit into `room`, the space after the last one included,
    /// which is the list's.
    fn fit(&self, room: u16) -> TabsFit {
        let counted = self.counts.iter().map(|(text, _)| text_width(text)).sum();
        TabsFit::of(room + 1, &self.widths, counted, self.active)
    }
}

/// Columns of the button that lists all tabs, without the space before it.
const LIST_WIDTH: u16 = 2;

/// The tabs, and behind them the button that lists all there are, to choose
/// from.
fn tabs_row(
    row: Rect,
    panel: PanelKind,
    tabs: &Tabs,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let right = row.right().saturating_sub(LIST_WIDTH);
    let fit = tabs.fit(right.saturating_sub(row.x));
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
        let tab = &tabs.all[index];
        // The counts follow after a column of their own.
        let counts = match tab {
            PanelTab::Git if fit.counts => &tabs.counts[..],
            PanelTab::Projects => tabs.waiting.as_slice(),
            _ => &[],
        };
        let end = if fit.tight && counts.is_empty() { "" } else { " " };
        let room = usize::from(right.saturating_sub(x + 1));
        let label = format!(" {}{end}", truncate(&tab_name(tab, ctx.plugins), room));
        let hit = Hit::ToolTab(panel, index);
        let mut area = put(buf, x, row.y, &label, look(hit, index == tabs.active), right);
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
    let list = format!(" {} ", ctx.theme.icons.expanded);
    let hit = Hit::Panels(panel);
    let drawn = put(buf, x, row.y, &list, look(hit, false), row.right() + 1);
    hits.add(drawn, hit);
}

/// The buttons of what a sidebar shows, before the one that hides it.
fn own_buttons(shown: &PanelTab, views: &ToolViews, ctx: &ViewContext<'_>) -> Vec<Button<'static>> {
    let icons = ctx.theme.icons;
    match shown {
        PanelTab::Projects => sidebar::buttons(ctx).to_vec(),
        PanelTab::Files => vec![Button::new(icons.collapse_all, Hit::ResetFolders, ctx)],
        PanelTab::Git => {
            // Folding every group: folds while any is open, else unfolds.
            let fold = if views.changes.any_expanded() {
                Button::new(icons.collapse_all, Hit::ExpandChanges(false), ctx)
            } else {
                Button::new(icons.expand_all, Hit::ExpandChanges(true), ctx)
            };
            // Grouping by folder: lit while on.
            let by_folder = views.changes.by_folder();
            let mut group = Button::new(icons.folders, Hit::GroupChanges(!by_folder), ctx);
            if by_folder {
                group = group.idle(Style::new().fg(ctx.theme.accent));
            }
            let history = Button::new(icons.history, Hit::GitButton(GitButton::History), ctx);
            let history = views.changes.repository().map(|_| history);
            history.into_iter().chain([group, fold]).collect()
        }
        PanelTab::Database => vec![
            Button::new(icons.sync, Hit::Database(DatabaseHit::Refresh), ctx),
            Button::new(icons.add, Hit::Database(DatabaseHit::Add), ctx),
        ],
        PanelTab::Plugin(_) => Vec::new(),
    }
}

/// The narrowest a card is for the buttons of what it shows, and for three
/// of them.
const BUTTONS_FROM: u16 = 17;
const THREE_FROM: u16 = 23;

/// The columns a sidebar needs to show all its tabs and `more`, with two
/// buttons beside them.
#[must_use]
pub fn width_with(view: &View, plugins: &Plugins, panel: PanelKind, more: &PanelTab) -> u16 {
    let mut tabs = tabs(view, plugins, panel);
    if !tabs.contains(more) {
        tabs.push(more.clone());
    }
    let names: u16 = tabs.iter().map(|tab| text_width(&tab_name(tab, plugins)) + 1).sum();
    // The frame with the space inside it, and the list's button.
    names + 2 * super::ICON_BUTTON + 5
}

/// Draws a sidebar.
pub fn render(
    panel: &PanelArea,
    projects: &mut sidebar::ProjectList,
    views: &mut ToolViews,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let Some(shown) = shown_tab(ctx.state.view, ctx.plugins, panel.kind) else { return };
    let content = panel_content(panel.card);
    card(buf, panel.card, "", content.x, ctx.theme.border, ctx.theme.heading);
    let mut buttons = own_buttons(&shown, views, ctx);
    if panel.card.width < BUTTONS_FROM {
        buttons.clear();
    } else if panel.card.width < THREE_FROM && buttons.len() > 2 {
        buttons.remove(0);
    }
    // The tabs, on the top border where other cards have their title: the
    // active one like those titles, the others quieter, lighting up on
    // hover.
    let tabs = Tabs::of(panel.kind, &shown, views, ctx);
    let x = content.x.saturating_sub(1).max(panel.card.x + 1);
    let room = |buttons: usize| {
        let buttons = u16::try_from(buttons + 1).unwrap_or(1) * super::ICON_BUTTON;
        content.right().saturating_sub(buttons).saturating_sub(x)
    };
    // They come before the buttons: a tab without room would be forgotten.
    // Adding a project stays.
    let fits = |buttons| tabs.fit(room(buttons).saturating_sub(LIST_WIDTH)).shown.len();
    let stay = usize::from(shown == PanelTab::Projects).min(buttons.len());
    let best = (stay..=buttons.len()).rev().max_by_key(|count| (fits(*count), *count));
    buttons.drain(..buttons.len() - best.unwrap_or(stay));
    let row = Rect::new(x, panel.card.y, room(buttons.len()), 1);
    tabs_row(row, panel.kind, &tabs, buf, ctx, hits);
    buttons.push(super::panels::hide_button(panel.side, panel.kind, ctx));
    let count = u16::try_from(buttons.len()).unwrap_or(1);
    let mut x = buttons_before(content.right(), count);
    for button in buttons {
        x = button.draw(buf, x, panel.card.y, ctx, hits).right();
    }
    // The scrollbar lies on the card's right border, like the terminals'
    // one beside them.
    let track = Rect { x: panel.card.right().saturating_sub(1), width: 1, ..panel.inner };
    match &shown {
        PanelTab::Projects => sidebar::render(panel.inner, projects, buf, ctx, hits),
        PanelTab::Files => files::render(&mut views.files, panel.inner, track, buf, ctx, hits),
        PanelTab::Git => changes::render(&mut views.changes, panel.inner, track, buf, ctx, hits),
        PanelTab::Database => {
            database::render(&mut views.database, panel.inner, track, buf, ctx, hits);
        }
        PanelTab::Plugin(view) => {
            let waits = waits(plugin_panel(view, ctx.plugins).map(|(plugin, _)| plugin));
            let focused = views.plugins.focused == Some(panel.kind);
            let spot = PluginSpot::Panel(panel.kind);
            if let Some(viewer) = views.plugins.viewer(spot) {
                let at = PluginArea { spot, area: panel.inner, track, focused };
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
        // FILES, GIT, DB, and a plugin's.
        let names = [5, 3, 2, 2];
        let fit = |room, tabs: usize, counts| {
            let fit = TabsFit::of(room, &names[..tabs], counts, 0);
            (fit.tight, fit.counts, fit.shown.len())
        };
        assert_eq!(fit(19, 3, 0), (false, true, 3));
        assert_eq!(fit(21, 4, 3), (true, true, 4));
        assert_eq!(fit(18, 4, 3), (true, false, 4));
    }

    #[test]
    fn the_tab_that_shows_is_never_left_out() {
        let names = [5, 3, 2, 9, 7];
        let shown = |room, active| TabsFit::of(room, &names, 0, active).shown;
        assert_eq!(shown(22, 0), [0, 1, 2]);
        assert_eq!(shown(22, 4), [0, 1, 2, 4]);
        assert_eq!(shown(20, 4), [0, 1, 4]);
        // Cut short where even it alone has no room.
        assert_eq!(shown(6, 3), [3]);
    }

    #[test]
    fn a_sidebar_as_wide_as_it_needs_shows_all_its_tabs() {
        let (mut view, plugins) = (View::default(), Plugins::default());
        for tab in &PanelTab::OWN[1..3] {
            view.move_tab(tab.clone(), PanelKind::Left, 9);
        }
        let width = width_with(&view, &plugins, PanelKind::Left, &PanelTab::Database);
        let names = PanelTab::OWN.map(|tab| text_width(&tab_name(&tab, &plugins)));
        // What the frame, two buttons and the list leave.
        let shown =
            |width: u16| TabsFit::of(width - 2 * super::super::ICON_BUTTON - 4, &names, 0, 0).shown;
        assert_eq!((shown(width).len(), shown(width - 1).len()), (4, 3));
    }

    #[test]
    fn a_plugins_tab_shows_only_while_there_is_the_plugin() {
        let (mut view, plugins) = (View::default(), Plugins::default());
        let gone = PluginView { plugin: protocol::PluginId("gone".into()), view: "p".into() };
        let gone = PanelTab::Plugin(gone);
        view.keep_tab(gone.clone(), true);
        view.show_tab(gone.clone());
        assert_eq!(tabs(&view, &plugins, PanelKind::Right), PanelTab::OWN[1..]);
        assert_eq!(shown_tab(&view, &plugins, PanelKind::Right), Some(PanelTab::Files));
        // Its place is remembered: what goes last goes behind it.
        let last = index_before(&view, PanelKind::Right, &PanelTab::Files, None);
        assert_eq!(last, 3);
        let first = index_before(&view, PanelKind::Right, &PanelTab::Git, Some(&PanelTab::Files));
        assert_eq!(first, 0);
        // Alone in its sidebar, it says that it is gone.
        view.move_tab(PanelTab::Projects, PanelKind::Right, 0);
        view.move_tab(gone.clone(), PanelKind::Left, 0);
        assert_eq!(shown_tab(&view, &plugins, PanelKind::Left), Some(gone));
    }
}
