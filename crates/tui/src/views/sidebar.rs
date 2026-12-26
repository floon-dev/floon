//! The projects card: projects with their tabs, and below them the agents
//! waiting for the user.

use model::{PaneId, PanelKind, Project, Side, Tab, TabId, Target};
use protocol::Status;
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};

use super::{
    Button, NEEDS_YOU, Row, ViewContext, buttons_before, fill_rounded, fill_row, panel_card, pill,
    pill_width, put, round_ends, text_width,
};
use crate::{
    geometry::{PanelArea, panel_content},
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

/// The scroll position of the projects list, when its rows do not fit.
#[derive(Debug, Default, Clone, Copy)]
pub struct ProjectList {
    /// First row shown.
    pub first: usize,
    /// The active row last scrolled into view, and the list's height then:
    /// it is scrolled into view again when either changes, and otherwise
    /// left where the user scrolled.
    revealed: Option<(Shown, usize)>,
}

impl ProjectList {
    /// Scrolls by `delta` rows; the next frame keeps it in range.
    pub fn scroll(&mut self, delta: isize) {
        self.first = self.first.saturating_add_signed(delta);
    }

    /// Keeps the list within its `total` rows, `height` of which show,
    /// and brings `active` into view when it changed.
    fn place(&mut self, total: usize, height: usize, active: Option<(Shown, usize)>) {
        if let Some((shown, index)) = active
            && self.revealed != Some((shown, height))
        {
            self.revealed = Some((shown, height));
            if index < self.first {
                self.first = index;
            } else if index >= self.first + height {
                self.first = index + 1 - height;
            }
        }
        self.first = self.first.min(total.saturating_sub(height));
    }
}

/// What a row of the list shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    Project(model::ProjectId),
    Tab(TabId),
}

pub fn render(
    panel: &PanelArea,
    list_state: &mut ProjectList,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    panel_card(buf, panel.card, "Projects", ctx);
    if panel.card.width > 20 {
        header_buttons(panel.card, panel.side, buf, ctx, hits);
    }

    let waiting = ctx.state.panes_with(Status::NeedsInput);
    let area = panel.inner;
    // The inbox sits at the bottom: a blank row, its heading, its entries;
    // it grows upwards as agents wait, and is one line while none do.
    let inbox_rows = u16::try_from(waiting.len()).unwrap_or(u16::MAX);
    let inbox_top = area.bottom().saturating_sub(inbox_rows + 2);
    let list = if inbox_top > area.y + 2 {
        let inbox = Rect { y: inbox_top + 1, height: area.bottom() - inbox_top - 1, ..area };
        render_inbox(inbox, &waiting, buf, ctx, hits);
        Rect { height: inbox_top - area.y, ..area }
    } else {
        area
    };
    // The sessions shared with the user above it, as long as the projects
    // keep a few rows.
    let shared_rows = shared_rows(ctx);
    let list = if shared_rows > 0 && list.height > shared_rows + PROJECT_ROWS_KEPT {
        let top = list.bottom() - shared_rows;
        render_shared(Rect { y: top + 1, height: shared_rows - 1, ..list }, buf, ctx, hits);
        Rect { height: top - list.y, ..list }
    } else {
        list
    };
    render_projects(list, list_state, buf, ctx, hits);
}

/// Folding all projects (collapses while any is open, else expands),
/// adding one, and hiding the panel towards its `side`.
fn header_buttons(
    card: Rect,
    side: Side,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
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
    let hide = super::panels::hide_button(side, PanelKind::Projects, ctx);
    let buttons = [fold, Button::new(icons.add, Hit::NewProject, ctx), hide];
    let count = u16::try_from(buttons.len()).unwrap_or(1);
    let mut x = buttons_before(panel_content(card).right(), count);
    for button in buttons {
        x = button.draw(buf, x, card.y, ctx, hits).right();
    }
}

fn render_projects(
    area: Rect,
    list: &mut ProjectList,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let view = ctx.state.view;
    let mut entries = Vec::new();
    for project in view.visible_projects(ctx.state.workspace) {
        entries.push((project, None));
        if view.is_expanded(project.id) {
            entries.extend(project.tabs.iter().enumerate().map(|tab| (project, Some(tab))));
        }
    }
    // The active tab's row, else its project's while folded.
    let active = ctx.state.active_project().and_then(|project| {
        let tab = view.active_tab_of(project).filter(|_| view.is_expanded(project.id));
        let shown = tab.map_or(Shown::Project(project.id), |tab| Shown::Tab(tab.id));
        let index = entries.iter().position(|(p, t)| match (shown, t) {
            (Shown::Tab(id), Some((_, tab))) => tab.id == id,
            (Shown::Project(id), None) => p.id == id,
            _ => false,
        })?;
        Some((shown, index))
    });
    // The line saying how many projects are hidden sits right below the
    // last row, and at the bottom when the rows fill the list.
    let hidden = view.hidden_count(ctx.state.workspace);
    let line = hidden > 0 && area.height > 1;
    let height = if line { area.height - 1 } else { area.height };
    list.place(entries.len(), usize::from(height), active);
    let shown = u16::try_from(entries.len().saturating_sub(list.first)).unwrap_or(u16::MAX);
    let hidden_row = line.then(|| Rect::new(area.x, area.y + shown.min(height), area.width, 1));
    let area = Rect { height, ..area };

    let rows = (area.y..area.bottom()).map(|y| Rect::new(area.x, y, area.width, 1));
    for (row, (project, tab)) in rows.zip(entries.into_iter().skip(list.first)) {
        match tab {
            None => project_row(row, buf, project, ctx, hits),
            Some((index, tab)) => tab_row(row, index, project, tab, buf, ctx, hits),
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
    index: usize,
    project: &Project,
    tab: &Tab,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let hit = Hit::SidebarTab(tab.id);
    let project_active = ctx.state.view.is_active_project(ctx.state.workspace, project.id);
    let active = project_active && ctx.state.view.is_active_tab(project, tab.id);
    if active {
        fill_row(buf, row, ctx.theme.active);
    } else if ctx.hovered(hit) {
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
    ctx.marks(Some(Target::Tab(tab.id)), &mut text, buf);
    for pane in tab.panes() {
        ctx.marks(Some(Target::Pane(pane.id)), &mut text, buf);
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
    hits.add(row, hit);
}

fn project_row(
    row: Rect,
    buf: &mut Buffer,
    project: &Project,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let hit = Hit::Project(project.id);
    let sessions_hit = Hit::Sessions(project.id);
    let hovered = ctx.hovered(hit)
        || ctx.hovered(sessions_hit)
        || ctx.hovered(Hit::MissingFolder(project.id));
    let active = ctx.state.view.is_active_project(ctx.state.workspace, project.id);
    // A band across the row heads the project's group of tabs; the active
    // project's is washed in its color.
    let color = ctx.theme.project_color(project.color);
    let band = if hovered {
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
    let (badge, badge_style) = badge(project, ctx);
    put(buf, row.x + BADGE_LETTER - 1, row.y, &badge, badge_style, row.right());
    hits.add(row, hit);

    // What plugins say of it at the end; then the branch; before it the sessions button, always on the
    // active project and on hover on the others. The branch shortens to
    // leave the button its room.
    // A short name leaves the branch more room.
    let name_width = text_width(&project.name).min(Row::MIN_LABEL);
    let mut text =
        Row::new(row, row.x + NAME, row.right().saturating_sub(1)).gap(1).min_label(name_width);
    ctx.marks(Some(Target::Project(project.id)), &mut text, buf);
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
}

/// A project's badge, three cells wide: a rounded tile of the icon font
/// with its first letter, else the letter on a tint of its color.
pub(super) fn badge(project: &Project, ctx: &ViewContext<'_>) -> (String, Style) {
    let color = ctx.theme.project_color(project.color);
    let letter = project.name.chars().next().map_or('?', |c| c.to_ascii_uppercase());
    match ctx.theme.icons.tile(letter) {
        Some(tile) => (format!(" {tile} "), Style::new().fg(color)),
        None => (format!(" {letter} "), ctx.theme.tint(color)),
    }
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
    put(buf, area.x + TOGGLE, area.y, "SHARED WITH ME", ctx.theme.heading, right);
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

/// Agents waiting for the user, across all projects; a click jumps there.
fn render_inbox(
    area: Rect,
    waiting: &[PaneId],
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let right = area.right();
    let heading =
        put(buf, area.x + TOGGLE, area.y, &NEEDS_YOU.to_uppercase(), ctx.theme.heading, right);
    if waiting.is_empty() {
        // Right-aligned on the heading's row, like the rows' other details.
        let mut text = Row::new(area, heading.right() + 1, right.saturating_sub(1)).min_label(0);
        text.detail(buf, "all caught up", ctx.theme.muted);
        return;
    }
    let count = waiting.len().to_string();
    pill(buf, heading.right() + 1, area.y, &count, ctx.theme.tint(ctx.theme.attention), right);
    for (y, pane) in (area.y + 1..area.bottom()).zip(waiting) {
        let row = Rect::new(area.x, y, area.width, 1);
        let hit = Hit::Inbox(*pane);
        if ctx.hovered(hit) {
            fill_rounded(buf, row, ctx.theme.hover, ctx.theme.bar_color());
        }
        put(buf, area.x + TOGGLE, y, symbols::DOT, Style::new().fg(ctx.theme.attention), right);
        let mut text = Row::new(row, area.x + TOGGLE + 2, right.saturating_sub(1)).gap(1);
        if let Some(place) = super::wording::pane_place(&ctx.state, *pane) {
            text.detail(buf, &place, ctx.theme.muted);
        }
        text.label(buf, &ctx.state.pane_label(*pane), Style::new().add_modifier(Modifier::BOLD));
        hits.add(row, hit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_reveals_a_new_active_row_once() {
        let mut list = ProjectList::default();
        let tab = Shown::Tab(TabId::new());
        list.place(30, 10, Some((tab, 25)));
        assert_eq!(list.first, 16);
        // Scrolled away by the user, it stays while the active row is the same.
        list.scroll(-10);
        list.place(30, 10, Some((tab, 25)));
        assert_eq!(list.first, 6);
        list.scroll(100);
        list.place(30, 10, Some((tab, 25)));
        assert_eq!(list.first, 20);
        // A smaller list brings it back into view.
        list.place(30, 5, Some((tab, 25)));
        assert_eq!(list.first, 21);
        // Rows that fit do not scroll.
        list.place(5, 10, None);
        assert_eq!(list.first, 0);
    }
}
