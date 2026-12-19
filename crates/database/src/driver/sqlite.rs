//! SQLite files, through rusqlite: opened read-only, on a blocking thread.
//! A statement running longer than [`STATEMENT_LIMIT`] is interrupted,
//! as the servers stop theirs: the file has one connection.

use std::{
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use futures::{FutureExt, future::BoxFuture};
use protocol::{Cell, ColumnInfo, Page, RowsQuery, TableInfo, TableKind};
use rusqlite::{Connection, InterruptHandle, OpenFlags, types::ValueRef};

use super::{
    Driver, Error, Result, check_order,
    cursor::{self, Started},
    filter, long_text, message, order_by, page, result_column, value_sql, whole_of,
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
            if let Ok(done) = tokio::time::timeout(STATEMENT_LIMIT, job).await {
                return done.map_err(|_| Error::from("Reading the database failed."))?;
            }
            let interrupt = file.interrupt.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(interrupt) = interrupt.as_ref() {
                interrupt.interrupt();
            }
            Err("The statement took too long, and was stopped.".into())
        }
        .boxed()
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

fn quote(name: &str) -> String {
    sql::Dialect::Sqlite.quote(name)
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
                    "SELECT name, type, \"notnull\", dflt_value, pk FROM pragma_table_info(?1)",
                )
                .map_err(message)?;
            let columns: Vec<ColumnInfo> = statement
                .query_map([&table], |row| {
                    let type_name: String = row.get(1)?;
                    let not_null: bool = row.get(2)?;
                    let key: i64 = row.get(4)?;
                    Ok(ColumnInfo {
                        name: row.get(0)?,
                        numeric: numeric(&type_name),
                        binary: type_name.eq_ignore_ascii_case("blob"),
                        type_name: type_name.to_lowercase(),
                        nullable: !not_null,
                        key: key > 0,
                        default: row.get(3)?,
                    })
                })
                .map_err(message)?
                .collect::<std::result::Result<_, _>>()
                .map_err(message)?;
            if columns.is_empty() {
                return Err(Error::NoTable(table));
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
            Ok(order) => order_by(table, order, quote),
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
        let sql = match value_sql(table, key, &selected, quote, |index, _| format!("?{index}")) {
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

fn cell(value: ValueRef<'_>) -> Cell {
    match value {
        ValueRef::Null => Cell::Null,
        ValueRef::Integer(number) => Cell::Number(number.to_string()),
        ValueRef::Real(number) => Cell::Number(number.to_string()),
        ValueRef::Text(bytes) => long_text(&String::from_utf8_lossy(bytes)),
        ValueRef::Blob(bytes) => Cell::Bytes(bytes.len() as u64),
    }
}
