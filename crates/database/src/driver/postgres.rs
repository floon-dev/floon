//! PostgreSQL: how it writes what the server driver asks. Its tables are
//! those of the schema first on the search path, `public` as a rule.

use std::time::Duration;

use protocol::{Cell, ColumnInfo, TableInfo, TableKind};
use sqlx::{
    Decode, PgPool, Postgres as Sql, Row, ValueRef,
    postgres::{PgConnectOptions, PgPoolOptions, PgRow},
};

use super::{MOST_CONNECTIONS, cursor, result_row, server::Dialect};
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
         pg_get_expr(d.adbin, d.adrelid), t.typcategory = 'N', t.typname = 'bytea', \
         a.attgenerated <> '', a.attidentity <> '', \
         CASE WHEN t.typtype = 'd' THEN (WITH RECURSIVE base AS ( \
           SELECT t.typbasetype AS oid UNION ALL \
           SELECT b.typbasetype FROM pg_type b JOIN base USING (oid) WHERE b.typtype = 'd') \
           SELECT format_type(b.oid, -1) FROM pg_type b JOIN base USING (oid) \
           WHERE b.typtype <> 'd') END \
         FROM pg_attribute a JOIN pg_type t ON t.oid = a.atttypid \
         LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum \
         WHERE a.attrelid = (SELECT c.oid FROM pg_class c \
           JOIN pg_namespace n ON n.oid = c.relnamespace \
           WHERE n.nspname = current_schema() AND c.relname = $1) \
         AND a.attnum > 0 AND NOT a.attisdropped ORDER BY a.attnum";
    const FOREIGN: &'static str = "SELECT a.attname::text, r.relname::text, ra.attname::text \
         FROM pg_constraint c \
         CROSS JOIN LATERAL unnest(c.conkey, c.confkey) AS k(attnum, refnum) \
         JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = k.attnum \
         JOIN pg_class r ON r.oid = c.confrelid \
         JOIN pg_attribute ra ON ra.attrelid = c.confrelid AND ra.attnum = k.refnum \
         WHERE c.contype = 'f' AND c.conrelid = (SELECT c.oid FROM pg_class c \
           JOIN pg_namespace n ON n.oid = c.relnamespace \
           WHERE n.nspname = current_schema() AND c.relname = $1) \
         ORDER BY c.conname, a.attnum";
    // What a partitioned table holds is in its partitions.
    const DETAILS: &'static str = "WITH RECURSIVE found AS (SELECT c.oid, c.reltuples, \
           c.relkind FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
           WHERE n.nspname = current_schema() AND c.relname = $1 \
           AND c.relkind IN ('r', 'p', 'v', 'm', 'f')), \
         parts AS (SELECT oid FROM found WHERE relkind IN ('r', 'p', 'm') UNION ALL \
           SELECT i.inhrelid FROM pg_inherits i JOIN parts p ON i.inhparent = p.oid) \
         SELECT CASE WHEN reltuples < 0 OR relkind = 'v' THEN NULL ELSE reltuples::int8 END, \
         (SELECT sum(pg_table_size(oid))::int8 FROM parts), \
         (SELECT sum(pg_indexes_size(oid))::int8 FROM parts), \
         NULL::text, NULL::int8, NULL::int8 FROM found";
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
            .max_connections(MOST_CONNECTIONS)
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
            over: row.try_get(9)?,
            nullable: row.try_get(2)?,
            key: row.try_get(3)?,
            default: row.try_get(4)?,
            numeric: row.try_get(5)?,
            binary: row.try_get(6)?,
            refers: None,
            generated: row.try_get(7)?,
            // An identity, or a serial: its default takes the next number.
            auto: row.try_get::<bool, _>(8)?
                || row
                    .try_get::<Option<String>, _>(4)?
                    .is_some_and(|default| default.starts_with("nextval(")),
        })
    }

    fn text(expression: &str) -> String {
        format!("{expression}::text")
    }

    fn integer(expression: &str) -> String {
        format!("({expression})::int8")
    }

    /// Text, cast to the column's own type, so that an index finds it; but
    /// of any length: a cast to `varchar(5)` cuts what is longer without a
    /// word, where writing it to the column fails; one to a domain does so
    /// too, unless cast to the type it is over.
    fn parameter(index: usize, column: &ColumnInfo) -> String {
        format!("${index}::text::{}", any_length(column.over.as_ref().unwrap_or(&column.type_name)))
    }

    /// By the bytes of its text, whatever the column's collation.
    fn still(index: usize, column: &ColumnInfo) -> String {
        let text = Self::text(&Self::SQL.quote(&column.name));
        format!("{text} COLLATE \"C\" = ${index}::text")
    }

    /// It prepares every statement.
    fn is_unprepared(_: &sqlx::Error) -> bool {
        false
    }

    fn limit(parameters: usize) -> String {
        format!("LIMIT ${} OFFSET ${}", parameters + 1, parameters + 2)
    }

    fn changed(result: &sqlx::postgres::PgQueryResult) -> u64 {
        result.rows_affected()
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

/// The type `name`, as `format_type` writes it, without the length or the
/// precision it is declared with: `character varying(5)[]` is `character
/// varying[]`. `character` and `bit` alone are of one character and one
/// bit: their kind of any length is named otherwise.
fn any_length(name: &str) -> String {
    let (mut kept, mut depth, mut quoted) = (String::new(), 0_u32, false);
    for c in name.chars() {
        match c {
            '"' => quoted = !quoted,
            '(' if !quoted => depth += 1,
            _ => {}
        }
        if depth == 0 {
            kept.push(c);
        }
        if c == ')' && !quoted {
            depth = depth.saturating_sub(1);
        }
    }
    let (base, array) = kept.split_at(kept.find('[').unwrap_or(kept.len()));
    match base {
        "character" => format!("bpchar{array}"),
        "bit" => format!("varbit{array}"),
        _ => kept,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_type_of_any_length() {
        for (name, any) in [
            ("bigint", "bigint"),
            ("character varying(5)", "character varying"),
            ("character varying(5)[]", "character varying[]"),
            ("character(5)", "bpchar"),
            ("bit(4)[]", "varbit[]"),
            ("numeric(12,4)", "numeric"),
            ("timestamp(3) without time zone", "timestamp without time zone"),
            ("\"char\"", "\"char\""),
            ("shop.\"odd (type)\"", "shop.\"odd (type)\""),
        ] {
            assert_eq!(any_length(name), any);
        }
    }
}
