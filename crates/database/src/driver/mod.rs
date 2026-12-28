//! Drivers: what reads a kind of database. Each answers the questions of
//! [`Driver`], so that what asks them does not care which database it is;
//! another kind of database is another driver.
//!
//! Rows are read in a read-only transaction, as one prepared statement,
//! of a filter checked to only read: what the user types can neither
//! change data nor run a second statement. A page holds the start of each
//! long value: the servers cut it themselves; SQLite, a local file, is
//! cut as read.
//!
//! What changes a database runs in a [`Transaction`] of its own, once,
//! its values bound: never written into the statement.

pub mod cursor;
pub(crate) mod edit;
mod error;
mod mysql;
mod postgres;
mod server;
mod sqlite;

use std::sync::Arc;

use futures::future::BoxFuture;
use protocol::{
    CELL_CHARS, Cell, ColumnInfo, DatabaseKind, Order, Page, RowsQuery, TableDetails, TableInfo,
    VALUE_CHARS,
};

use crate::target::{Place, Target};

pub use error::{Error, Result};

/// Reads one database.
pub trait Driver: Send + Sync {
    /// Its tables and views, by name.
    fn tables(&self) -> BoxFuture<'_, Result<Vec<TableInfo>>>;

    /// The columns of `table`, in order.
    fn columns<'a>(&'a self, table: &'a str) -> BoxFuture<'a, Result<Vec<ColumnInfo>>>;

    /// The size of `table`, and what else it knows of it.
    fn details<'a>(&'a self, table: &'a str) -> BoxFuture<'a, Result<TableDetails>>;

    /// Rows of `table`, whose columns are `columns`.
    fn rows<'a>(
        &'a self,
        table: &'a str,
        columns: &'a [ColumnInfo],
        query: &'a RowsQuery,
    ) -> BoxFuture<'a, Result<Page>>;

    /// How many rows of `table` meet `filter`.
    fn count<'a>(&'a self, table: &'a str, filter: &'a str) -> BoxFuture<'a, Result<u64>>;

    /// The value of `column` whole, up to [`VALUE_CHARS`], in the row of
    /// `table` whose primary key is `key`: a key column and its value as
    /// text, each.
    fn value<'a>(
        &'a self,
        table: &'a str,
        key: &'a [(&'a ColumnInfo, String)],
        column: &'a ColumnInfo,
    ) -> BoxFuture<'a, Result<Cell>>;

    /// Starts `sql`, one statement, checked by the database as it
    /// prepares it, and run in a read-only transaction.
    fn run<'a>(&'a self, sql: &'a str) -> BoxFuture<'a, Result<cursor::Started>>;

    /// Begins a transaction that may change the database, for `writes`.
    fn begin(&self, writes: Writes) -> BoxFuture<'_, Result<Box<dyn Transaction>>>;

    /// Runs `sql`, one statement of the user's that refuses a
    /// transaction, as `VACUUM`: in none, on a connection let go of after.
    fn run_alone<'a>(&'a self, sql: &'a str) -> BoxFuture<'a, Result<Ran>>;

    /// How it writes the statements that change rows.
    fn writer(&self) -> edit::Writer;

    /// The server and its version, e.g. "PostgreSQL 16.4".
    fn version(&self) -> BoxFuture<'_, Result<String>>;

    /// Lets go of its connections.
    fn close(&self) -> BoxFuture<'_, ()>;
}

/// What a transaction is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Writes {
    /// Edits of rows, by statements floon writes: they leave their
    /// connection as it was.
    Edits,
    /// Statements the user writes. One may change its session for good, as
    /// `USE` and `SET` do, so its connection is closed after: an edit is
    /// never made on it, in another database or without its constraints.
    Statements,
}

/// Connections a server is asked for at most: those of the cursors and
/// the transactions kept open, and some for all else.
pub(crate) const MOST_CONNECTIONS: u32 = 7;

/// Most rows a statement run in a transaction gives: they are all read
/// at once, the transaction being held for more.
pub const MOST_ROWS: usize = 5_000;

/// What a statement run in a transaction gave.
#[derive(Debug, Default)]
pub struct Ran {
    /// Its columns, if it gives rows.
    pub columns: Vec<ColumnInfo>,
    /// Its rows, up to [`MOST_ROWS`].
    pub rows: Vec<cursor::Row>,
    /// It gave more rows than those.
    pub cut: bool,
    /// Bytes of whole long values the rows hold.
    whole: usize,
    /// Rows it changed.
    pub changed: u64,
}

impl Ran {
    /// Keeps `row`, unless there are enough; whole long values only up to
    /// what a cursor keeps of them. Returns whether it was kept.
    fn keep(&mut self, mut row: cursor::Row) -> bool {
        if self.rows.len() == MOST_ROWS {
            self.cut = true;
            return false;
        }
        self.whole += row.whole_bytes();
        if self.whole > cursor::WHOLE_BYTES {
            self.whole -= row.whole_bytes();
            row.whole.clear();
        }
        self.rows.push(row);
        true
    }
}

/// A transaction of one connection, open until committed or rolled back;
/// rolled back if dropped.
pub trait Transaction: Send {
    /// Runs `sql`, one statement, with `values` bound in order.
    fn run<'a>(
        &'a mut self,
        sql: &'a str,
        values: &'a [protocol::Value],
    ) -> BoxFuture<'a, Result<Ran>>;

    /// Runs `sql`, one statement of the user's, others to follow: if it
    /// fails, only what it did is undone. [`Error::Over`] if the
    /// transaction ended with it.
    fn step<'a>(&'a mut self, sql: &'a str) -> BoxFuture<'a, Result<Ran>>;

    fn commit(self: Box<Self>) -> BoxFuture<'static, Result<()>>;

    fn rollback(self: Box<Self>) -> BoxFuture<'static, Result<()>>;
}

/// The driver of `target`; connects when first asked something.
pub fn open(target: &Target) -> Result<Arc<dyn Driver>> {
    Ok(match (&target.place, target.kind) {
        (Place::Server(server), DatabaseKind::MySql | DatabaseKind::MariaDb) => {
            Arc::new(server::ServerDriver::<mysql::MySql>::new(server))
        }
        (Place::Server(server), DatabaseKind::Postgres) => {
            Arc::new(server::ServerDriver::<postgres::Postgres>::new(server))
        }
        (Place::File(path), DatabaseKind::Sqlite) => Arc::new(sqlite::Sqlite::new(path.clone())),
        _ => return Err("This database is not set up right.".into()),
    })
}

/// A value read whole: `text`, cut at [`VALUE_CHARS`] where it was
/// longer, of `chars` characters in all.
fn whole_cell(text: String, chars: u64) -> Cell {
    if chars > VALUE_CHARS as u64 { Cell::Cut { start: text, chars } } else { Cell::Text(text) }
}

/// `text` read whole, cut at [`VALUE_CHARS`].
fn whole_of(text: &str) -> Cell {
    whole_cell(text.chars().take(VALUE_CHARS).collect(), text.chars().count() as u64)
}

/// The statement that reads `selected`, a value's text and length, of
/// the row of `table` whose primary key is `key`; `is` writes that a key's
/// column is the nth value, bound in their order.
fn value_sql(
    table: &str,
    key: &[(&ColumnInfo, String)],
    selected: &str,
    quote: fn(&str) -> String,
    is: fn(usize, &ColumnInfo) -> String,
) -> Result<String> {
    if key.is_empty() {
        return Err("This table has no primary key to find the row by.".into());
    }
    let found: Vec<String> =
        key.iter().enumerate().map(|(index, (key, _))| is(index + 1, key)).collect();
    Ok(format!("SELECT {selected} FROM {} WHERE {}", quote(table), found.join(" AND ")))
}

/// A row a statement gave: each value cut as a page shows it, and the
/// whole text of those cut.
fn result_row<'v>(
    values: impl Iterator<Item = Option<&'v [u8]>>,
    columns: &[ColumnInfo],
) -> cursor::Row {
    let mut row = cursor::Row::default();
    for (index, (value, column)) in values.zip(columns).enumerate() {
        let Some(value) = value else {
            row.cells.push(Cell::Null);
            continue;
        };
        let cell = result_cell(value, column);
        if matches!(cell, Cell::Cut { .. }) {
            let text = String::from_utf8_lossy(value);
            row.whole.push((index, text.chars().take(VALUE_CHARS).collect()));
        }
        row.cells.push(cell);
    }
    row
}

/// A cell of text the database cut at [`CELL_CHARS`], `chars` long in all.
fn text_cell(start: Option<String>, chars: Option<i64>) -> Cell {
    let Some(start) = start else { return Cell::Null };
    let chars = chars.and_then(|chars| u64::try_from(chars).ok()).unwrap_or_default();
    if chars > CELL_CHARS as u64 { Cell::Cut { start, chars } } else { Cell::Text(start) }
}

/// A column of what a statement gives, by its type's name as the
/// database says it, of those it names `numbers` and `bytes`.
fn result_column(name: &str, type_name: &str, numbers: &[&str], bytes: &[&str]) -> ColumnInfo {
    let lower = type_name.to_ascii_lowercase();
    let base = lower.split([' ', '(']).next().unwrap_or_default();
    ColumnInfo {
        name: name.to_owned(),
        numeric: numbers.contains(&base),
        binary: bytes.contains(&base),
        type_name: lower,
        nullable: true,
        ..ColumnInfo::default()
    }
}

/// A value a statement gave, as text or bytes. A column said to be binary
/// may hold text: MySQL says so of every column of a `_bin` collation,
/// such as MariaDB's JSON; its values that read as text show as text.
fn result_cell(value: &[u8], column: &ColumnInfo) -> Cell {
    if column.binary {
        return match std::str::from_utf8(value) {
            Ok(text) if is_text(text) => long_text(text),
            _ => Cell::Bytes(value.len() as u64),
        };
    }
    let text = String::from_utf8_lossy(value);
    if column.numeric {
        return Cell::Number(text.into_owned());
    }
    long_text(&text)
}

/// Whether `text` reads as text: no controls but line breaks and tabs.
fn is_text(text: &str) -> bool {
    !text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
}

/// Text, cut at [`CELL_CHARS`] with its length kept.
fn long_text(text: &str) -> Cell {
    match text.char_indices().nth(CELL_CHARS) {
        Some((cut, _)) => {
            Cell::Cut { start: text[..cut].to_owned(), chars: text.chars().count() as u64 }
        }
        None => Cell::Text(text.to_owned()),
    }
}

/// Checks the columns to sort by, which go into SQL as names.
///
/// The primary key follows, where it is not in it: rows read a page after
/// the other then come in one order, and a row changed stays in place.
fn check_order(columns: &[ColumnInfo], order: &[Order]) -> Result<Vec<Order>> {
    if let Some(order) =
        order.iter().find(|order| !columns.iter().any(|column| column.name == order.column))
    {
        return Err(Error::NoColumn(order.column.clone()));
    }
    let key = columns
        .iter()
        .filter(|column| column.key && !order.iter().any(|order| order.column == column.name))
        .map(|column| Order { column: column.name.clone(), descending: false });
    Ok(order.iter().cloned().chain(key).collect())
}

/// `ORDER BY …` for `order`, names quoted with `quote`. Each column is
/// named with its table: a value read as text may take its column's name,
/// and would be sorted as text.
fn order_by(table: &str, order: &[Order], quote: fn(&str) -> String) -> String {
    if order.is_empty() {
        return String::new();
    }
    let terms: Vec<String> = order
        .iter()
        .map(|order| {
            let direction = if order.descending { " DESC" } else { "" };
            format!("{}.{}{direction}", quote(table), quote(&order.column))
        })
        .collect();
    format!(" ORDER BY {}", terms.join(", "))
}

/// `WHERE (…)` for the user's filter, checked before to only read.
fn filter(filter: &str) -> String {
    let filter = filter.trim().trim_end_matches(';');
    if filter.is_empty() { String::new() } else { format!(" WHERE ({filter})") }
}

/// The indexes of the key's columns.
fn key(columns: &[ColumnInfo]) -> Vec<usize> {
    columns.iter().enumerate().filter(|(_, column)| column.key).map(|(index, _)| index).collect()
}

/// A page of `rows` read with one more than asked: whether more follow.
fn page(columns: &[ColumnInfo], mut rows: Vec<Vec<Cell>>, query: &RowsQuery) -> Page {
    let more = rows.len() > query.limit as usize;
    rows.truncate(query.limit as usize);
    Page { columns: columns.to_vec(), key: key(columns), rows, offset: query.offset, more }
}

/// What went wrong with a server, said plainly where it is a usual
/// mistake, else as the database says it.
fn sql_message(err: sqlx::Error) -> String {
    match &err {
        sqlx::Error::Database(db) => match db.code().as_deref() {
            // Signing in failed.
            Some("28000" | "28P01") => "Wrong user or password.".into(),
            // MySQL's unknown database, PostgreSQL's.
            Some("42000") if db.message().starts_with("Unknown database") => {
                "There is no such database on the server.".into()
            }
            Some("3D000") => "There is no such database on the server.".into(),
            _ => message(db.message()),
        },
        // Refused connections are tried again until the time is up.
        sqlx::Error::PoolTimedOut => "No answer. Is it running?".into(),
        sqlx::Error::Io(io) if io.kind() == std::io::ErrorKind::ConnectionRefused => {
            "No answer. Is it running?".into()
        }
        // Unreachable, or a name that is not known.
        sqlx::Error::Io(_) => "The server can't be reached.".into(),
        _ => message(err),
    }
}

/// A database's error, as it says it, on one line.
fn message(err: impl std::fmt::Display) -> String {
    let text = err.to_string();
    let text = text.strip_prefix("error returned from database: ").unwrap_or(&text);
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_long_text_and_keeps_its_length() {
        assert_eq!(text_cell(None, None), Cell::Null);
        assert_eq!(text_cell(Some("ab".into()), Some(2)), Cell::Text("ab".into()));
        let cut = text_cell(Some("a".repeat(CELL_CHARS)), Some(9000));
        assert!(matches!(cut, Cell::Cut { chars: 9000, .. }));
    }

    #[test]
    fn text_said_to_be_binary_shows_as_text() {
        let blob = result_column("meta_data", "BLOB", &[], &["blob"]);
        let json = br#"{"a": [1, 2]}"#;
        assert_eq!(result_cell(json, &blob), Cell::Text(r#"{"a": [1, 2]}"#.into()));
        assert_eq!(result_cell(b"\x89PNG\r\n\x1a\n", &blob), Cell::Bytes(8));
        assert_eq!(result_cell(b"a\0b", &blob), Cell::Bytes(3));
    }

    #[test]
    fn types_by_their_base_name() {
        let column = result_column("n", "BIGINT UNSIGNED", &["bigint"], &[]);
        assert!(column.numeric && !column.binary);
        assert!(result_column("p", "POINT", &[], &["point"]).binary);
    }

    #[test]
    fn sorts_only_by_columns_it_has() {
        let column = ColumnInfo {
            name: "id".into(),
            type_name: "int".into(),
            nullable: false,
            key: true,
            numeric: true,
            ..ColumnInfo::default()
        };
        let ok = [Order { column: "id".into(), descending: true }];
        assert_eq!(check_order(std::slice::from_ref(&column), &ok).unwrap(), ok);
        // By the key, where nothing else orders.
        let by_key = [Order { column: "id".into(), descending: false }];
        assert_eq!(check_order(std::slice::from_ref(&column), &[]).unwrap(), by_key);
        let bad = [Order { column: "id`; drop".into(), descending: false }];
        assert!(check_order(&[column], &bad).is_err());
        assert_eq!(order_by("t", &ok, |name| format!("`{name}`")), " ORDER BY `t`.`id` DESC");
    }
}
