//! The sums, in a database: how often each event came on each day, by app,
//! version, system and source. A new kind of event needs nothing new here.

use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError},
};

use rusqlite::{Connection, Result, params};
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

/// A line of a table on the page with all numbers.
pub type Line = (String, u64);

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
        let all = Day(0);
        Ok(Installs {
            apps: self.sums("app", EventName::Installed, "", all)?.into_iter().collect(),
            plugins: self
                .sums("value", EventName::PluginInstalled, "%", all)?
                .into_iter()
                .collect(),
        })
    }

    /// How many used each app in the `period` that `day` is in.
    pub fn users(&self, period: Period, day: Day) -> Result<Vec<Line>> {
        let since = match period {
            Period::Day => day,
            Period::Week => day.week(),
            Period::Month => day.month(),
        };
        self.sums("app", EventName::Opened, period.name(), since)
    }

    /// The sums of `event` with a `value` like this since `since`, by
    /// `column`, the largest first.
    pub fn sums(
        &self,
        column: &'static str,
        event: EventName,
        value: &str,
        since: Day,
    ) -> Result<Vec<Line>> {
        let sql = format!(
            "SELECT {column}, SUM(count) FROM counts
             WHERE event = ?1 AND value LIKE ?2 AND day >= ?3
             GROUP BY 1 ORDER BY 2 DESC, 1"
        );
        let connection = self.connection();
        let mut query = connection.prepare(&sql)?;
        query
            .query_map(params![event.name(), value, since.to_string()], |row| {
                let count: i64 = row.get(1)?;
                Ok((row.get(0)?, count.unsigned_abs()))
            })?
            .collect()
    }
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
        assert_eq!(numbers.users(Period::Day, today).unwrap(), [("terminal".into(), 2)]);
        // The phone was opened in December.
        assert_eq!(numbers.users(Period::Month, today).unwrap(), [("terminal".into(), 1)]);
    }
}
