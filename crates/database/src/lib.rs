//! A project's databases: the one its `.env` names and those the user
//! saved for it, read through a [`driver`] per kind of database.
//!
//! [`Databases`] answers every [`DatabaseRequest`]; it knows nothing of
//! who asks, so that any interface can browse through floon's engine.
//! Each database is opened once and kept, with the columns of its tables,
//! until its settings change: a page of rows costs one query.

mod consoles;
pub mod driver;
mod env;
mod saved;
mod ssh;
mod target;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use protocol::{
    Access, Cell, ColumnInfo, ConnectionSource, DatabaseConnection, DatabaseKind, DatabaseReply,
    DatabaseRequest, Page, RowsQuery, Statement, StatementResult, ValueOf,
};
use sql::{Dialect, StatementKind};

pub use crate::target::{Hop, HopAuth, Place, Server, Target};
use crate::{
    consoles::Consoles,
    driver::{
        Driver,
        cursor::{Cursor, GONE, Started},
    },
    saved::SavedConnections,
    ssh::{SshError, Tunnel},
};

/// The id of the database a project's `.env` names.
pub const ENV_CONNECTION: &str = "env";

/// Longest a request takes before it is given up.
const TIMEOUT: Duration = Duration::from_secs(40);

/// Most rows a page has.
pub const MAX_ROWS: u32 = 5_000;

/// Most cursors open at once; each holds a connection.
const MAX_CURSORS: usize = 6;

/// The databases of every project, open or not.
pub struct Databases {
    saved: SavedConnections,
    consoles: Consoles,
    open: Mutex<HashMap<(PathBuf, String), Arc<Opened>>>,
    cursors: Mutex<HashMap<u64, OpenCursor>>,
    next_cursor: AtomicU64,
}

/// The rows of a statement being read, and whose.
struct OpenCursor {
    root: PathBuf,
    connection: String,
    sql: String,
    cursor: Arc<Cursor>,
    used: Instant,
}

/// A database opened, as it was set up when opened.
struct Opened {
    target: Target,
    driver: Arc<dyn Driver>,
    /// The SSH tunnel the driver connects through, if it is reached so.
    tunnel: Option<Tunnel>,
    /// The columns of its tables, as last read.
    columns: Mutex<HashMap<String, Arc<Vec<ColumnInfo>>>>,
}

impl std::fmt::Debug for Databases {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Databases").finish_non_exhaustive()
    }
}

impl Databases {
    /// Saves connections in `file`, and the consoles' texts beside it;
    /// only in memory without one.
    #[must_use]
    pub fn new(file: Option<PathBuf>) -> Self {
        let consoles = file.as_ref().map(|file| file.with_file_name("database-consoles.json"));
        Self {
            saved: SavedConnections::new(file),
            consoles: Consoles::new(consoles),
            open: Mutex::default(),
            cursors: Mutex::default(),
            next_cursor: AtomicU64::new(1),
        }
    }

    /// Answers `request` about the project at `root`.
    pub async fn answer(&self, root: &Path, request: DatabaseRequest) -> DatabaseReply {
        // What went wrong in its SSH tunnel says more than what the driver
        // saw of it: a connection closed.
        let connection = connection_of(&request).map(str::to_owned);
        let tunnel_failure = || {
            let connection = connection.as_deref()?;
            let open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
            open.get(&(root.to_owned(), connection.to_owned()))?.tunnel.as_ref()?.failure()
        };
        let _ = tunnel_failure();
        match tokio::time::timeout(TIMEOUT, self.reply(root, request)).await {
            Ok(Ok(reply)) => reply,
            Ok(Err(message)) => {
                DatabaseReply::Failed { message: tunnel_failure().unwrap_or(message) }
            }
            Err(_) => DatabaseReply::Failed {
                message: tunnel_failure().unwrap_or_else(|| "The database did not answer.".into()),
            },
        }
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
            DatabaseRequest::Rows { connection, table, query, .. } => {
                let opened = self.ready(root, &connection).await?;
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
                DatabaseReply::Count { rows: opened.driver.count(&table, &filter).await? }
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
                let sql = self.checked(root, &connection, &statement)?;
                if let Some(open) = cursor.and_then(|id| self.cursor(root, &connection, &sql, id)) {
                    match open.count().await {
                        Err(err) if err == GONE => {}
                        rows => return Ok(DatabaseReply::Count { rows: rows? }),
                    }
                }
                match self.ready(root, &connection).await?.driver.run(&sql).await? {
                    Started::Rows(cursor) => DatabaseReply::Count { rows: cursor.count().await? },
                    Started::Done { .. } => DatabaseReply::Count { rows: 0 },
                }
            }
            DatabaseRequest::Release { cursor, .. } => {
                let removed = self.lock_cursors().remove(&cursor);
                drop(removed);
                DatabaseReply::Done
            }
            DatabaseRequest::Value { connection, of, .. } => {
                DatabaseReply::Value { cell: self.value(root, &connection, of).await? }
            }
            DatabaseRequest::Console { connection, .. } => {
                DatabaseReply::Console { text: self.consoles.text(root, &connection) }
            }
            DatabaseRequest::SaveConsole { connection, text, .. } => {
                self.consoles.save(root, &connection, text)?;
                DatabaseReply::Done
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
        let (driver, tunnel) = connect(&target)?;
        if let Some(tunnel) = &tunnel {
            match tunnel.ready().await {
                Ok(()) => {}
                Err(SshError::Unknown { host, port, key }) => {
                    let (key, fingerprint) = ssh::describe_key(&key);
                    return Ok(DatabaseReply::UnknownHost { host, port, key, fingerprint });
                }
                Err(SshError::Failed(message)) => return Err(message),
            }
        }
        let version = driver.version().await;
        let millis = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
        driver.close().await;
        // What went wrong in the tunnel says more than the driver can.
        let failure = tunnel.as_ref().and_then(Tunnel::failure);
        Ok(DatabaseReply::Tested { server: version.map_err(|err| failure.unwrap_or(err))?, millis })
    }

    /// Runs `statement` and reads `limit` rows from `offset`: on from
    /// `cursor` while it is open, else from the start.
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
        let sql = self.checked(root, connection, statement)?;
        let limit = limit.clamp(1, MAX_ROWS);
        let millis = || u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
        let rows = |cursor: &Cursor, id, (rows, more)| DatabaseReply::Ran {
            cursor: Some(id),
            result: Arc::new(StatementResult::Rows {
                page: Page {
                    columns: cursor.columns.clone(),
                    key: Vec::new(),
                    rows,
                    offset,
                    more,
                    writable: false,
                },
            }),
            millis: millis(),
        };
        if let Some(id) = cursor
            && let Some(open) = self.cursor(root, connection, &sql, id)
        {
            match open.page(offset, limit).await {
                // Closed meanwhile: started again.
                Err(err) if err == GONE => {}
                read => return Ok(rows(&open, id, read?)),
            }
        }
        match self.ready(root, connection).await?.driver.run(&sql).await? {
            Started::Done { changed } => Ok(DatabaseReply::Ran {
                cursor: None,
                result: Arc::new(StatementResult::Done { changed }),
                millis: millis(),
            }),
            Started::Rows(cursor) => {
                let (id, cursor) = self.keep(root, connection, sql, cursor);
                let read = cursor.page(offset, limit).await?;
                Ok(rows(&cursor, id, read))
            }
        }
    }

    /// A value whole: of a table's row, read by its key; or of a row a
    /// statement gave, from its cursor while open, else run again.
    async fn value(&self, root: &Path, connection: &str, of: ValueOf) -> driver::Result<Cell> {
        match of {
            ValueOf::Row { table, key, column } => {
                let opened = self.ready(root, connection).await?;
                let columns = match opened.cached_columns(&table) {
                    Some(columns) => columns,
                    None => opened.read_columns(&table).await?,
                };
                let find = |name: &str| {
                    columns
                        .iter()
                        .find(|column| column.name == name)
                        .ok_or_else(|| format!("There is no column {name}."))
                };
                let key = key
                    .into_iter()
                    .map(|(name, value)| Ok((find(&name)?, value)))
                    .collect::<driver::Result<Vec<_>>>()?;
                opened.driver.value(&table, &key, find(&column)?).await
            }
            ValueOf::Result { statement, cursor, row, column } => {
                let sql = self.checked(root, connection, &statement)?;
                if let Some(open) = cursor.and_then(|id| self.cursor(root, connection, &sql, id)) {
                    match open.value(row, column).await {
                        Err(err) if err == GONE => {}
                        cell => return cell,
                    }
                }
                match self.ready(root, connection).await?.driver.run(&sql).await? {
                    Started::Rows(cursor) => cursor.value(row, column).await,
                    Started::Done { .. } => Err("The statement gives no rows now.".into()),
                }
            }
        }
    }

    /// The one statement `statement` holds, if it may run as asked.
    fn checked(
        &self,
        root: &Path,
        connection: &str,
        statement: &Statement,
    ) -> driver::Result<String> {
        let dialect = match self.target(root, connection)?.kind {
            DatabaseKind::MySql | DatabaseKind::MariaDb => Dialect::MySql,
            DatabaseKind::Postgres => Dialect::Postgres,
            DatabaseKind::Sqlite => Dialect::Sqlite,
        };
        let found = sql::statements(&statement.sql, dialect);
        let [one] = found.as_slice() else {
            return Err(if found.is_empty() {
                "Write a statement to run.".into()
            } else {
                "Run one statement at a time.".into()
            });
        };
        match (statement.access, one.kind) {
            (Access::ReadOnly, StatementKind::Read) => {}
            (Access::ReadOnly, StatementKind::Change | StatementKind::Schema) => {
                return Err("Read only: this would change the database.".into());
            }
            (Access::ReadOnly, StatementKind::Transaction | StatementKind::Other) => {
                // Its first word shows a typo, as `selec`.
                let text = &statement.sql[one.range.clone()];
                let word = text.split(|c: char| !c.is_alphanumeric() && c != '_').next();
                return Err(format!(
                    "Read only: “{}” does not read; only statements that read run.",
                    word.unwrap_or(text)
                ));
            }
        }
        Ok(statement.sql[one.range.clone()].to_owned())
    }

    fn lock_cursors(&self) -> std::sync::MutexGuard<'_, HashMap<u64, OpenCursor>> {
        self.cursors.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Cursor `id`, if it reads `sql` of this database.
    fn cursor(&self, root: &Path, connection: &str, sql: &str, id: u64) -> Option<Arc<Cursor>> {
        let mut cursors = self.lock_cursors();
        let open = cursors.get_mut(&id)?;
        if open.root != root || open.connection != connection || open.sql != sql {
            return None;
        }
        open.used = Instant::now();
        Some(Arc::clone(&open.cursor))
    }

    /// Keeps `cursor` open, closing the one used longest ago when too
    /// many are.
    fn keep(
        &self,
        root: &Path,
        connection: &str,
        sql: String,
        cursor: Cursor,
    ) -> (u64, Arc<Cursor>) {
        let id = self.next_cursor.fetch_add(1, Ordering::Relaxed);
        let cursor = Arc::new(cursor);
        let mut cursors = self.lock_cursors();
        if cursors.len() >= MAX_CURSORS
            && let Some(oldest) =
                cursors.iter().min_by_key(|(_, open)| open.used).map(|(id, _)| *id)
        {
            cursors.remove(&oldest);
        }
        let open = OpenCursor {
            root: root.to_owned(),
            connection: connection.to_owned(),
            sql,
            cursor: Arc::clone(&cursor),
            used: Instant::now(),
        };
        cursors.insert(id, open);
        (id, cursor)
    }

    /// The databases of the project at `root`: its `.env`'s first.
    fn connections(&self, root: &Path) -> Vec<DatabaseConnection> {
        let from_env = env::discover(root).map(|target| {
            let file = env::file(root);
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
            }
        });
        let saved = self.saved.of(root).into_iter().map(|saved| {
            let target = saved.target(root);
            DatabaseConnection {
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
                .unwrap_or_else(|| Err("The .env names no database.".into()));
        }
        self.saved
            .find(root, id)
            .map(|saved| saved.target(root))
            .ok_or_else(|| "It is not saved.".into())
    }

    /// The database, opened again if its settings changed since.
    fn opened(&self, root: &Path, id: &str) -> driver::Result<Arc<Opened>> {
        let target = self.target(root, id)?;
        let key = (root.to_owned(), id.to_owned());
        let replaced = {
            let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
            match open.get(&key) {
                Some(opened) if opened.target == target => return Ok(Arc::clone(opened)),
                _ => {}
            }
            let (driver, tunnel) = connect(&target)?;
            let opened = Arc::new(Opened { driver, tunnel, target, columns: Mutex::default() });
            let replaced = open.insert(key, Arc::clone(&opened));
            (opened, replaced)
        };
        let (opened, replaced) = replaced;
        // Closed beside: closing waits for connections still being made.
        if let Some(old) = replaced {
            tokio::spawn(async move { old.driver.close().await });
        }
        Ok(opened)
    }

    /// The database, opened, its SSH tunnel connected if it has one.
    async fn ready(&self, root: &Path, id: &str) -> driver::Result<Arc<Opened>> {
        let opened = self.opened(root, id)?;
        if let Some(tunnel) = &opened.tunnel {
            tunnel.ready().await.map_err(|err| err.message())?;
        }
        Ok(opened)
    }

    fn close(&self, root: &Path, id: &str) {
        // Its cursors first: they hold its connections.
        self.lock_cursors().retain(|_, open| open.root != root || open.connection != id);
        let key = (root.to_owned(), id.to_owned());
        let removed = self.open.lock().unwrap_or_else(PoisonError::into_inner).remove(&key);
        if let Some(opened) = removed {
            tokio::spawn(async move { opened.driver.close().await });
        }
    }
}

/// The driver of `target`, and the SSH tunnel it connects through if it
/// is reached through one: the driver then connects to the tunnel.
fn connect(target: &Target) -> driver::Result<(Arc<dyn Driver>, Option<Tunnel>)> {
    let Place::Server(server @ Server { via: Some(hop), .. }) = &target.place else {
        return Ok((driver::open(target)?, None));
    };
    let tunnel = Tunnel::open(hop.clone(), server.host.clone(), server.port)?;
    let local =
        Server { host: "127.0.0.1".into(), port: tunnel.port(), via: None, ..server.clone() };
    let driver = driver::open(&Target { kind: target.kind, place: Place::Server(local) })?;
    Ok((driver, Some(tunnel)))
}

/// The connection `request` is about, if one.
fn connection_of(request: &DatabaseRequest) -> Option<&str> {
    match request {
        DatabaseRequest::Tables { connection, .. }
        | DatabaseRequest::Columns { connection, .. }
        | DatabaseRequest::Rows { connection, .. }
        | DatabaseRequest::Count { connection, .. }
        | DatabaseRequest::Run { connection, .. }
        | DatabaseRequest::CountRun { connection, .. }
        | DatabaseRequest::Value { connection, .. } => Some(connection),
        _ => None,
    }
}

impl Opened {
    fn cached_columns(&self, table: &str) -> Option<Arc<Vec<ColumnInfo>>> {
        self.columns.lock().unwrap_or_else(PoisonError::into_inner).get(table).cloned()
    }

    async fn read_columns(&self, table: &str) -> driver::Result<Arc<Vec<ColumnInfo>>> {
        let columns = Arc::new(self.driver.columns(table).await?);
        let mut cache = self.columns.lock().unwrap_or_else(PoisonError::into_inner);
        cache.insert(table.to_owned(), Arc::clone(&columns));
        Ok(columns)
    }

    fn forget_columns(&self) {
        self.columns.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }
}
