//! MySQL and MariaDB, through sqlx.

use std::time::Duration;

use futures::{FutureExt, future::BoxFuture};
use protocol::{CELL_CHARS, Cell, ColumnInfo, Page, RowsQuery, TableInfo, TableKind};
use sqlx::{
    AssertSqlSafe, Decode, Executor, MySql as Sql, MySqlPool, Row, ValueRef,
    mysql::{MySqlConnectOptions, MySqlPoolOptions, MySqlQueryResult, MySqlRow},
};

use super::{
    Driver, Result, check_order, cursor::Started, filter, order_by, page, result_cell, run_on,
    sql_message, text_cell,
};
use crate::target::Server;

/// How every read begins.
const READ_ONLY: &str = "START TRANSACTION READ ONLY";

/// Longest a statement runs, in milliseconds.
const STATEMENT_LIMIT: u32 = 30_000;

pub(super) struct MySql {
    pool: MySqlPool,
}

impl MySql {
    pub fn new(server: &Server) -> Self {
        let options = MySqlConnectOptions::new()
            .host(&server.host)
            .port(server.port)
            .username(&server.user)
            .password(&server.password)
            .database(&server.database)
            .charset("utf8mb4");
        let pool = MySqlPoolOptions::new()
            .max_connections(5)
            .min_connections(0)
            .acquire_timeout(Duration::from_secs(5))
            .idle_timeout(Duration::from_secs(300))
            .after_connect(|connection, _| {
                Box::pin(async move {
                    // MariaDB names it otherwise; neither minds the other's
                    // missing.
                    let limit = format!("SET SESSION MAX_EXECUTION_TIME = {STATEMENT_LIMIT}");
                    let _ = connection.execute(AssertSqlSafe(limit)).await;
                    let seconds = STATEMENT_LIMIT / 1000;
                    let limit = format!("SET SESSION max_statement_time = {seconds}");
                    let _ = connection.execute(AssertSqlSafe(limit)).await;
                    Ok(())
                })
            })
            .connect_lazy_with(options);
        Self { pool }
    }
}

fn quote(name: &str) -> String {
    format!("`{}`", name.replace('`', "``"))
}

const NUMERIC: [&str; 12] = [
    "tinyint",
    "smallint",
    "mediumint",
    "int",
    "integer",
    "bigint",
    "decimal",
    "numeric",
    "float",
    "double",
    "real",
    "year",
];

const BINARY: [&str; 15] = [
    "binary",
    "varbinary",
    "tinyblob",
    "blob",
    "mediumblob",
    "longblob",
    "bit",
    "geometry",
    "point",
    "linestring",
    "polygon",
    "multipoint",
    "multilinestring",
    "multipolygon",
    "geometrycollection",
];

impl Driver for MySql {
    fn tables(&self) -> BoxFuture<'_, Result<Vec<TableInfo>>> {
        async move {
            let rows = sqlx::query(
                "SELECT CAST(TABLE_NAME AS CHAR), CAST(TABLE_TYPE AS CHAR), \
                 CAST(TABLE_ROWS AS SIGNED) FROM information_schema.TABLES \
                 WHERE TABLE_SCHEMA = DATABASE() ORDER BY TABLE_NAME",
            )
            .fetch_all(&self.pool)
            .await
            .map_err(sql_message)?;
            rows.iter()
                .map(|row| {
                    let kind: String = row.try_get(1)?;
                    let rows: Option<i64> = row.try_get(2)?;
                    Ok(TableInfo {
                        name: row.try_get(0)?,
                        kind: if kind.contains("VIEW") {
                            TableKind::View
                        } else {
                            TableKind::Table
                        },
                        rows: rows.and_then(|rows| u64::try_from(rows).ok()),
                    })
                })
                .collect::<std::result::Result<_, sqlx::Error>>()
                .map_err(sql_message)
        }
        .boxed()
    }

    fn columns<'a>(&'a self, table: &'a str) -> BoxFuture<'a, Result<Vec<ColumnInfo>>> {
        async move {
            let rows = sqlx::query(
                "SELECT CAST(COLUMN_NAME AS CHAR), CAST(COLUMN_TYPE AS CHAR), \
                 CAST(DATA_TYPE AS CHAR), CAST(IS_NULLABLE = 'YES' AS SIGNED), \
                 CAST(COLUMN_KEY = 'PRI' AS SIGNED), CAST(COLUMN_DEFAULT AS CHAR) \
                 FROM information_schema.COLUMNS \
                 WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = ? ORDER BY ORDINAL_POSITION",
            )
            .bind(table)
            .fetch_all(&self.pool)
            .await
            .map_err(sql_message)?;
            if rows.is_empty() {
                return Err(format!("There is no table {table}."));
            }
            rows.iter()
                .map(column)
                .collect::<std::result::Result<_, sqlx::Error>>()
                .map_err(sql_message)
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
            let selected: Vec<String> = columns.iter().map(select).collect();
            let sql = format!(
                "SELECT {} FROM {}{}{} LIMIT ? OFFSET ?",
                selected.join(", "),
                quote(table),
                filter(&query.filter),
                order_by(table, order, quote),
            );
            let mut transaction = self.pool.begin_with(READ_ONLY).await.map_err(sql_message)?;
            // Bound values make it a prepared statement: one statement only.
            let rows = sqlx::query(AssertSqlSafe(sql))
                .bind(u64::from(query.limit) + 1)
                .bind(query.offset)
                .fetch_all(&mut *transaction)
                .await
                .map_err(sql_message)?;
            transaction.rollback().await.map_err(sql_message)?;
            let rows = rows.iter().map(|row| cells(row, columns)).collect::<Vec<_>>();
            Ok(page(columns, rows, query))
        }
        .boxed()
    }

    fn count<'a>(&'a self, table: &'a str, condition: &'a str) -> BoxFuture<'a, Result<u64>> {
        async move {
            // The bound limit makes it a prepared statement: one only.
            let sql = format!("SELECT COUNT(*) FROM {}{} LIMIT ?", quote(table), filter(condition));
            let mut transaction = self.pool.begin_with(READ_ONLY).await.map_err(sql_message)?;
            let count: i64 = sqlx::query_scalar(AssertSqlSafe(sql))
                .bind(1_i64)
                .fetch_one(&mut *transaction)
                .await
                .map_err(sql_message)?;
            transaction.rollback().await.map_err(sql_message)?;
            Ok(u64::try_from(count).unwrap_or_default())
        }
        .boxed()
    }

    fn run<'a>(&'a self, sql: &'a str) -> BoxFuture<'a, Result<Started>> {
        run_on(&self.pool, READ_ONLY, sql, result_cells, MySqlQueryResult::rows_affected).boxed()
    }

    fn version(&self) -> BoxFuture<'_, Result<String>> {
        async move {
            let version: String = sqlx::query_scalar("SELECT CAST(VERSION() AS CHAR)")
                .fetch_one(&self.pool)
                .await
                .map_err(sql_message)?;
            Ok(server(&version))
        }
        .boxed()
    }

    fn close(&self) -> BoxFuture<'_, ()> {
        self.pool.close().boxed()
    }
}

/// "MariaDB 11.4.2" of "11.4.2-MariaDB-ubu2404", "MySQL 8.4.0" of "8.4.0".
fn server(version: &str) -> String {
    let number = version.split('-').next().unwrap_or(version);
    let name = if version.contains("MariaDB") { "MariaDB" } else { "MySQL" };
    format!("{name} {number}")
}

fn column(row: &MySqlRow) -> std::result::Result<ColumnInfo, sqlx::Error> {
    let data_type: String = row.try_get(2)?;
    let data_type = data_type.to_lowercase();
    let nullable: i64 = row.try_get(3)?;
    let key: i64 = row.try_get(4)?;
    Ok(ColumnInfo {
        name: row.try_get(0)?,
        type_name: row.try_get(1)?,
        nullable: nullable != 0,
        key: key != 0,
        numeric: NUMERIC.contains(&data_type.as_str()),
        binary: BINARY.contains(&data_type.as_str()),
        default: row.try_get(5)?,
    })
}

/// What is read of a column: its size for binary data, its text cut by
/// the database with its length, a number as text.
fn select(column: &ColumnInfo) -> String {
    let name = quote(&column.name);
    if column.binary {
        format!("CAST(OCTET_LENGTH({name}) AS SIGNED)")
    } else if column.numeric {
        format!("CAST({name} AS CHAR)")
    } else {
        format!("LEFT(CAST({name} AS CHAR), {CELL_CHARS}), CAST(CHAR_LENGTH({name}) AS SIGNED)")
    }
}

fn cells(row: &MySqlRow, columns: &[ColumnInfo]) -> Vec<Cell> {
    let mut index = 0;
    columns
        .iter()
        .map(|column| {
            let cell = if column.binary {
                let size: Option<i64> = row.try_get(index).ok().flatten();
                size.map_or(Cell::Null, |size| Cell::Bytes(u64::try_from(size).unwrap_or_default()))
            } else if column.numeric {
                let text: Option<String> = row.try_get(index).ok().flatten();
                text.map_or(Cell::Null, Cell::Number)
            } else {
                index += 1;
                text_cell(row.try_get(index - 1).ok().flatten(), row.try_get(index).ok().flatten())
            };
            index += 1;
            cell
        })
        .collect()
}

/// The values of a row a statement gave, as the server sent them: text.
fn result_cells(row: &MySqlRow, columns: &[ColumnInfo]) -> Vec<Cell> {
    columns
        .iter()
        .enumerate()
        .map(|(index, column)| match row.try_get_raw(index) {
            Ok(value) if !value.is_null() => <&[u8] as Decode<Sql>>::decode(value)
                .map_or(Cell::Null, |bytes| result_cell(bytes, column)),
            _ => Cell::Null,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_the_server() {
        assert_eq!(super::server("11.4.2-MariaDB-ubu2404"), "MariaDB 11.4.2");
        assert_eq!(super::server("8.4.0"), "MySQL 8.4.0");
    }
}
