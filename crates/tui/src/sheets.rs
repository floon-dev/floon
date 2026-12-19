//! What the tabs of tables and query consoles show while floon runs: a
//! table's rows, a console's text and results. The tabs are the
//! workspace's, ordered, listed and kept like any other; what they show is
//! this interface's own, as a project's databases are reached on this
//! computer only, never from other devices, nor shared.

use std::collections::{HashMap, HashSet};

use crossterm::event::KeyEvent;
use model::{ProjectId, Sheet, TabId, Workspace};
use protocol::{DatabaseConnection, DatabaseReply, DatabaseRequest, TableInfo, TableKind};
use ratatui::layout::Position;

use crate::{
    hit::Hit,
    views::{
        console_view::Console,
        grid::{ChunkRequest, Grid, Want},
        table_view::{SheetOutcome, TableViewer},
    },
};

/// What a sheet's tab shows: a table, or a database's console.
#[derive(Debug)]
pub enum SheetView {
    Table(Box<TableViewer>),
    Console(Box<Console>),
}

impl SheetView {
    /// The rows shown, while there are some.
    pub fn grid_mut(&mut self) -> Option<&mut Grid> {
        match self {
            Self::Table(viewer) => Some(viewer.grid_mut()),
            Self::Console(console) => console.grid_mut(),
        }
    }

    pub fn requests(&mut self) -> Vec<ChunkRequest> {
        match self {
            Self::Table(viewer) => viewer.requests(),
            Self::Console(console) => console.requests(),
        }
    }

    pub fn answer(&mut self, generation: u64, want: Want, reply: &DatabaseReply) {
        match self {
            Self::Table(viewer) => viewer.answer(generation, want, reply),
            Self::Console(console) => console.answer(generation, want, reply),
        }
    }

    pub fn key(&mut self, key: KeyEvent) -> SheetOutcome {
        match self {
            Self::Table(viewer) => viewer.key(key),
            Self::Console(console) => console.key(key),
        }
    }

    pub fn click(&mut self, hit: Hit, double: bool, at: Position, extend: bool) -> SheetOutcome {
        match self {
            Self::Table(viewer) => viewer.click(hit, double),
            Self::Console(console) => console.click(hit, double, at, extend),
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
    pub fn close(&mut self) -> Vec<ChunkRequest> {
        match self {
            Self::Table(viewer) => {
                viewer.grid_mut().release();
                viewer.requests()
            }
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
    /// Projects whose databases were asked for and have not come yet.
    asked: HashSet<ProjectId>,
    /// Statements to add to a console once its tab shows it.
    prefill: HashMap<(ProjectId, String), String>,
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
    pub fn follow(
        &mut self,
        workspace: &Workspace,
        table_info: impl Fn(ProjectId, &str, &str) -> Option<TableInfo>,
    ) -> Followed {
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
                let view = make(project.id, database.clone(), sheet, &table_info);
                let mut open = SheetTab { id: tab.id, project: project.id, view };
                if let SheetView::Console(console) = &mut open.view {
                    followed.consoles.push((tab.id, console.text_request()));
                    if let Some(statement) =
                        self.prefill.remove(&(project.id, sheet.connection.clone()))
                    {
                        console.add(&statement);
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
        self.databases.insert(project, databases);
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

    pub fn get_mut(&mut self, id: TabId) -> Option<&mut SheetTab> {
        self.open.get_mut(&id)
    }

    #[cfg(test)]
    fn get(&self, id: TabId) -> Option<&SheetTab> {
        self.open.get(&id)
    }

    /// Every sheet shown, to keep the consoles' texts.
    pub fn all_mut(&mut self) -> impl Iterator<Item = &mut SheetTab> {
        self.open.values_mut()
    }
}

/// What shows `sheet`.
fn make(
    project: ProjectId,
    database: DatabaseConnection,
    sheet: &Sheet,
    table_info: impl Fn(ProjectId, &str, &str) -> Option<TableInfo>,
) -> SheetView {
    match &sheet.table {
        Some(table) => {
            let info = table_info(project, &sheet.connection, table).unwrap_or_else(|| TableInfo {
                name: table.clone(),
                kind: TableKind::Table,
                rows: None,
            });
            SheetView::Table(Box::new(TableViewer::new(project, database, info)))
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
        let none = |_: ProjectId, _: &str, _: &str| None;

        // The databases are asked for once.
        let followed = sheets.follow(&workspace, none);
        assert_eq!(followed.ask, [project]);
        assert_eq!(sheets.follow(&workspace, none).ask, []);
        assert!(sheets.get(users).is_none());

        sheets.prefill(project, "env".into(), "SELECT 1;".into());
        sheets.listed(project, vec![database("shop")]);
        let followed = sheets.follow(&workspace, none);
        assert!(matches!(sheets.get(users).map(|tab| &tab.view), Some(SheetView::Table(_))));
        assert_eq!(followed.consoles.len(), 1, "the console asks for its text");
        let Some(SheetView::Console(shown)) = sheets.get_mut(console).map(|tab| &mut tab.view)
        else {
            panic!("console")
        };
        shown.loaded(Some("select 2;".into()));
        assert!(shown.save(true).is_some_and(|save| format!("{save:?}").contains("SELECT 1;")));

        workspace.remove_tab(users).unwrap();
        let followed = sheets.follow(&workspace, none);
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
        let followed = sheets.follow(&workspace, |_, _, _| None);
        assert_eq!(followed.ask, []);
        assert!(sheets.get(tab).is_none());
    }
}
