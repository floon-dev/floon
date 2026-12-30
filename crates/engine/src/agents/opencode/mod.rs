//! `OpenCode`: reports its state (OSC 7501), also a question it asks
//! (`state=blocked:kind=question`), as seen with `OpenCode` 2.4; floon
//! takes `OpenCode` 2 and later, whose files it reads. It reports
//! each of its sessions too, with an `id`; the report without one is the
//! program's own.
//!
//! It keeps its sessions in a database, `opencode/opencode.db` in the data
//! folder (`$XDG_DATA_HOME`, else `~/.local/share`, on macOS too), with
//! their folder and title, in the table `session_v2`. `opencode --session
//! <id>` continues one. Their
//! conversations are there too ([`conversation`]).

mod conversation;
mod models;
mod prompts;
mod saved;
mod work;

use std::{
    io,
    path::{Path, PathBuf},
};

use protocol::{AgentKind, AgentSession, ModelInUse};
use rusqlite::OptionalExtension;
use serde_json::Value;

use self::conversation::{Messages, Session};
use super::{
    Agent, Form, FormKeys, Snapshot, Transcript, form,
    models::{Catalog, InUse, Switch},
    option_value, program_path, search_path,
    steps::StepsTranscript,
    work::WorkReader,
};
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

    fn prompts(&self) -> &'static dyn term::Prompts {
        &prompts::OpenCodePrompts
    }

    fn start_with(&self, prompt: &str) -> String {
        format!("opencode --prompt={prompt}")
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

    fn work(&self, id: &str) -> Option<Box<dyn WorkReader>> {
        let database = database().filter(|database| database.is_file())?;
        Some(Box::new(work::Reader::new(database, id)))
    }

    fn models(&self, cwd: &Path) -> io::Result<Option<Catalog>> {
        let Some(program) = program_path("opencode") else { return Ok(None) };
        models::catalog(&program, &search_path::get(), cwd).map(Some)
    }

    fn model_in_use(&self, id: &str, catalog: &Catalog) -> InUse {
        database().map_or_else(InUse::default, |database| models::in_use(&database, id, catalog))
    }

    fn switch_model(
        &self,
        session: Option<&str>,
        to: &ModelInUse,
        _from: Option<&ModelInUse>,
    ) -> Option<Switch> {
        models::switch(session?, to)
    }

    fn form(&self, id: &str) -> Option<Form> {
        waiting_form(&database()?, id)
            .inspect_err(|err| tracing::debug!(%err, "cannot read the questions of OpenCode"))
            .ok()?
    }

    fn form_keys(&self) -> FormKeys {
        use term::{KeyCode, KeyInput, Modifiers};
        // Tabs as Claude Code's, but Enter closes a written answer, and
        // Tab moves on from there.
        const WRITTEN_NEXT: [KeyInput; 2] = [
            KeyInput::new(KeyCode::Enter, Modifiers::empty()),
            KeyInput::new(KeyCode::Tab, Modifiers::empty()),
        ];
        FormKeys { written_next: &WRITTEN_NEXT, ..FormKeys::TABS }
    }

    fn export(&self, id: &str) -> io::Result<Snapshot> {
        saved::export_with(&program()?, &search_path::get(), id)
    }

    fn import(&self, snapshot: &Snapshot, folder: &Path) -> io::Result<()> {
        let database = database().ok_or_else(|| not_found("no home folder"))?;
        saved::import_with(&program()?, &search_path::get(), &database, snapshot, folder)
    }
}

/// Where `opencode` is.
fn program() -> io::Result<PathBuf> {
    program_path("opencode").ok_or_else(|| not_found("OpenCode is not installed"))
}

fn not_found(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, message)
}

/// The questions of the last `question` tool of session `id`, while it
/// runs: until the user answers them.
fn waiting_form(database: &Path, id: &str) -> rusqlite::Result<Option<Form>> {
    let Some(connection) = open_database(database) else { return Ok(None) };
    let data: Option<String> = connection
        .query_row(
            "SELECT data FROM session_part
             WHERE session_id = ?1 AND type = 'tool' AND data LIKE '%\"name\":\"question\"%'
             ORDER BY time_created DESC LIMIT 1",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(data.and_then(|data| form_of(&serde_json::from_str(&data).ok()?)))
}

/// The questions of a `question` tool's part, while it runs.
fn form_of(part: &Value) -> Option<Form> {
    if part["name"] != "question" || part["state"]["status"] != "running" {
        return None;
    }
    let questions = form::questions(&part["state"]["input"]["questions"], "multiple")?;
    Some(Form { id: part["id"].as_str()?.to_owned(), questions })
}

fn database() -> Option<PathBuf> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| std::env::home_dir().map(|home| home.join(".local/share")))?;
    Some(data.join("opencode/opencode.db"))
}

/// The sessions in `folders`: not archived ones, nor those it started for
/// a task of another (subagents).
fn query(database: &Path, folders: &[PathBuf]) -> rusqlite::Result<Vec<AgentSession>> {
    let Some(connection) = open_database(database) else { return Ok(Vec::new()) };
    let mut statement = connection.prepare(
        "SELECT id, directory, title, time_updated
         FROM session_v2
         WHERE parent_id IS NULL
           AND time_archived IS NULL
           AND directory IN (SELECT value FROM json_each(?1))",
    )?;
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
    fn a_running_question_tool_waits_for_its_answers() {
        let running: Value = serde_json::from_str(r#"{"type":"tool","id":"6490","name":"question","state":{"status":"running","input":{"questions":[{"question":"Which color do you prefer?","header":"Color","options":[{"label":"Red","description":"A bold, warm color"}]},{"question":"Which fruits do you like?","header":"Fruits","multiple":true,"options":[{"label":"Apple","description":"Crisp and sweet"}]}]}}}"#).unwrap();
        let form = form_of(&running).unwrap();
        assert_eq!(form.id, "6490");
        assert_eq!(form.questions[0].header.as_deref(), Some("Color"));
        assert!(form.questions[1].several);
        let mut done = running;
        done["state"]["status"] = "completed".into();
        assert_eq!(form_of(&done), None);
    }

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
            "CREATE TABLE session_v2 (id TEXT, parent_id TEXT, directory TEXT, title TEXT,
                time_updated INTEGER, time_archived INTEGER);
             INSERT INTO session_v2 VALUES
                ('ses_a', NULL, '/src', 'Red or blue', 20000, NULL),
                ('ses_b', 'ses_a', '/src', 'Subtask', 30000, NULL),
                ('ses_c', NULL, '/src', 'Old', 40000, 41000),
                ('ses_d', NULL, '/other', 'Elsewhere', 50000, NULL),
                ('ses_e', NULL, '/src', NULL, 60000, NULL);",
        )
        .unwrap();
        let sessions = query(&path, &[PathBuf::from("/src")]).unwrap();
        let found: Vec<_> =
            sessions.iter().map(|s| (s.id.as_str(), s.title.as_str(), s.updated)).collect();
        assert_eq!(found, [("ses_a", "Red or blue", 20)]);
    }
}
