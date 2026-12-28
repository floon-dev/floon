//! A project's databases: the one its `.env` names and those the user
//! saved for it, read through a [`driver`] per kind of database.
//!
//! [`Databases`] answers every [`DatabaseRequest`]; it knows nothing of
//! who asks, so that any interface can browse through floon's engine.
//! Each database is opened once and kept, with the columns of its tables,
//! until its settings change: a page of rows costs one query.
//!
//! What may change a database is decided here, never by an interface:
//! only those the user allowed, by [`policy`], and what destroys data
//! once the user confirmed it.

mod consoles;
mod cursors;
pub mod driver;
mod env;
mod open;
mod policy;
mod saved;
mod ssh;
mod target;
mod transactions;
mod writable;

use std::{
    future::Future,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use protocol::{
    ConnectionSource, DatabaseConnection, DatabaseReply, DatabaseRequest, Page, RowChange,
    RowsQuery, Statement, StatementResult, ValueOf,
};

pub use crate::target::{Hop, HopAuth, Place, Server, Target};
use crate::{
    consoles::Consoles,
    cursors::Cursors,
    driver::{
        Error, Ran, Writes,
        cursor::{self, Cursor, Started},
        edit,
    },
    open::{Open, Opened},
    policy::{Allowed, Checked},
    saved::SavedConnections,
    ssh::SshError,
    transactions::Transactions,
    writable::Writable,
};

/// The id of the database a project's `.env` names.
pub const ENV_CONNECTION: &str = "env";

/// Longest a request takes before it is given up.
const TIMEOUT: Duration = Duration::from_secs(40);

/// Most rows a page has.
pub const MAX_ROWS: u32 = 5_000;

// However many results and transactions are open of a database, there is
// a connection to read a table with, and one to edit it.
const _: () =
    assert!(cursors::MAX_OF_ONE + transactions::MOST + 2 <= driver::MOST_CONNECTIONS as usize);

/// The databases of every project, open or not.
pub struct Databases {
    saved: SavedConnections,
    consoles: Consoles,
    open: Open,
    cursors: Cursors,
    writable: Writable,
    transactions: Transactions,
}

/// What a statement gave, read through a cursor.
enum Through<T> {
    /// No rows: done, having changed as many.
    Done { changed: u64 },
    /// What was read from cursor `id`.
    Read { id: u64, cursor: Arc<Cursor>, read: T },
}

impl std::fmt::Debug for Databases {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Databases").finish_non_exhaustive()
    }
}

impl Databases {
    /// Saves connections in `file`, and beside it the consoles' texts
    /// and the databases allowed changing; only in memory without one.
    #[must_use]
    pub fn new(file: Option<PathBuf>) -> Self {
        let beside = |name| file.as_ref().map(|file| file.with_file_name(name));
        Self {
            consoles: Consoles::new(beside("database-consoles.json")),
            writable: Writable::new(beside("database-writable.json")),
            saved: SavedConnections::new(file),
            open: Open::default(),
            cursors: Cursors::default(),
            transactions: Transactions::default(),
        }
    }

    /// Answers `request` about the project at `root`.
    pub async fn answer(&self, root: &Path, request: DatabaseRequest) -> DatabaseReply {
        let started = Instant::now();
        let connection = request.connection().map(str::to_owned);
        // What went wrong in its SSH tunnel meanwhile says more than what
        // the driver saw of it: a connection closed.
        let tunnel_failure = || {
            let opened = self.open.get(root, connection.as_deref()?)?;
            opened.tunnel_failure(started)
        };
        let failed = match tokio::time::timeout(TIMEOUT, self.reply(root, request)).await {
            Ok(Ok(reply)) => return reply,
            Ok(Err(Error::Confirm(message))) => return DatabaseReply::Confirm { message },
            Ok(Err(Error::Over(message))) => return DatabaseReply::TransactionOver { message },
            Ok(Err(err)) => err.to_string(),
            Err(_) => "The database did not answer.".to_owned(),
        };
        DatabaseReply::Failed { message: tunnel_failure().unwrap_or(failed) }
    }

    async fn reply(&self, root: &Path, request: DatabaseRequest) -> driver::Result<DatabaseReply> {
        Ok(match request {
            DatabaseRequest::Connections { .. } => {
                DatabaseReply::Connections { connections: self.connections(root) }
            }
            DatabaseRequest::Tables { connection, .. } => {
                let opened = self.ready(root, &connection).await?;
                let tables = opened.driver.tables().await?;
                opened.forget_columns();
                DatabaseReply::Tables { tables }
            }
            DatabaseRequest::Columns { connection, table, .. } => {
                let opened = self.ready(root, &connection).await?;
                let columns = opened.read_columns(&table).await?;
                DatabaseReply::Columns { columns: columns.to_vec() }
            }
            DatabaseRequest::Details { connection, table, .. } => {
                let opened = self.ready(root, &connection).await?;
                DatabaseReply::Details { details: opened.driver.details(&table).await? }
            }
            DatabaseRequest::Rows { connection, table, query, .. } => {
                let opened = self.ready(root, &connection).await?;
                policy::check_filter(opened.target.kind.dialect(), &query.filter)?;
                let query = RowsQuery { limit: query.limit.clamp(1, MAX_ROWS), ..query };
                // A first page reads the columns again: the table may have
                // changed since.
                let columns = match opened.cached_columns(&table) {
                    Some(columns) if query.offset > 0 => columns,
                    _ => opened.read_columns(&table).await?,
                };
                let page = opened.driver.rows(&table, &columns, &query).await?;
                DatabaseReply::Rows { page: Arc::new(page) }
            }
            DatabaseRequest::Count { connection, table, filter, .. } => {
                let opened = self.ready(root, &connection).await?;
                policy::check_filter(opened.target.kind.dialect(), &filter)?;
                let rows = opened.driver.count(&table, &filter).await?;
                DatabaseReply::Count { rows, cursor: None }
            }
            DatabaseRequest::Test { settings, .. } => self.test(root, settings).await?,
            DatabaseRequest::TrustHost { host, port, key, .. } => {
                ssh::trust(&host, port, &key)?;
                DatabaseReply::Done
            }
            DatabaseRequest::Save { settings, .. } => {
                let id = settings.id.clone();
                let connection = self.saved.save(root, settings)?;
                if let Some(id) = id {
                    self.close(root, &id);
                }
                DatabaseReply::Saved { connection }
            }
            DatabaseRequest::Remove { connection, .. } => {
                self.saved.remove(root, &connection)?;
                self.close(root, &connection);
                self.writable.set(root, &connection, "", false)?;
                // Its console's text goes with it.
                self.consoles.save(root, &connection, String::new())?;
                DatabaseReply::Removed
            }
            DatabaseRequest::Settings { connection, .. } => {
                let saved = self.saved.find(root, &connection).ok_or("It is not saved.")?;
                DatabaseReply::Settings { settings: saved.settings() }
            }
            DatabaseRequest::Run { connection, statement, cursor, offset, limit, .. } => {
                self.run(root, &connection, &statement, cursor, offset, limit).await?
            }
            DatabaseRequest::CountRun { connection, statement, cursor, .. } => {
                let counted = self
                    .through(root, &connection, &statement, cursor, false, |cursor| async move {
                        cursor.count().await
                    })
                    .await?;
                match counted {
                    Through::Done { .. } => DatabaseReply::Count { rows: 0, cursor: None },
                    Through::Read { id, read, .. } => {
                        DatabaseReply::Count { rows: read, cursor: Some(id) }
                    }
                }
            }
            DatabaseRequest::Release { cursor, .. } => {
                self.cursors.release(cursor);
                DatabaseReply::Done
            }
            DatabaseRequest::Value { connection, of, .. } => {
                self.value(root, &connection, of).await?
            }
            DatabaseRequest::Console { connection, .. } => {
                DatabaseReply::Console { text: self.consoles.text(root, &connection) }
            }
            DatabaseRequest::SaveConsole { connection, text, .. } => {
                self.consoles.save(root, &connection, text)?;
                DatabaseReply::Done
            }
            request @ (DatabaseRequest::SetWritable { .. }
            | DatabaseRequest::Begin { .. }
            | DatabaseRequest::Commit { .. }
            | DatabaseRequest::Rollback { .. }
            | DatabaseRequest::Edit { .. }
            // The engine's own, which holds the changes.
            | DatabaseRequest::Hold { .. }
            | DatabaseRequest::Submit { .. }) => self.change(root, request).await?,
        })
    }

    /// Answers what changes a database, or allows it.
    async fn change(&self, root: &Path, request: DatabaseRequest) -> driver::Result<DatabaseReply> {
        Ok(match request {
            DatabaseRequest::SetWritable { connection, writable, .. } => {
                let target = self.target(root, &connection)?;
                self.writable.set(root, &connection, &where_is(&target), writable)?;
                // Read only from now on: what waits for a commit too.
                if !writable && let Some(opened) = self.open.get(root, &connection) {
                    self.transactions.close_of(&opened);
                }
                DatabaseReply::Done
            }
            DatabaseRequest::Begin { connection, .. } => {
                let opened = self.ready(root, &connection).await?;
                policy::check_writes(self.allowed(root, &connection, &opened.target))?;
                let transaction = self.transactions.begin(&opened).await?;
                DatabaseReply::Began { transaction }
            }
            DatabaseRequest::Commit { transaction, .. } => {
                self.transactions.end(transaction, true).await?;
                DatabaseReply::Done
            }
            DatabaseRequest::Rollback { transaction, .. } => {
                self.transactions.end(transaction, false).await?;
                DatabaseReply::Done
            }
            DatabaseRequest::Edit { connection, table, changes, confirmed, preview, .. } => {
                let asked = Asked { confirmed, preview };
                self.edit(root, &connection, &table, &changes, asked).await?
            }
            _ => return Err("It changes nothing.".into()),
        })
    }

    /// What the user allowed of the connection `id`, at `target`.
    fn allowed(&self, root: &Path, id: &str, target: &Target) -> Allowed {
        Allowed {
            writes: self.writable.allows(root, id, &where_is(target)),
            production: id == ENV_CONNECTION && env::production(root),
        }
    }

    /// Makes `changes` to `table`, all in one transaction, or none; or
    /// only says how, previewed.
    async fn edit(
        &self,
        root: &Path,
        connection: &str,
        table: &str,
        changes: &[RowChange],
        asked: Asked,
    ) -> driver::Result<DatabaseReply> {
        let start = Instant::now();
        let opened = self.ready(root, connection).await?;
        let allowed = self.allowed(root, connection, &opened.target);
        policy::check_edit(allowed, asked.confirmed || asked.preview)?;
        if changes.is_empty() {
            return Err("Nothing to change.".into());
        }
        // As the table is now: it may have changed since it was read.
        let columns = opened.read_columns(table).await?;
        let writer = opened.driver.writer();
        let statements = changes
            .iter()
            .map(|change| edit::statement(writer, table, &columns, change))
            .collect::<driver::Result<Vec<_>>>()?;
        if asked.preview {
            let statements = statements.into_iter().map(|bound| bound.shown).collect();
            return Ok(DatabaseReply::Edited { statements, millis: 0 });
        }
        let mut transaction = opened.driver.begin(Writes::Edits).await?;
        for (index, bound) in statements.iter().enumerate() {
            let failed = match transaction.run(&bound.sql, &bound.values).await {
                Ok(ran) if bound.one_row && ran.changed == 0 => {
                    "The row changed or is gone since it was read: reload to see it.".to_owned()
                }
                Ok(ran) if bound.one_row && ran.changed > 1 => {
                    format!("It would change {} rows: its key finds more than one.", ran.changed)
                }
                Ok(_) => continue,
                Err(err) => err.to_string(),
            };
            let _ = transaction.rollback().await;
            return Ok(DatabaseReply::EditFailed {
                change: index,
                message: failed,
                statement: bound.shown.clone(),
                row: None,
            });
        }
        transaction.commit().await?;
        Ok(DatabaseReply::Edited {
            statements: statements.into_iter().map(|bound| bound.shown).collect(),
            millis: millis_since(start),
        })
    }

    /// Runs `statement`, or reads on from its `cursor`: `limit` rows from
    /// `offset`, or what it changed.
    async fn run(
        &self,
        root: &Path,
        connection: &str,
        statement: &Statement,
        cursor: Option<u64>,
        offset: u64,
        limit: u32,
    ) -> driver::Result<DatabaseReply> {
        let start = Instant::now();
        let limit = limit.clamp(1, MAX_ROWS);
        // Only a first run, of no cursor yet: a cursor gone is never run
        // again for a statement that writes.
        let first = cursor.is_none() && offset == 0;
        let ran = self
            .through(root, connection, statement, cursor, first, |cursor| async move {
                cursor.page(offset, limit).await
            })
            .await?;
        let millis = millis_since(start);
        Ok(match ran {
            Through::Done { changed } => DatabaseReply::Ran {
                cursor: None,
                result: Arc::new(StatementResult::Done { changed }),
                millis,
            },
            Through::Read { id, cursor, read: (rows, more) } => {
                let columns = cursor.columns.clone();
                let page = Page { columns, key: Vec::new(), rows, offset, more };
                let result = Arc::new(StatementResult::Rows { page, cut: cursor.cut });
                DatabaseReply::Ran { cursor: Some(id), result, millis }
            }
        })
    }

    /// Connects with `settings`, to see that they work: the server and
    /// its version, or the SSH server's key if it is not known yet.
    async fn test(
        &self,
        root: &Path,
        settings: protocol::ConnectionSettings,
    ) -> driver::Result<DatabaseReply> {
        let target = self.saved.connection(root, settings)?.target(root);
        let start = Instant::now();
        let (driver, tunnel) = open::connect(&target)?;
        if let Some(tunnel) = &tunnel {
            match tunnel.ready().await {
                Ok(()) => {}
                Err(SshError::Unknown { host, port, key }) => {
                    let (key, fingerprint) = ssh::describe_key(&key);
                    return Ok(DatabaseReply::UnknownHost { host, port, key, fingerprint });
                }
                Err(SshError::Failed(message)) => return Err(message.into()),
            }
        }
        let version = driver.version().await;
        let millis = millis_since(start);
        driver.close().await;
        // What went wrong in the tunnel says more than the driver can.
        let failure = tunnel.as_ref().and_then(|tunnel| tunnel.failure_since(start));
        let server = version.map_err(|err| failure.map_or(err, Error::from))?;
        Ok(DatabaseReply::Tested { server, millis })
    }

    /// Runs `statement`, checked, and reads what `read` reads of it: from
    /// `cursor` while it is open, else from a cursor started again, kept.
    /// A statement that writes, or runs in a transaction, runs only when
    /// `first` asked, never again: its rows are read from memory.
    async fn through<T, F, R>(
        &self,
        root: &Path,
        connection: &str,
        statement: &Statement,
        cursor: Option<u64>,
        first: bool,
        read: F,
    ) -> driver::Result<Through<T>>
    where
        F: Fn(Arc<Cursor>) -> R,
        R: Future<Output = driver::Result<T>>,
    {
        let opened = self.opened(root, connection)?;
        let allowed = self.allowed(root, connection, &opened.target);
        let Checked { sql, writes, alone } =
            policy::checked(opened.target.kind.dialect(), statement, allowed)?;
        let once = writes || statement.transaction.is_some();
        opened.ready().await?;
        if let Some(id) = cursor
            && let Some(open) = self.cursors.get(&opened, &sql, id)
        {
            match read(Arc::clone(&open)).await {
                // Closed meanwhile: started again, if it may be.
                Err(Error::Gone) if !once => {}
                Err(Error::Gone) => return Err(ROWS_GONE.into()),
                read => return Ok(Through::Read { id, cursor: open, read: read? }),
            }
        }
        if once {
            if !first {
                return Err(ROWS_GONE.into());
            }
            let ran = if alone {
                opened.driver.run_alone(&sql).await?
            } else {
                self.run_once(&opened, &sql, statement.transaction).await?
            };
            // What it did may change the tables listed, and their columns.
            if writes {
                opened.forget_columns();
            }
            if ran.columns.is_empty() {
                return Ok(Through::Done { changed: ran.changed });
            }
            let (id, cursor) = self.cursors.keep(&opened, sql, cursor::fixed(ran));
            let read = read(Arc::clone(&cursor)).await?;
            return Ok(Through::Read { id, cursor, read });
        }
        match opened.driver.run(&sql).await? {
            Started::Done { changed } => Ok(Through::Done { changed }),
            Started::Rows(cursor) => {
                let (id, cursor) = self.cursors.keep(&opened, sql, cursor);
                let read = read(Arc::clone(&cursor)).await?;
                Ok(Through::Read { id, cursor, read })
            }
        }
    }

    /// Runs `sql` once: in `transaction`, or in one of its own, committed
    /// if it succeeds.
    async fn run_once(
        &self,
        opened: &Arc<Opened>,
        sql: &str,
        transaction: Option<u64>,
    ) -> driver::Result<Ran> {
        if let Some(transaction) = transaction {
            return self.transactions.run(transaction, opened, sql).await;
        }
        let mut transaction = opened.driver.begin(Writes::Statements).await?;
        match transaction.run(sql, &[]).await {
            Ok(ran) => {
                transaction.commit().await?;
                Ok(ran)
            }
            Err(err) => {
                let _ = transaction.rollback().await;
                Err(err)
            }
        }
    }

    /// A value whole: of a table's row, read by its key; or of a row a
    /// statement gave, from its cursor.
    async fn value(
        &self,
        root: &Path,
        connection: &str,
        of: ValueOf,
    ) -> driver::Result<DatabaseReply> {
        match of {
            ValueOf::Row { table, key, column } => {
                let opened = self.ready(root, connection).await?;
                let columns = opened.columns(&table).await?;
                let find = |name: &str| {
                    columns
                        .iter()
                        .find(|column| column.name == name)
                        .ok_or_else(|| Error::NoColumn(name.to_owned()))
                };
                let key = key
                    .into_iter()
                    .map(|(name, value)| Ok((find(&name)?, value)))
                    .collect::<driver::Result<Vec<_>>>()?;
                let cell = opened.driver.value(&table, &key, find(&column)?).await?;
                Ok(DatabaseReply::Value { cell, cursor: None })
            }
            ValueOf::Result { statement, cursor, row, column } => {
                let found = self
                    .through(root, connection, &statement, cursor, false, |cursor| async move {
                        cursor.value(row, column).await
                    })
                    .await?;
                match found {
                    Through::Done { .. } => Err("The statement gives no rows now.".into()),
                    Through::Read { id, read, .. } => {
                        Ok(DatabaseReply::Value { cell: read, cursor: Some(id) })
                    }
                }
            }
        }
    }

    /// The databases of the project at `root`: its `.env`'s first.
    fn connections(&self, root: &Path) -> Vec<DatabaseConnection> {
        let from_env = env::discover(root).map(|target| {
            let file = env::file(root);
            let allowed = target
                .as_ref()
                .map(|target| self.allowed(root, ENV_CONNECTION, target))
                .unwrap_or_default();
            let (name, kind, target) = match target {
                Ok(target) => (target.database_name(), target.kind, target.describe()),
                Err(message) => (".env".into(), protocol::DatabaseKind::MySql, message),
            };
            let detail = file
                .file_name()
                .map_or_else(|| ".env".to_owned(), |name| name.to_string_lossy().into_owned());
            DatabaseConnection {
                id: ENV_CONNECTION.into(),
                name,
                kind,
                source: ConnectionSource::Env { file },
                target,
                detail,
                writable: allowed.writes,
                production: allowed.production,
            }
        });
        let saved = self.saved.of(root).into_iter().map(|saved| {
            let target = saved.target(root);
            DatabaseConnection {
                writable: self.allowed(root, &saved.id, &target).writes,
                production: false,
                id: saved.id,
                name: saved.name,
                kind: saved.kind,
                source: ConnectionSource::Saved,
                detail: target.detail(root),
                target: target.describe(),
            }
        });
        from_env.into_iter().chain(saved).collect()
    }

    /// Where the connection `id` of the project at `root` is, as now set.
    fn target(&self, root: &Path, id: &str) -> driver::Result<Target> {
        if id == ENV_CONNECTION {
            return env::discover(root)
                .unwrap_or_else(|| Err("The .env names no database.".into()))
                .map_err(Error::from);
        }
        self.saved
            .find(root, id)
            .map(|saved| saved.target(root))
            .ok_or_else(|| "It is not saved.".into())
    }

    /// The database, opened again if its settings changed since: what
    /// was open of it before closes, its cursors first.
    fn opened(&self, root: &Path, id: &str) -> driver::Result<Arc<Opened>> {
        let (opened, replaced) = self.open.open(root, id, self.target(root, id)?)?;
        if let Some(old) = replaced {
            self.cursors.close_of(&old);
            self.transactions.close_of(&old);
            old.close();
        }
        Ok(opened)
    }

    /// The database, opened, its SSH tunnel connected if it has one.
    async fn ready(&self, root: &Path, id: &str) -> driver::Result<Arc<Opened>> {
        let opened = self.opened(root, id)?;
        opened.ready().await?;
        Ok(opened)
    }

    fn close(&self, root: &Path, id: &str) {
        if let Some(opened) = self.open.remove(root, id) {
            self.cursors.close_of(&opened);
            self.transactions.close_of(&opened);
            opened.close();
        }
    }
}

/// What the user asked of an edit.
#[derive(Debug, Clone, Copy)]
struct Asked {
    /// Agreed to what it asked first.
    confirmed: bool,
    /// Only to see what would run.
    preview: bool,
}

/// Said of the rows of a statement that ran once, no longer kept.
const ROWS_GONE: &str = "Its rows are no longer open: run it again to see them.";

/// Where `target` is, as the databases allowed changing keep it.
fn where_is(target: &Target) -> String {
    format!("{} {}", target.kind.name(), target.describe())
}

fn millis_since(start: Instant) -> u64 {
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}
