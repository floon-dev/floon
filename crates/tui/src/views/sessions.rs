//! The new-tab picker of a project: open a terminal, start a coding agent,
//! or continue one of its saved sessions. A search narrows long lists; the
//! wheel scrolls.

use model::ProjectId;
use protocol::{AgentSession, Command};
use ratatui::{
    buffer::Buffer,
    layout::{Margin, Position, Rect},
    style::{Modifier, Style},
};

use super::{
    Align, Row, ViewContext, ago, centered, file_size, fill_rounded, fill_row, floating_card,
    lift_text, new_tab::NewTab, placement::Offset, put, round_ends, text_width, truncate,
};
use crate::{
    hit::{Hit, HitMap, Movable},
    widgets::TextInput,
};

/// Widest the picker gets.
const MAX_WIDTH: u16 = 84;
/// Most rows of the list shown at once.
const MAX_ROWS: u16 = 14;
/// Rows besides the list: frame, search, blank, blank, footer.
const CHROME: u16 = 6;
/// Columns between the frame and the content.
const PAD_X: u16 = 2;

/// An open session picker.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionPicker {
    pub project: ProjectId,
    pub query: TextInput,
    /// First row of the list shown.
    pub scroll: usize,
    /// Row chosen with the keyboard.
    pub selected: usize,
    /// How far it was dragged from the middle of the screen.
    pub offset: Offset,
}

impl SessionPicker {
    #[must_use]
    pub fn new(project: ProjectId) -> Self {
        Self {
            project,
            query: TextInput::new(""),
            scroll: 0,
            selected: 0,
            offset: Offset::default(),
        }
    }

    /// The rows for the current search: a terminal and new sessions first
    /// (while not searching), then the saved sessions that match.
    #[must_use]
    pub fn entries<'a>(&self, ctx: &ViewContext<'a>) -> Vec<NewTab<'a>> {
        let query = self.query.value();
        let starts = if query.trim().is_empty() { NewTab::starts(&ctx.state) } else { Vec::new() };
        let found = ctx.state.search(self.project, query).map(NewTab::Resume);
        starts.into_iter().chain(found).collect()
    }

    /// What choosing the row at `index` does.
    #[must_use]
    pub fn command(&self, index: usize, ctx: &ViewContext<'_>) -> Option<Command> {
        self.entries(ctx).get(index).map(|entry| entry.command(self.project))
    }

    /// The picker's area on `screen`: in the middle, or where it was
    /// dragged.
    #[must_use]
    pub fn area(&self, screen: Rect) -> Rect {
        self.offset.place(Self::base_area(screen), screen)
    }

    /// The picker's area on `screen` unless dragged.
    #[must_use]
    pub fn base_area(screen: Rect) -> Rect {
        let width = MAX_WIDTH.min(screen.width.saturating_sub(8));
        let height = (MAX_ROWS + CHROME).min(screen.height.saturating_sub(4));
        centered(screen, width, height)
    }

    /// How many rows of the list show at once.
    #[must_use]
    pub fn rows(screen: Rect) -> usize {
        usize::from(Self::base_area(screen).height.saturating_sub(CHROME))
    }

    /// Scrolls the list by `delta` rows, within its `total`; the
    /// keyboard's row stays among the rows shown.
    pub fn scroll_by(&mut self, delta: isize, total: usize, rows: usize) {
        self.scroll = self.scroll.saturating_add_signed(delta).min(total.saturating_sub(rows));
        let last_shown = (self.scroll + rows).min(total).saturating_sub(1);
        self.selected = self.selected.clamp(self.scroll, last_shown.max(self.scroll));
    }

    /// Keeps the scroll position and the keyboard's row within a list that
    /// may have shrunk, e.g. after sessions were removed.
    pub fn clamp(&mut self, total: usize, rows: usize) {
        self.scroll = self.scroll.min(total.saturating_sub(rows));
        self.selected = self.selected.min(total.saturating_sub(1));
    }

    /// Moves the keyboard's row by `delta`, scrolling it into view.
    pub fn move_selection(&mut self, delta: isize, total: usize, rows: usize) {
        if total == 0 {
            return;
        }
        self.selected = self.selected.saturating_add_signed(delta).min(total - 1);
        if self.selected < self.scroll {
            self.scroll = self.selected;
        } else if self.selected >= self.scroll + rows {
            self.scroll = self.selected + 1 - rows;
        }
    }

    /// The row that is lit, and that Enter chooses: the one under the
    /// pointer, else the keyboard's.
    #[must_use]
    pub fn lit(&self, hover: Option<Hit>) -> usize {
        match hover {
            Some(Hit::PickerRow(index)) => index,
            _ => self.selected,
        }
    }

    /// Starts over at the top, e.g. after the search changed.
    pub fn reset(&mut self) {
        self.scroll = 0;
        self.selected = 0;
    }
}

/// Draws the picker; returns where the search field's cursor is.
pub fn render(
    picker: &SessionPicker,
    screen: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Position> {
    hits.add(screen, Hit::Backdrop);
    let area = picker.area(screen);
    let inner = area.inner(Margin::new(PAD_X, 1));
    let name = ctx.state.workspace.project(picker.project).map_or("", |p| p.name.as_str());
    let title = format!("New tab · {name}");
    let title_style = Style::new().add_modifier(Modifier::BOLD);
    let border = ctx.theme.float_border;
    floating_card(buf, area, (&title, inner.x, title_style), border, ctx.theme.surface);
    hits.add(area, Hit::Overlay);
    hits.add(Rect { height: 1, ..area }, Hit::MoveHandle(Movable::Picker));
    if inner.height < 4 {
        return None;
    }
    let cursor = search_field(picker, Rect { height: 1, ..inner }, buf, ctx);

    let entries = picker.entries(ctx);
    let list = Rect { y: inner.y + 2, height: inner.height.saturating_sub(4), ..inner };
    if entries.is_empty() {
        // Only a search finds nothing: a terminal is always offered.
        put(buf, list.x + 2, list.y, "No sessions match the search", ctx.theme.muted, list.right());
        return Some(cursor);
    }
    let columns = Columns::of(ctx.state.sessions.of(picker.project));
    let outside = ctx.theme.surface_color();
    let highlighted = picker.lit(ctx.hover);
    let visible = entries.iter().enumerate().skip(picker.scroll).take(usize::from(list.height));
    for (row_y, (index, entry)) in (list.y..).zip(visible) {
        let row = Rect::new(list.x, row_y, list.width, 1);
        if index == highlighted {
            fill_rounded(buf, row, ctx.theme.highlight, outside);
        }
        if let NewTab::Resume(session) = entry {
            session_row(row, session, columns, buf, ctx);
        } else {
            let (icon, label) = entry.label(ctx.theme.icons);
            let style = Style::new().fg(ctx.theme.accent);
            put(buf, row.x + 2, row.y, icon, style, row.right());
            put(buf, row.x + 5, row.y, &label, style, row.right());
        }
        if index == highlighted {
            lift_text(buf, row, ctx.theme.highlight);
        }
        hits.add(row, Hit::PickerRow(index));
    }

    // How much there is, and how to get at the rest.
    let sessions = entries.iter().filter(|entry| matches!(entry, NewTab::Resume(_))).count();
    let noun = if sessions == 1 { "session" } else { "sessions" };
    let footer = if entries.len() > usize::from(list.height) {
        format!("{sessions} {noun} · scroll for more, or type to search")
    } else {
        format!("{sessions} {noun}")
    };
    put(buf, inner.x + 2, inner.bottom() - 1, &footer, ctx.theme.muted, inner.right());
    Some(cursor)
}

/// The search field, like a row of the list so its text lines up; returns
/// where its cursor is.
fn search_field(
    picker: &SessionPicker,
    row: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) -> Position {
    let field = Style::new().bg(ctx.theme.active.bg.unwrap_or_default());
    fill_row(buf, row, field);
    round_ends(buf, row, ctx.theme.surface_color());
    put(buf, row.x + 2, row.y, ctx.theme.icons.search, ctx.theme.muted, row.right());
    let text = Rect { x: row.x + 5, width: row.width.saturating_sub(7), ..row };
    if picker.query.value().is_empty() {
        put(buf, text.x, text.y, "Search sessions", ctx.theme.muted, text.right());
        Position::new(text.x, text.y)
    } else {
        picker.query.render(text, buf, field)
    }
}

/// Widest a branch name gets in the list.
const BRANCH_WIDTH: usize = 24;
/// Columns of the time ("59 min ago") and of the size ("1023.9KB").
const WHEN_WIDTH: u16 = 10;
const SIZE_WIDTH: u16 = 8;
/// Columns the title keeps before the agent and branch columns give way.
const MIN_TITLE: u16 = 16;

/// Widths of the detail columns, so they line up from row to row.
#[derive(Debug, Clone, Copy)]
struct Columns {
    /// Zero where all sessions are of one agent, which then goes unnamed.
    agent: u16,
    branch: u16,
}

impl Columns {
    fn of(sessions: &[AgentSession]) -> Self {
        let mixed = sessions.iter().any(|s| Some(s.agent) != sessions.first().map(|f| f.agent));
        let agent = sessions.iter().map(|s| text_width(s.agent.name())).max().filter(|_| mixed);
        let branch = sessions
            .iter()
            .filter_map(|s| s.branch.as_deref())
            .map(|branch| text_width(&truncate(branch, BRANCH_WIDTH)) + 2)
            .max();
        Self { agent: agent.unwrap_or(0), branch: branch.unwrap_or(0) }
    }
}

/// A saved session: its title on the left; when it was last active (or
/// that it is open), its size, branch and agent in columns on the right.
fn session_row(
    row: Rect,
    session: &AgentSession,
    columns: Columns,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    let mut text = Row::new(row, row.x + 2, row.right().saturating_sub(2)).min_label(MIN_TITLE);
    let muted = ctx.theme.muted;
    if ctx.state.pane_of(session).is_some() {
        let open = Style::new().fg(ctx.theme.accent);
        text.column(buf, WHEN_WIDTH, "open", open, Align::Right);
    } else {
        text.column(buf, WHEN_WIDTH, &ago(ctx.now, session.updated), muted, Align::Right);
    }
    // Agents that keep sessions in a database tell no size.
    let size = if session.size > 0 { file_size(session.size) } else { String::new() };
    text.column(buf, SIZE_WIDTH, &size, muted, Align::Right);
    if columns.branch > 0 {
        let branch = session
            .branch
            .as_deref()
            .map(|branch| ctx.branch_label(&truncate(branch, BRANCH_WIDTH)));
        text.column(buf, columns.branch, &branch.unwrap_or_default(), muted, Align::Left);
    }
    if columns.agent > 0 {
        text.column(buf, columns.agent, session.agent.name(), muted, Align::Left);
    }
    text.label(buf, &session.title, Style::new());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keyboard_row_stays_in_view() {
        let mut picker = SessionPicker::new(ProjectId::new());
        picker.move_selection(5, 20, 3);
        assert_eq!((picker.selected, picker.scroll), (5, 3));
        picker.move_selection(-5, 20, 3);
        assert_eq!((picker.selected, picker.scroll), (0, 0));
        picker.scroll_by(100, 20, 3);
        assert_eq!(picker.scroll, 17);
        // The wheel takes the keyboard's row along, so Enter never
        // chooses a row out of sight.
        assert_eq!(picker.selected, 17);
        assert_eq!(picker.lit(Some(Hit::PickerRow(18))), 18);
        picker.clamp(4, 3);
        assert_eq!((picker.selected, picker.scroll), (3, 1));
    }
}
