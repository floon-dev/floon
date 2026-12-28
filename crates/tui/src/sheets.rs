//! What the tabs of tables and query consoles show while floon runs: a
//! table's rows, a console's text and results. The tabs are the
//! workspace's, ordered, listed and kept like any other; what they show is
//! this interface's own, as a project's databases are reached on this
//! computer only, never from other devices, nor shared. The changes to a
//! table's rows not submitted yet are floon's, for every interface.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use crossterm::event::KeyEvent;
use model::{ProjectId, Sheet, TabId, Workspace};
use protocol::{
    DatabaseConnection, DatabaseReply, DatabaseRequest, TableInfo, TableKind, edits::Edits,
};
use ratatui::layout::Position;

use crate::{
    actions::SheetAction,
    hit::SheetHit,
    views::{
        console_view::Console,
        grid::{CellChoices, Grid, GridRequest, Want},
        sheet::SheetOutcome,
        table_view::TableViewer,
    },
};

/// What a press on a sheet holds while the mouse moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetDrag {
    /// A scrollbar's thumb, held so far into it: the value's while it
    /// shows, else the rows'.
    Scrollbar(u16),
    /// The sideways scrollbar's thumb, held so far into it.
    Sideways(u16),
    /// The thumb of the scrollbar of what ran in a console, held so far
    /// into it.
    Output(u16),
    /// Selecting a console's text.
    Text,
    /// The line between a console's text and its results.
    Split,
}

/// What a sheet's tab shows: a table, or a database's console.
#[derive(Debug)]
pub enum SheetView {
    Table(Box<TableViewer>),
    Console(Box<Console>),
}

impl SheetView {
    /// The rows shown, while there are some.
    fn grid_mut(&mut self) -> Option<&mut Grid> {
        match self {
            Self::Table(viewer) => Some(viewer.grid_mut()),
            Self::Console(console) => console.grid_mut(),
        }
    }

    pub fn requests(&mut self) -> Vec<GridRequest> {
        match self {
            Self::Table(viewer) => viewer.requests(),
            Self::Console(console) => console.requests(),
        }
    }

    /// What is asked even while the tab is not shown: to close cursors no
    /// longer read, and to hold the last edits.
    pub fn releases(&mut self) -> Vec<GridRequest> {
        match self {
            Self::Table(viewer) => viewer.releases(),
            Self::Console(console) => console.releases(),
        }
    }

    /// What was asked, answered; says what the interface is to do.
    pub fn answer(&mut self, generation: u64, want: Want, reply: &DatabaseReply) -> SheetOutcome {
        match self {
            Self::Table(viewer) => viewer.answer(generation, want, reply),
            Self::Console(console) => console.answer(generation, want, reply),
        }
    }

    /// What closing it would lose, in words: changes not submitted, or
    /// not committed.
    #[must_use]
    pub fn unsaved(&self) -> Option<String> {
        match self {
            Self::Table(viewer) if viewer.has_changes() => {
                Some(format!("{}, not submitted.", viewer.changes()))
            }
            Self::Table(_) => None,
            Self::Console(console) => console.uncommitted().map(|rows| format!("{rows}.")),
        }
    }

    /// What the user agreed to, asked in a dialog.
    pub fn act(&mut self, action: SheetAction) -> SheetOutcome {
        match self {
            Self::Table(viewer) => viewer.act(action),
            Self::Console(console) => {
                console.act(action);
                SheetOutcome::None
            }
        }
    }

    /// Selects the cell at `row` and `column`, and says what its menu
    /// offers; a console's rows offer nothing.
    pub fn cell_choices(&mut self, row: usize, column: usize) -> Option<CellChoices> {
        match self {
            Self::Table(viewer) => Some(viewer.grid_mut().cell_choices(row, column)),
            Self::Console(_) => None,
        }
    }

    /// The column at `index` of the rows shown, as its header's hint:
    /// what it refers to.
    #[must_use]
    pub fn column_hint(&self, index: usize) -> Option<String> {
        let grid = match self {
            Self::Table(viewer) => viewer.grid(),
            Self::Console(console) => console.grid()?,
        };
        grid.column_hint(index)
    }

    pub fn key(&mut self, key: KeyEvent) -> SheetOutcome {
        match self {
            Self::Table(viewer) => viewer.key(key),
            Self::Console(console) => console.key(key),
        }
    }

    /// A press on `hit`, at `at`; `extend` as with Shift held. While a
    /// value shows whole, a press beside it closes it.
    pub fn press(
        &mut self,
        hit: SheetHit,
        double: bool,
        at: Position,
        extend: bool,
    ) -> (SheetOutcome, Option<SheetDrag>) {
        let value = self.grid_mut().is_some_and(|grid| grid.showing_value());
        if value && !hit.in_value() {
            self.close_value();
            return (SheetOutcome::None, None);
        }
        let drag = match hit {
            SheetHit::Scrollbar | SheetHit::ValueScrollbar => {
                self.grid_mut().and_then(|grid| grid.grab(at.y)).map(SheetDrag::Scrollbar)
            }
            SheetHit::Sideways => {
                self.grid_mut().and_then(|grid| grid.grab_sideways(at.x)).map(SheetDrag::Sideways)
            }
            SheetHit::OutputScrollbar => match self {
                Self::Console(console) => console.output_mut().grab(at.y).map(SheetDrag::Output),
                Self::Table(_) => None,
            },
            SheetHit::Split if matches!(self, Self::Console(_)) => Some(SheetDrag::Split),
            _ => None,
        };
        if drag.is_some() {
            return (SheetOutcome::None, drag);
        }
        // In the larger editor of a value, the cursor goes where pressed.
        if hit == SheetHit::EditorText
            && let Some(grid) = self.grid_mut().filter(|grid| grid.editing_full())
        {
            grid.press_editor(at, extend);
            return (SheetOutcome::None, None);
        }
        let outcome = match self {
            Self::Table(viewer) => viewer.click(hit, double),
            Self::Console(console) => console.click(hit, double, at, extend),
        };
        let text = hit == SheetHit::Editor && matches!(self, Self::Console(_));
        (outcome, text.then_some(SheetDrag::Text))
    }

    /// The mouse, held down by `drag`, moved to `at`.
    pub fn drag(&mut self, drag: SheetDrag, at: Position) {
        match (drag, self) {
            (SheetDrag::Scrollbar(grab), view) => {
                if let Some(grid) = view.grid_mut() {
                    grid.drag(at.y, grab);
                }
            }
            (SheetDrag::Sideways(grab), view) => {
                if let Some(grid) = view.grid_mut().filter(|grid| !grid.showing_value()) {
                    grid.drag_sideways(at.x, grab);
                }
            }
            (SheetDrag::Output(grab), Self::Console(console)) => {
                console.output_mut().drag(at.y, grab);
            }
            (SheetDrag::Text, Self::Console(console)) => console.drag_text(at),
            (SheetDrag::Split, Self::Console(console)) => console.resize(at.y),
            (SheetDrag::Output(_) | SheetDrag::Text | SheetDrag::Split, Self::Table(_)) => {}
        }
    }

    /// The wheel turned by `delta` over `hit`: the console's text, what ran
    /// in it, the columns over the sideways scrollbar, else the rows or the value
    /// shown whole.
    pub fn wheel(&mut self, hit: SheetHit, delta: isize) {
        if let Self::Console(console) = &mut *self {
            match hit {
                SheetHit::Editor => return console.scroll_text(delta * 3),
                SheetHit::OutputText | SheetHit::OutputScrollbar | SheetHit::Confirm => {
                    return console.output_mut().scroll(delta * 3);
                }
                _ => {}
            }
        }
        let Some(grid) = self.grid_mut() else { return };
        match hit {
            SheetHit::Sideways if !grid.showing_value() => grid.scroll_sideways(delta),
            _ => grid.wheel(delta * 3),
        }
    }

    /// The wheel turned sideways by `delta`: the columns scroll, unless a
    /// value shows whole.
    pub fn wheel_sideways(&mut self, delta: isize) {
        if let Some(grid) = self.grid_mut().filter(|grid| !grid.showing_value()) {
            grid.scroll_sideways(delta);
        }
    }

    /// Closes the value shown whole, if one is.
    pub fn close_value(&mut self) {
        if let Some(grid) = self.grid_mut() {
            grid.close_value();
        }
    }

    pub fn paste(&mut self, text: &str) {
        match self {
            Self::Table(viewer) => viewer.paste(text),
            Self::Console(console) => console.paste(text),
        }
    }

    /// The request that keeps a console's text, if it is to be kept: at
    /// once with `now`.
    pub fn save(&mut self, now: bool) -> Option<DatabaseRequest> {
        match self {
            Self::Table(_) => None,
            Self::Console(console) => console.save(now),
        }
    }

    /// What lets go of what the database holds for it, on closing.
    pub fn close(&mut self) -> Vec<GridRequest> {
        match self {
            Self::Table(viewer) => viewer.grid_mut().close(),
            Self::Console(console) => console.close(),
        }
    }

    fn listed(&mut self, database: &DatabaseConnection) {
        match self {
            Self::Table(viewer) => viewer.listed(database),
            Self::Console(console) => console.listed(database),
        }
    }
}

/// What a sheet's tab shows, of a project.
#[derive(Debug)]
pub struct SheetTab {
    pub id: TabId,
    pub project: ProjectId,
    pub view: SheetView,
}

/// What the tabs of sheets show, made once their databases are known.
#[derive(Debug, Default)]
pub struct Sheets {
    open: HashMap<TabId, SheetTab>,
    /// The databases of each project, as last listed.
    databases: HashMap<ProjectId, Vec<DatabaseConnection>>,
    /// The tables of a project's database, as last listed: a table's tab
    /// estimates its rows from them.
    tables: HashMap<(ProjectId, String), Vec<TableInfo>>,
    /// Projects whose databases were asked for and have not come yet.
    asked: HashSet<ProjectId>,
    /// Statements to add to a console once its tab shows it.
    prefill: HashMap<(ProjectId, String), String>,
    /// Filters to apply to a table once its tab shows it: of a project,
    /// a database and a table.
    filters: HashMap<(ProjectId, String, String), String>,
    /// The changes floon holds for tables whose tabs do not show them yet.
    held: HashMap<TabId, Arc<Edits>>,
}

/// What [`Sheets::follow`] found to do.
#[derive(Debug, Default)]
pub struct Followed {
    /// Projects whose databases are to be asked for.
    pub ask: Vec<ProjectId>,
    /// The new consoles, to ask for their text.
    pub consoles: Vec<(TabId, DatabaseRequest)>,
    /// What tabs closed showed, to let go.
    pub gone: Vec<SheetTab>,
}

impl Sheets {
    /// Follows the workspace: what closed tabs showed goes, and tabs whose
    /// databases are known show them.
    pub fn follow(&mut self, workspace: &Workspace) -> Followed {
        let mut followed = Followed::default();
        let listed: HashSet<TabId> = workspace
            .projects
            .iter()
            .flat_map(|project| &project.tabs)
            .filter(|tab| tab.sheet().is_some())
            .map(|tab| tab.id)
            .collect();
        let gone: Vec<TabId> =
            self.open.keys().filter(|id| !listed.contains(id)).copied().collect();
        self.held.retain(|id, _| listed.contains(id));
        followed.gone = gone.iter().filter_map(|id| self.open.remove(id)).collect();
        for project in &workspace.projects {
            for tab in &project.tabs {
                let Some(sheet) = tab.sheet() else { continue };
                if self.open.contains_key(&tab.id) {
                    continue;
                }
                let Some(databases) = self.databases.get(&project.id) else {
                    if self.asked.insert(project.id) {
                        followed.ask.push(project.id);
                    }
                    continue;
                };
                // No longer listed: the tab says so.
                let Some(database) = databases.iter().find(|d| d.id == sheet.connection) else {
                    continue;
                };
                let tables = self.tables.get(&(project.id, sheet.connection.clone()));
                let view = make(project.id, tab.id, database.clone(), sheet, tables);
                let mut open = SheetTab { id: tab.id, project: project.id, view };
                match &mut open.view {
                    SheetView::Console(console) => {
                        followed.consoles.push((tab.id, console.text_request()));
                        if let Some(statement) =
                            self.prefill.remove(&(project.id, sheet.connection.clone()))
                        {
                            console.add(&statement);
                        }
                    }
                    SheetView::Table(viewer) => {
                        if let Some(held) = self.held.remove(&tab.id) {
                            viewer.show_held(&held);
                        }
                        let table = sheet.table.clone().unwrap_or_default();
                        let key = (project.id, sheet.connection.clone(), table);
                        if let Some(filter) = self.filters.remove(&key) {
                            viewer.filter_by(&filter);
                        }
                    }
                }
                self.open.insert(tab.id, open);
            }
        }
        followed
    }

    /// The databases of `project` as listed: its tabs show them as they
    /// are now; then [`Self::follow`] opens those that waited for them.
    pub fn listed(&mut self, project: ProjectId, databases: Vec<DatabaseConnection>) {
        self.asked.remove(&project);
        for tab in self.open.values_mut().filter(|tab| tab.project == project) {
            for database in &databases {
                tab.view.listed(database);
            }
        }
        self.tables.retain(|(of, connection), _| {
            *of != project || databases.iter().any(|database| database.id == *connection)
        });
        self.databases.insert(project, databases);
    }

    /// The tables of `connection` of `project`, as listed.
    pub fn tables(&mut self, project: ProjectId, connection: String, tables: Vec<TableInfo>) {
        self.tables.insert((project, connection), tables);
    }

    /// The changes floon holds for the table of `tab`.
    pub fn held(&mut self, tab: TabId, edits: Arc<Edits>) {
        match self.open.get_mut(&tab).map(|tab| &mut tab.view) {
            Some(SheetView::Table(viewer)) => viewer.show_held(&edits),
            Some(SheetView::Console(_)) => {}
            None => {
                self.held.insert(tab, edits);
            }
        }
    }

    /// The databases of `project` could not be listed: asked again when
    /// its tabs show next.
    pub fn not_listed(&mut self, project: ProjectId) {
        self.asked.remove(&project);
    }

    /// Whether the databases of `project` were listed.
    #[must_use]
    pub fn knows(&self, project: ProjectId) -> bool {
        self.databases.contains_key(&project)
    }

    /// Adds `statement` to the console of `connection` once it shows.
    pub fn prefill(&mut self, project: ProjectId, connection: String, statement: String) {
        self.prefill.insert((project, connection), statement);
    }

    /// Filters `table` of `connection` by `filter` once its tab shows it.
    pub fn filter_on_open(
        &mut self,
        project: ProjectId,
        connection: String,
        table: String,
        filter: String,
    ) {
        self.filters.insert((project, connection, table), filter);
    }

    pub fn get_mut(&mut self, id: TabId) -> Option<&mut SheetTab> {
        self.open.get_mut(&id)
    }

    pub fn get(&self, id: TabId) -> Option<&SheetTab> {
        self.open.get(&id)
    }

    /// What closing the sheets would lose, in words, each.
    pub fn unsaved(&self) -> impl Iterator<Item = String> {
        self.open.values().filter_map(|tab| tab.view.unsaved())
    }

    /// Whether a console of database `connection` of `project` has a
    /// transaction open: the rows it changed, in words.
    #[must_use]
    pub fn uncommitted(&self, project: ProjectId, connection: &str) -> Option<String> {
        self.open.values().find_map(|tab| match &tab.view {
            SheetView::Console(console) if console.is_of(project, connection) => {
                console.uncommitted()
            }
            _ => None,
        })
    }

    /// Every sheet shown, to keep the consoles' texts.
    pub fn all_mut(&mut self) -> impl Iterator<Item = &mut SheetTab> {
        self.open.values_mut()
    }
}

/// What shows `sheet`.
fn make(
    project: ProjectId,
    tab: TabId,
    database: DatabaseConnection,
    sheet: &Sheet,
    tables: Option<&Vec<TableInfo>>,
) -> SheetView {
    match &sheet.table {
        Some(table) => {
            let listed = tables.into_iter().flatten().find(|info| info.name == *table);
            let info = listed.cloned().unwrap_or_else(|| TableInfo {
                name: table.clone(),
                kind: TableKind::Table,
                rows: None,
            });
            SheetView::Table(Box::new(TableViewer::new(project, tab, database, info)))
        }
        None => SheetView::Console(Box::new(Console::new(project, database))),
    }
}

#[cfg(test)]
mod tests {
    use protocol::ConnectionSource;

    use super::*;

    fn database(name: &str) -> DatabaseConnection {
        DatabaseConnection {
            id: "env".into(),
            name: name.into(),
            kind: protocol::DatabaseKind::MySql,
            source: ConnectionSource::Saved,
            target: String::new(),
            detail: ".env".into(),
            writable: false,
            production: false,
        }
    }

    fn sheet(table: Option<&str>) -> Sheet {
        Sheet { connection: "env".into(), database: "shop".into(), table: table.map(Into::into) }
    }

    #[test]
    fn tabs_show_once_their_databases_are_listed_and_let_go_when_closed() {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(None, "/tmp/shop".into());
        let users = workspace.add_sheet(project, sheet(Some("users"))).unwrap();
        let console = workspace.add_sheet(project, sheet(None)).unwrap();
        let mut sheets = Sheets::default();

        // The databases are asked for once.
        let followed = sheets.follow(&workspace);
        assert_eq!(followed.ask, [project]);
        assert_eq!(sheets.follow(&workspace).ask, []);
        assert!(sheets.get(users).is_none());

        sheets.prefill(project, "env".into(), "SELECT 1;".into());
        sheets.listed(project, vec![database("shop")]);
        let followed = sheets.follow(&workspace);
        assert!(matches!(sheets.get(users).map(|tab| &tab.view), Some(SheetView::Table(_))));
        assert_eq!(followed.consoles.len(), 1, "the console asks for its text");
        let Some(SheetView::Console(shown)) = sheets.get_mut(console).map(|tab| &mut tab.view)
        else {
            panic!("console")
        };
        shown.loaded(Some("select 2;".into()));
        assert!(shown.save(true).is_some_and(|save| format!("{save:?}").contains("SELECT 1;")));

        workspace.remove_tab(users).unwrap();
        let followed = sheets.follow(&workspace);
        assert_eq!(followed.gone.iter().map(|tab| tab.id).collect::<Vec<_>>(), [users]);
        assert!(sheets.get(users).is_none());
        assert!(sheets.get(console).is_some());
    }

    #[test]
    fn a_database_no_longer_listed_shows_nothing() {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(None, "/tmp/shop".into());
        let mut gone = sheet(Some("users"));
        gone.connection = "removed".into();
        let tab = workspace.add_sheet(project, gone).unwrap();
        let mut sheets = Sheets::default();
        sheets.listed(project, vec![database("shop")]);
        let followed = sheets.follow(&workspace);
        assert_eq!(followed.ask, []);
        assert!(sheets.get(tab).is_none());
    }
}
