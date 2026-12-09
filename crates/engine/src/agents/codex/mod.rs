//! Codex: reports its state (OSC 7501) on its own, also a permission it
//! waits for (`state=blocked:kind=permission`), as seen with Codex 0.172.
//!
//! It keeps its sessions ("threads") in a database, `state_<n>.sqlite` in
//! `~/.codex` (or `$CODEX_HOME`), with their folder, name and branch, and
//! the file of each conversation, its rollout (see [`conversation`]);
//! `codex resume <id>` continues one.

mod conversation;

use std::path::{Path, PathBuf};

use protocol::{AgentKind, AgentSession};

use self::conversation::Rollout;
use super::{
    Agent, Transcript,
    steps::{Lines, StepsTranscript},
};
use crate::history::{SessionFiles, clean, folder_list, open_database};

pub(super) struct Codex;

impl Agent for Codex {
    fn kind(&self) -> AgentKind {
        AgentKind::Codex
    }

    fn names(&self) -> &'static [&'static str] {
        &["codex"]
    }

    fn markers(&self) -> &'static [&'static str] {
        &["@openai/codex"]
    }

    fn program(&self) -> &'static str {
        "codex"
    }

    fn resume(&self, id: &str) -> String {
        format!("codex resume {id}")
    }

    fn session_argument(&self, command: &[String]) -> Option<String> {
        // `codex resume <id>`, options anywhere.
        let mut args = command.iter().skip(1).filter(|arg| !arg.starts_with('-'));
        args.position(|arg| arg == "resume")?;
        args.next().cloned()
    }

    fn sessions(&self, folders: &[PathBuf], _files: &mut SessionFiles) -> Vec<AgentSession> {
        let Some(database) = home().and_then(|home| database(&home)) else { return Vec::new() };
        query(&database, folders)
            .inspect_err(|err| tracing::debug!(%err, "cannot read the sessions of Codex"))
            .unwrap_or_default()
    }

    fn transcript(&self, id: &str) -> Option<Box<dyn Transcript>> {
        let database = home().and_then(|home| database(&home))?;
        let path = rollout(&database, id)
            .inspect_err(|err| tracing::debug!(%err, "cannot find the rollout of a Codex session"))
            .ok()??;
        path.is_file().then(|| {
            Box::new(StepsTranscript::<Rollout>::new(id, Lines::new(path))) as Box<dyn Transcript>
        })
    }
}

/// The file of the session `id`, where its database names one.
fn rollout(database: &Path, id: &str) -> rusqlite::Result<Option<PathBuf>> {
    let Some(connection) = open_database(database) else { return Ok(None) };
    let path: Option<String> = connection
        .query_row("SELECT rollout_path FROM threads WHERE id = ?1", [id], |row| row.get(0))
        .or_else(|err| match err {
            rusqlite::Error::QueryReturnedNoRows => Ok(None),
            err => Err(err),
        })?;
    Ok(path.filter(|path| !path.is_empty()).map(PathBuf::from))
}

/// Where Codex keeps its files.
fn home() -> Option<PathBuf> {
    std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|home| home.join(".codex")))
}

/// The newest of its databases, `state_<n>.sqlite`.
fn database(home: &Path) -> Option<PathBuf> {
    std::fs::read_dir(home)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_str()?.to_owned();
            let version: u32 =
                name.strip_prefix("state_")?.strip_suffix(".sqlite")?.parse().ok()?;
            Some((version, entry.path()))
        })
        .max_by_key(|(version, _)| *version)
        .map(|(_, path)| path)
}

/// The sessions the user started in `folders`: not archived ones, nor
/// those Codex started for itself (subagents).
fn query(database: &Path, folders: &[PathBuf]) -> rusqlite::Result<Vec<AgentSession>> {
    let Some(connection) = open_database(database) else { return Ok(Vec::new()) };
    let mut statement = connection.prepare(
        "SELECT id, cwd, name, title, first_user_message, git_branch, updated_at, rollout_path
         FROM threads
         WHERE archived = 0
           AND attached_thread_parent_id IS NULL
           AND COALESCE(thread_source, 'user') = 'user'
           AND id NOT IN (SELECT child_thread_id FROM thread_spawn_edges)
           AND cwd IN (SELECT value FROM json_each(?1))",
    )?;
    let rows = statement.query_map([folder_list(folders)], |row| {
        let names: [Option<String>; 3] = [row.get(2)?, row.get(3)?, row.get(4)?];
        let file: Option<String> = row.get(7)?;
        let (id, cwd): (String, String) = (row.get(0)?, row.get(1)?);
        let branch: Option<String> = row.get(5)?;
        let updated: i64 = row.get(6)?;
        Ok(names.into_iter().flatten().find_map(|name| clean(&name)).map(|title| AgentSession {
            agent: AgentKind::Codex,
            id,
            title,
            cwd: PathBuf::from(cwd),
            branch: branch.filter(|branch| !branch.is_empty()),
            updated: u64::try_from(updated).unwrap_or(0),
            size: file.and_then(|file| std::fs::metadata(file).ok()).map_or(0, |meta| meta.len()),
        }))
    })?;
    // Rows that do not read are left out, rather than all of them.
    Ok(rows.filter_map(Result::ok).flatten().collect())
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::*;
    use crate::agents::tests::args;

    #[test]
    fn command_lines_name_the_session() {
        let named = |list: &[&str]| Codex.session_argument(&args(list));
        assert_eq!(named(&["codex", "resume", "01a2-b"]).as_deref(), Some("01a2-b"));
        assert_eq!(named(&["codex", "--yolo", "resume", "01a2"]).as_deref(), Some("01a2"));
        assert_eq!(named(&["codex", "resume"]), None);
        assert_eq!(named(&["codex", "fix the resume bug"]), None);
    }

    #[test]
    fn sessions_are_read_from_the_database() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state_5.sqlite");
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE threads (id TEXT, cwd TEXT, name TEXT, title TEXT,
                first_user_message TEXT, git_branch TEXT, updated_at INTEGER,
                rollout_path TEXT, archived INTEGER, attached_thread_parent_id TEXT,
                thread_source TEXT);
             CREATE TABLE thread_spawn_edges (parent_thread_id TEXT, child_thread_id TEXT);
             INSERT INTO threads VALUES
                ('a', '/src', 'Fix login', 'fix the login', 'fix the login', 'main', 20, '/none', 0, NULL, 'user'),
                ('b', '/src', NULL, '', 'add  tests', '', 30, NULL, 0, NULL, 'user'),
                ('c', '/src', 'Old', 'old', 'old', NULL, 10, NULL, 1, NULL, 'user'),
                ('d', '/src', 'Helper', 'x', 'x', NULL, 40, NULL, 0, NULL, 'user'),
                ('e', '/elsewhere', 'Other', 'x', 'x', NULL, 50, NULL, 0, NULL, 'user');
             INSERT INTO thread_spawn_edges VALUES ('a', 'd');",
        )
        .unwrap();
        assert_eq!(database(dir.path()), Some(path.clone()));

        let mut sessions = query(&path, &[PathBuf::from("/src")]).unwrap();
        sessions.sort_by_key(|session| session.updated);
        let found: Vec<(&str, &str, Option<&str>)> = sessions
            .iter()
            .map(|s| (s.id.as_str(), s.title.as_str(), s.branch.as_deref()))
            .collect();
        // The name Codex gave wins; else the first prompt. Archived
        // sessions, subagents and other folders are left out.
        assert_eq!(found, [("a", "Fix login", Some("main")), ("b", "add tests", None)]);
    }
}
