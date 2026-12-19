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

use crossterm::event::{KeyCode, KeyEvent};
use model::ProjectId;
use protocol::{ConnectionSource, DatabaseConnection, DatabaseRequest, TableInfo, TableKind};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};

use super::{ViewContext, fill_rounded, list_scrollbar, put, text_width, truncate};
use crate::{
    hit::{DatabaseHit, Hit, HitMap},
    widgets::ListScroll,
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
        let again = self.project == project && matches!(self.connections, Some(Load::Ready(_)));
        self.project = project;
        let project = project?;
        if !again {
            self.connections = Some(Load::Asked);
            self.rebuild();
        }
        Some(DatabaseRequest::Connections { project })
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

    /// A table of connection `id`, as listed.
    #[must_use]
    pub fn table(&self, id: &str, table: &str) -> Option<&TableInfo> {
        match &self.connection(id)?.tables {
            Some(Load::Ready(tables)) => tables.iter().find(|listed| listed.name == table),
            _ => None,
        }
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

    fn rebuild(&mut self) {
        let selected = self.rows.get(self.selected).copied();
        let mut rows = Vec::new();
        for (index, connection) in self.list().iter().enumerate() {
            rows.push(Row::Connection(index));
            if !connection.expanded {
                continue;
            }
            match &connection.tables {
                Some(Load::Ready(tables)) if !tables.is_empty() => {
                    for kind in [TableKind::Table, TableKind::View] {
                        let mut of_kind =
                            tables.iter().enumerate().filter(|(_, table)| table.kind == kind);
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
        }
        if matches!(self.connections, Some(Load::Ready(_))) && rows.is_empty() {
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

/// Why there are no databases to show yet, if there are none.
fn not_listed<'a>(view: &'a DatabaseView, ctx: &ViewContext<'_>) -> Option<(&'a str, Style)> {
    match &view.connections {
        None if view.project.is_none() => Some(("No project open", ctx.theme.muted)),
        None | Some(Load::Asked) => Some(("Loading…", ctx.theme.muted)),
        Some(Load::Failed(error)) => Some((error, Style::new().fg(ctx.theme.danger))),
        Some(Load::Ready(_)) => None,
    }
}

pub fn render(
    view: &mut DatabaseView,
    area: Rect,
    track: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    if let Some((text, style)) = not_listed(view, ctx) {
        let text = truncate(text, usize::from(area.width.saturating_sub(2)));
        put(buf, area.x + 1, area.y, &text, style, area.right());
        return;
    }
    let total = view.rows.len();
    let first = view.scroll.layout(area.height, track, total, Some(view.selected));
    let outside = ctx.theme.surface_color();
    let icons = ctx.theme.icons;
    for (y, (index, row)) in (area.y..area.bottom()).zip(view.rows.iter().enumerate().skip(first)) {
        let line = Rect::new(area.x, y, area.width, 1);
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
            // Cut short before the name is, and left out where only a
            // stub of it would fit.
            let x = drawn.right() + 1;
            let room = usize::from(right.saturating_sub(x));
            if let Some(detail) = detail.filter(|_| room >= 4) {
                put(buf, x, y, &truncate(detail, room), ctx.theme.muted, right);
            }
        };
        match *row {
            Row::Connection(index) => {
                let connection = &view.list()[index];
                let icon = (icons.database, Style::new().fg(ctx.theme.accent));
                let style = Style::new().add_modifier(Modifier::BOLD);
                let info = &connection.info;
                let detail = Some(info.detail.as_str()).filter(|detail| !detail.is_empty());
                node(0, Some(connection.expanded), icon, &info.name, style, detail);
            }
            Row::Folder(index, kind) => {
                let connection = &view.list()[index];
                let Some(Load::Ready(tables)) = &connection.tables else { continue };
                let count = tables.iter().filter(|table| table.kind == kind).count().to_string();
                let name = match kind {
                    TableKind::Table => "tables",
                    TableKind::View => "views",
                };
                let icon = (icons.folder, Style::new().fg(ctx.theme.accent));
                let open = Some(connection.folder_open(kind));
                node(1, open, icon, name, Style::new(), Some(&count));
            }
            Row::Table(connection, table) => {
                let Some(Load::Ready(tables)) = &view.list()[connection].tables else { continue };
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
    // Where the project's .env names none: why, under the button.
    if view.list().is_empty() && total + 2 < usize::from(area.height) {
        let y = area.y + u16::try_from(total).unwrap_or(0) + 1;
        put(buf, area.x + 1, y, "None found in .env.", ctx.theme.muted, area.right());
    }
    list_scrollbar(&view.scroll, total, Hit::ToolScrollbar, buf, ctx, hits);
}

/// The database a table or console is of, at the right of its footer
/// `area`: what it is, its name and where it is, as much as fits in a
/// third. Returns the rest of the footer.
pub fn footer_label(
    database: &DatabaseConnection,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) -> Rect {
    let icon = ctx.theme.icons.database;
    let kind = database.kind.name();
    let detail = Some(database.detail.as_str()).filter(|detail| !detail.is_empty());
    // `◎ MySQL · shop 127.0.0.1`: what it is goes first, then where, then
    // the name is cut short.
    let width = |kind: Option<&str>, name: &str, detail: Option<&str>| {
        text_width(icon)
            + 1
            + kind.map_or(0, |kind| text_width(kind) + 3)
            + text_width(name)
            + detail.map_or(0, |detail| text_width(detail) + 1)
    };
    let room = area.width / 3;
    let name = &database.name;
    let fitting = [(Some(kind), detail), (None, detail), (None, None)]
        .into_iter()
        .find(|(kind, detail)| width(*kind, name, *detail) <= room);
    let (kind, name, detail) = if let Some((kind, detail)) = fitting {
        (kind, name.clone(), detail)
    } else {
        let fits = usize::from(room.saturating_sub(text_width(icon) + 1));
        if fits < 4 {
            return area;
        }
        (None, truncate(name, fits), None)
    };
    let right = area.right().saturating_sub(1);
    let start = right.saturating_sub(width(kind, &name, detail));
    let text = ctx.theme.secondary;
    let mut x = put(buf, start, area.y, icon, Style::new().fg(ctx.theme.accent), right).right() + 1;
    if let Some(kind) = kind {
        x = put(buf, x, area.y, kind, text, right).right();
        x = put(buf, x, area.y, " · ", ctx.theme.muted, right).right();
    }
    x = put(buf, x, area.y, &name, text, right).right();
    if let Some(detail) = detail {
        put(buf, x + 1, area.y, detail, ctx.theme.muted, right);
    }
    Rect { width: start.saturating_sub(area.x + 2), ..area }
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
}
