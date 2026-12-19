//! PostgreSQL, through sqlx: the tables of the schema first on the search
//! path, `public` as a rule.

use std::time::Duration;

use futures::{FutureExt, future::BoxFuture};
use protocol::{CELL_CHARS, Cell, ColumnInfo, Page, RowsQuery, TableInfo, TableKind, VALUE_CHARS};
use sqlx::{
    AssertSqlSafe, Decode, PgPool, Postgres as Sql, Row, ValueRef,
    postgres::{PgConnectOptions, PgPoolOptions, PgQueryResult, PgRow},
};

use super::{
    Driver, Result, check_order,
    cursor::{self, Started},
    filter, order_by, page, result_row, run_on, sql_message, text_cell, value_sql, whole_cell,
};
use crate::target::Server;

/// How every read begins.
const READ_ONLY: &str = "BEGIN READ ONLY";

/// What a value read whole selects of column `name`: its text, cut at
/// [`VALUE_CHARS`], and its length.
fn whole_selected(name: &str) -> String {
    format!("left({name}::text, {VALUE_CHARS}), char_length({name}::text)::int8")
}

/// The placeholder of a key's value: text, cast to the key's own type, so
/// that its index finds the row.
const PARAMETER: fn(usize, &ColumnInfo) -> String =
    |index, key| format!("${index}::text::{}", key.type_name);

pub(super) struct Postgres {
    pool: PgPool,
}

impl Postgres {
    pub fn new(server: &Server) -> Self {
        let mut options = PgConnectOptions::new()
            .host(&server.host)
            .port(server.port)
            .application_name(meta::APP_NAME)
            .options([("statement_timeout", "30s")]);
        if !server.user.is_empty() {
            options = options.username(&server.user);
        }
        if !server.password.is_empty() {
            options = options.password(&server.password);
        }
        if !server.database.is_empty() {
            options = options.database(&server.database);
        }
        let pool = PgPoolOptions::new()
            .max_connections(5)
            .min_connections(0)
            .acquire_timeout(Duration::from_secs(5))
            .idle_timeout(Duration::from_secs(300))
            .connect_lazy_with(options);
        Self { pool }
    }
}

fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

impl Driver for Postgres {
    fn tables(&self) -> BoxFuture<'_, Result<Vec<TableInfo>>> {
        async move {
            let rows = sqlx::query(
                "SELECT c.relname::text, c.relkind IN ('v', 'm'), \
                 CASE WHEN c.reltuples < 0 THEN NULL ELSE c.reltuples::int8 END \
                 FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
                 WHERE n.nspname = current_schema() AND c.relkind IN ('r', 'p', 'v', 'm', 'f') \
                 ORDER BY c.relname",
            )
            .fetch_all(&self.pool)
            .await
            .map_err(sql_message)?;
            rows.iter()
                .map(|row| {
                    let view: bool = row.try_get(1)?;
                    let rows: Option<i64> = row.try_get(2)?;
                    Ok(TableInfo {
                        name: row.try_get(0)?,
                        kind: if view { TableKind::View } else { TableKind::Table },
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
                "SELECT a.attname::text, format_type(a.atttypid, a.atttypmod), NOT a.attnotnull, \
                 EXISTS (SELECT 1 FROM pg_index i WHERE i.indrelid = a.attrelid \
                   AND i.indisprimary AND a.attnum = ANY(i.indkey)), \
                 pg_get_expr(d.adbin, d.adrelid), t.typcategory = 'N', t.typname = 'bytea' \
                 FROM pg_attribute a JOIN pg_type t ON t.oid = a.atttypid \
                 LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum \
                 WHERE a.attrelid = (SELECT c.oid FROM pg_class c \
                   JOIN pg_namespace n ON n.oid = c.relnamespace \
                   WHERE n.nspname = current_schema() AND c.relname = $1) \
                 AND a.attnum > 0 AND NOT a.attisdropped ORDER BY a.attnum",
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
                "SELECT {} FROM {}{}{} LIMIT $1 OFFSET $2",
                selected.join(", "),
                quote(table),
                filter(&query.filter),
                order_by(table, order, quote),
            );
            let mut transaction = self.pool.begin_with(READ_ONLY).await.map_err(sql_message)?;
            let limit = i64::from(query.limit) + 1;
            let offset = i64::try_from(query.offset).unwrap_or(i64::MAX);
            // Bound values make it a prepared statement: one statement only.
            let rows = sqlx::query(AssertSqlSafe(sql))
                .bind(limit)
                .bind(offset)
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
            let sql =
                format!("SELECT COUNT(*) FROM {}{} LIMIT $1", quote(table), filter(condition));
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

    fn value<'a>(
        &'a self,
        table: &'a str,
        key: &'a [(&'a ColumnInfo, String)],
        column: &'a ColumnInfo,
    ) -> BoxFuture<'a, Result<Cell>> {
        async move {
            let name = quote(&column.name);
            let sql = value_sql(table, key, &whole_selected(&name), quote, PARAMETER)?;
            let mut transaction = self.pool.begin_with(READ_ONLY).await.map_err(sql_message)?;
            // Bound values make it a prepared statement: one statement only.
            let mut query = sqlx::query(AssertSqlSafe(sql));
            for (_, value) in key {
                query = query.bind(value);
            }
            let row = query.fetch_optional(&mut *transaction).await.map_err(sql_message)?;
            transaction.rollback().await.map_err(sql_message)?;
            let row = row.ok_or("That row is no longer there.")?;
            let text: Option<String> = row.try_get(0).map_err(sql_message)?;
            let chars: Option<i64> = row.try_get(1).map_err(sql_message)?;
            let chars = chars.and_then(|chars| u64::try_from(chars).ok()).unwrap_or_default();
            Ok(text.map_or(Cell::Null, |text| whole_cell(text, chars)))
        }
        .boxed()
    }

    fn run<'a>(&'a self, sql: &'a str) -> BoxFuture<'a, Result<Started>> {
        run_on(&self.pool, READ_ONLY, sql, result_cells, PgQueryResult::rows_affected).boxed()
    }

    fn version(&self) -> BoxFuture<'_, Result<String>> {
        async move {
            let version: String = sqlx::query_scalar("SHOW server_version")
                .fetch_one(&self.pool)
                .await
                .map_err(sql_message)?;
            // "16.4 (Debian 16.4-1.pgdg120+2)"
            let number = version.split_whitespace().next().unwrap_or_default();
            Ok(format!("PostgreSQL {number}"))
        }
        .boxed()
    }

    fn close(&self) -> BoxFuture<'_, ()> {
        self.pool.close().boxed()
    }
}

fn column(row: &PgRow) -> std::result::Result<ColumnInfo, sqlx::Error> {
    Ok(ColumnInfo {
        name: row.try_get(0)?,
        type_name: row.try_get(1)?,
        nullable: row.try_get(2)?,
        key: row.try_get(3)?,
        default: row.try_get(4)?,
        numeric: row.try_get(5)?,
        binary: row.try_get(6)?,
    })
}

/// What is read of a column: its size for binary data, its text cut by
/// the database with its length, a number as text.
fn select(column: &ColumnInfo) -> String {
    let name = quote(&column.name);
    if column.binary {
        format!("octet_length({name})::int8")
    } else if column.numeric {
        format!("{name}::text")
    } else {
        format!("left({name}::text, {CELL_CHARS}), char_length({name}::text)::int8")
    }
}

fn cells(row: &PgRow, columns: &[ColumnInfo]) -> Vec<Cell> {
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

/// The values of a row a statement gave, as the server sent them: text;
/// binary data as hex, `\x…`, two digits a byte.
fn result_cells(row: &PgRow, columns: &[ColumnInfo]) -> cursor::Row {
    let values = (0..columns.len()).map(|index| match row.try_get_raw(index) {
        Ok(value) if !value.is_null() => <&str as Decode<Sql>>::decode(value).ok(),
        _ => None,
    });
    let mut row = result_row(values.clone().map(|text| text.map(str::as_bytes)), columns);
    // Binary data comes as hex, `\x…`, two digits a byte.
    for ((cell, column), text) in row.cells.iter_mut().zip(columns).zip(values) {
        if let (true, Some(text)) = (column.binary, text) {
            *cell = Cell::Bytes((text.len().saturating_sub(2) / 2) as u64);
        }
    }
    row
}
