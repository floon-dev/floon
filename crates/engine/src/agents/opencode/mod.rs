//! `OpenCode`: reports its state (OSC 7501), also a question it asks
//! (`state=blocked:kind=question`), as seen with `OpenCode` 2.4. It reports
//! each of its sessions too, with an `id`; the report without one is the
//! program's own.
//!
//! It keeps its sessions in a database, `opencode/opencode.db` in the data
//! folder (`$XDG_DATA_HOME`, else `~/.local/share`, on macOS too), with
//! their folder and title: in the table `session_v2` since `OpenCode` 2,
//! `session` before. `opencode --session <id>` continues one. Their
//! conversations are there too ([`conversation`]).

mod conversation;

use std::path::{Path, PathBuf};

use protocol::{AgentKind, AgentSession};

use self::conversation::{Messages, Session};
use super::{Agent, Transcript, option_value, steps::StepsTranscript};
use crate::history::{SessionFiles, clean, folder_list, open_database};

pub(super) struct OpenCode;

impl Agent for OpenCode {
    fn kind(&self) -> AgentKind {
        AgentKind::OpenCode
    }

    fn names(&self) -> &'static [&'static str] {
        &["opencode"]
    }

    fn markers(&self) -> &'static [&'static str] {
        &["opencode"]
    }

    fn program(&self) -> &'static str {
        "opencode"
    }

    fn resume(&self, id: &str) -> String {
        format!("opencode --session {id}")
    }

    fn session_argument(&self, command: &[String]) -> Option<String> {
        option_value(command, &["--session", "-s"])
    }

    fn sessions(&self, folders: &[PathBuf], _files: &mut SessionFiles) -> Vec<AgentSession> {
        let Some(database) = database() else { return Vec::new() };
        query(&database, folders)
            .inspect_err(|err| tracing::debug!(%err, "cannot read the sessions of OpenCode"))
            .unwrap_or_default()
    }

    fn transcript(&self, id: &str) -> Option<Box<dyn Transcript>> {
        let database = database().filter(|database| database.is_file())?;
        Some(Box::new(StepsTranscript::<Session>::new(id, Messages::new(database, id))))
    }
}

fn database() -> Option<PathBuf> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| std::env::home_dir().map(|home| home.join(".local/share")))?;
    Some(data.join("opencode/opencode.db"))
}

/// Its tables of sessions, the newest first.
const TABLES: [&str; 2] = ["session_v2", "session"];

/// The sessions in `folders`: not archived ones, nor those it started for
/// a task of another (subagents).
fn query(database: &Path, folders: &[PathBuf]) -> rusqlite::Result<Vec<AgentSession>> {
    let Some(connection) = open_database(database) else { return Ok(Vec::new()) };
    let exists = |table: &str| {
        connection
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [table],
                |_| Ok(()),
            )
            .is_ok()
    };
    let Some(table) = TABLES.into_iter().find(|table| exists(table)) else { return Ok(Vec::new()) };
    let mut statement = connection.prepare(&format!(
        "SELECT id, directory, title, time_updated
         FROM {table}
         WHERE parent_id IS NULL
           AND time_archived IS NULL
           AND directory IN (SELECT value FROM json_each(?1))"
    ))?;
    let rows = statement.query_map([folder_list(folders)], |row| {
        let (id, cwd): (String, String) = (row.get(0)?, row.get(1)?);
        // None before its first prompt.
        let title: Option<String> = row.get(2)?;
        // In milliseconds.
        let updated: i64 = row.get(3)?;
        Ok(title.as_deref().and_then(clean).map(|title| AgentSession {
            agent: AgentKind::OpenCode,
            id,
            title,
            cwd: PathBuf::from(cwd),
            branch: None,
            updated: u64::try_from(updated / 1000).unwrap_or(0),
            size: 0,
        }))
    })?;
    Ok(rows.filter_map(Result::ok).flatten().collect())
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::*;
    use crate::agents::tests::args;

    #[test]
    fn command_lines_name_the_session() {
        let named = |list: &[&str]| OpenCode.session_argument(&args(list));
        assert_eq!(named(&["opencode", "--session", "ses_1"]).as_deref(), Some("ses_1"));
        assert_eq!(named(&["opencode", "-s", "ses_2"]).as_deref(), Some("ses_2"));
        assert_eq!(named(&["opencode", "-c"]), None);
    }

    #[test]
    fn sessions_are_read_from_the_database() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("opencode.db");
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE session (id TEXT, parent_id TEXT, directory TEXT, title TEXT,
                time_updated INTEGER, time_archived INTEGER);
             INSERT INTO session VALUES
                ('ses_a', NULL, '/src', 'Red or blue', 20000, NULL),
                ('ses_b', 'ses_a', '/src', 'Subtask', 30000, NULL),
                ('ses_c', NULL, '/src', 'Old', 40000, 41000),
                ('ses_d', NULL, '/other', 'Elsewhere', 50000, NULL);",
        )
        .unwrap();
        let found = |path| {
            let sessions = query(path, &[PathBuf::from("/src")]).unwrap();
            sessions.iter().map(|s| (s.id.clone(), s.title.clone(), s.updated)).collect::<Vec<_>>()
        };
        assert_eq!(found(&path), [("ses_a".to_owned(), "Red or blue".to_owned(), 20)]);

        // Since OpenCode 2, sessions are in a new table; the old one stays.
        db.execute_batch(
            "CREATE TABLE session_v2 (id TEXT, parent_id TEXT, directory TEXT, title TEXT,
                time_updated INTEGER, time_archived INTEGER);
             INSERT INTO session_v2 VALUES
                ('ses_a', NULL, '/src', 'Red or blue', 20000, NULL),
                ('ses_e', NULL, '/src', 'Newer', 60000, NULL),
                ('ses_f', NULL, '/src', NULL, 70000, NULL);",
        )
        .unwrap();
        let mut sessions = found(&path);
        sessions.sort();
        assert_eq!(
            sessions,
            [
                ("ses_a".to_owned(), "Red or blue".to_owned(), 20),
                ("ses_e".to_owned(), "Newer".to_owned(), 60)
            ]
        );
    }
}
