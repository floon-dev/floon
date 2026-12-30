//! Browsing databases: the Database tool, the tables and consoles open in
//! tabs and the dialog that adds or changes a database, and what the
//! engine answers them.

use crossterm::event::{KeyEvent, KeyModifiers, MouseEvent};
use model::{Panel, ProjectId, Sheet, TabId};
use protocol::{Command, DatabaseReply, DatabaseRequest, RequestId};

use super::App;
use crate::{
    actions::{self, Action, DatabaseAction, DatabaseItem, SheetAction},
    hit::{DatabaseHit, Hit, SheetHit},
    panels::Tool,
    sheets::{SheetDrag, SheetTab, SheetView},
    views::{
        connection_dialog::{ConnectionDialog, ConnectionOutcome, Tested},
        database::{DatabaseOutcome, Item},
        dialog::Dialog,
        grid::Want,
        sheet::SheetOutcome,
        table_info::{TableInfo, TableOf},
        toast::ToastKind,
    },
};

/// What a request to the engine was for, to know where its answer goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum DatabaseAsk {
    Connections(ProjectId),
    Tables(ProjectId, String),
    /// Rows for a tab's grid, as it stood, or their count.
    Rows {
        project: ProjectId,
        tab: TabId,
        generation: u64,
        want: Want,
    },
    /// The text of a tab's console, as kept.
    ConsoleText(TabId),
    /// Done without an answer to show: a cursor let go, a text kept.
    Quiet,
    /// Testing the dialog's settings, at this attempt.
    Test(u64),
    /// Saving the dialog's database.
    Save,
    Remove,
    /// What is known of the table a dialog tells of, or its rows counted.
    Table(TableOf),
    /// A saved database's settings, to change them.
    Settings(ProjectId),
    /// Trusting the SSH server the dialog's test found.
    Trust,
    /// Allowing changes to a database of a project, or only reading.
    Writable(ProjectId),
}

impl App {
    /// Sends `request`; its answer goes where `ask` says.
    fn send_database(&mut self, request: DatabaseRequest, ask: DatabaseAsk) {
        // Only the latest answer about the same counts: an earlier one
        // may come later.
        if matches!(ask, DatabaseAsk::Connections(_) | DatabaseAsk::Tables(..)) {
            self.database_asks.retain(|_, asked| *asked != ask);
        }
        let id = self.engine.send(Command::Database(request));
        self.database_asks.insert(id, ask);
    }

    /// Sends `request`, its answer told apart by what it asked.
    fn ask_database(&mut self, request: DatabaseRequest) {
        let ask = match &request {
            DatabaseRequest::Connections { project } => DatabaseAsk::Connections(*project),
            DatabaseRequest::Tables { project, connection } => {
                DatabaseAsk::Tables(*project, connection.clone())
            }
            DatabaseRequest::Save { .. } => DatabaseAsk::Save,
            DatabaseRequest::Remove { .. } => DatabaseAsk::Remove,
            DatabaseRequest::Settings { project, .. } => DatabaseAsk::Settings(*project),
            DatabaseRequest::TrustHost { .. } => DatabaseAsk::Trust,
            DatabaseRequest::SetWritable { project, .. } => DatabaseAsk::Writable(*project),
            // What else is asked says what for itself, through
            // `send_database`: rows by their grid, a console's text by its
            // tab, a test by its attempt. Sent here, only a failure shows.
            DatabaseRequest::Release { .. }
            | DatabaseRequest::SaveConsole { .. }
            | DatabaseRequest::Test { .. }
            | DatabaseRequest::Rows { .. }
            | DatabaseRequest::Count { .. }
            | DatabaseRequest::Run { .. }
            | DatabaseRequest::CountRun { .. }
            | DatabaseRequest::Value { .. }
            | DatabaseRequest::Console { .. }
            | DatabaseRequest::Columns { .. }
            | DatabaseRequest::Details { .. }
            | DatabaseRequest::Begin { .. }
            | DatabaseRequest::Commit { .. }
            | DatabaseRequest::Rollback { .. }
            | DatabaseRequest::Edit { .. }
            | DatabaseRequest::Hold { .. }
            | DatabaseRequest::Submit { .. } => DatabaseAsk::Quiet,
        };
        self.send_database(request, ask);
    }

    /// Opens or closes the dialog that adds or changes a database. What
    /// an earlier one asked is not answered to it.
    fn set_connection_dialog(&mut self, dialog: Option<ConnectionDialog>) {
        self.database_asks
            .retain(|_, ask| !matches!(ask, DatabaseAsk::Test(_) | DatabaseAsk::Trust));
        self.connection_dialog = dialog;
    }

    /// Shows the databases of the active project while the Database tool
    /// is.
    pub(super) fn refresh_database(&mut self) {
        if !self.panels().shows(&Panel::Database) {
            return;
        }
        let project = self.snapshot().active_project().map(|project| project.id);
        if let Some(request) = self.tools.database.show(project, false) {
            self.ask_database(request);
        }
    }

    /// The tab shown, if it is a table's or a console's.
    pub(super) fn shown_sheet_tab(&self) -> Option<TabId> {
        self.snapshot().active_tab().filter(|tab| tab.sheet().is_some()).map(|tab| tab.id)
    }

    /// What the sheet's tab shown shows, if one is shown.
    pub(super) fn shown_sheet(&mut self) -> Option<&mut SheetTab> {
        let tab = self.shown_sheet_tab()?;
        self.sheets.get_mut(tab)
    }

    /// Follows the workspace: what closed tabs showed is let go, and the
    /// tabs whose databases are known show them; the databases of the
    /// others are asked for.
    pub(super) fn follow_sheets(&mut self) {
        let followed = self.sheets.follow(&self.workspace);
        for project in followed.ask {
            self.ask_database(DatabaseRequest::Connections { project });
        }
        for (tab, request) in followed.consoles {
            self.send_database(request, DatabaseAsk::ConsoleText(tab));
        }
        for tab in followed.gone {
            self.let_go(tab);
        }
        self.request_rows();
    }

    /// Asks for the rows the tab shown is to show, and lets go of the
    /// cursors no sheet reads any more.
    pub(super) fn request_rows(&mut self) {
        let shown = self.shown_sheet_tab();
        let mut asked = Vec::new();
        for tab in self.sheets.all_mut() {
            let requests =
                if Some(tab.id) == shown { tab.view.requests() } else { tab.view.releases() };
            asked.extend(requests.into_iter().map(|chunk| (tab.id, tab.project, chunk)));
        }
        for (tab, project, chunk) in asked {
            let (generation, want) = (chunk.generation, chunk.want);
            let ask = DatabaseAsk::Rows { project, tab, generation, want };
            self.send_database(chunk.request, ask);
        }
    }

    /// Keeps the text of the consoles open, if changed: at once with
    /// `now`, else at most every second.
    pub(super) fn keep_console_text(&mut self, now: bool) {
        let saves: Vec<_> = self.sheets.all_mut().filter_map(|tab| tab.view.save(now)).collect();
        for save in saves {
            self.ask_database(save);
        }
    }

    /// A tab closed: its console's text is kept, and what the database
    /// holds for it let go.
    fn let_go(&mut self, mut tab: SheetTab) {
        if let Some(save) = tab.view.save(true) {
            self.ask_database(save);
        }
        for request in tab.view.close() {
            self.ask_database(request.request);
        }
    }

    pub(super) fn on_database_reply(&mut self, request: RequestId, reply: DatabaseReply) -> bool {
        let Some(ask) = self.database_asks.remove(&request) else { return false };
        let failed = match &reply {
            DatabaseReply::Failed { message } => Some(message.clone()),
            _ => None,
        };
        match (ask, reply) {
            (DatabaseAsk::Connections(project), reply) => {
                let listed = if let DatabaseReply::Connections { connections } = reply {
                    self.sheets.listed(project, connections.clone());
                    Ok(connections)
                } else {
                    self.sheets.not_listed(project);
                    Err(failed.unwrap_or_default())
                };
                for request in self.tools.database.connections(project, listed) {
                    self.ask_database(request);
                }
                self.follow_sheets();
            }
            (DatabaseAsk::Tables(project, connection), reply) => {
                let tables = match reply {
                    DatabaseReply::Tables { tables } => {
                        self.sheets.tables(project, connection.clone(), tables.clone());
                        Ok(tables)
                    }
                    _ => Err(failed.unwrap_or_default()),
                };
                self.tools.database.tables(project, &connection, tables);
            }
            (DatabaseAsk::Rows { project, tab, generation, want }, reply) => {
                self.on_rows(project, tab, (generation, want), &reply);
            }
            (DatabaseAsk::ConsoleText(tab), reply) => {
                if let Some(SheetView::Console(console)) =
                    self.sheets.get_mut(tab).map(|t| &mut t.view)
                {
                    if let DatabaseReply::Console { text } = reply {
                        console.loaded(Some(text));
                    } else {
                        console.loaded(None);
                        self.toast(failed.unwrap_or_default(), ToastKind::Error);
                    }
                }
            }
            (DatabaseAsk::Save, DatabaseReply::Saved { .. })
            | (DatabaseAsk::Remove, DatabaseReply::Removed) => {
                self.set_connection_dialog(None);
                if let Some(request) = self.tools.database.refresh() {
                    self.ask_database(request);
                }
            }
            (DatabaseAsk::Save | DatabaseAsk::Remove, _) => {
                // Closed meanwhile, the failure shows as a toast.
                match (&mut self.connection_dialog, failed) {
                    (Some(dialog), Some(message)) => dialog.failed(message),
                    (None, Some(message)) => self.toast(message, ToastKind::Error),
                    (_, None) => {}
                }
            }
            (DatabaseAsk::Test(attempt), reply) => {
                if let Some(dialog) = &mut self.connection_dialog {
                    dialog.tested(attempt, tested(reply));
                }
            }
            (DatabaseAsk::Trust, reply) => {
                if let Some(dialog) = &mut self.connection_dialog {
                    if let Some(message) = failed {
                        dialog.failed(message);
                    } else if reply == DatabaseReply::Done {
                        let outcome = dialog.trusted();
                        self.on_connection_outcome(outcome);
                    }
                }
            }
            (DatabaseAsk::Table(of), reply) => self.on_table_told(&of, reply),
            (DatabaseAsk::Writable(project), DatabaseReply::Done) => {
                self.ask_database(DatabaseRequest::Connections { project });
            }
            (DatabaseAsk::Settings(project), DatabaseReply::Settings { settings }) => {
                self.set_connection_dialog(Some(ConnectionDialog::edit(project, settings)));
            }
            (DatabaseAsk::Settings(_) | DatabaseAsk::Quiet | DatabaseAsk::Writable(_), _) => {
                if let Some(message) = failed {
                    self.toast(message, ToastKind::Error);
                }
            }
        }
        true
    }

    /// What a grid asked, answered: to the tab, or if it closed
    /// meanwhile, a cursor the answer opened is let go.
    fn on_rows(
        &mut self,
        project: ProjectId,
        tab: TabId,
        (generation, want): (u64, Want),
        reply: &DatabaseReply,
    ) {
        // Counted below the rows, a failure has no place of its own.
        if let (Want::Count, DatabaseReply::Failed { message }) = (want, reply)
            && self.sheets.get(tab).is_some()
        {
            self.toast(message.clone(), ToastKind::Error);
        }
        match self.sheets.get_mut(tab) {
            Some(open) => {
                let outcome = open.view.answer(generation, want, reply);
                self.on_sheet_outcome(tab, outcome);
                return;
            }
            None => {
                if let DatabaseReply::Ran { cursor: Some(cursor), .. }
                | DatabaseReply::Count { cursor: Some(cursor), .. }
                | DatabaseReply::Value { cursor: Some(cursor), .. } = reply
                {
                    self.ask_database(DatabaseRequest::Release { project, cursor: *cursor });
                }
            }
        }
        self.request_rows();
    }

    /// Keys for the Database tool while it has them; returns whether it
    /// took the key.
    pub(super) fn on_database_key(&mut self, key: KeyEvent) -> bool {
        let outcome = self.tools.database.key(key);
        if outcome == DatabaseOutcome::Leave {
            self.tools.focus(None);
            return false;
        }
        self.on_database_outcome(outcome);
        true
    }

    pub(super) fn on_database_press(&mut self, hit: Hit, double: bool) {
        self.tools.focus(Some(Tool::Database));
        let outcome = match hit {
            Hit::Database(DatabaseHit::Row(index)) => self.tools.database.click(index, double),
            Hit::Database(DatabaseHit::Add) => DatabaseOutcome::Add,
            Hit::Database(DatabaseHit::Refresh) => {
                self.tools.database.refresh().map_or(DatabaseOutcome::None, DatabaseOutcome::Ask)
            }
            Hit::Database(DatabaseHit::Filter) => {
                self.tools.database.filtering = true;
                DatabaseOutcome::None
            }
            _ => DatabaseOutcome::None,
        };
        self.on_database_outcome(outcome);
    }

    fn on_database_outcome(&mut self, outcome: DatabaseOutcome) {
        let project = self.tools.database.project();
        match outcome {
            DatabaseOutcome::None | DatabaseOutcome::Leave => {}
            DatabaseOutcome::Ask(request) => self.ask_database(request),
            DatabaseOutcome::Open { connection, table } => self.open_table(&connection, &table),
            DatabaseOutcome::Add => {
                if let Some(project) = project {
                    self.set_connection_dialog(Some(ConnectionDialog::new(project)));
                }
            }
            DatabaseOutcome::Edit(connection) => {
                if let Some(project) = project {
                    self.ask_database(DatabaseRequest::Settings { project, connection });
                }
            }
            DatabaseOutcome::Remove { connection, name } => {
                if let Some(project) = project {
                    self.ask_to_remove_database(project, connection, &name);
                }
            }
        }
    }

    /// Does what a menu of the Database tool chose.
    pub(super) fn on_database_action(&mut self, project: ProjectId, action: DatabaseAction) {
        if let DatabaseAction::SetWritable { connection, writable } = action {
            self.ask_database(DatabaseRequest::SetWritable { project, connection, writable });
            return;
        }
        // The tool shows the active project's databases.
        if self.tools.database.project() != Some(project) {
            return;
        }
        let outcome = match action {
            DatabaseAction::OpenTable { connection, table } => {
                DatabaseOutcome::Open { connection, table }
            }
            DatabaseAction::OpenConsole { connection, table } => {
                self.open_console(&connection, table.as_deref());
                DatabaseOutcome::None
            }
            DatabaseAction::TableInfo { connection, table } => {
                self.show_table_info(TableOf { project, connection, table });
                DatabaseOutcome::None
            }
            DatabaseAction::Refresh => {
                self.tools.database.refresh().map_or(DatabaseOutcome::None, DatabaseOutcome::Ask)
            }
            DatabaseAction::Change(connection) => DatabaseOutcome::Edit(connection),
            DatabaseAction::AskToRemove { connection, name } => {
                DatabaseOutcome::Remove { connection, name }
            }
            DatabaseAction::Remove(connection) => {
                self.ask_database(DatabaseRequest::Remove { project, connection });
                DatabaseOutcome::None
            }
            DatabaseAction::SetWritable { .. } => DatabaseOutcome::None,
        };
        self.on_database_outcome(outcome);
    }

    /// Opens the dialog that tells what the database knows of a table.
    fn show_table_info(&mut self, of: TableOf) {
        let Some(info) = self.tools.database.info(&of.connection) else { return };
        self.dialog = Some(Dialog::table_info(&of.table, TableInfo::new(of.clone(), info.kind)));
        let request = DatabaseRequest::Details {
            project: of.project,
            connection: of.connection.clone(),
            table: of.table.clone(),
        };
        self.send_database(request, DatabaseAsk::Table(of));
    }

    /// Counts the rows of the table the dialog tells of.
    pub(super) fn count_table(&mut self) {
        let table = self.dialog.as_mut().and_then(|dialog| dialog.table.as_mut());
        if let Some((of, request)) = table.and_then(TableInfo::count) {
            self.send_database(request, DatabaseAsk::Table(of));
        }
    }

    /// The database told of the table `of`: to the dialog, if it still
    /// shows it.
    fn on_table_told(&mut self, of: &TableOf, reply: DatabaseReply) {
        let table = self.dialog.as_mut().and_then(|dialog| dialog.table.as_mut());
        let Some(table) = table.filter(|table| table.is_of(of)) else { return };
        match reply {
            DatabaseReply::Details { details } => table.answered(details),
            DatabaseReply::Count { rows, .. } => table.counted(rows),
            DatabaseReply::Failed { message } => {
                table.failed();
                self.toast(message, ToastKind::Error);
            }
            _ => {}
        }
    }

    fn ask_to_remove_database(&mut self, project: ProjectId, connection: String, name: &str) {
        let lines = vec![
            format!("“{name}” is no longer listed, and its settings are deleted."),
            "The database itself stays as it is.".into(),
        ];
        let remove = Action::Database { project, action: DatabaseAction::Remove(connection) };
        self.set_connection_dialog(None);
        self.dialog = Some(Dialog::confirm("Remove database?", lines, "Remove", remove));
    }

    /// The context menu of row `index` of the Database tool, which it
    /// selects.
    pub(super) fn database_menu(&mut self, index: usize) -> Option<Vec<actions::MenuEntry>> {
        self.tools.focus(Some(Tool::Database));
        let project = self.tools.database.project()?;
        let item = match self.tools.database.item(index)? {
            Item::Connection(info) => DatabaseItem::Connection {
                id: &info.id,
                name: &info.name,
                env: match &info.source {
                    protocol::ConnectionSource::Env { file } => Some(file.as_path()),
                    protocol::ConnectionSource::Saved => None,
                },
            },
            Item::Folder => DatabaseItem::Folder,
            Item::Table { connection, table } => DatabaseItem::Table { connection, table },
        };
        Some(actions::database_menu(project, item))
    }

    /// Opens `table` of `connection` in a tab, or shows its tab.
    fn open_table(&mut self, connection: &str, table: &str) {
        self.open_sheet(connection, Some(table));
    }

    /// Opens the console of `connection` in a tab, or shows its tab; from
    /// a table, with a statement that reads it.
    fn open_console(&mut self, connection: &str, table: Option<&str>) {
        let Some(project) = self.tools.database.project() else { return };
        let Some(info) = self.tools.database.info(connection) else { return };
        if let Some(table) = table {
            let statement = format!("SELECT * FROM {};", info.kind.dialect().name(table));
            let console = self
                .workspace
                .project(project)
                .into_iter()
                .flat_map(|project| &project.tabs)
                .find(|tab| {
                    tab.sheet().is_some_and(|s| s.connection == connection && s.table.is_none())
                })
                .and_then(|tab| self.sheets.get_mut(tab.id));
            match console.map(|tab| &mut tab.view) {
                Some(SheetView::Console(console)) => console.add(&statement),
                _ => self.sheets.prefill(project, connection.to_owned(), statement),
            }
        }
        self.open_sheet(connection, None);
    }

    /// Opens a tab that shows `table` of `connection`, else its console,
    /// or shows the one that does.
    fn open_sheet(&mut self, connection: &str, table: Option<&str>) {
        let Some(project) = self.tools.database.project() else { return };
        let Some(info) = self.tools.database.info(connection) else { return };
        let sheet = Sheet {
            connection: connection.to_owned(),
            database: info.name.clone(),
            table: table.map(str::to_owned),
        };
        // The tool knows the databases as listed now.
        if !self.sheets.knows(project) {
            let listed = self.tools.database.listed();
            self.sheets.listed(project, listed);
        }
        self.keep_console_text(true);
        self.engine.send(Command::OpenSheet { project, sheet });
        self.tools.focus(None);
    }

    /// Keys for the dialog that adds a database while it is open; returns
    /// whether it was.
    pub(super) fn on_database_overlay_key(&mut self, key: KeyEvent) -> bool {
        let Some(dialog) = &mut self.connection_dialog else { return false };
        let outcome = dialog.key(key);
        self.on_connection_outcome(outcome);
        true
    }

    /// Keys for the tab shown in place of the terminals, if one is;
    /// returns whether one was.
    pub(super) fn on_table_key(&mut self, key: KeyEvent) -> bool {
        let Some(shown) = self.shown_sheet() else { return false };
        let tab = shown.id;
        let outcome = shown.view.key(key);
        self.on_sheet_outcome(tab, outcome);
        true
    }

    /// A press on the sheet shown; returns what it holds while the mouse
    /// moves.
    pub(super) fn on_sheet_press(
        &mut self,
        hit: SheetHit,
        double: bool,
        mouse: MouseEvent,
    ) -> Option<SheetDrag> {
        let shown = self.shown_sheet()?;
        let tab = shown.id;
        let at = ratatui::layout::Position::new(mouse.column, mouse.row);
        let extend = mouse.modifiers.contains(KeyModifiers::SHIFT);
        let (outcome, drag) = shown.view.press(hit, double, at, extend);
        self.on_sheet_outcome(tab, outcome);
        drag
    }

    /// Does what the sheet of `tab` asked; then asks for what it wants.
    fn on_sheet_outcome(&mut self, tab: TabId, outcome: SheetOutcome) {
        let project = self.sheets.get(tab).map(|open| open.project);
        let database = self.sheet_database(tab);
        match outcome {
            SheetOutcome::None => {}
            SheetOutcome::Copy(text) => {
                self.perform(Action::CopyText(text));
            }
            SheetOutcome::Note(text) => self.toast(text, ToastKind::Info),
            SheetOutcome::SetWritable(writable) => {
                if let (Some(project), Some((connection, name))) = (project, database) {
                    self.ask_to_set_writable(project, connection, &name, writable);
                }
            }
            SheetOutcome::Confirm(message) => {
                let go = Action::Sheet { tab, action: SheetAction::Confirmed };
                let table =
                    matches!(self.sheets.get(tab).map(|t| &t.view), Some(SheetView::Table(_)));
                let (title, label) =
                    if table { ("Submit changes?", "Submit") } else { ("Run it?", "Run") };
                let lines = vec![message, "It can't be undone.".into()];
                self.dialog = Some(Dialog::confirm(title, lines, label, go));
            }
            SheetOutcome::Preview { statements, dialect } => {
                let submit = Action::Sheet { tab, action: SheetAction::Submit };
                let (shown, more) = previewed(&statements);
                let sql = (shown.as_slice(), more, dialect);
                let dialog = Dialog::offer_sql(
                    "Submit changes?",
                    "In one transaction:",
                    sql,
                    "Submit",
                    submit,
                );
                self.dialog = Some(dialog);
            }
            SheetOutcome::Follow { table, filter } => {
                if let (Some(project), Some((connection, _))) = (project, database) {
                    self.follow_reference(project, &connection, &table, filter);
                }
            }
        }
        self.request_rows();
        self.keep_console_text(false);
    }

    /// The database a sheet's tab is of: its id and its name.
    fn sheet_database(&self, tab: TabId) -> Option<(String, String)> {
        let open = self.sheets.get(tab)?;
        let sheet =
            self.workspace.project(open.project)?.tabs.iter().find(|t| t.id == tab)?.sheet()?;
        Some((sheet.connection.clone(), sheet.database.clone()))
    }

    /// Allows changes to a database, asking first; or only reading.
    fn ask_to_set_writable(
        &mut self,
        project: ProjectId,
        connection: String,
        name: &str,
        writable: bool,
    ) {
        let uncommitted = self.sheets.uncommitted(project, &connection);
        let action = Action::Database {
            project,
            action: DatabaseAction::SetWritable { connection, writable },
        };
        if !writable {
            match uncommitted {
                Some(rows) => {
                    let lines = vec![format!("{rows}: the transaction is rolled back.")];
                    self.dialog = Some(Dialog::confirm("Only read?", lines, "Roll back", action));
                }
                None => {
                    self.perform(action);
                }
            }
            return;
        }
        let lines = vec![
            format!("Statements may change “{name}”; its rows can be edited."),
            "Statements that destroy data ask first.".into(),
        ];
        self.dialog = Some(Dialog::confirm("Allow changes?", lines, "Allow changes", action));
    }

    /// Opens `table` of `connection` where `filter` holds: the row a value
    /// refers to.
    fn follow_reference(
        &mut self,
        project: ProjectId,
        connection: &str,
        table: &str,
        filter: String,
    ) {
        let open = self
            .workspace
            .project(project)
            .into_iter()
            .flat_map(|project| &project.tabs)
            .find(|tab| {
                tab.sheet().is_some_and(|s| {
                    s.connection == connection && s.table.as_deref() == Some(table)
                })
            })
            .map(|tab| tab.id);
        match open.and_then(|tab| self.sheets.get_mut(tab)).map(|tab| &mut tab.view) {
            Some(SheetView::Table(viewer)) => viewer.filter_by(&filter),
            _ => {
                self.sheets.filter_on_open(
                    project,
                    connection.to_owned(),
                    table.to_owned(),
                    filter,
                );
            }
        }
        let Some(database) = self.sheet_database_name(project, connection) else { return };
        let sheet =
            Sheet { connection: connection.to_owned(), database, table: Some(table.to_owned()) };
        self.engine.send(Command::OpenSheet { project, sheet });
    }

    /// The name of database `connection` of `project`, as a tab of it has.
    fn sheet_database_name(&self, project: ProjectId, connection: &str) -> Option<String> {
        self.workspace
            .project(project)?
            .tabs
            .iter()
            .filter_map(|tab| tab.sheet())
            .find(|sheet| sheet.connection == connection)
            .map(|sheet| sheet.database.clone())
    }

    /// Does what a dialog agreed to of the sheet of `tab`.
    pub(super) fn on_sheet_action(&mut self, tab: TabId, action: SheetAction) {
        let Some(open) = self.sheets.get_mut(tab) else { return };
        let outcome = open.view.act(action);
        self.on_sheet_outcome(tab, outcome);
    }

    pub(super) fn on_connection_press(&mut self, hit: Option<Hit>) {
        let Some(dialog) = &mut self.connection_dialog else { return };
        let Some(hit) = hit else { return };
        let outcome = dialog.click(hit);
        self.on_connection_outcome(outcome);
    }

    fn on_connection_outcome(&mut self, outcome: ConnectionOutcome) {
        let Some(project) = self.connection_dialog.as_ref().map(|dialog| dialog.project) else {
            return;
        };
        match outcome {
            ConnectionOutcome::None => {}
            ConnectionOutcome::Cancel => self.set_connection_dialog(None),
            ConnectionOutcome::Test { settings, attempt } => {
                let request = DatabaseRequest::Test { project, settings };
                self.send_database(request, DatabaseAsk::Test(attempt));
            }
            ConnectionOutcome::Save(settings) => {
                self.ask_database(DatabaseRequest::Save { project, settings });
            }
            ConnectionOutcome::Trust { host, port, key } => {
                self.ask_database(DatabaseRequest::TrustHost { project, host, port, key });
            }
            ConnectionOutcome::Remove(connection) => {
                let name = self
                    .tools
                    .database
                    .info(&connection)
                    .map_or_else(|| connection.clone(), |info| info.name.clone());
                self.ask_to_remove_database(project, connection, &name);
            }
        }
    }
}

/// The statements submitting would run, as the dialog lists them.
fn previewed(statements: &[String]) -> (Vec<String>, Option<String>) {
    /// Statements shown, and characters of one.
    const MOST: usize = 8;
    const CHARS: usize = 220;
    let shown = statements.iter().take(MOST).map(|sql| {
        // Of a long one, its start and its end: which row it is of.
        let sql = sql.replace(['\n', '\r', '\t'], " ");
        let chars = sql.chars().count();
        if chars <= CHARS {
            return format!("{sql};");
        }
        let start: String = sql.chars().take(CHARS * 2 / 3).collect();
        let end: String = sql.chars().skip(chars - CHARS / 3).collect();
        format!("{start} … {end};")
    });
    let more =
        (statements.len() > MOST).then(|| format!("… and {} more.", statements.len() - MOST));
    (shown.collect(), more)
}

/// What a test of the dialog's settings found.
fn tested(reply: DatabaseReply) -> Tested {
    match reply {
        DatabaseReply::Tested { server, millis } => Tested::Connected { server, millis },
        DatabaseReply::UnknownHost { host, port, key, fingerprint } => {
            Tested::UnknownHost { host, port, key, fingerprint }
        }
        DatabaseReply::Failed { message } => Tested::Failed(message),
        _ => Tested::Failed(String::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preview_shows_which_row_a_long_statement_is_of() {
        let long = format!("UPDATE t SET bio = '{}' WHERE id = 7", "é\n".repeat(500));
        let mut statements = vec!["DELETE FROM t WHERE id = 1".to_owned(); 9];
        statements[0] = long;
        let (shown, more) = previewed(&statements);
        assert_eq!(shown.len(), 8);
        assert!(shown[0].starts_with("UPDATE t SET bio = 'é é"), "{}", shown[0]);
        assert!(shown[0].ends_with("' WHERE id = 7;"), "{}", shown[0]);
        assert_eq!(more.as_deref(), Some("… and 1 more."));
    }
}
