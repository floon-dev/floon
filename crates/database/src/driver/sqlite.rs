//! SQLite files, through rusqlite: opened read-only, on a blocking thread.
//! A statement running longer than [`STATEMENT_LIMIT`] is interrupted,
//! as the servers stop theirs: the file has one connection to read, and
//! each transaction that writes opens one of its own.

use std::{
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use futures::{FutureExt, future::BoxFuture};
use protocol::{Cell, ColumnInfo, ForeignKey, Page, RowsQuery, TableDetails, TableInfo, TableKind};
use rusqlite::{Connection, InterruptHandle, OpenFlags, types::ValueRef};

use super::{
    Driver, Error, Ran, Result, Transaction, Writes, check_order,
    cursor::{self, Started},
    edit, filter, long_text, message, order_by, page, result_column, value_sql, whole_of,
};

/// Longest a statement runs.
const STATEMENT_LIMIT: Duration = Duration::from_secs(30);

pub(super) struct Sqlite {
    file: File,
}

/// The file, and its connection: opened when first asked, one at a time.
#[derive(Clone)]
struct File {
    path: PathBuf,
    connection: Arc<Mutex<Option<Connection>>>,
    /// Stops what the connection runs.
    interrupt: Arc<Mutex<Option<InterruptHandle>>>,
}

impl Sqlite {
    pub fn new(path: PathBuf) -> Self {
        Self { file: File { path, connection: Arc::default(), interrupt: Arc::default() } }
    }

    /// Runs `f` with the connection on a blocking thread.
    fn with<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
    ) -> BoxFuture<'static, Result<T>> {
        self.file.with(f)
    }
}

impl File {
    /// Runs `f` with the connection, opened if it is not, on a blocking
    /// thread; interrupted once it takes too long.
    fn with<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
    ) -> BoxFuture<'static, Result<T>> {
        let file = self.clone();
        async move {
            let job = tokio::task::spawn_blocking({
                let file = file.clone();
                move || {
                    let mut connection =
                        file.connection.lock().unwrap_or_else(PoisonError::into_inner);
                    if connection.is_none() {
                        let opened = open(&file.path)?;
                        *file.interrupt.lock().unwrap_or_else(PoisonError::into_inner) =
                            Some(opened.get_interrupt_handle());
                        *connection = Some(opened);
                    }
                    f(connection.as_ref().expect("opened"))
                }
            });
            let interrupt = Arc::clone(&file.interrupt);
            limited(job, move || {
                if let Some(interrupt) =
                    interrupt.lock().unwrap_or_else(PoisonError::into_inner).as_ref()
                {
                    interrupt.interrupt();
                }
            })
            .await
        }
        .boxed()
    }
}

/// What `job` gives, unless it runs longer than [`STATEMENT_LIMIT`]: then
/// `interrupt` stops it.
async fn limited<T>(
    job: tokio::task::JoinHandle<Result<T>>,
    interrupt: impl FnOnce(),
) -> Result<T> {
    if let Ok(done) = tokio::time::timeout(STATEMENT_LIMIT, job).await {
        return done.map_err(|_| Error::from("Reading the database failed."))?;
    }
    interrupt();
    Err("The statement took too long, and was stopped.".into())
}

/// A transaction that writes, on a connection of its own; rolled back
/// when dropped, as its connection closes.
struct Writing {
    connection: Arc<Mutex<Connection>>,
    interrupt: Arc<InterruptHandle>,
}

impl Writing {
    /// Opens the file to write, in a transaction begun if `begin`.
    fn open(path: &std::path::Path, begin: bool) -> Result<Self> {
        if !path.is_file() {
            return Err(format!("There is no database file at {}.", path.display()).into());
        }
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let connection = Connection::open_with_flags(path, flags).map_err(message)?;
        connection.busy_timeout(Duration::from_secs(5)).map_err(message)?;
        // As Laravel has it: foreign keys hold.
        connection.pragma_update(None, "foreign_keys", true).map_err(message)?;
        if begin {
            connection.execute_batch("BEGIN").map_err(message)?;
        }
        let interrupt = Arc::new(connection.get_interrupt_handle());
        Ok(Self { connection: Arc::new(Mutex::new(connection)), interrupt })
    }

    /// Runs `f` with the connection on a blocking thread, interrupted
    /// once it takes too long.
    fn with<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
    ) -> BoxFuture<'static, Result<T>> {
        let connection = Arc::clone(&self.connection);
        let interrupt = Arc::clone(&self.interrupt);
        let job = tokio::task::spawn_blocking(move || {
            f(&connection.lock().unwrap_or_else(PoisonError::into_inner))
        });
        async move { limited(job, move || interrupt.interrupt()).await }.boxed()
    }
}

impl Transaction for Writing {
    fn run<'a>(
        &'a mut self,
        sql: &'a str,
        values: &'a [protocol::Value],
    ) -> BoxFuture<'a, Result<Ran>> {
        let sql = sql.to_owned();
        let values: Vec<Option<String>> = values
            .iter()
            .map(|value| match value {
                protocol::Value::Null => None,
                protocol::Value::Text(text) => Some(text.clone()),
            })
            .collect();
        self.with(move |connection| {
            // Prepared: more than one statement is refused.
            let mut statement = connection.prepare(&sql).map_err(message)?;
            let names: Vec<String> = statement.column_names().map(str::to_owned).collect();
            let params = rusqlite::params_from_iter(&values);
            let before = connection.total_changes();
            if names.is_empty() {
                statement.execute(params).map_err(message)?;
                return Ok(Ran { changed: changed_since(connection, before), ..Ran::default() });
            }
            let columns: Vec<ColumnInfo> =
                names.iter().map(|name| result_column(name, "", &[], &[])).collect();
            let width = columns.len();
            let mut ran = Ran { columns, ..Ran::default() };
            let mut rows = statement.query(params).map_err(message)?;
            while let Some(row) = rows.next().map_err(message)? {
                let mut kept = cursor::Row::default();
                for index in 0..width {
                    let value = row.get_ref(index).map_err(message)?;
                    let cell = cell(value);
                    if let (Cell::Cut { .. }, ValueRef::Text(bytes)) = (&cell, value) {
                        let text = String::from_utf8_lossy(bytes);
                        kept.whole
                            .push((index, text.chars().take(protocol::VALUE_CHARS).collect()));
                    }
                    kept.cells.push(cell);
                }
                if !ran.keep(kept) {
                    break;
                }
            }
            drop(rows);
            ran.changed = changed_since(connection, before);
            Ok(ran)
        })
    }

    fn step<'a>(&'a mut self, sql: &'a str) -> BoxFuture<'a, Result<Ran>> {
        async move {
            let ran = self.run(sql, &[]).await;
            // A statement that fails undoes only itself, but for a few that
            // roll all back, as `INSERT OR ROLLBACK`, or one interrupted.
            let over = self.with(|connection| Ok(connection.is_autocommit())).await?;
            match ran {
                Err(err) if over => {
                    Err(Error::Over(format!("{err} The transaction was rolled back.")))
                }
                ran => ran,
            }
        }
        .boxed()
    }

    fn commit(self: Box<Self>) -> BoxFuture<'static, Result<()>> {
        self.with(|connection| {
            connection.execute_batch("COMMIT").map_err(|err| message(err).into())
        })
    }

    fn rollback(self: Box<Self>) -> BoxFuture<'static, Result<()>> {
        self.with(|connection| {
            connection.execute_batch("ROLLBACK").map_err(|err| message(err).into())
        })
    }
}

/// Reads what `sql` gives: `limit` rows from `offset`, whether more
/// follow and, with no limit, how many there are.
fn read_statement(
    connection: &Connection,
    sql: &str,
    offset: u64,
    limit: Option<u32>,
) -> Result<(Vec<Vec<Cell>>, bool, u64)> {
    let mut statement = connection.prepare(sql).map_err(message)?;
    let width = statement.column_count();
    let mut rows = statement.query([]).map_err(message)?;
    let (mut position, mut read, mut more) = (0_u64, Vec::new(), false);
    while let Some(row) = rows.next().map_err(message)? {
        position += 1;
        if position <= offset {
            continue;
        }
        let Some(limit) = limit else { continue };
        if read.len() == limit as usize {
            more = true;
            break;
        }
        let cells = (0..width)
            .map(|index| row.get_ref(index).map(cell))
            .collect::<std::result::Result<_, _>>()
            .map_err(message)?;
        read.push(cells);
    }
    Ok((read, more, position))
}

/// The value of row `row` at `column` that `sql` gives, whole.
fn read_value(connection: &Connection, sql: &str, row: u64, column: usize) -> Result<Cell> {
    let mut statement = connection.prepare(sql).map_err(message)?;
    let mut rows = statement.query([]).map_err(message)?;
    for _ in 0..row {
        rows.next().map_err(message)?.ok_or(Error::NoRow)?;
    }
    let found = rows.next().map_err(message)?.ok_or(Error::NoRow)?;
    Ok(match found.get_ref(column).map_err(message)? {
        ValueRef::Text(bytes) => whole_of(&String::from_utf8_lossy(bytes)),
        value => cell(value),
    })
}

fn open(path: &std::path::Path) -> Result<Connection> {
    if !path.is_file() {
        return Err(format!("There is no database file at {}.", path.display()).into());
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = Connection::open_with_flags(path, flags).map_err(message)?;
    connection.busy_timeout(Duration::from_secs(5)).map_err(message)?;
    connection.pragma_update(None, "query_only", true).map_err(message)?;
    Ok(connection)
}

/// Rows the last statement changed, `before` having been changed in all
/// before it: what SQLite tells of a statement that changes none, as
/// `CREATE TABLE`, is of the one before.
fn changed_since(connection: &Connection, before: u64) -> u64 {
    if connection.total_changes() == before { 0 } else { connection.changes() }
}

fn quote(name: &str) -> String {
    sql::Dialect::Sqlite.quote(name)
}

/// The condition that a key's `column` is the `index`th parameter, given
/// as text: SQLite reads it as the column's type, where it has one.
fn is(index: usize, column: &ColumnInfo) -> String {
    let typed = !column.type_name.is_empty() && !column.type_name.contains("blob");
    if typed { format!("{} = ?{index}", quote(&column.name)) } else { still(index, column) }
}

/// The condition that `column` still holds the `index`th parameter, the
/// text it was read as: as text, to the letter's case, or as a number.
fn still(index: usize, column: &ColumnInfo) -> String {
    let name = quote(&column.name);
    format!(
        "({name} = ?{index} COLLATE BINARY OR (typeof({name}) IN ('integer', 'real') \
         AND CAST({name} AS NUMERIC) = ?{index}))"
    )
}

/// Whether a declared type holds numbers, by SQLite's rules of affinity.
fn numeric(type_name: &str) -> bool {
    let upper = type_name.to_uppercase();
    ["INT", "REAL", "FLOA", "DOUB", "NUM", "DEC", "BOOL"].iter().any(|part| upper.contains(part))
}

impl Driver for Sqlite {
    fn tables(&self) -> BoxFuture<'_, Result<Vec<TableInfo>>> {
        self.with(|connection| {
            let mut statement = connection
                .prepare(
                    "SELECT name, type = 'view' FROM sqlite_schema \
                     WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%' ORDER BY name",
                )
                .map_err(message)?;
            let tables = statement
                .query_map([], |row| {
                    let view: bool = row.get(1)?;
                    Ok(TableInfo {
                        name: row.get(0)?,
                        kind: if view { TableKind::View } else { TableKind::Table },
                        rows: None,
                    })
                })
                .map_err(message)?
                .collect::<std::result::Result<_, _>>()
                .map_err(message)?;
            Ok(tables)
        })
    }

    fn columns<'a>(&'a self, table: &'a str) -> BoxFuture<'a, Result<Vec<ColumnInfo>>> {
        let table = table.to_owned();
        self.with(move |connection| {
            let mut statement = connection
                .prepare(
                    "SELECT name, type, \"notnull\", dflt_value, pk, hidden \
                     FROM pragma_table_xinfo(?1) WHERE hidden <> 1",
                )
                .map_err(message)?;
            let mut columns: Vec<ColumnInfo> = statement
                .query_map([&table], |row| {
                    let type_name: String = row.get(1)?;
                    let not_null: bool = row.get(2)?;
                    let key: i64 = row.get(4)?;
                    let hidden: i64 = row.get(5)?;
                    let lower = type_name.to_lowercase();
                    Ok(ColumnInfo {
                        name: row.get(0)?,
                        numeric: numeric(&type_name),
                        binary: type_name.eq_ignore_ascii_case("blob"),
                        // A key of one integer column is the row's id:
                        // given when left out.
                        auto: key == 1 && lower == "integer",
                        type_name: lower,
                        over: None,
                        nullable: !not_null,
                        key: key > 0,
                        default: row.get(3)?,
                        refers: None,
                        // 2 virtual, 3 stored.
                        generated: hidden >= 2,
                    })
                })
                .map_err(message)?
                .collect::<std::result::Result<_, _>>()
                .map_err(message)?;
            if columns.is_empty() {
                return Err(Error::NoTable(table));
            }
            if columns.iter().filter(|column| column.key).count() > 1 {
                // No row id: each is to be given.
                for column in &mut columns {
                    column.auto = false;
                }
            }
            let mut statement = connection
                .prepare("SELECT \"from\", \"table\", \"to\" FROM pragma_foreign_key_list(?1)")
                .map_err(message)?;
            let foreign = statement
                .query_map([&table], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                    ))
                })
                .map_err(message)?
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(message)?;
            for (name, table, to) in foreign {
                // No column named: the other table's primary key.
                let column = match to {
                    Some(to) => to,
                    None => primary_key(connection, &table)?.unwrap_or_else(|| "rowid".into()),
                };
                if let Some(found) = columns.iter_mut().find(|found| found.name == name) {
                    found.refers.get_or_insert(ForeignKey { table, column });
                }
            }
            Ok(columns)
        })
    }

    fn rows<'a>(
        &'a self,
        table: &'a str,
        columns: &'a [ColumnInfo],
        query: &'a RowsQuery,
    ) -> BoxFuture<'a, Result<Page>> {
        let order = match check_order(columns, &query.order) {
            Ok(order) => order_by(table, &order, quote),
            Err(err) => return async move { Err(err) }.boxed(),
        };
        let selected: Vec<String> = columns.iter().map(|column| quote(&column.name)).collect();
        let sql = format!(
            "SELECT {} FROM {}{}{order} LIMIT ?1 OFFSET ?2",
            selected.join(", "),
            quote(table),
            filter(&query.filter),
        );
        let (limit, offset) = (i64::from(query.limit) + 1, query.offset);
        let width = columns.len();
        let read = self.with(move |connection| {
            // Prepared: more than one statement is refused.
            let mut statement = connection.prepare(&sql).map_err(message)?;
            let offset = i64::try_from(offset).unwrap_or(i64::MAX);
            let mut rows = statement.query([limit, offset]).map_err(message)?;
            let mut read = Vec::new();
            while let Some(row) = rows.next().map_err(message)? {
                let cells = (0..width)
                    .map(|index| row.get_ref(index).map(cell))
                    .collect::<std::result::Result<_, _>>()
                    .map_err(message)?;
                read.push(cells);
            }
            Ok(read)
        });
        async move { Ok(page(columns, read.await?, query)) }.boxed()
    }

    fn details<'a>(&'a self, table: &'a str) -> BoxFuture<'a, Result<TableDetails>> {
        let table = table.to_owned();
        self.with(move |connection| {
            let there = "SELECT COUNT(*) FROM sqlite_schema \
                         WHERE name = ?1 AND type IN ('table', 'view')";
            let there: i64 =
                connection.query_row(there, [&table], |row| row.get(0)).map_err(message)?;
            if there == 0 {
                return Err(Error::NoTable(table));
            }
            // The pages of the table alone are read, not the whole file.
            let size = |of: &str| -> Result<Option<u64>> {
                let sql = format!(
                    "SELECT SUM(pgsize) FROM dbstat WHERE aggregate = TRUE AND name IN \
                     (SELECT name FROM sqlite_schema WHERE type = '{of}' AND tbl_name = ?1)"
                );
                let size: Option<i64> =
                    connection.query_row(&sql, [&table], |row| row.get(0)).map_err(message)?;
                Ok(size.and_then(|size| u64::try_from(size).ok()))
            };
            let data = size("table")?;
            let indexes = size("index")?.or(data.map(|_| 0));
            Ok(TableDetails { data, indexes, ..TableDetails::default() })
        })
    }

    fn count<'a>(&'a self, table: &'a str, condition: &'a str) -> BoxFuture<'a, Result<u64>> {
        let sql = format!("SELECT COUNT(*) FROM {}{}", quote(table), filter(condition));
        self.with(move |connection| {
            // Prepared: more than one statement is refused.
            let count: i64 = connection.query_row(&sql, [], |row| row.get(0)).map_err(message)?;
            Ok(u64::try_from(count).unwrap_or_default())
        })
    }

    fn value<'a>(
        &'a self,
        table: &'a str,
        key: &'a [(&'a ColumnInfo, String)],
        column: &'a ColumnInfo,
    ) -> BoxFuture<'a, Result<Cell>> {
        let selected = format!("CAST({} AS TEXT)", quote(&column.name));
        let sql = match value_sql(table, key, &selected, quote, is) {
            Ok(sql) => sql,
            Err(err) => return async move { Err(err) }.boxed(),
        };
        let values: Vec<String> = key.iter().map(|(_, value)| value.clone()).collect();
        self.with(move |connection| {
            // Prepared: more than one statement is refused.
            let mut statement = connection.prepare(&sql).map_err(message)?;
            let mut rows = statement.query(rusqlite::params_from_iter(&values)).map_err(message)?;
            let row = rows.next().map_err(message)?.ok_or(Error::NoRow)?;
            let text: Option<String> = row.get(0).map_err(message)?;
            Ok(text.map_or(Cell::Null, |text| whole_of(&text)))
        })
    }

    fn run<'a>(&'a self, sql: &'a str) -> BoxFuture<'a, Result<Started>> {
        let sql = sql.to_owned();
        let file = self.file.clone();
        // Prepared: more than one statement is refused; the connection
        // is read-only, so nothing it runs changes the file.
        let prepared = self.with({
            let sql = sql.clone();
            move |connection| {
                let statement = connection.prepare(&sql).map_err(message)?;
                let names = statement.column_names().map(str::to_owned).collect();
                Ok::<Vec<String>, Error>(names)
            }
        });
        async move {
            let names = prepared.await?;
            if names.is_empty() {
                let changed = file
                    .with(move |connection| Ok(connection.execute(&sql, []).map_err(message)?))
                    .await?;
                return Ok(Started::Done { changed: changed as u64 });
            }
            // Its values say what they are, whatever the column's type.
            let columns = names.iter().map(|name| result_column(name, "", &[], &[])).collect();
            let read = {
                let (sql, file) = (sql.clone(), file.clone());
                move |offset, limit| {
                    let sql = sql.clone();
                    file.with(move |connection| read_statement(connection, &sql, offset, limit))
                }
            };
            let value = move |row, column| {
                let sql = sql.clone();
                file.with(move |connection| read_value(connection, &sql, row, column))
            };
            let cursor = cursor::reread(columns, read, value);
            Ok(Started::Rows(cursor))
        }
        .boxed()
    }

    fn begin(&self, _: Writes) -> BoxFuture<'_, Result<Box<dyn Transaction>>> {
        let path = self.file.path.clone();
        async move {
            let writing = tokio::task::spawn_blocking(move || Writing::open(&path, true))
                .await
                .map_err(|_| Error::from("Opening the database failed."))??;
            Ok(Box::new(writing) as Box<dyn Transaction>)
        }
        .boxed()
    }

    fn run_alone<'a>(&'a self, sql: &'a str) -> BoxFuture<'a, Result<Ran>> {
        let path = self.file.path.clone();
        async move {
            let mut writing = tokio::task::spawn_blocking(move || Writing::open(&path, false))
                .await
                .map_err(|_| Error::from("Opening the database failed."))??;
            writing.run(sql, &[]).await
        }
        .boxed()
    }

    fn writer(&self) -> edit::Writer {
        edit::Writer {
            dialect: sql::Dialect::Sqlite,
            parameter: |index, _| format!("?{index}"),
            is,
            still,
        }
    }

    fn version(&self) -> BoxFuture<'_, Result<String>> {
        self.with(|connection| {
            let version: String = connection
                .query_row("SELECT sqlite_version()", [], |row| row.get(0))
                .map_err(message)?;
            Ok(format!("SQLite {version}"))
        })
    }

    fn close(&self) -> BoxFuture<'_, ()> {
        let connection = Arc::clone(&self.file.connection);
        async move {
            let _ = tokio::task::spawn_blocking(move || {
                connection.lock().unwrap_or_else(PoisonError::into_inner).take();
            })
            .await;
        }
        .boxed()
    }
}

/// The first column of `table`'s primary key, if it has one.
fn primary_key(connection: &Connection, table: &str) -> Result<Option<String>> {
    let found = connection
        .query_row("SELECT name FROM pragma_table_info(?1) WHERE pk = 1", [table], |row| row.get(0))
        .map(Some)
        .or_else(|err| match err {
            rusqlite::Error::QueryReturnedNoRows => Ok(None),
            err => Err(err),
        });
    found.map_err(|err| message(err).into())
}

fn cell(value: ValueRef<'_>) -> Cell {
    match value {
        ValueRef::Null => Cell::Null,
        ValueRef::Integer(number) => Cell::Number(number.to_string()),
        // `1.0`, not `1`, which is another value; and all its digits.
        ValueRef::Real(number) => Cell::Number(format!("{number:?}")),
        ValueRef::Text(bytes) => long_text(&String::from_utf8_lossy(bytes)),
        ValueRef::Blob(bytes) => Cell::Bytes(bytes.len() as u64),
    }
}
