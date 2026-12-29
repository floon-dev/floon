//! The sidebars: a card each, whose top border holds its tabs, and inside
//! it what the active one shows: the projects, Files, Git, DB, or a plugin's
//! panel. All there are are listed behind the tabs.

use model::{PanelKind, PanelTab, Tool};
use protocol::{Plugin, PluginState, Status};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::Style,
};

use super::{
    Button, ViewContext, buttons_before, card, changes, database, files, panel_title,
    plugin_view::{self, PluginArea},
    put, sidebar, text_width, truncate, wrap,
};
use crate::{
    geometry::{PanelArea, panel_content},
    hit::{DatabaseHit, GitButton, Hit, HitMap, PluginSpot},
    plugin_views::PluginViews,
    sidebars::SeenTabs,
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

/// How much is said of the commits to sync, behind Git: the more, the better.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Counts {
    Nothing,
    /// That there are some.
    Arrows,
    /// How many there are.
    Numbers,
}

/// How the tabs make do with the room there is. The line between them always
/// stays: without it, they read as one.
#[derive(Debug, Clone, PartialEq)]
struct TabsFit {
    counts: Counts,
    /// Those with room, in order; the others are in the list behind them.
    shown: Vec<usize>,
}

impl TabsFit {
    /// The best that fits `room`: `names` are the columns of the tabs' names,
    /// `arrows` how many ways there are commits to sync, and `numbers` the
    /// columns of how many. The `active` one always shows.
    fn of(room: u16, names: &[u16], (numbers, arrows): (u16, u16), active: usize) -> Self {
        let every: Vec<_> = (0..names.len()).collect();
        let width = |at: usize| names[at] + BETWEEN;
        let all: u16 = every.iter().map(|at| width(*at)).sum();
        let ways = [
            (Counts::Numbers, numbers),
            (Counts::Arrows, arrows * ARROW_WIDTH),
            (Counts::Nothing, 0),
        ];
        if let Some((counts, _)) = ways.into_iter().find(|(_, counts)| all + counts <= room) {
            return Self { counts, shown: every };
        }
        let mut left = room.saturating_sub(width(active) + MORE_WIDTH);
        let others = every.iter().filter(|at| **at != active);
        let others = others.take_while(|at| {
            let rest = left.checked_sub(width(**at));
            left = rest.unwrap_or(left);
            rest.is_some()
        });
        let mut shown: Vec<_> = others.copied().chain([active]).collect();
        shown.sort_unstable();
        Self { counts: Counts::Nothing, shown }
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
    /// Behind Git: an arrow and how many.
    counts: Vec<(String, Style)>,
    /// Behind the projects.
    waiting: Option<(String, Style)>,
    /// The columns of each.
    widths: Vec<u16>,
}

impl Tabs {
    fn of(panel: PanelKind, shown: &PanelTab, views: &ToolViews, ctx: &ViewContext<'_>) -> Self {
        let tabs = ctx.seen_tabs().of(panel);
        let behind = |tab: PanelTab| tabs.contains(&tab) && *shown != tab;
        let counts =
            if behind(PanelTab::Git) { sync_counts(&views.changes, ctx) } else { Vec::new() };
        let waiting = if behind(PanelTab::Projects) { waiting(ctx) } else { None };
        let width = |tab: &PanelTab| {
            let waiting = waiting.as_ref().filter(|_| *tab == PanelTab::Projects);
            text_width(ctx.seen_tabs().title(tab)) + waiting.map_or(0, |(text, _)| text_width(text))
        };
        let widths = tabs.iter().map(width).collect();
        let active = tabs.iter().position(|tab| tab == shown).unwrap_or(0);
        Self { all: tabs, active, counts, waiting, widths }
    }

    /// How they fit into `room`. The space after the last one is the list's,
    /// and no line follows it.
    fn fit(&self, room: u16) -> TabsFit {
        let numbers = self.counts.iter().map(|(text, _)| text_width(text)).sum();
        let arrows = u16::try_from(self.counts.len()).unwrap_or(0);
        TabsFit::of(room + 2, &self.widths, (numbers, arrows), self.active)
    }
}

/// Columns of the button that lists all tabs, without the space before it.
const LIST_WIDTH: u16 = 2;
/// Columns between the names of two tabs: a space, the line, a space.
const BETWEEN: u16 = 3;
/// Columns of an arrow without its number, and the space after it.
const ARROW_WIDTH: u16 = 2;
/// Columns of how many tabs have no room, before the list's button.
const MORE_WIDTH: u16 = 3;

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
    let more = tabs.all.len() - fit.shown.len();
    let right = if more > 0 { right.saturating_sub(MORE_WIDTH) } else { right };
    let look = |hit: Hit, active: bool| {
        if active {
            panel_title(ctx)
        } else if ctx.hovered(hit) {
            ctx.theme.tab.patch(ctx.theme.secondary)
        } else {
            ctx.theme.tab
        }
    };
    let mut x = row.x;
    for index in fit.shown {
        let tab = &tabs.all[index];
        // The counts follow after a column of their own.
        let counts = match tab {
            PanelTab::Git if fit.counts != Counts::Nothing => &tabs.counts[..],
            PanelTab::Projects => tabs.waiting.as_slice(),
            _ => &[],
        };
        let room = usize::from(right.saturating_sub(x + 1));
        let label = format!(" {} ", truncate(ctx.seen_tabs().title(tab), room));
        let hit = Hit::PanelTab(panel, index);
        let mut area = put(buf, x, row.y, &label, look(hit, index == tabs.active), right + 1);
        for (text, style) in counts {
            let arrow = text.chars().next().map(|arrow| format!("{arrow} "));
            let arrow = arrow.filter(|_| fit.counts == Counts::Arrows && *tab == PanelTab::Git);
            let text = arrow.as_ref().unwrap_or(text);
            let drawn = put(buf, area.right(), row.y, text, *style, right + 1);
            area.width = drawn.right().saturating_sub(area.x);
        }
        hits.add(area, hit);
        x = area.right() + 1;
    }
    let x = x.saturating_sub(2);
    let more = if more > 0 { format!("+{more} ") } else { String::new() };
    let list = format!(" {more}{} ", ctx.theme.icons.expanded);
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

/// From one button to the next where they are close: an icon and the line.
const CLOSE: u16 = 2;
/// The most buttons beside the one that hides a sidebar.
const MOST_BUTTONS: u16 = 3;

/// The columns a sidebar needs to show all its tabs and `more`, with every
/// button beside them.
#[must_use]
pub fn width_with(seen: SeenTabs<'_>, panel: PanelKind, more: &PanelTab) -> u16 {
    let mut tabs = seen.of(panel);
    if !tabs.contains(more) {
        tabs.push(more.clone());
    }
    let names: u16 = tabs.iter().map(|tab| text_width(seen.title(tab)) + BETWEEN).sum();
    // The frame with the space inside it, and the list's button.
    names + MOST_BUTTONS * CLOSE + super::ICON_BUTTON + 3
}

/// What a sidebar without tabs shows: how it gets one.
fn render_empty(
    panel: &PanelArea,
    content: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let hide = super::panels::hide_button(panel.side, panel.kind, ctx);
    hide.draw(buf, buttons_before(content.right(), 1), panel.card.y, ctx, hits);
    let mut centered = |text: &str, y: u16, style: Style| {
        let x = content.x + content.width.saturating_sub(text_width(text)) / 2;
        put(buf, x, y, text, style, content.right())
    };
    let rows =
        wrap("No tabs here. Drag one here, or open one:", usize::from(content.width.min(24)));
    let height = u16::try_from(rows.len()).unwrap_or(0) + 2;
    if panel.inner.height < height {
        return;
    }
    let mut y = panel.inner.y + (panel.inner.height - height) / 2;
    for row in &rows {
        centered(row, y, ctx.theme.muted);
        y += 1;
    }
    let hit = Hit::Panels(panel.kind);
    let accent = ctx.theme.accent;
    let style = if ctx.hovered(hit) { ctx.theme.filled_hover(accent) } else { ctx.theme.selected };
    hits.add(centered(" Open a tab ", y + 1, style), hit);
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
    let content = panel_content(panel.card);
    card(buf, panel.card, "", content.x, ctx.theme.border, ctx.theme.tab);
    let Some(shown) = ctx.seen_tabs().shown(panel.kind) else {
        render_empty(panel, content, buf, ctx, hits);
        return;
    };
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
    let room = |(buttons, step): (usize, u16)| {
        let buttons = u16::try_from(buttons).unwrap_or(0) * step + super::ICON_BUTTON;
        content.right().saturating_sub(buttons).saturating_sub(x)
    };
    // They come before the buttons, which move together before one goes: a
    // tab without room would be forgotten. Adding a project stays.
    let stay = usize::from(shown == PanelTab::Projects).min(buttons.len());
    let ways =
        (stay..=buttons.len()).flat_map(|count| [(count, CLOSE), (count, super::ICON_BUTTON)]);
    let best = ways.max_by_key(|way| {
        let fit = tabs.fit(room(*way).saturating_sub(LIST_WIDTH));
        (fit.shown.len(), way.0, fit.counts, way.1)
    });
    let (count, step) = best.unwrap_or((stay, CLOSE));
    buttons.drain(..buttons.len() - count);
    let row = Rect::new(x, panel.card.y, room((count, step)), 1);
    tabs_row(row, panel.kind, &tabs, buf, ctx, hits);
    buttons.push(super::panels::hide_button(panel.side, panel.kind, ctx));
    let last = buttons_before(content.right(), 1);
    for (button, before) in buttons.iter().rev().zip(0..) {
        button.draw(buf, last.saturating_sub(before * step), panel.card.y, ctx, hits);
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
            let waits = waits(ctx.seen_tabs().plugin_panel(view).map(|(plugin, _)| plugin));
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
    use model::View;
    use protocol::Plugins;

    use super::*;

    #[test]
    fn the_tabs_make_do_with_the_room_there_is() {
        // Four tabs, the last one a plugin's.
        let names = [5, 3, 2, 2];
        let fit = |room, tabs: usize, counts| {
            let fit = TabsFit::of(room, &names[..tabs], counts, 0);
            (fit.counts, fit.shown.len())
        };
        assert_eq!(fit(19, 3, (0, 0)), (Counts::Numbers, 3));
        assert_eq!(fit(28, 4, (4, 1)), (Counts::Numbers, 4));
        assert_eq!(fit(27, 4, (4, 1)), (Counts::Arrows, 4));
        assert_eq!(fit(25, 4, (4, 1)), (Counts::Nothing, 4));
        assert_eq!(fit(23, 4, (4, 1)), (Counts::Nothing, 3));
    }

    #[test]
    fn the_tab_that_shows_is_never_left_out() {
        let names = [5, 3, 2, 9, 7];
        let shown = |room, active| TabsFit::of(room, &names, (0, 0), active).shown;
        assert_eq!(shown(22, 0), [0, 1, 2]);
        assert_eq!(shown(32, 4), [0, 1, 2, 4]);
        assert_eq!(shown(27, 4), [0, 1, 4]);
        // Cut short where even it alone has no room.
        assert_eq!(shown(6, 3), [3]);
    }

    #[test]
    fn a_sidebar_as_wide_as_it_needs_shows_all_its_tabs() {
        let (mut view, plugins) = (View::default(), Plugins::default());
        for tab in &PanelTab::OWN[1..3] {
            view.move_tab(tab, PanelKind::Left, None);
        }
        let seen = SeenTabs { view: &view, plugins: &plugins };
        let width = width_with(seen, PanelKind::Left, &PanelTab::Database);
        let names = PanelTab::OWN.map(|tab| text_width(seen.title(&tab)));
        // What the frame, the buttons and the list leave.
        let shown = |width: u16| {
            let room = width - MOST_BUTTONS * CLOSE - super::super::ICON_BUTTON - 3;
            TabsFit::of(room, &names, (0, 0), 0).shown
        };
        assert_eq!((shown(width).len(), shown(width - 1).len()), (4, 3));
        // At first the right one has room for its own.
        let view = View::default();
        let seen = SeenTabs { view: &view, plugins: &plugins };
        let right = view.panel(PanelKind::Right).unwrap().size;
        assert!(width_with(seen, PanelKind::Right, &PanelTab::Database) <= right);
    }
}
