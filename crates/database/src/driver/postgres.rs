//! PostgreSQL: how it writes what the server driver asks. Its tables are
//! those of the schema first on the search path, `public` as a rule.

use std::time::Duration;

use protocol::{Cell, ColumnInfo, TableInfo, TableKind};
use sqlx::{
    Decode, PgPool, Postgres as Sql, Row, ValueRef,
    postgres::{PgConnectOptions, PgPoolOptions, PgRow},
};

use super::{cursor, result_row, server::Dialect};
use crate::target::Server;

pub(super) struct Postgres;

impl Dialect for Postgres {
    type Db = Sql;

    const SQL: sql::Dialect = sql::Dialect::Postgres;
    const READ_ONLY: &'static str = "BEGIN READ ONLY";
    const TABLES: &'static str = "SELECT c.relname::text, c.relkind IN ('v', 'm'), \
         CASE WHEN c.reltuples < 0 THEN NULL ELSE c.reltuples::int8 END \
         FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
         WHERE n.nspname = current_schema() AND c.relkind IN ('r', 'p', 'v', 'm', 'f') \
         ORDER BY c.relname";
    const COLUMNS: &'static str = "SELECT a.attname::text, format_type(a.atttypid, a.atttypmod), \
         NOT a.attnotnull, \
         EXISTS (SELECT 1 FROM pg_index i WHERE i.indrelid = a.attrelid \
           AND i.indisprimary AND a.attnum = ANY(i.indkey)), \
         pg_get_expr(d.adbin, d.adrelid), t.typcategory = 'N', t.typname = 'bytea' \
         FROM pg_attribute a JOIN pg_type t ON t.oid = a.atttypid \
         LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum \
         WHERE a.attrelid = (SELECT c.oid FROM pg_class c \
           JOIN pg_namespace n ON n.oid = c.relnamespace \
           WHERE n.nspname = current_schema() AND c.relname = $1) \
         AND a.attnum > 0 AND NOT a.attisdropped ORDER BY a.attnum";
    const VERSION: &'static str = "SHOW server_version";
    const NUMBERS: &'static [&'static str] = &[
        "smallint", "integer", "bigint", "int2", "int4", "int8", "float4", "float8", "real",
        "double", "numeric", "decimal", "oid", "money",
    ];
    const BYTES: &'static [&'static str] = &["bytea"];

    fn pool(server: &Server) -> PgPool {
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
        PgPoolOptions::new()
            .max_connections(5)
            .min_connections(0)
            .acquire_timeout(Duration::from_secs(5))
            .idle_timeout(Duration::from_secs(300))
            .connect_lazy_with(options)
    }

    fn table(row: &PgRow) -> sqlx::Result<TableInfo> {
        let view: bool = row.try_get(1)?;
        let rows: Option<i64> = row.try_get(2)?;
        Ok(TableInfo {
            name: row.try_get(0)?,
            kind: if view { TableKind::View } else { TableKind::Table },
            rows: rows.and_then(|rows| u64::try_from(rows).ok()),
        })
    }

    fn column(row: &PgRow) -> sqlx::Result<ColumnInfo> {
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

    fn text(expression: &str) -> String {
        format!("{expression}::text")
    }

    fn integer(expression: &str) -> String {
        format!("({expression})::int8")
    }

    /// Text, cast to the key's own type, so that its index finds the row.
    fn parameter(index: usize, key: &ColumnInfo) -> String {
        format!("${index}::text::{}", key.type_name)
    }

    fn limit(parameters: usize) -> String {
        format!("LIMIT ${} OFFSET ${}", parameters + 1, parameters + 2)
    }

    /// "PostgreSQL 16.4" of "16.4 (Debian 16.4-1.pgdg120+2)".
    fn server(version: &str) -> String {
        let number = version.split_whitespace().next().unwrap_or_default();
        format!("PostgreSQL {number}")
    }

    /// As the server sent them: text; binary data as hex, `\x…`, two
    /// digits a byte.
    fn values(row: &PgRow, columns: &[ColumnInfo]) -> sqlx::Result<cursor::Row> {
        let values = (0..columns.len())
            .map(|index| {
                let value = row.try_get_raw(index)?;
                if value.is_null() {
                    return Ok(None);
                }
                <&str as Decode<Sql>>::decode(value).map(Some).map_err(sqlx::Error::Decode)
            })
            .collect::<sqlx::Result<Vec<_>>>()?;
        // Binary data is not text: only its size is shown.
        let texts = values
            .iter()
            .zip(columns)
            .map(|(text, column)| if column.binary { None } else { text.map(str::as_bytes) });
        let mut row = result_row(texts, columns);
        for ((cell, column), text) in row.cells.iter_mut().zip(columns).zip(&values) {
            if let (true, Some(text)) = (column.binary, text) {
                *cell = Cell::Bytes((text.len().saturating_sub(2) / 2) as u64);
            }
        }
        Ok(row)
    }
}
