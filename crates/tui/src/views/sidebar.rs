//! The projects in a sidebar, with their tabs, and below them the sessions
//! shared with the user.

use crossterm::event::KeyCode;
use model::{Project, ProjectId, Tab, TabId, Target, View, Workspace};
use protocol::Status;
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};

use super::{
    Button, NEEDS_YOU, Row, ViewContext, fill_rounded, fill_row, letter_tile, lift_text, pill,
    pill_width, put, round_ends, text_width,
};
use crate::{
    hit::{Hit, HitMap},
    theme::symbols,
};

/// Columns of a row, from the panel's inner edge: the project's toggle,
/// the letter of its badge (tab status markers sit below it) and its name
/// (tab labels start below it).
const TOGGLE: u16 = 1;
const BADGE_LETTER: u16 = 4;
const NAME: u16 = 7;

/// Widest a branch gets in a row.
const BRANCH_WIDTH: u16 = 18;

/// Rows the projects keep: below them, the sessions shared with the user
/// show only if these are left.
const PROJECT_ROWS_KEPT: u16 = 4;

/// The projects list: how it is scrolled, and the row the keys are on.
#[derive(Debug, Default)]
pub struct ProjectList {
    /// First row shown.
    pub first: usize,
    /// Whether it has the keys instead of the terminal.
    pub focused: bool,
    /// The row the keys are on; none is the active one.
    selected: Option<Shown>,
    /// Whether the keys went to another row, to be scrolled into view.
    moved: bool,
    /// Rows that showed when it was last drawn.
    height: usize,
    /// The active row last scrolled into view, and the list's height then:
    /// it is scrolled into view again when either changes, and otherwise
    /// left where the user scrolled.
    revealed: Option<(Shown, usize)>,
}

impl ProjectList {
    /// Gives it the keys, on the row of `project` or else the active one.
    pub fn focus(&mut self, project: Option<ProjectId>) {
        self.focused = true;
        self.selected = project.map(Shown::Project);
    }

    /// Takes the keys from it.
    pub fn leave(&mut self) {
        (self.focused, self.selected) = (false, None);
    }

    /// Moves with the arrows, folds with Left and Right, and opens with
    /// Enter what a click on the row does.
    pub fn key(&mut self, code: KeyCode, view: &View, workspace: &Workspace) -> ProjectOutcome {
        let entries = entries(view, workspace);
        let Some(last) = entries.len().checked_sub(1) else { return ProjectOutcome::Leave };
        let at = self.selected_index(&entries).or_else(|| active_index(&entries, view, workspace));
        let page = self.height.max(1);
        let to = match code {
            KeyCode::Esc => return ProjectOutcome::Leave,
            KeyCode::Home => 0,
            KeyCode::End => last,
            _ => {
                let Some(at) = at else {
                    self.select(&entries, 0);
                    return ProjectOutcome::None;
                };
                let (project, tab) = entries[at];
                let is_open = !project.tabs.is_empty() && view.is_expanded(project.id);
                match (code, tab) {
                    (KeyCode::Up, _) => at.saturating_sub(1),
                    (KeyCode::Down, _) => at + 1,
                    (KeyCode::PageUp, _) => at.saturating_sub(page),
                    (KeyCode::PageDown, _) => at + page,
                    (KeyCode::Enter, Some((_, tab))) => return ProjectOutcome::Tab(tab.id),
                    (KeyCode::Enter, None) if project.tabs.is_empty() => {
                        return ProjectOutcome::Project(project.id);
                    }
                    (KeyCode::Enter, None) => {
                        self.select(&entries, at);
                        return ProjectOutcome::Expand(project.id, !is_open);
                    }
                    (KeyCode::Right, None) if is_open => at + 1,
                    (KeyCode::Right, None) if !project.tabs.is_empty() => {
                        self.select(&entries, at);
                        return ProjectOutcome::Expand(project.id, true);
                    }
                    (KeyCode::Left, None) if is_open => {
                        self.select(&entries, at);
                        return ProjectOutcome::Expand(project.id, false);
                    }
                    // From a tab to its project.
                    (KeyCode::Left, Some((index, _))) => at - index - 1,
                    _ => at,
                }
            }
        };
        self.select(&entries, to.min(last));
        ProjectOutcome::None
    }

    fn select(&mut self, entries: &[Entry<'_>], index: usize) {
        self.selected = entries.get(index).map(shown);
        self.moved = true;
    }

    fn selected_index(&self, entries: &[Entry<'_>]) -> Option<usize> {
        let selected = self.selected?;
        entries.iter().position(|entry| shown(entry) == selected)
    }

    /// Scrolls by `delta` rows; the next frame keeps it in range.
    pub fn scroll(&mut self, delta: isize) {
        self.first = self.first.saturating_add_signed(delta);
    }

    /// Keeps the list within its `total` rows, `height` of which show, and
    /// brings `active` into view when it changed, and `selected`, the row
    /// of the keys, when they moved.
    fn place(
        &mut self,
        total: usize,
        height: usize,
        active: Option<(Shown, usize)>,
        selected: Option<usize>,
    ) {
        self.height = height;
        if let Some((shown, index)) = active
            && self.revealed != Some((shown, height))
        {
            self.revealed = Some((shown, height));
            self.reveal(index);
        }
        if std::mem::take(&mut self.moved)
            && let Some(index) = selected
        {
            self.reveal(index);
        }
        self.first = self.first.min(total.saturating_sub(height));
    }

    fn reveal(&mut self, index: usize) {
        if index < self.first {
            self.first = index;
        } else if index >= self.first + self.height {
            self.first = index + 1 - self.height;
        }
    }
}

/// What a key in the list asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectOutcome {
    None,
    /// The keys go back to the terminal.
    Leave,
    /// Goes to a tab.
    Tab(TabId),
    /// Goes to a project without tabs.
    Project(ProjectId),
    /// Unfolds a project, or folds it.
    Expand(ProjectId, bool),
}

/// A row: a project, or one of its tabs with its index.
type Entry<'a> = (&'a Project, Option<(usize, &'a Tab)>);

/// The rows of the list, from the top.
fn entries<'a>(view: &'a View, workspace: &'a Workspace) -> Vec<Entry<'a>> {
    let mut entries = Vec::new();
    for project in view.visible_projects(workspace) {
        entries.push((project, None));
        if view.is_expanded(project.id) {
            entries.extend(project.tabs.iter().enumerate().map(|tab| (project, Some(tab))));
        }
    }
    entries
}

fn shown((project, tab): &Entry<'_>) -> Shown {
    tab.map_or(Shown::Project(project.id), |(_, tab)| Shown::Tab(tab.id))
}

/// The row of the active tab, else of its project while that is folded.
fn active_index(entries: &[Entry<'_>], view: &View, workspace: &Workspace) -> Option<usize> {
    let project = view.active_project(workspace)?;
    let tab = view.active_tab_of(project).filter(|_| view.is_expanded(project.id));
    let active = tab.map_or(Shown::Project(project.id), |tab| Shown::Tab(tab.id));
    entries.iter().position(|entry| shown(entry) == active)
}

/// What a row of the list shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    Project(ProjectId),
    Tab(TabId),
}

/// Draws the projects into `area`.
pub fn render(
    area: Rect,
    list_state: &mut ProjectList,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    // Below the rows: a click beside them gives the list the keys.
    hits.add(area, Hit::ProjectsArea);
    // The sessions shared with the user at the bottom, as long as the
    // projects keep a few rows.
    let shared_rows = shared_rows(ctx);
    let list = if shared_rows > 0 && area.height > shared_rows + PROJECT_ROWS_KEPT {
        let top = area.bottom() - shared_rows;
        render_shared(Rect { y: top + 1, height: shared_rows - 1, ..area }, buf, ctx, hits);
        Rect { height: top - area.y, ..area }
    } else {
        area
    };
    render_projects(list, list_state, buf, ctx, hits);
}

/// Folding all projects (collapses while any is open, else expands), and
/// adding one.
pub(super) fn buttons(ctx: &ViewContext<'_>) -> [Button<'static>; 2] {
    let icons = ctx.theme.icons;
    let any_open = ctx
        .state
        .view
        .visible_projects(ctx.state.workspace)
        .any(|p| ctx.state.view.is_expanded(p.id));
    let fold = if any_open {
        Button::new(icons.collapse_all, Hit::ExpandProjects(false), ctx)
    } else {
        Button::new(icons.expand_all, Hit::ExpandProjects(true), ctx)
    };
    [fold, Button::new(icons.add, Hit::NewProject, ctx)]
}

fn render_projects(
    area: Rect,
    list: &mut ProjectList,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let view = ctx.state.view;
    let entries = entries(view, ctx.state.workspace);
    let active = active_index(&entries, view, ctx.state.workspace);
    let selected = if list.focused { list.selected_index(&entries).or(active) } else { None };
    let active = active.map(|index| (shown(&entries[index]), index));
    // The line saying how many projects are hidden sits right below the
    // last row, and at the bottom when the rows fill the list.
    let hidden = view.hidden_count(ctx.state.workspace);
    let line = hidden > 0 && area.height > 1;
    let height = if line { area.height - 1 } else { area.height };
    list.place(entries.len(), usize::from(height), active, selected);
    let below = u16::try_from(entries.len().saturating_sub(list.first)).unwrap_or(u16::MAX);
    let hidden_row = line.then(|| Rect::new(area.x, area.y + below.min(height), area.width, 1));
    let area = Rect { height, ..area };

    let rows = (area.y..area.bottom()).map(|y| Rect::new(area.x, y, area.width, 1));
    for (row, (index, (project, tab))) in rows.zip(entries.into_iter().enumerate().skip(list.first))
    {
        let has_keys = selected == Some(index);
        match tab {
            None => project_row(row, project, has_keys, buf, ctx, hits),
            Some(tab) => tab_row(row, project, tab, has_keys, buf, ctx, hits),
        }
    }
    if let Some(row) = hidden_row {
        hidden_line(row, hidden, buf, ctx, hits);
    }
}

/// Says how many projects are hidden, so they are never gone unseen; a
/// click shows them.
fn hidden_line(
    row: Rect,
    hidden: usize,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let hit = Hit::ShowHidden;
    if ctx.hovered(hit) {
        fill_rounded(buf, row, ctx.theme.hover, ctx.theme.bar_color());
    }
    let count = format!("{hidden} hidden");
    let text = put(buf, row.x + BADGE_LETTER - 1, row.y, &count, ctx.theme.muted, row.right());
    let dot = put(buf, text.right(), row.y, " · ", ctx.theme.muted, row.right());
    let style = if ctx.hovered(hit) { Style::new().fg(ctx.theme.accent) } else { ctx.theme.button };
    put(buf, dot.right(), row.y, "Show", style, row.right());
    hits.add(row, hit);
}

/// A tab under its project: its status under the badge's letter, its
/// number and label under the name; a guide ties it to the project.
fn tab_row(
    row: Rect,
    project: &Project,
    (index, tab): (usize, &Tab),
    has_keys: bool,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let hit = Hit::SidebarTab(tab.id);
    let project_active = ctx.state.view.is_active_project(ctx.state.workspace, project.id);
    let active = project_active && ctx.state.view.is_active_tab(project, tab.id);
    if has_keys {
        fill_row(buf, row, ctx.theme.highlight);
    } else if active {
        fill_row(buf, row, ctx.theme.active);
    } else if ctx.hovered(hit) || ctx.mark_hovered(Target::Tab(tab.id)) {
        fill_row(buf, row, ctx.theme.hover);
    }
    let status = ctx.state.tab_status(tab);
    let (symbol, symbol_style) = ctx.status_symbol(status);
    put(buf, row.x + BADGE_LETTER, row.y, symbol, symbol_style, row.right());
    // The active project's guide in its color, the others' quiet.
    let guide = if project_active {
        Style::new().fg(ctx.theme.project_color(project.color))
    } else {
        ctx.theme.border
    };
    put(buf, row.x + TOGGLE, row.y, "│", guide, row.right());
    round_ends(buf, row, ctx.theme.bar_color());

    // An agent asking the user gets a pill at the end of the row, in its
    // last cell, where a highlight ends; otherwise the tab's own branch.
    let mut text = Row::new(row, row.x + NAME, row.right().saturating_sub(1)).gap(1);
    if status == Status::NeedsInput
        && let Some(x) = text.reserve(pill_width(NEEDS_YOU) - 1)
    {
        let tint = ctx.theme.tint(ctx.theme.attention);
        pill(buf, x, row.y, NEEDS_YOU, tint, row.right());
    }
    ctx.marks(Target::Tab(tab.id), &mut text, buf, hits);
    for pane in tab.panes() {
        ctx.marks(Target::Pane(pane.id), &mut text, buf, hits);
    }
    if status != Status::NeedsInput
        && let Some(branch) = ctx.state.tab_branch(project, tab)
    {
        text.detail_shortened(buf, &ctx.branch_label(branch), ctx.theme.muted, BRANCH_WIDTH);
    }
    let style = if active { Style::new() } else { ctx.theme.secondary };
    // Numbered like in the top bar.
    let label = match ctx.sheet_icon(tab) {
        Some(icon) => format!("{} {icon} {}", index + 1, ctx.state.tab_label(tab)),
        None => format!("{} {}", index + 1, ctx.state.tab_label(tab)),
    };
    text.label(buf, &label, style);
    if has_keys {
        lift_text(buf, row, ctx.theme.highlight);
    }
    hits.add(row, hit);
}

fn project_row(
    row: Rect,
    project: &Project,
    has_keys: bool,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let hit = Hit::Project(project.id);
    let sessions_hit = Hit::Sessions(project.id);
    let hovered = ctx.hovered(hit)
        || ctx.hovered(sessions_hit)
        || ctx.hovered(Hit::MissingFolder(project.id))
        || ctx.mark_hovered(Target::Project(project.id));
    let active = ctx.state.view.is_active_project(ctx.state.workspace, project.id);
    // A band across the row heads the project's group of tabs; the active
    // project's is washed in its color.
    let color = ctx.theme.project_color(project.color);
    let band = if has_keys {
        ctx.theme.highlight
    } else if hovered {
        ctx.theme.hover
    } else if active {
        ctx.theme.active_group(color)
    } else {
        ctx.theme.group
    };
    fill_rounded(buf, row, band, ctx.theme.bar_color());
    // The arrow, only where there are tabs to show or hide.
    if !project.tabs.is_empty() {
        let toggle = if ctx.state.view.is_expanded(project.id) {
            ctx.theme.icons.expanded
        } else {
            ctx.theme.icons.collapsed
        };
        let style = if hovered { Style::new() } else { ctx.theme.muted };
        put(buf, row.x + TOGGLE, row.y, toggle, style, row.right());
    }
    hits.add(row, hit);

    // What plugins say of it at the end; then the branch; before it the
    // sessions button, always on the active project and on hover on the
    // others. The branch shortens to leave the button its room.
    // A short name leaves the branch more room.
    let name_width = text_width(&project.name).min(Row::MIN_LABEL);
    let mut text =
        Row::new(row, row.x + NAME, row.right().saturating_sub(1)).gap(1).min_label(name_width);
    ctx.marks(Target::Project(project.id), &mut text, buf, hits);
    // Newer elsewhere: shown on every project, lit.
    let newer = ctx.sync.versions(project.id).iter().any(|version| version.newer);
    let button = ((hovered || active || newer) && ctx.state.offers_agents(project.id))
        .then(|| sessions_text(project, ctx));
    let button_width = button.as_deref().map_or(0, |text| text_width(text) + 2);
    if ctx.state.folder_missing(project.id) {
        // In place of the branch, which a missing folder has none of.
        let style = Style::new().fg(ctx.theme.attention);
        if let Some(area) = text.detail(buf, "missing", style) {
            hits.add(area, Hit::MissingFolder(project.id));
        }
    } else if let Some(branch) = ctx.state.project_branch(project.id) {
        // The button and the gap before the branch; the label's gap.
        let button_room = if button_width > 0 { button_width + 1 } else { 0 };
        let max = text.label_end().saturating_sub(row.x + NAME + name_width + 1 + button_room);
        text.detail_shortened(buf, &ctx.branch_label(branch), ctx.theme.muted, max);
    }
    if let Some(label) = &button
        && let Some(x) = text.reserve(button_width)
    {
        let idle = if newer { Style::new().fg(ctx.theme.accent) } else { Style::new() };
        Button::new(label, sessions_hit, ctx).idle(idle).draw(buf, x, row.y, ctx, hits);
    }
    // Bold for every project: they head their tabs.
    text.label(buf, &project.name, Style::new().add_modifier(Modifier::BOLD));
    if has_keys {
        lift_text(buf, row, ctx.theme.highlight);
    }
    // Last, as it keeps its colour on every row.
    let (badge, badge_style) = badge(project, ctx);
    put(buf, row.x + BADGE_LETTER - 1, row.y, &badge, badge_style, row.right());
}

/// A project's badge: the tile of its first letter, in its color.
pub(super) fn badge(project: &Project, ctx: &ViewContext<'_>) -> (String, Style) {
    letter_tile(&project.name, ctx.theme.project_color(project.color), ctx)
}

/// The sessions button's text: the icon, and how many saved sessions are
/// not open, with the versions synced elsewhere.
fn sessions_text(project: &Project, ctx: &ViewContext<'_>) -> String {
    let synced = ctx.sync.versions(project.id).len();
    match ctx.state.resumable(project.id).count() + synced {
        0 => ctx.theme.icons.history.to_owned(),
        saved => format!("{} {saved}", ctx.theme.icons.history),
    }
}

/// Rows of the sessions shared with the user, a blank one above them
/// included: none while there are none.
fn shared_rows(ctx: &ViewContext<'_>) -> u16 {
    let floons = &ctx.guest.floons;
    if floons.is_empty() {
        return 0;
    }
    let sessions: usize = floons.iter().map(|floon| floon.sessions.len().max(1)).sum();
    u16::try_from(2 + floons.len() + sessions).unwrap_or(u16::MAX)
}

/// The sessions others share with the user, by whose floon they are on;
/// a click shows one.
fn render_shared(area: Rect, buf: &mut Buffer, ctx: &ViewContext<'_>, hits: &mut HitMap) {
    let right = area.right();
    put(buf, area.x + TOGGLE, area.y, "Shared with me", ctx.theme.heading, right);
    let mut y = area.y + 1;
    for floon in &ctx.guest.floons {
        if y >= area.bottom() {
            return;
        }
        let (dot, dot_style) = if floon.online {
            (symbols::DOT, Style::new().fg(ctx.theme.accent))
        } else {
            ("○", ctx.theme.muted)
        };
        put(buf, area.x + TOGGLE, y, dot, dot_style, right);
        let mut text = Row::new(
            Rect::new(area.x, y, area.width, 1),
            area.x + TOGGLE + 2,
            right.saturating_sub(1),
        )
        .gap(1);
        if !floon.online {
            text.detail(buf, "offline", ctx.theme.muted);
        }
        text.label(buf, &floon.name, Style::new().add_modifier(Modifier::BOLD));
        y += 1;
        if floon.sessions.is_empty() && y < area.bottom() {
            let waiting = if floon.online { "Loading…" } else { "Offline" };
            put(buf, area.x + NAME, y, waiting, ctx.theme.muted, right);
            y += 1;
        }
        for session in floon.sessions.iter() {
            if y >= area.bottom() {
                return;
            }
            let row = Rect::new(area.x, y, area.width, 1);
            let hit = Hit::Visit(session.pane);
            if ctx.visiting == Some(session.pane) {
                fill_rounded(buf, row, ctx.theme.highlight, ctx.theme.bar_color());
            } else if ctx.hovered(hit) {
                fill_rounded(buf, row, ctx.theme.hover, ctx.theme.bar_color());
            }
            let (symbol, symbol_style) = ctx.status_symbol(session.status);
            put(buf, area.x + BADGE_LETTER, y, symbol, symbol_style, right);
            let mut text = Row::new(row, area.x + NAME, right.saturating_sub(1)).gap(1);
            if session.writes {
                text.detail(buf, "writing", Style::new().fg(ctx.theme.accent));
            }
            text.label(buf, &session.label, Style::new());
            if ctx.visiting == Some(session.pane) {
                super::lift_text(buf, row, ctx.theme.highlight);
            }
            hits.add(row, hit);
            y += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_reveals_a_new_active_row_once() {
        let mut list = ProjectList::default();
        let tab = Shown::Tab(TabId::new());
        list.place(30, 10, Some((tab, 25)), None);
        assert_eq!(list.first, 16);
        // Scrolled away by the user, it stays while the active row is the same.
        list.scroll(-10);
        list.place(30, 10, Some((tab, 25)), None);
        assert_eq!(list.first, 6);
        list.scroll(100);
        list.place(30, 10, Some((tab, 25)), None);
        assert_eq!(list.first, 20);
        // A smaller list brings it back into view.
        list.place(30, 5, Some((tab, 25)), None);
        assert_eq!(list.first, 21);
        // Rows that fit do not scroll.
        list.place(5, 10, None, None);
        assert_eq!(list.first, 0);
    }
}
