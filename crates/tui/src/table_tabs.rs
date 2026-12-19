//! Tables and query consoles open in tabs of the middle area, after the
//! terminals. They are this interface's own: a project's databases are
//! reached on this computer only, never from other devices, nor shared.

use crossterm::event::KeyEvent;
use model::ProjectId;
use protocol::{DatabaseConnection, DatabaseReply, DatabaseRequest, TableInfo};
use ratatui::layout::Position;

use crate::{
    hit::Hit,
    theme::Icons,
    views::{
        console_view::Console,
        grid::{ChunkRequest, Grid, Want},
        table_view::{SheetOutcome, TableViewer},
    },
};

/// What a tab shows: a table, or a database's console.
#[derive(Debug)]
pub enum Sheet {
    Table(Box<TableViewer>),
    Console(Box<Console>),
}

impl Sheet {
    /// The tab's label.
    #[must_use]
    pub fn label(&self, icons: &Icons) -> String {
        match self {
            Self::Table(viewer) => format!(" {} {}", icons.table, viewer.info().name),
            Self::Console(console) => format!(" {} {}", icons.console, console.name()),
        }
    }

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
}

/// A table or a console open in a tab.
#[derive(Debug)]
pub struct TableTab {
    pub id: u64,
    pub project: ProjectId,
    pub sheet: Sheet,
}

/// The tables open, and the one shown, if one is: it is shown in place of
/// the terminals while its project is active.
#[derive(Debug, Default)]
pub struct TableTabs {
    tabs: Vec<TableTab>,
    active: Option<u64>,
    next: u64,
}

impl TableTabs {
    /// Shows `table` of `database` in its tab, opening one if none is.
    /// Returns its id.
    pub fn open(
        &mut self,
        project: ProjectId,
        database: DatabaseConnection,
        table: TableInfo,
    ) -> u64 {
        let open = self.tabs.iter().find(|tab| {
            tab.project == project
                && matches!(&tab.sheet, Sheet::Table(viewer) if viewer.is(&database.id, &table.name))
        });
        let id = if let Some(tab) = open {
            tab.id
        } else {
            let viewer = Box::new(TableViewer::new(project, database, table));
            self.add(project, Sheet::Table(viewer))
        };
        self.active = Some(id);
        id
    }

    /// Shows the console of `database` in its tab, opening one if none
    /// is: then it is new, and asks for its text.
    pub fn open_console(
        &mut self,
        project: ProjectId,
        database: DatabaseConnection,
    ) -> (&mut Console, Option<DatabaseRequest>) {
        let open = self.tabs.iter().find(|tab| {
            tab.project == project
                && matches!(&tab.sheet, Sheet::Console(console) if console.is(&database.id))
        });
        let (id, new) = if let Some(tab) = open {
            (tab.id, false)
        } else {
            let console = Box::new(Console::new(project, database));
            (self.add(project, Sheet::Console(console)), true)
        };
        self.active = Some(id);
        let Some(Sheet::Console(console)) = self.get_mut(id).map(|tab| &mut tab.sheet) else {
            unreachable!("just opened");
        };
        let request = new.then(|| console.text_request());
        (console, request)
    }

    /// The databases of `project` as listed again, for its tabs to show
    /// as they are now.
    pub fn listed(&mut self, project: ProjectId, databases: &[DatabaseConnection]) {
        for tab in self.tabs.iter_mut().filter(|tab| tab.project == project) {
            for database in databases {
                match &mut tab.sheet {
                    Sheet::Table(viewer) => viewer.listed(database),
                    Sheet::Console(console) => console.listed(database),
                }
            }
        }
    }

    fn add(&mut self, project: ProjectId, sheet: Sheet) -> u64 {
        self.next += 1;
        self.tabs.push(TableTab { id: self.next, project, sheet });
        self.next
    }

    /// Closes tab `id`, and returns it; the one shown, the tab beside it
    /// of its project is shown, if there is one, else the terminals.
    pub fn close(&mut self, id: u64) -> Option<TableTab> {
        let at = self.tabs.iter().position(|tab| tab.id == id)?;
        let closed = self.tabs.remove(at);
        if self.active == Some(id) {
            let same = |tab: &&TableTab| tab.project == closed.project;
            let before = self.tabs[..at].iter().rev().find(same);
            let beside = self.tabs[at..].iter().find(same).or(before);
            self.active = beside.map(|tab| tab.id);
        }
        Some(closed)
    }

    /// Shows tab `id`.
    pub fn activate(&mut self, id: u64) {
        if self.tabs.iter().any(|tab| tab.id == id) {
            self.active = Some(id);
        }
    }

    /// Shows the terminals again.
    pub fn deactivate(&mut self) {
        self.active = None;
    }

    /// The tables open of `project`, in the order opened.
    pub fn of(&self, project: ProjectId) -> impl Iterator<Item = &TableTab> {
        self.tabs.iter().filter(move |tab| tab.project == project)
    }

    /// The tab shown in place of the terminals of `project`, the active
    /// project, if one is.
    #[must_use]
    pub fn shown(&self, project: Option<ProjectId>) -> Option<&TableTab> {
        let id = self.active?;
        self.tabs.iter().find(|tab| tab.id == id && Some(tab.project) == project)
    }

    pub fn shown_mut(&mut self, project: Option<ProjectId>) -> Option<&mut TableTab> {
        let id = self.active?;
        self.tabs.iter_mut().find(|tab| tab.id == id && Some(tab.project) == project)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut TableTab> {
        self.tabs.iter_mut().find(|tab| tab.id == id)
    }

    /// Every tab, to keep the consoles' texts.
    pub fn all_mut(&mut self) -> impl Iterator<Item = &mut TableTab> {
        self.tabs.iter_mut()
    }

    /// Closes the tabs of projects no longer there; returns them.
    pub fn retain_projects(&mut self, exists: impl Fn(ProjectId) -> bool) -> Vec<TableTab> {
        let (kept, gone) =
            std::mem::take(&mut self.tabs).into_iter().partition(|tab| exists(tab.project));
        self.tabs = kept;
        if self.active.is_some_and(|id| self.tabs.iter().all(|tab| tab.id != id)) {
            self.active = None;
        }
        gone
    }
}

#[cfg(test)]
mod tests {
    use protocol::{ConnectionSource, DatabaseKind, TableKind};

    use super::*;

    fn database(name: &str) -> DatabaseConnection {
        DatabaseConnection {
            id: "env".into(),
            name: name.into(),
            kind: DatabaseKind::MySql,
            source: ConnectionSource::Saved,
            target: String::new(),
            detail: ".env".into(),
        }
    }

    fn table(name: &str) -> TableInfo {
        TableInfo { name: name.into(), kind: TableKind::Table, rows: None }
    }

    #[test]
    fn a_table_opens_once_and_closing_shows_the_one_beside() {
        let mut tabs = TableTabs::default();
        let project = ProjectId::new();
        let users = tabs.open(project, database("shop"), table("users"));
        let orders = tabs.open(project, database("shop"), table("orders"));
        assert_eq!(tabs.open(project, database("shop"), table("users")), users);
        assert_eq!(tabs.of(project).count(), 2);
        assert_eq!(tabs.shown(Some(project)).map(|tab| tab.id), Some(users));
        assert!(tabs.shown(Some(ProjectId::new())).is_none(), "another project's");
        tabs.close(users);
        assert_eq!(tabs.shown(Some(project)).map(|tab| tab.id), Some(orders));
        tabs.deactivate();
        assert!(tabs.shown(Some(project)).is_none());
        tabs.close(orders);
        assert_eq!(tabs.of(project).count(), 0);
        // A database's console opens once, and asks for its text then.
        let (_, asked) = tabs.open_console(project, database("shop"));
        assert!(asked.is_some());
        let (_, asked) = tabs.open_console(project, database("shop"));
        assert!(asked.is_none());
        assert_eq!(tabs.of(project).count(), 1);
        // Renamed, the tab shows its new name.
        tabs.listed(project, &[database("umex")]);
        let label = tabs.of(project).next().unwrap().sheet.label(&crate::theme::Icons::UNICODE);
        assert!(label.ends_with("umex"), "{label}");
    }
}
