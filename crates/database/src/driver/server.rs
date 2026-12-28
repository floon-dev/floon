//! A database server through sqlx: the one driver of MySQL, MariaDB and
//! PostgreSQL. What differs between them, the SQL of their catalogs and
//! how they write a few things, is their [`Dialect`].

use futures::{FutureExt, TryStreamExt, future::BoxFuture};
use protocol::{
    CELL_CHARS, Cell, ColumnInfo, ForeignKey, Page, RowsQuery, TableDetails, TableInfo, VALUE_CHARS,
};
use sqlx::{
    AssertSqlSafe, ColumnIndex, Connection, Database, Decode, Either, Encode, Executor,
    IntoArguments, Pool, Row, Type, query::Query,
};

use super::{
    Driver, Error, Ran, Result, Transaction, Writes, check_order, cursor, edit, filter, order_by,
    page, result_column, sql_message, text_cell, value_sql, whole_cell,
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
    /// The foreign keys of a table, named by its one parameter: each
    /// column's name, and the table and column it refers to.
    const FOREIGN: &'static str;
    /// What it knows of a table, named by its one parameter: its rows as
    /// estimated, the bytes of its rows and of its indexes, its engine,
    /// and when it was made and last changed, in seconds since 1970.
    const DETAILS: &'static str;
    /// Has a connection tell [`Self::DETAILS`] as they are now and not as
    /// kept from before, and undoes that. Older servers refuse it: they
    /// keep nothing.
    const FRESH: Option<[&'static str; 2]> = None;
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
    /// `column` given as text.
    fn parameter(index: usize, column: &ColumnInfo) -> String;

    /// The condition that a key's `column` is the `index`th parameter.
    fn is(index: usize, column: &ColumnInfo) -> String {
        format!("{} = {}", Self::SQL.quote(&column.name), Self::parameter(index, column))
    }

    /// The condition that `column` still holds the `index`th parameter,
    /// the text it was read as: byte by byte.
    fn still(index: usize, column: &ColumnInfo) -> String;

    /// Whether `err` says that the server can't prepare a statement, which
    /// then runs as it is.
    fn is_unprepared(err: &sqlx::Error) -> bool;

    /// The limit and offset of a page, its last two parameters.
    fn limit(parameters: usize) -> String;

    /// Rows a statement changed, as its result says.
    fn changed(result: &<Self::Db as Database>::QueryResult) -> u64;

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
    Option<String>: Type<D::Db> + for<'t> Encode<'t, D::Db>,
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
            let mut columns: Vec<ColumnInfo> =
                rows.iter().map(D::column).collect::<sqlx::Result<_>>().map_err(sql_message)?;
            let foreign = bound::<D>(sqlx::query(D::FOREIGN), &[table])
                .fetch_all(&self.pool)
                .await
                .map_err(sql_message)?;
            for row in &foreign {
                let (name, table, column): (String, String, String) =
                    (row.try_get(0), row.try_get(1), row.try_get(2))
                        .try_into_all()
                        .map_err(sql_message)?;
                if let Some(found) = columns.iter_mut().find(|found| found.name == name) {
                    found.refers.get_or_insert(ForeignKey { table, column });
                }
            }
            Ok(columns)
        }
        .boxed()
    }

    fn details<'a>(&'a self, table: &'a str) -> BoxFuture<'a, Result<TableDetails>> {
        async move {
            let mut connection = self.pool.acquire().await.map_err(sql_message)?;
            if let Some([fresh, _]) = D::FRESH {
                let _ = (&mut *connection).execute(fresh).await;
            }
            let row = bound::<D>(sqlx::query(D::DETAILS), &[table])
                .fetch_optional(&mut *connection)
                .await
                .map_err(sql_message)?;
            if let Some([_, kept]) = D::FRESH {
                let _ = (&mut *connection).execute(kept).await;
            }
            let row = row.ok_or_else(|| Error::NoTable(table.to_owned()))?;
            let number = |index: usize| -> sqlx::Result<Option<u64>> {
                let number: Option<i64> = row.try_get(index)?;
                Ok(number.and_then(|number| u64::try_from(number).ok()))
            };
            let details = || {
                Ok(TableDetails {
                    rows: number(0)?,
                    data: number(1)?,
                    indexes: number(2)?,
                    engine: row.try_get(3)?,
                    created: number(4)?,
                    changed: number(5)?,
                })
            };
            Ok(details().map_err(sql_message)?)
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
                order_by(table, &order, quote::<D>),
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
            let sql = value_sql(table, key, &selected, quote::<D>, D::is)?;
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

    fn begin(&self, writes: Writes) -> BoxFuture<'_, Result<Box<dyn Transaction>>> {
        async move {
            let mut connection = self.pool.acquire().await.map_err(sql_message)?;
            if writes == Writes::Statements {
                connection.close_on_drop();
            }
            let transaction =
                sqlx::Transaction::begin(connection, None).await.map_err(sql_message)?;
            Ok(Box::new(ServerTransaction::<D> { transaction }) as Box<dyn Transaction>)
        }
        .boxed()
    }

    fn run_alone<'a>(&'a self, sql: &'a str) -> BoxFuture<'a, Result<Ran>> {
        async move {
            let mut connection = self.pool.acquire().await.map_err(sql_message)?;
            // It may change its session, as any statement of the user's.
            connection.close_on_drop();
            run_text::<D>(&mut connection, sql).await
        }
        .boxed()
    }

    fn writer(&self) -> edit::Writer {
        edit::Writer { dialect: D::SQL, parameter: D::parameter, is: D::is, still: D::still }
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

/// Three values of a row, read or the first error.
trait TryIntoAll<A, B, C> {
    fn try_into_all(self) -> sqlx::Result<(A, B, C)>;
}

impl<A, B, C> TryIntoAll<A, B, C> for (sqlx::Result<A>, sqlx::Result<B>, sqlx::Result<C>) {
    fn try_into_all(self) -> sqlx::Result<(A, B, C)> {
        Ok((self.0?, self.1?, self.2?))
    }
}

/// A transaction on one of the server's connections.
struct ServerTransaction<D: Dialect> {
    transaction: sqlx::Transaction<'static, D::Db>,
}

impl<D: Dialect> Transaction for ServerTransaction<D>
where
    for<'c> &'c mut <D::Db as Database>::Connection: Executor<'c, Database = D::Db>,
    <D::Db as Database>::Arguments: IntoArguments<D::Db>,
    Option<String>: Type<D::Db> + for<'t> Encode<'t, D::Db>,
    usize: ColumnIndex<<D::Db as Database>::Row>,
{
    fn run<'a>(
        &'a mut self,
        sql: &'a str,
        values: &'a [protocol::Value],
    ) -> BoxFuture<'a, Result<Ran>> {
        async move {
            if values.is_empty() {
                return run_text::<D>(&mut self.transaction, sql).await;
            }
            // Bound values make it a prepared statement: one statement.
            let mut query = sqlx::query(AssertSqlSafe(sql.to_owned()));
            for value in values {
                query = query.bind(match value {
                    protocol::Value::Null => None,
                    protocol::Value::Text(text) => Some(text.clone()),
                });
            }
            collect::<D, _>(&mut self.transaction, query)
                .await
                .map_err(|err| sql_message(err).into())
        }
        .boxed()
    }

    fn step<'a>(&'a mut self, sql: &'a str) -> BoxFuture<'a, Result<Ran>> {
        async move {
            // In a savepoint of its own: PostgreSQL gives up a transaction
            // whole once a statement in it fails, and then answers its
            // commit as if it were done. A savepoint that is gone after
            // tells that the transaction ended.
            let mut step = self
                .transaction
                .begin()
                .await
                .map_err(|err| Error::Over(format!("{OVER} {}", sql_message(err))))?;
            match run_text::<D>(&mut step, sql).await {
                Ok(ran) => match step.commit().await {
                    Ok(()) => Ok(ran),
                    Err(_) => Err(Error::Over(
                        "It ran, and ended the transaction: what came before it is committed."
                            .into(),
                    )),
                },
                Err(err) => match step.rollback().await {
                    Ok(()) => Err(err),
                    Err(_) => Err(Error::Over(format!("{err} {OVER}"))),
                },
            }
        }
        .boxed()
    }

    fn commit(self: Box<Self>) -> BoxFuture<'static, Result<()>> {
        async move { self.transaction.commit().await.map_err(|err| sql_message(err).into()) }
            .boxed()
    }

    fn rollback(self: Box<Self>) -> BoxFuture<'static, Result<()>> {
        async move { self.transaction.rollback().await.map_err(|err| sql_message(err).into()) }
            .boxed()
    }
}

/// Said when the server ended a transaction because a statement failed, as
/// MySQL does to end a deadlock.
const OVER: &str = "The transaction was rolled back.";

/// Runs `sql`, one statement, as text, so that its rows come in the text
/// the cells are read from. It is prepared first: the server refuses a
/// second statement so. What it can't prepare runs as it is, checked to
/// be one.
async fn run_text<D>(connection: &mut <D::Db as Database>::Connection, sql: &str) -> Result<Ran>
where
    D: Dialect,
    for<'c> &'c mut <D::Db as Database>::Connection: Executor<'c, Database = D::Db>,
    usize: ColumnIndex<<D::Db as Database>::Row>,
{
    use sqlx::SqlSafeStr;
    let prepared = connection.prepare(AssertSqlSafe(sql.to_owned()).into_sql_str()).await.map(drop);
    match prepared {
        Err(err) if !D::is_unprepared(&err) => return Err(sql_message(err).into()),
        _ => {}
    }
    let query = sqlx::raw_sql(AssertSqlSafe(sql.to_owned()));
    collect::<D, _>(connection, query).await.map_err(|err| sql_message(err).into())
}

/// What `query` gives on `connection`: its rows, up to [`MOST_ROWS`],
/// and the rows it changed.
async fn collect<'q, D, Q>(
    connection: &mut <D::Db as Database>::Connection,
    query: Q,
) -> sqlx::Result<Ran>
where
    D: Dialect,
    Q: sqlx::Execute<'q, D::Db> + 'q,
    for<'c> &'c mut <D::Db as Database>::Connection: Executor<'c, Database = D::Db>,
    usize: ColumnIndex<<D::Db as Database>::Row>,
{
    let mut ran = Ran::default();
    let mut stream = connection.fetch_many(query);
    while let Some(item) = stream.try_next().await? {
        match item {
            Either::Left(result) => ran.changed += D::changed(&result),
            Either::Right(row) => {
                if ran.columns.is_empty() {
                    ran.columns = columns_of::<D>(&row);
                }
                if !ran.cut {
                    ran.keep(D::values(&row, &ran.columns)?);
                }
            }
        }
    }
    Ok(ran)
}
