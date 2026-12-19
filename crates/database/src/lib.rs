//! A project's databases: the one its `.env` names and those the user
//! saved for it, read through a [`driver`] per kind of database.
//!
//! [`Databases`] answers every [`DatabaseRequest`]; it knows nothing of
//! who asks, so that any interface can browse through floon's engine.
//! Each database is opened once and kept, with the columns of its tables,
//! until its settings change: a page of rows costs one query.

mod consoles;
mod cursors;
pub mod driver;
mod env;
mod open;
mod policy;
mod saved;
mod ssh;
mod target;

use std::{
    future::Future,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use protocol::{
    ConnectionSource, DatabaseConnection, DatabaseReply, DatabaseRequest, Page, RowsQuery,
    Statement, StatementResult, ValueOf,
};

pub use crate::target::{Hop, HopAuth, Place, Server, Target};
use crate::{
    consoles::Consoles,
    cursors::Cursors,
    driver::{
        Error,
        cursor::{Cursor, Started},
    },
    open::{Open, Opened},
    saved::SavedConnections,
    ssh::SshError,
};

/// The id of the database a project's `.env` names.
pub const ENV_CONNECTION: &str = "env";

/// Longest a request takes before it is given up.
const TIMEOUT: Duration = Duration::from_secs(40);

/// Most rows a page has.
pub const MAX_ROWS: u32 = 5_000;

/// The databases of every project, open or not.
pub struct Databases {
    saved: SavedConnections,
    consoles: Consoles,
    open: Open,
    cursors: Cursors,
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
    /// Saves connections in `file`, and the consoles' texts beside it;
    /// only in memory without one.
    #[must_use]
    pub fn new(file: Option<PathBuf>) -> Self {
        let consoles = file.as_ref().map(|file| file.with_file_name("database-consoles.json"));
        Self {
            saved: SavedConnections::new(file),
            consoles: Consoles::new(consoles),
            open: Open::default(),
            cursors: Cursors::default(),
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
                    .through(root, &connection, &statement, cursor, |cursor| async move {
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
        let ran = self
            .through(root, connection, statement, cursor, |cursor| async move {
                cursor.page(offset, limit).await
            })
            .await?;
        let millis = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
        Ok(match ran {
            Through::Done { changed } => DatabaseReply::Ran {
                cursor: None,
                result: Arc::new(StatementResult::Done { changed }),
                millis,
            },
            Through::Read { id, cursor, read: (rows, more) } => {
                let columns = cursor.columns.clone();
                let page = Page { columns, key: Vec::new(), rows, offset, more };
                let result = Arc::new(StatementResult::Rows { page });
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
        let millis = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
        driver.close().await;
        // What went wrong in the tunnel says more than the driver can.
        let failure = tunnel.as_ref().and_then(|tunnel| tunnel.failure_since(start));
        let server = version.map_err(|err| failure.map_or(err, Error::from))?;
        Ok(DatabaseReply::Tested { server, millis })
    }

    /// Runs `statement`, checked, and reads what `read` reads of it: from
    /// `cursor` while it is open, else from a cursor started again, kept.
    async fn through<T, F, R>(
        &self,
        root: &Path,
        connection: &str,
        statement: &Statement,
        cursor: Option<u64>,
        read: F,
    ) -> driver::Result<Through<T>>
    where
        F: Fn(Arc<Cursor>) -> R,
        R: Future<Output = driver::Result<T>>,
    {
        let opened = self.opened(root, connection)?;
        let sql = policy::checked(opened.target.kind.dialect(), statement)?;
        opened.ready().await?;
        if let Some(id) = cursor
            && let Some(open) = self.cursors.get(&opened, &sql, id)
        {
            match read(Arc::clone(&open)).await {
                // Closed meanwhile: started again.
                Err(Error::Gone) => {}
                read => return Ok(Through::Read { id, cursor: open, read: read? }),
            }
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
                    .through(root, connection, &statement, cursor, |cursor| async move {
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
            opened.close();
        }
    }
}
