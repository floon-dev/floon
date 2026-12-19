//! A database server through sqlx: the one driver of MySQL, MariaDB and
//! PostgreSQL. What differs between them, the SQL of their catalogs and
//! how they write a few things, is their [`Dialect`].

use futures::{FutureExt, future::BoxFuture};
use protocol::{CELL_CHARS, Cell, ColumnInfo, Page, RowsQuery, TableInfo, VALUE_CHARS};
use sqlx::{
    AssertSqlSafe, ColumnIndex, Database, Decode, Encode, Executor, IntoArguments, Pool, Row, Type,
    query::Query,
};

use super::{
    Driver, Error, Result, check_order, cursor, filter, order_by, page, result_column, sql_message,
    text_cell, value_sql, whole_cell,
};
use crate::target::Server;

/// How one kind of server writes what the driver asks of it.
pub(super) trait Dialect: Send + Sync + 'static {
    type Db: Database;

    const SQL: sql::Dialect;
    /// How every read begins.
    const READ_ONLY: &'static str;
    /// Its tables and views: their names, kinds and rows as estimated.
    const TABLES: &'static str;
    /// The columns of a table, named by its one parameter.
    const COLUMNS: &'static str;
    /// Its version, as it says it.
    const VERSION: &'static str;
    /// Its types of numbers, and of binary data, by their base names.
    const NUMBERS: &'static [&'static str];
    const BYTES: &'static [&'static str];

    /// Connections to `server`, made when first needed.
    fn pool(server: &Server) -> Pool<Self::Db>;

    fn table(row: &<Self::Db as Database>::Row) -> sqlx::Result<TableInfo>;

    fn column(row: &<Self::Db as Database>::Row) -> sqlx::Result<ColumnInfo>;

    /// `expression` as text.
    fn text(expression: &str) -> String;

    /// `expression` as a 64-bit integer.
    fn integer(expression: &str) -> String;

    /// The placeholder of the `index`th parameter, from 1, a value of
    /// `key` given as text.
    fn parameter(index: usize, key: &ColumnInfo) -> String;

    /// The limit and offset of a page, its last two parameters.
    fn limit(parameters: usize) -> String;

    /// "MySQL 8.4.0" of what [`Self::VERSION`] gives.
    fn server(version: &str) -> String;

    /// The values of a row a statement gave.
    fn values(
        row: &<Self::Db as Database>::Row,
        columns: &[ColumnInfo],
    ) -> sqlx::Result<cursor::Row>;
}

pub(super) struct ServerDriver<D: Dialect> {
    pool: Pool<D::Db>,
}

impl<D: Dialect> ServerDriver<D> {
    pub fn new(server: &Server) -> Self {
        Self { pool: D::pool(server) }
    }
}

fn quote<D: Dialect>(name: &str) -> String {
    D::SQL.quote(name)
}

/// What is read of a column for a page: its size for binary data, a
/// number as text, else its text cut at [`CELL_CHARS`] and its length.
fn select<D: Dialect>(column: &ColumnInfo) -> String {
    let name = quote::<D>(&column.name);
    if column.binary {
        D::integer(&format!("OCTET_LENGTH({name})"))
    } else if column.numeric {
        D::text(&name)
    } else {
        cut::<D>(&name, CELL_CHARS)
    }
}

/// The text of `name` cut at `chars`, and its length.
fn cut<D: Dialect>(name: &str, chars: usize) -> String {
    let text = D::text(name);
    format!("LEFT({text}, {chars}), {}", D::integer(&format!("CHAR_LENGTH({text})")))
}

/// The cells of a page's row, read as [`select`] asked.
fn cells<D: Dialect>(
    row: &<D::Db as Database>::Row,
    columns: &[ColumnInfo],
) -> sqlx::Result<Vec<Cell>>
where
    i64: Type<D::Db> + for<'r> Decode<'r, D::Db>,
    String: Type<D::Db> + for<'r> Decode<'r, D::Db>,
    usize: ColumnIndex<<D::Db as Database>::Row>,
{
    let mut index = 0;
    let mut next = || {
        index += 1;
        index - 1
    };
    columns
        .iter()
        .map(|column| {
            Ok(if column.binary {
                let size: Option<i64> = row.try_get(next())?;
                size.map_or(Cell::Null, |size| Cell::Bytes(u64::try_from(size).unwrap_or_default()))
            } else if column.numeric {
                let text: Option<String> = row.try_get(next())?;
                text.map_or(Cell::Null, Cell::Number)
            } else {
                text_cell(row.try_get(next())?, row.try_get(next())?)
            })
        })
        .collect()
}

/// A column of what a statement gives.
fn result_of<D: Dialect>(column: &<D::Db as Database>::Column) -> ColumnInfo {
    use sqlx::{Column, TypeInfo};
    result_column(column.name(), column.type_info().name(), D::NUMBERS, D::BYTES)
}

/// The columns of a row a statement gave.
fn columns_of<D: Dialect>(row: &<D::Db as Database>::Row) -> Vec<ColumnInfo> {
    row.columns().iter().map(result_of::<D>).collect()
}

/// `query` with `values` bound, in order.
fn bound<'q, D: Dialect>(
    mut query: Query<'q, D::Db, <D::Db as Database>::Arguments>,
    values: &[&str],
) -> Query<'q, D::Db, <D::Db as Database>::Arguments>
where
    String: Type<D::Db> + for<'t> Encode<'t, D::Db>,
{
    for value in values {
        query = query.bind((*value).to_owned());
    }
    query
}

impl<D: Dialect> Driver for ServerDriver<D>
where
    for<'c> &'c mut <D::Db as Database>::Connection: Executor<'c, Database = D::Db>,
    <D::Db as Database>::Arguments: IntoArguments<D::Db>,
    i64: Type<D::Db> + for<'t> Encode<'t, D::Db> + for<'r> Decode<'r, D::Db>,
    String: Type<D::Db> + for<'t> Encode<'t, D::Db> + for<'r> Decode<'r, D::Db>,
    usize: ColumnIndex<<D::Db as Database>::Row>,
{
    fn tables(&self) -> BoxFuture<'_, Result<Vec<TableInfo>>> {
        async move {
            let rows = sqlx::query(D::TABLES).fetch_all(&self.pool).await.map_err(sql_message)?;
            let tables = rows.iter().map(D::table).collect::<sqlx::Result<_>>();
            Ok(tables.map_err(sql_message)?)
        }
        .boxed()
    }

    fn columns<'a>(&'a self, table: &'a str) -> BoxFuture<'a, Result<Vec<ColumnInfo>>> {
        async move {
            let rows = bound::<D>(sqlx::query(D::COLUMNS), &[table])
                .fetch_all(&self.pool)
                .await
                .map_err(sql_message)?;
            if rows.is_empty() {
                return Err(Error::NoTable(table.to_owned()));
            }
            let columns = rows.iter().map(D::column).collect::<sqlx::Result<_>>();
            Ok(columns.map_err(sql_message)?)
        }
        .boxed()
    }

    fn rows<'a>(
        &'a self,
        table: &'a str,
        columns: &'a [ColumnInfo],
        query: &'a RowsQuery,
    ) -> BoxFuture<'a, Result<Page>> {
        async move {
            let order = check_order(columns, &query.order)?;
            let selected: Vec<String> = columns.iter().map(select::<D>).collect();
            let sql = format!(
                "SELECT {} FROM {}{}{} {}",
                selected.join(", "),
                quote::<D>(table),
                filter(&query.filter),
                order_by(table, order, quote::<D>),
                D::limit(0),
            );
            let mut transaction = self.pool.begin_with(D::READ_ONLY).await.map_err(sql_message)?;
            // Bound values make it a prepared statement: one statement only.
            let rows = sqlx::query(AssertSqlSafe(sql))
                .bind(i64::from(query.limit) + 1)
                .bind(i64::try_from(query.offset).unwrap_or(i64::MAX))
                .fetch_all(&mut *transaction)
                .await
                .map_err(sql_message)?;
            transaction.rollback().await.map_err(sql_message)?;
            let rows = rows.iter().map(|row| cells::<D>(row, columns)).collect::<sqlx::Result<_>>();
            Ok(page(columns, rows.map_err(sql_message)?, query))
        }
        .boxed()
    }

    fn count<'a>(&'a self, table: &'a str, condition: &'a str) -> BoxFuture<'a, Result<u64>> {
        async move {
            let sql = format!(
                "SELECT COUNT(*) FROM {}{} {}",
                quote::<D>(table),
                filter(condition),
                D::limit(0)
            );
            let mut transaction = self.pool.begin_with(D::READ_ONLY).await.map_err(sql_message)?;
            // Bound values make it a prepared statement: one statement only.
            let row = sqlx::query(AssertSqlSafe(sql))
                .bind(1_i64)
                .bind(0_i64)
                .fetch_one(&mut *transaction)
                .await
                .map_err(sql_message)?;
            transaction.rollback().await.map_err(sql_message)?;
            let count: i64 = row.try_get(0).map_err(sql_message)?;
            Ok(u64::try_from(count).unwrap_or_default())
        }
        .boxed()
    }

    fn value<'a>(
        &'a self,
        table: &'a str,
        key: &'a [(&'a ColumnInfo, String)],
        column: &'a ColumnInfo,
    ) -> BoxFuture<'a, Result<Cell>> {
        async move {
            let selected = cut::<D>(&quote::<D>(&column.name), VALUE_CHARS);
            let sql = value_sql(table, key, &selected, quote::<D>, D::parameter)?;
            let values: Vec<&str> = key.iter().map(|(_, value)| value.as_str()).collect();
            let mut transaction = self.pool.begin_with(D::READ_ONLY).await.map_err(sql_message)?;
            // Bound values make it a prepared statement: one statement only.
            let row = bound::<D>(sqlx::query(AssertSqlSafe(sql)), &values)
                .fetch_optional(&mut *transaction)
                .await
                .map_err(sql_message)?;
            transaction.rollback().await.map_err(sql_message)?;
            let row = row.ok_or(Error::NoRow)?;
            let text: Option<String> = row.try_get(0).map_err(sql_message)?;
            let chars: Option<i64> = row.try_get(1).map_err(sql_message)?;
            let chars = chars.and_then(|chars| u64::try_from(chars).ok()).unwrap_or_default();
            Ok(text.map_or(Cell::Null, |text| whole_cell(text, chars)))
        }
        .boxed()
    }

    fn run<'a>(&'a self, sql: &'a str) -> BoxFuture<'a, Result<cursor::Started>> {
        async move {
            use sqlx::{SqlSafeStr, Statement};
            // Prepared first: the server refuses more than one statement,
            // and names the columns.
            let columns: Vec<ColumnInfo> = {
                let mut connection = self.pool.acquire().await.map_err(sql_message)?;
                let prepared = (&mut *connection)
                    .prepare(AssertSqlSafe(sql.to_owned()).into_sql_str())
                    .await
                    .map_err(sql_message)?;
                prepared.columns().iter().map(result_of::<D>).collect()
            };
            // MySQL names none for some statements that give rows, as
            // `EXPLAIN`: the first row names them.
            let named = (!columns.is_empty()).then_some(columns);
            let (begin, sql) = (D::READ_ONLY, sql.to_owned());
            cursor::server(self.pool.clone(), begin, sql, named, D::values, columns_of::<D>).await
        }
        .boxed()
    }

    fn version(&self) -> BoxFuture<'_, Result<String>> {
        async move {
            let row = sqlx::query(D::VERSION).fetch_one(&self.pool).await.map_err(sql_message)?;
            let version: String = row.try_get(0).map_err(sql_message)?;
            Ok(D::server(&version))
        }
        .boxed()
    }

    fn close(&self) -> BoxFuture<'_, ()> {
        self.pool.close().boxed()
    }
}
