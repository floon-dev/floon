//! MySQL and MariaDB: how they write what the server driver asks.

use std::time::Duration;

use protocol::{ColumnInfo, TableInfo, TableKind};
use sqlx::{
    AssertSqlSafe, Decode, Executor, MySql as Sql, MySqlPool, Row, ValueRef,
    mysql::{MySqlConnectOptions, MySqlDatabaseError, MySqlPoolOptions, MySqlRow},
};

use super::{MOST_CONNECTIONS, cursor, result_row, server::Dialect};
use crate::target::Server;

/// Longest a statement runs, in milliseconds.
const STATEMENT_LIMIT: u32 = 30_000;

pub(super) struct MySql;

impl Dialect for MySql {
    type Db = Sql;

    const SQL: sql::Dialect = sql::Dialect::MySql;
    const READ_ONLY: &'static str = "START TRANSACTION READ ONLY";
    const TABLES: &'static str = "SELECT CAST(TABLE_NAME AS CHAR), CAST(TABLE_TYPE AS CHAR), \
         CAST(TABLE_ROWS AS SIGNED) FROM information_schema.TABLES \
         WHERE TABLE_SCHEMA = DATABASE() ORDER BY TABLE_NAME";
    const COLUMNS: &'static str = "SELECT CAST(COLUMN_NAME AS CHAR), CAST(COLUMN_TYPE AS CHAR), \
         CAST(DATA_TYPE AS CHAR), CAST(IS_NULLABLE = 'YES' AS SIGNED), \
         CAST(COLUMN_KEY = 'PRI' AS SIGNED), CAST(COLUMN_DEFAULT AS CHAR), \
         CAST(EXTRA AS CHAR) \
         FROM information_schema.COLUMNS \
         WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = ? ORDER BY ORDINAL_POSITION";
    const FOREIGN: &'static str = "SELECT CAST(COLUMN_NAME AS CHAR), \
         CAST(REFERENCED_TABLE_NAME AS CHAR), CAST(REFERENCED_COLUMN_NAME AS CHAR) \
         FROM information_schema.KEY_COLUMN_USAGE \
         WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = ? \
         AND REFERENCED_TABLE_NAME IS NOT NULL ORDER BY ORDINAL_POSITION";
    const DETAILS: &'static str = "SELECT CAST(TABLE_ROWS AS SIGNED), \
         CAST(DATA_LENGTH AS SIGNED), CAST(INDEX_LENGTH AS SIGNED), CAST(ENGINE AS CHAR), \
         CAST(UNIX_TIMESTAMP(CREATE_TIME) AS SIGNED), \
         CAST(UNIX_TIMESTAMP(UPDATE_TIME) AS SIGNED) FROM information_schema.TABLES \
         WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = ?";
    /// MySQL 8 keeps them for a day.
    const FRESH: Option<[&'static str; 2]> = Some([
        "SET SESSION information_schema_stats_expiry = 0",
        "SET SESSION information_schema_stats_expiry = DEFAULT",
    ]);
    const VERSION: &'static str = "SELECT CAST(VERSION() AS CHAR)";
    const NUMBERS: &'static [&'static str] = &[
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
        "boolean",
    ];
    const BYTES: &'static [&'static str] = &[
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

    fn pool(server: &Server) -> MySqlPool {
        let options = MySqlConnectOptions::new()
            .host(&server.host)
            .port(server.port)
            .username(&server.user)
            .password(&server.password)
            .database(&server.database)
            .charset("utf8mb4");
        MySqlPoolOptions::new()
            .max_connections(MOST_CONNECTIONS)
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
            .connect_lazy_with(options)
    }

    fn table(row: &MySqlRow) -> sqlx::Result<TableInfo> {
        let kind: String = row.try_get(1)?;
        let rows: Option<i64> = row.try_get(2)?;
        Ok(TableInfo {
            name: row.try_get(0)?,
            kind: if kind.contains("VIEW") { TableKind::View } else { TableKind::Table },
            rows: rows.and_then(|rows| u64::try_from(rows).ok()),
        })
    }

    fn column(row: &MySqlRow) -> sqlx::Result<ColumnInfo> {
        let data_type: String = row.try_get(2)?;
        let data_type = data_type.to_lowercase();
        let nullable: i64 = row.try_get(3)?;
        let key: i64 = row.try_get(4)?;
        let extra: Option<String> = row.try_get(6)?;
        let extra = extra.unwrap_or_default().to_ascii_lowercase();
        Ok(ColumnInfo {
            name: row.try_get(0)?,
            type_name: row.try_get(1)?,
            over: None,
            nullable: nullable != 0,
            key: key != 0,
            numeric: Self::NUMBERS.contains(&data_type.as_str()),
            binary: Self::BYTES.contains(&data_type.as_str()),
            default: row.try_get(5)?,
            refers: None,
            // MySQL says `VIRTUAL GENERATED`, MariaDB `VIRTUAL GENERATED`
            // or `STORED GENERATED`. MySQL's `DEFAULT_GENERATED` is only a
            // default it computes, as CURRENT_TIMESTAMP.
            generated: extra.contains(" generated"),
            auto: extra.contains("auto_increment"),
        })
    }

    fn text(expression: &str) -> String {
        format!("CAST({expression} AS CHAR)")
    }

    fn integer(expression: &str) -> String {
        format!("CAST({expression} AS SIGNED)")
    }

    fn parameter(_: usize, _: &ColumnInfo) -> String {
        "?".to_owned()
    }

    /// As bytes: compared as text, `a` is `A` in most collations, and the
    /// same as `a ` in the rest.
    fn still(_: usize, column: &ColumnInfo) -> String {
        let text = Self::text(&Self::SQL.quote(&column.name));
        format!("CAST({text} AS BINARY) = CAST(? AS BINARY)")
    }

    /// `ER_UNSUPPORTED_PS`: its SQLSTATE is that of many others.
    fn is_unprepared(err: &sqlx::Error) -> bool {
        let sqlx::Error::Database(err) = err else { return false };
        err.try_downcast_ref::<MySqlDatabaseError>().is_some_and(|err| err.number() == 1295)
    }

    fn limit(_: usize) -> String {
        "LIMIT ? OFFSET ?".to_owned()
    }

    fn changed(result: &sqlx::mysql::MySqlQueryResult) -> u64 {
        result.rows_affected()
    }

    /// "MariaDB 11.4.2" of "11.4.2-MariaDB-ubu2404", "MySQL 8.4.0" of "8.4.0".
    fn server(version: &str) -> String {
        let number = version.split('-').next().unwrap_or(version);
        let name = if version.contains("MariaDB") { "MariaDB" } else { "MySQL" };
        format!("{name} {number}")
    }

    /// As the server sent them: text.
    fn values(row: &MySqlRow, columns: &[ColumnInfo]) -> sqlx::Result<cursor::Row> {
        let values = (0..columns.len())
            .map(|index| {
                let value = row.try_get_raw(index)?;
                if value.is_null() {
                    return Ok(None);
                }
                <&[u8] as Decode<Sql>>::decode(value).map(Some).map_err(sqlx::Error::Decode)
            })
            .collect::<sqlx::Result<Vec<_>>>()?;
        Ok(result_row(values.into_iter(), columns))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_server() {
        assert_eq!(MySql::server("11.4.2-MariaDB-ubu2404"), "MariaDB 11.4.2");
        assert_eq!(MySql::server("8.4.0"), "MySQL 8.4.0");
    }
}
