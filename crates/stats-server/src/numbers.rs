//! The sums, in a database: how often each event came on each day, by app,
//! version, system and source. A new kind of event needs nothing new here.

use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError},
};

use rusqlite::{Connection, Result, Row, params};
use serde::Serialize;
use stats::{Day, Event, EventName, Period, Report};

#[derive(Debug)]
pub struct Numbers(Mutex<Connection>);

/// What everyone may see.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Installs {
    /// By app.
    pub apps: BTreeMap<String, u64>,
    /// By the plugin's id.
    pub plugins: BTreeMap<String, u64>,
}

/// For each name its count on every day, from a first to a last.
pub type Series = BTreeMap<String, Vec<u64>>;

/// What tells the names of a [`Series`] apart.
#[derive(Debug, Clone, Copy)]
pub enum By {
    App,
    /// These within their app, as `terminal/linux`.
    Source,
    System,
    Value,
    Version,
}

impl By {
    /// The name, in SQL.
    fn name(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Source => "app || '/' || source",
            Self::System => "app || '/' || os",
            Self::Value => "app || '/' || value",
            Self::Version => "app || '/' || version",
        }
    }
}

/// A day in SQL as [`Day`] counts them, since 1970.
const DAY: &str = "CAST(julianday(day) - julianday('1970-01-01') AS INTEGER)";

impl Numbers {
    pub fn open(path: &Path) -> Result<Self> {
        Self::with(Connection::open(path)?)
    }

    fn with(connection: Connection) -> Result<Self> {
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS counts (
                day TEXT NOT NULL,
                app TEXT NOT NULL,
                version TEXT NOT NULL,
                os TEXT NOT NULL,
                source TEXT NOT NULL,
                event TEXT NOT NULL,
                value TEXT NOT NULL,
                count INTEGER NOT NULL,
                PRIMARY KEY (day, app, version, os, source, event, value)
            ) WITHOUT ROWID",
        )?;
        Ok(Self(Mutex::new(connection)))
    }

    fn connection(&self) -> MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds `events` of `report` to the sums of `day`.
    pub fn add(&self, day: Day, report: &Report, events: &[Event]) -> Result<()> {
        let mut connection = self.connection();
        let change = connection.transaction()?;
        for event in events {
            change.execute(
                "INSERT INTO counts VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT DO UPDATE SET count = count + excluded.count",
                params![
                    day.to_string(),
                    report.app.name(),
                    report.version,
                    report.os,
                    report.source.map_or("", stats::Source::name),
                    event.name.name(),
                    event.value.as_deref().unwrap_or_default(),
                    event.count,
                ],
            )?;
        }
        change.commit()
    }

    pub fn installs(&self) -> Result<Installs> {
        Ok(Installs {
            apps: self.sums("app", EventName::Installed)?,
            plugins: self.sums("value", EventName::PluginInstalled)?,
        })
    }

    /// How often `event` came in all, by `column`.
    fn sums(&self, column: &'static str, event: EventName) -> Result<BTreeMap<String, u64>> {
        let sql = format!("SELECT {column}, SUM(count) FROM counts WHERE event = ?1 GROUP BY 1");
        let connection = self.connection();
        let mut query = connection.prepare(&sql)?;
        query.query_map([event.name()], |row| Ok((row.get(0)?, count(row, 1)?)))?.collect()
    }

    /// The first day with a count.
    pub fn first_day(&self) -> Result<Option<Day>> {
        let sql = format!("SELECT MIN({DAY}) FROM counts");
        let day = |row: &Row| row.get::<_, Option<i64>>(0);
        Ok(self.connection().query_row(&sql, [], day)?.map(|day| Day(day.unsigned_abs())))
    }

    /// How often `event` came, of a `period` if it has one, on each day
    /// `from` the first to the `last`.
    pub fn series(
        &self,
        event: EventName,
        period: Option<Period>,
        by: By,
        from: Day,
        last: Day,
    ) -> Result<Series> {
        let sql = format!(
            "SELECT {}, {DAY}, SUM(count) FROM counts
             WHERE event = ?1 AND (?2 IS NULL OR value = ?2) AND day BETWEEN ?3 AND ?4
             GROUP BY 1, 2",
            by.name()
        );
        let period = period.map(Period::name);
        let days = usize::try_from(last.0 - from.0).unwrap_or_default() + 1;
        let connection = self.connection();
        let mut query = connection.prepare(&sql)?;
        let mut rows =
            query.query(params![event.name(), period, from.to_string(), last.to_string()])?;
        let mut series = Series::new();
        while let Some(row) = rows.next()? {
            let at = usize::try_from(count(row, 1)? - from.0).unwrap_or(usize::MAX);
            let counts = series.entry(row.get(0)?).or_insert_with(|| vec![0; days]);
            if let Some(there) = counts.get_mut(at) {
                *there = count(row, 2)?;
            }
        }
        Ok(series)
    }
}

/// SQLite knows no unsigned numbers.
fn count(row: &Row, column: usize) -> Result<u64> {
    row.get::<_, i64>(column).map(i64::unsigned_abs)
}

#[cfg(test)]
pub fn empty() -> Numbers {
    Numbers::with(Connection::open_in_memory().unwrap()).unwrap()
}

#[cfg(test)]
mod tests {
    use stats::App;

    use super::*;

    #[test]
    fn reports_add_up() {
        let numbers = empty();
        let report = |app| Report {
            app,
            version: "0.7.0".into(),
            os: "linux".into(),
            source: None,
            events: Vec::new(),
        };
        let today = Day(20_819);
        let events = [
            Event::installed(),
            Event::opened(Period::Day),
            Event::opened(Period::Month),
            Event::plugin_installed("notes"),
        ];
        numbers.add(today, &report(App::Terminal), &events).unwrap();
        numbers.add(today, &report(App::Terminal), &events[1..2]).unwrap();
        numbers.add(today.before(1), &report(App::Android), &events[..3]).unwrap();
        let installs = numbers.installs().unwrap();
        assert_eq!(installs.apps, [("android".into(), 1), ("terminal".into(), 1)].into());
        assert_eq!(installs.plugins, [("notes".into(), 1)].into());
        assert_eq!(numbers.first_day().unwrap(), Some(today.before(1)));
        let series =
            |event, period, by| numbers.series(event, period, by, today.before(2), today).unwrap();
        let opened = |period| series(EventName::Opened, Some(period), By::App);
        let both = [("android".into(), vec![0, 1, 0]), ("terminal".into(), vec![0, 0, 2])];
        assert_eq!(opened(Period::Day), both.into());
        assert_eq!(opened(Period::Month)["terminal"], [0, 0, 1]);
        assert!(opened(Period::Week).is_empty());
        let plugins = series(EventName::PluginInstalled, None, By::Value);
        assert_eq!(plugins, [("terminal/notes".into(), vec![0, 0, 1])].into());
        let systems = series(EventName::Installed, None, By::System);
        assert_eq!(systems["android/linux"], [0, 1, 0]);
    }
}
