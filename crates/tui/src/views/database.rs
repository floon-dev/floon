//! The Database tool: the active project's databases, as a tree like an
//! IDE's: each folds open to folders of its tables and views. A table
//! opens in a tab.
//!
//! ```text
//! ⌄ ◎ shop
//!     ⌄ ▭ tables 3
//!           ▦ migrations
//!           ▦ orders
//!           ▦ users
//!     › ▭ views 1
//! › ◎ analytics
//! ```
//!
//! A field above the tree filters it by name, as the file browser's does:
//! typing while the tree has the keys starts it. It looks through the
//! tables already listed; a database not opened yet shows if its name
//! matches, and opened, its tables are filtered too.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use model::ProjectId;
use protocol::{ConnectionSource, DatabaseConnection, DatabaseRequest, TableInfo, TableKind};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Modifier, Style},
};

use super::{
    ViewContext, file_search::SearchField, fill_rounded, list_scrollbar, put, text_width, truncate,
};
use crate::{
    hit::{DatabaseHit, Hit, HitMap},
    widgets::{ListScroll, TextInput},
};

/// Columns each level of the tree is indented by.
const INDENT: u16 = 2;

/// Something asked of the engine and not answered yet, or what it said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Load<T> {
    Asked,
    Failed(String),
    Ready(T),
}

#[derive(Debug)]
struct Connection {
    info: DatabaseConnection,
    expanded: bool,
    /// Its tables and views, once asked for.
    tables: Option<Load<Vec<TableInfo>>>,
    /// Whether the folder of its tables is open, and of its views.
    tables_open: bool,
    views_open: bool,
}

impl Connection {
    fn new(info: DatabaseConnection) -> Self {
        Self { info, expanded: false, tables: None, tables_open: true, views_open: false }
    }

    fn folder_open(&self, kind: TableKind) -> bool {
        match kind {
            TableKind::Table => self.tables_open,
            TableKind::View => self.views_open,
        }
    }
}

/// A row of the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Connection(usize),
    /// The folder of a connection's tables or views.
    Folder(usize, TableKind),
    /// A table of a connection, by its place in the list of its tables.
    Table(usize, usize),
    /// What is loading under a connection, or what went wrong.
    Note(usize),
    /// Adds a database to the project, where it has none.
    Add,
}

/// What a row of the tree is, for its context menu.
#[derive(Debug, Clone, Copy)]
pub enum Item<'a> {
    Connection(&'a DatabaseConnection),
    Folder,
    Table { connection: &'a str, table: &'a str },
}

/// What a key or a click asks of the interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DatabaseOutcome {
    None,
    /// Asks the engine.
    Ask(DatabaseRequest),
    /// Opens a table of a connection in a tab.
    Open {
        connection: String,
        table: String,
    },
    /// Adds a database to the project.
    Add,
    /// Changes a saved database.
    Edit(String),
    /// Asks whether to remove a saved database, by its id and name.
    Remove {
        connection: String,
        name: String,
    },
    /// Gives the keys back to the terminal.
    Leave,
}

#[derive(Debug, Default)]
pub struct DatabaseView {
    pub focused: bool,
    /// The project shown.
    project: Option<ProjectId>,
    connections: Option<Load<Vec<Connection>>>,
    rows: Vec<Row>,
    selected: usize,
    pub scroll: ListScroll,
    /// What the tree is filtered by.
    filter: TextInput,
    /// Whether keys go to the filter.
    pub filtering: bool,
    /// Where the filter's cursor was drawn while it has the keys.
    pub cursor: Option<Position>,
}

impl DatabaseView {
    /// Shows the databases of `project`; asks for them when it is another
    /// one than shown, or when `again`.
    pub fn show(&mut self, project: Option<ProjectId>, again: bool) -> Option<DatabaseRequest> {
        if self.project == project && !again && self.connections.is_some() {
            return None;
        }
        if self.project != project {
            self.selected = 0;
            self.scroll.reset();
        }
        // Asked again, the tree stays while it comes, and keeps what is
        // open.
        let keep = self.project == project && matches!(self.connections, Some(Load::Ready(_)));
        self.project = project;
        if !keep {
            self.connections = project.map(|_| Load::Asked);
            self.rebuild();
        }
        Some(DatabaseRequest::Connections { project: project? })
    }

    /// Asks again for what is shown: the databases, then the tables of
    /// those open.
    pub fn refresh(&mut self) -> Option<DatabaseRequest> {
        self.show(self.project, true)
    }

    #[must_use]
    pub fn project(&self) -> Option<ProjectId> {
        self.project
    }

    /// The databases of `project`, as the engine listed them. Those open
    /// before stay open as they were, their tables asked for again.
    pub fn connections(
        &mut self,
        project: ProjectId,
        listed: Result<Vec<DatabaseConnection>, String>,
    ) -> Vec<DatabaseRequest> {
        if self.project != Some(project) {
            return Vec::new();
        }
        let old = match self.connections.take() {
            Some(Load::Ready(old)) => old,
            _ => Vec::new(),
        };
        let mut asks = Vec::new();
        self.connections = Some(match listed {
            Err(message) => Load::Failed(message),
            Ok(listed) => {
                // The only one opens by itself.
                let single = listed.len() == 1;
                let list = listed
                    .into_iter()
                    .map(|info| {
                        let before = old.iter().find(|c| c.info.id == info.id);
                        let mut connection = Connection::new(info);
                        if let Some(before) = before {
                            connection.expanded = before.expanded;
                            connection.tables_open = before.tables_open;
                            connection.views_open = before.views_open;
                        } else {
                            connection.expanded = single;
                        }
                        if connection.expanded {
                            asks.push(DatabaseRequest::Tables {
                                project,
                                connection: connection.info.id.clone(),
                            });
                            // What was listed stays while it comes again.
                            connection.tables = Some(match before.map(|b| &b.tables) {
                                Some(Some(Load::Ready(tables))) => Load::Ready(tables.clone()),
                                _ => Load::Asked,
                            });
                        }
                        connection
                    })
                    .collect();
                Load::Ready(list)
            }
        });
        self.rebuild();
        asks
    }

    /// The tables of a connection, as the engine listed them.
    pub fn tables(
        &mut self,
        project: ProjectId,
        connection: &str,
        tables: Result<Vec<TableInfo>, String>,
    ) {
        if self.project != Some(project) {
            return;
        }
        if let Some(found) = self.connection_mut(connection) {
            found.tables = Some(match tables {
                Ok(tables) => Load::Ready(tables),
                Err(message) => Load::Failed(message),
            });
        }
        self.rebuild();
    }

    /// The databases listed, if they were.
    #[must_use]
    pub fn listed(&self) -> Vec<DatabaseConnection> {
        match &self.connections {
            Some(Load::Ready(list)) => list.iter().map(|c| c.info.clone()).collect(),
            _ => Vec::new(),
        }
    }

    /// The connection `id`, as listed.
    #[must_use]
    pub fn info(&self, id: &str) -> Option<&DatabaseConnection> {
        self.connection(id).map(|connection| &connection.info)
    }

    /// What row `index` is, for its context menu; it is selected.
    pub fn item(&mut self, index: usize) -> Option<Item<'_>> {
        let row = *self.rows.get(index)?;
        self.selected = index;
        let list = self.list();
        Some(match row {
            Row::Connection(connection) => Item::Connection(&list[connection].info),
            Row::Folder(..) => Item::Folder,
            Row::Table(connection, table) => {
                let connection = &list[connection];
                let Some(Load::Ready(tables)) = &connection.tables else { return None };
                Item::Table { connection: &connection.info.id, table: &tables[table].name }
            }
            Row::Note(_) | Row::Add => return None,
        })
    }

    fn list(&self) -> &[Connection] {
        match &self.connections {
            Some(Load::Ready(list)) => list,
            _ => &[],
        }
    }

    fn connection(&self, id: &str) -> Option<&Connection> {
        self.list().iter().find(|connection| connection.info.id == id)
    }

    fn connection_mut(&mut self, id: &str) -> Option<&mut Connection> {
        match &mut self.connections {
            Some(Load::Ready(list)) => list.iter_mut().find(|connection| connection.info.id == id),
            _ => None,
        }
    }

    /// The filter as typed, in lower case; empty while there is none.
    fn query(&self) -> String {
        self.filter.value().trim().to_lowercase()
    }

    fn rebuild(&mut self) {
        let selected = self.rows.get(self.selected).copied();
        let query = self.query();
        let mut rows = Vec::new();
        for (index, connection) in self.list().iter().enumerate() {
            if query.is_empty() {
                rows.extend(tree_rows(index, connection));
            } else {
                rows.extend(filtered_rows(index, connection, &query));
            }
        }
        if matches!(self.connections, Some(Load::Ready(_))) && rows.is_empty() && query.is_empty() {
            rows.push(Row::Add);
        }
        self.rows = rows;
        // The selection stays on its row where it still is, else on its
        // connection.
        let keep = selected.and_then(|selected| {
            self.rows.iter().position(|row| *row == selected).or_else(|| match selected {
                Row::Table(connection, _) | Row::Note(connection) | Row::Folder(connection, _) => {
                    self.rows.iter().position(|row| *row == Row::Connection(connection))
                }
                _ => None,
            })
        });
        self.selected = keep.unwrap_or(self.selected).min(self.rows.len().saturating_sub(1));
    }

    /// Rows of the tree, for scrolling.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len().max(1)
    }

    /// Opens or closes a connection; opened, its tables are asked for
    /// unless listed.
    fn toggle(&mut self, index: usize, open: Option<bool>) -> DatabaseOutcome {
        let project = self.project;
        let Some(Load::Ready(list)) = &mut self.connections else { return DatabaseOutcome::None };
        let Some(connection) = list.get_mut(index) else { return DatabaseOutcome::None };
        connection.expanded = open.unwrap_or(!connection.expanded);
        let ask = connection.expanded && !matches!(connection.tables, Some(Load::Ready(_)));
        let request = match project {
            Some(project) if ask => {
                connection.tables = Some(Load::Asked);
                let connection = connection.info.id.clone();
                DatabaseOutcome::Ask(DatabaseRequest::Tables { project, connection })
            }
            _ => DatabaseOutcome::None,
        };
        self.rebuild();
        request
    }

    /// Opens or closes a folder of a connection.
    fn toggle_folder(&mut self, index: usize, kind: TableKind, open: Option<bool>) {
        // Filtered, a folder shows what matches in it.
        if !self.query().is_empty() {
            return;
        }
        let Some(Load::Ready(list)) = &mut self.connections else { return };
        let Some(connection) = list.get_mut(index) else { return };
        let folder = match kind {
            TableKind::Table => &mut connection.tables_open,
            TableKind::View => &mut connection.views_open,
        };
        *folder = open.unwrap_or(!*folder);
        self.rebuild();
    }

    fn activate(&mut self, at: usize) -> DatabaseOutcome {
        match self.rows.get(at).copied() {
            Some(Row::Connection(index)) => self.toggle(index, None),
            Some(Row::Folder(index, kind)) => {
                self.toggle_folder(index, kind, None);
                DatabaseOutcome::None
            }
            Some(Row::Table(connection, table)) => {
                let connection = &self.list()[connection];
                let Some(Load::Ready(tables)) = &connection.tables else {
                    return DatabaseOutcome::None;
                };
                DatabaseOutcome::Open {
                    connection: connection.info.id.clone(),
                    table: tables[table].name.clone(),
                }
            }
            Some(Row::Note(connection)) => {
                // What failed is tried again.
                let failed = matches!(self.list()[connection].tables, Some(Load::Failed(_)));
                if failed { self.toggle(connection, Some(true)) } else { DatabaseOutcome::None }
            }
            Some(Row::Add) => DatabaseOutcome::Add,
            None => DatabaseOutcome::None,
        }
    }

    /// The saved connection the selection is in.
    fn saved_selected(&self) -> Option<&DatabaseConnection> {
        let index = match self.rows.get(self.selected)? {
            Row::Connection(index)
            | Row::Folder(index, _)
            | Row::Table(index, _)
            | Row::Note(index) => *index,
            Row::Add => return None,
        };
        let info = &self.list().get(index)?.info;
        (info.source == ConnectionSource::Saved).then_some(info)
    }

    /// Where Left goes from row `at`: the row it is in.
    fn parent(&self, at: usize) -> Option<usize> {
        let target = match self.rows.get(at)? {
            Row::Table(connection, table) => {
                let Some(Load::Ready(tables)) = &self.list()[*connection].tables else {
                    return None;
                };
                Row::Folder(*connection, tables[*table].kind)
            }
            Row::Folder(connection, _) | Row::Note(connection) => Row::Connection(*connection),
            _ => return None,
        };
        self.rows.iter().position(|row| *row == target)
    }

    pub fn key(&mut self, key: KeyEvent) -> DatabaseOutcome {
        if self.filter_key(key) {
            return DatabaseOutcome::None;
        }
        let last = self.rows.len().saturating_sub(1);
        let current = self.rows.get(self.selected).copied();
        match key.code {
            KeyCode::Up => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down => self.selected = (self.selected + 1).min(last),
            KeyCode::PageUp => self.selected = self.selected.saturating_sub(self.scroll.page()),
            KeyCode::PageDown => self.selected = (self.selected + self.scroll.page()).min(last),
            KeyCode::Home => self.selected = 0,
            KeyCode::End => self.selected = last,
            KeyCode::Right => match current {
                Some(Row::Connection(index)) => return self.toggle(index, Some(true)),
                Some(Row::Folder(index, kind)) => self.toggle_folder(index, kind, Some(true)),
                _ => {}
            },
            KeyCode::Left => match current {
                Some(Row::Connection(index)) => return self.toggle(index, Some(false)),
                Some(Row::Folder(index, kind)) if self.list()[index].folder_open(kind) => {
                    self.toggle_folder(index, kind, Some(false));
                }
                _ => self.selected = self.parent(self.selected).unwrap_or(self.selected),
            },
            KeyCode::Enter => return self.activate(self.selected),
            KeyCode::F(2) => {
                if let Some(info) = self.saved_selected() {
                    return DatabaseOutcome::Edit(info.id.clone());
                }
            }
            KeyCode::Delete => {
                if let Some(info) = self.saved_selected() {
                    let (connection, name) = (info.id.clone(), info.name.clone());
                    return DatabaseOutcome::Remove { connection, name };
                }
            }
            KeyCode::F(5) => {
                return self.refresh().map_or(DatabaseOutcome::None, DatabaseOutcome::Ask);
            }
            // Esc and keys for the terminal.
            _ => return DatabaseOutcome::Leave,
        }
        self.scroll.reveal();
        DatabaseOutcome::None
    }

    /// Whether `key` is the filter's: typing starts it; while it has the
    /// keys, it edits it, but for moving through the tree and opening;
    /// Esc empties it.
    fn filter_key(&mut self, key: KeyEvent) -> bool {
        let typed = matches!(key.code, KeyCode::Char(_))
            && !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        let filtered = !self.filter.value().is_empty();
        match key.code {
            KeyCode::Esc if self.filtering || filtered => {
                self.clear_filter();
                return true;
            }
            KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown | KeyCode::Enter => {
                return false;
            }
            _ if typed || (self.filtering && key.code != KeyCode::Tab) => {}
            KeyCode::Backspace if filtered => {}
            _ => return false,
        }
        let before = self.filter.value().to_owned();
        if !self.filter.handle_key(key) {
            return false;
        }
        self.filtering = true;
        if self.filter.value() != before {
            self.filtered();
        }
        true
    }

    /// Empties the filter: the tree shows whole again.
    pub fn clear_filter(&mut self) {
        self.filter = TextInput::default();
        self.filtering = false;
        self.filtered();
    }

    /// Pastes into the filter.
    pub fn paste(&mut self, text: &str) {
        self.filtering = true;
        self.filter.insert(text.trim());
        self.filtered();
    }

    /// The filter changed: the tree shows what matches, the first match
    /// selected.
    fn filtered(&mut self) {
        self.rebuild();
        let query = self.query();
        if !query.is_empty() {
            let first = self.rows.iter().position(|row| matches!(row, Row::Table(..)));
            self.selected = first.unwrap_or(0);
        }
        self.scroll.reveal();
    }

    /// A click on row `index`: a database or folder folds open or shut; a
    /// table opens on a double click.
    pub fn click(&mut self, index: usize, double: bool) -> DatabaseOutcome {
        self.selected = index.min(self.rows.len().saturating_sub(1));
        match self.rows.get(index) {
            Some(Row::Table(..)) if double => self.activate(index),
            Some(Row::Table(..)) => DatabaseOutcome::None,
            _ => self.activate(index),
        }
    }
}

/// The rows of `connection`, at `index`, unfiltered: its folders, as they
/// are open, once it is.
fn tree_rows(index: usize, connection: &Connection) -> Vec<Row> {
    let mut rows = vec![Row::Connection(index)];
    if !connection.expanded {
        return rows;
    }
    match &connection.tables {
        Some(Load::Ready(tables)) if !tables.is_empty() => {
            for kind in [TableKind::Table, TableKind::View] {
                let mut of_kind = tables.iter().enumerate().filter(|(_, table)| table.kind == kind);
                if of_kind.clone().next().is_none() {
                    continue;
                }
                rows.push(Row::Folder(index, kind));
                if connection.folder_open(kind) {
                    rows.extend(of_kind.by_ref().map(|(at, _)| Row::Table(index, at)));
                }
            }
        }
        _ => rows.push(Row::Note(index)),
    }
    rows
}

/// The rows of `connection` filtered by `query`: the tables and views that
/// match, in open folders; else the database itself if its name matches,
/// or while its tables load.
fn filtered_rows(index: usize, connection: &Connection, query: &str) -> Vec<Row> {
    let mut rows = vec![Row::Connection(index)];
    let named = connection.info.name.to_lowercase().contains(query);
    let Some(Load::Ready(tables)) = &connection.tables else {
        if connection.expanded {
            rows.push(Row::Note(index));
        } else if !named {
            rows.clear();
        }
        return rows;
    };
    for kind in [TableKind::Table, TableKind::View] {
        let matching: Vec<Row> = tables
            .iter()
            .enumerate()
            .filter(|(_, table)| shown(table, kind, query))
            .map(|(at, _)| Row::Table(index, at))
            .collect();
        if !matching.is_empty() {
            rows.push(Row::Folder(index, kind));
            rows.extend(matching);
        }
    }
    if rows.len() == 1 && !named {
        rows.clear();
    }
    rows
}

/// Whether `table` is of `kind` and matches `query`, if there is one.
fn shown(table: &TableInfo, kind: TableKind, query: &str) -> bool {
    table.kind == kind && (query.is_empty() || table.name.to_lowercase().contains(query))
}

/// Where `query`, in lower case, is in `name`: the byte range to mark, if
/// lower case keeps the name's length.
fn found_in(name: &str, query: &str) -> Option<std::ops::Range<usize>> {
    let lower = name.to_lowercase();
    if query.is_empty() || lower.len() != name.len() {
        return None;
    }
    lower.find(query).map(|start| start..start + query.len())
}

/// Why there are no databases to show yet, if there are none.
fn not_listed<'a>(view: &'a DatabaseView, ctx: &ViewContext<'_>) -> Option<(&'a str, Style)> {
    match &view.connections {
        None if view.project.is_none() => Some(("No project open", ctx.theme.muted)),
        None | Some(Load::Asked) => Some(("Loading…", ctx.theme.muted)),
        Some(Load::Failed(error)) => Some((error, Style::new().fg(ctx.theme.danger))),
        Some(Load::Ready(_)) => None,
    }
}

/// The filter, on the tree's first row, and how many tables match.
fn render_filter(
    view: &mut DatabaseView,
    row: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let query = view.query();
    let typing = view.focused && view.filtering;
    let count = (!query.is_empty())
        .then(|| view.rows.iter().filter(|row| matches!(row, Row::Table(..))).count())
        .filter(|count| *count > 0)
        .map(|count| count.to_string());
    let field = SearchField {
        input: &view.filter,
        hint: if typing { "Type to filter tables" } else { "Filter tables" },
        count: count.as_deref(),
        typing,
        hit: Hit::Database(DatabaseHit::Filter),
        idle: None,
        outside: ctx.theme.bar_color(),
    };
    view.cursor = field.render(row, buf, ctx, hits);
}

pub fn render(
    view: &mut DatabaseView,
    area: Rect,
    track: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    if area.height < 2 {
        return;
    }
    render_filter(view, Rect { height: 1, ..area }, buf, ctx, hits);
    let query = view.query();
    let area = Rect { y: area.y + 1, height: area.height - 1, ..area };
    let track = Rect { y: track.y + 1, height: track.height.saturating_sub(1), ..track };
    if let Some((text, style)) = not_listed(view, ctx) {
        let text = truncate(text, usize::from(area.width.saturating_sub(2)));
        put(buf, area.x + 1, area.y, &text, style, area.right());
        return;
    }
    if !query.is_empty() && view.rows.is_empty() {
        put(buf, area.x + 1, area.y, "Nothing matches", ctx.theme.muted, area.right());
        return;
    }
    let total = view.rows.len();
    let first = view.scroll.layout(area.height, track, total, Some(view.selected));
    for (y, index) in (area.y..area.bottom()).zip(first..total) {
        render_row(view, index, Rect::new(area.x, y, area.width, 1), &query, buf, ctx, hits);
    }
    // Where the project's .env names none: why, under the button.
    if view.list().is_empty() && total + 2 < usize::from(area.height) {
        let y = area.y + u16::try_from(total).unwrap_or(0) + 1;
        put(buf, area.x + 1, y, "None found in .env.", ctx.theme.muted, area.right());
    }
    list_scrollbar(&view.scroll, total, Hit::ToolScrollbar(model::Tool::Database), buf, ctx, hits);
}

/// Row `index` of the tree on `line`.
fn render_row(
    view: &DatabaseView,
    index: usize,
    line: Rect,
    query: &str,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let row = &view.rows[index];
    let y = line.y;
    let outside = ctx.theme.surface_color();
    let icons = ctx.theme.icons;
    let right = line.right().saturating_sub(1);
    let hit = Hit::Database(DatabaseHit::Row(index));
    let is_selected = index == view.selected;
    if is_selected && view.focused {
        fill_rounded(buf, line, ctx.theme.highlight, outside);
    } else if is_selected {
        fill_rounded(buf, line, ctx.theme.highlight_dim, outside);
    } else if ctx.hovered(hit) {
        fill_rounded(buf, line, ctx.theme.hover, outside);
    }
    hits.add(line, hit);
    // A row of the tree at `level`: its fold arrow, if it folds, its
    // icon and its name, and what follows the name.
    let mut node = |level: u16,
                    open: Option<bool>,
                    (icon, icon_style): (&str, Style),
                    name: &str,
                    style: Style,
                    detail: Option<&str>| {
        // Folders are named by kind, not by what is filtered.
        let found = found_in(name, query).filter(|_| level != 1);
        let x = line.x + 1 + level * INDENT;
        if let Some(open) = open {
            let arrow = if open { icons.expanded } else { icons.collapsed };
            put(buf, x, y, arrow, ctx.theme.muted, right);
        }
        // On the focused highlight, an accent icon would vanish.
        let icon_style = if is_selected && view.focused { Style::new() } else { icon_style };
        put(buf, x + 2, y, icon, icon_style, right);
        let name_x = x + 4;
        let name = truncate(name, usize::from(right.saturating_sub(name_x)));
        let drawn = put(buf, name_x, y, &name, style, right);
        // What matches the filter, marked where it is not cut off.
        if let Some(found) = found.filter(|found| found.end <= name.len()) {
            let x = name_x + text_width(&name[..found.start]);
            let mark = Style::new().fg(ctx.theme.accent).add_modifier(Modifier::BOLD);
            put(buf, x, y, &name[found], style.patch(mark), right);
        }
        // Cut short before the name is, and left out where only a
        // stub of it would fit.
        let x = drawn.right() + 1;
        let room = usize::from(right.saturating_sub(x));
        if let Some(detail) = detail.filter(|_| room >= 4) {
            put(buf, x, y, &truncate(detail, room), ctx.theme.muted, right);
        }
    };
    match *row {
        Row::Connection(at) => {
            let connection = &view.list()[at];
            let icon = (icons.database, Style::new().fg(ctx.theme.accent));
            let style = Style::new().add_modifier(Modifier::BOLD);
            let info = &connection.info;
            let detail = Some(info.detail.as_str()).filter(|detail| !detail.is_empty());
            // Filtered, it shows open where its tables match.
            let open = connection.expanded
                || view.rows.get(index + 1).is_some_and(|next| !matches!(next, Row::Connection(_)));
            node(0, Some(open), icon, &info.name, style, detail);
        }
        Row::Folder(index, kind) => {
            let connection = &view.list()[index];
            let Some(Load::Ready(tables)) = &connection.tables else { return };
            let count = tables.iter().filter(|table| shown(table, kind, query)).count().to_string();
            let name = match kind {
                TableKind::Table => "tables",
                TableKind::View => "views",
            };
            let icon = (icons.folder, Style::new().fg(ctx.theme.accent));
            let open = Some(connection.folder_open(kind) || !query.is_empty());
            node(1, open, icon, name, Style::new(), Some(&count));
        }
        Row::Table(connection, table) => {
            let Some(Load::Ready(tables)) = &view.list()[connection].tables else { return };
            let table = &tables[table];
            let icon = match table.kind {
                TableKind::Table => icons.table,
                TableKind::View => icons.view,
            };
            node(2, None, (icon, ctx.theme.secondary), &table.name, Style::new(), None);
        }
        Row::Note(connection) => {
            let (text, style) = match &view.list()[connection].tables {
                Some(Load::Failed(error)) => (error.clone(), Style::new().fg(ctx.theme.danger)),
                Some(Load::Ready(_)) => ("No tables".to_owned(), ctx.theme.muted),
                _ => ("Loading…".to_owned(), ctx.theme.muted),
            };
            let x = line.x + 1 + INDENT + 2;
            let text = truncate(&text, usize::from(right.saturating_sub(x)));
            put(buf, x, y, &text, style, right);
        }
        Row::Add => {
            let style = if ctx.hovered(hit) || is_selected {
                Style::new().fg(ctx.theme.accent)
            } else {
                ctx.theme.muted
            };
            let icon = put(buf, line.x + 1, y, icons.add, style, right);
            put(buf, icon.right() + 1, y, "Add a database…", style, right);
        }
    }
}

#[cfg(test)]
mod tests {
    use protocol::DatabaseKind;

    use super::*;

    fn info(id: &str) -> DatabaseConnection {
        DatabaseConnection {
            id: id.into(),
            name: id.into(),
            kind: DatabaseKind::MySql,
            source: ConnectionSource::Saved,
            target: String::new(),
            detail: String::new(),
            writable: false,
            production: false,
        }
    }

    fn table(name: &str, kind: TableKind) -> TableInfo {
        TableInfo { name: name.into(), kind, rows: Some(1) }
    }

    #[test]
    fn a_single_database_opens_to_its_tables() {
        let mut view = DatabaseView::default();
        let project = ProjectId::new();
        assert!(view.show(Some(project), false).is_some());
        assert!(view.show(Some(project), false).is_none());
        let asks = view.connections(project, Ok(vec![info("a")]));
        assert_eq!(asks.len(), 1);
        let listed = vec![
            table("users", TableKind::Table),
            table("admins", TableKind::View),
            table("orders", TableKind::Table),
        ];
        view.tables(project, "a", Ok(listed));
        // The database, its tables' folder open, its views' shut.
        let expected = vec![
            Row::Connection(0),
            Row::Folder(0, TableKind::Table),
            Row::Table(0, 0),
            Row::Table(0, 2),
            Row::Folder(0, TableKind::View),
        ];
        assert_eq!(view.rows, expected);
        view.key(KeyEvent::from(KeyCode::Down));
        view.key(KeyEvent::from(KeyCode::Down));
        let opened = view.key(KeyEvent::from(KeyCode::Enter));
        let expected = DatabaseOutcome::Open { connection: "a".into(), table: "users".into() };
        assert_eq!(opened, expected);
        // Left goes up to the folder, folds it, then up to the database.
        view.key(KeyEvent::from(KeyCode::Left));
        view.key(KeyEvent::from(KeyCode::Left));
        assert_eq!(view.rows.len(), 3);
        view.key(KeyEvent::from(KeyCode::Left));
        assert_eq!(view.selected, 0);
        assert_eq!(view.key(KeyEvent::from(KeyCode::F(2))), DatabaseOutcome::Edit("a".into()));
        let remove = DatabaseOutcome::Remove { connection: "a".into(), name: "a".into() };
        assert_eq!(view.key(KeyEvent::from(KeyCode::Delete)), remove);
    }

    #[test]
    fn opening_another_asks_for_its_tables_once() {
        let mut view = DatabaseView::default();
        let project = ProjectId::new();
        view.show(Some(project), false);
        assert_eq!(view.connections(project, Ok(vec![info("a"), info("b")])), Vec::new());
        let asked = view.key(KeyEvent::from(KeyCode::Right));
        assert!(matches!(asked, DatabaseOutcome::Ask(DatabaseRequest::Tables { .. })));
        view.tables(project, "a", Ok(vec![table("t", TableKind::Table)]));
        view.key(KeyEvent::from(KeyCode::Left));
        assert_eq!(view.key(KeyEvent::from(KeyCode::Right)), DatabaseOutcome::None);
    }

    #[test]
    fn listing_again_keeps_what_is_open() {
        let mut view = DatabaseView::default();
        let project = ProjectId::new();
        view.show(Some(project), false);
        view.connections(project, Ok(vec![info("a"), info("b")]));
        view.key(KeyEvent::from(KeyCode::Right));
        view.tables(project, "a", Ok(vec![table("t", TableKind::Table)]));
        let asks = view.connections(project, Ok(vec![info("a"), info("b")]));
        assert_eq!(asks.len(), 1);
        assert_eq!(view.rows.len(), 4, "the tables stay while asked again");
    }

    #[test]
    fn typing_filters_the_tables_listed_and_esc_shows_all_again() {
        let mut view = DatabaseView::default();
        let project = ProjectId::new();
        view.show(Some(project), false);
        view.connections(project, Ok(vec![info("shop"), info("blog")]));
        view.key(KeyEvent::from(KeyCode::Right));
        let listed = vec![
            table("users", TableKind::Table),
            table("orders", TableKind::Table),
            table("user_names", TableKind::View),
        ];
        view.tables(project, "shop", Ok(listed));
        for c in "USER".chars() {
            assert_eq!(view.key(KeyEvent::from(KeyCode::Char(c))), DatabaseOutcome::None);
        }
        // Matches in open folders, the first selected; "blog" is left out.
        let expected = vec![
            Row::Connection(0),
            Row::Folder(0, TableKind::Table),
            Row::Table(0, 0),
            Row::Folder(0, TableKind::View),
            Row::Table(0, 2),
        ];
        assert_eq!(view.rows, expected);
        assert_eq!(view.selected, 2);
        let opened = view.key(KeyEvent::from(KeyCode::Enter));
        let expected = DatabaseOutcome::Open { connection: "shop".into(), table: "users".into() };
        assert_eq!(opened, expected);
        // A database not opened shows by its name.
        view.clear_filter();
        view.paste("blo");
        assert_eq!(view.rows, [Row::Connection(1)]);
        view.key(KeyEvent::from(KeyCode::Char('x')));
        assert_eq!(view.rows, []);
        view.key(KeyEvent::from(KeyCode::Esc));
        assert_eq!(view.rows.len(), 6, "the tree as it was");
        assert_eq!(found_in("Users", "ser"), Some(1..4));
    }
}
