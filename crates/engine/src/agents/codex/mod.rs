//! Codex: reports its state (OSC 7501) on its own, also a permission it
//! waits for (`state=blocked:kind=permission`), as seen with Codex 0.172.
//!
//! It keeps its sessions ("threads") in a database, `state_<n>.sqlite` in
//! `~/.codex` (or `$CODEX_HOME`), with their folder, name and branch, and
//! the file of each conversation, its rollout (see [`conversation`]);
//! `codex resume <id>` continues one.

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
use serde_json::Value;
use term::{KeyCode, KeyInput, Modifiers};

use self::conversation::{Rollout, reply_answers};
use super::{
    Agent, Form, FormKeys, Snapshot, Transcript,
    form::{self, FormQuestion, Opener},
    models::{Catalog, InUse, Switch},
    search_path,
    steps::{Lines, StepsTranscript},
    work::{LinesReader, WorkReader},
};
use crate::history::{SessionFiles, clean, folder_list, json_lines, open_database, read_tail};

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

    fn prompts(&self) -> &'static dyn term::Prompts {
        &prompts::CodexPrompts
    }

    fn start_with(&self, prompt: &str) -> String {
        format!("codex -- {prompt}")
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

    fn work(&self, id: &str) -> Option<Box<dyn WorkReader>> {
        let database = home().and_then(|home| database(&home))?;
        let path = rollout(&database, id).ok()?.filter(|path| path.is_file())?;
        let id = id.to_owned();
        Some(Box::new(LinesReader::<work::Lines>::new(path, move || {
            work::helpers(&database, &id)
                .inspect_err(|err| tracing::debug!(%err, "cannot read the helpers of Codex"))
                .unwrap_or_default()
        })))
    }

    fn models(&self, _cwd: &Path) -> io::Result<Option<Catalog>> {
        let program = super::program_path("codex");
        models::catalog(program.as_deref(), &search_path::get(), &home_dir()?).map(Some)
    }

    fn model_in_use(&self, id: &str, catalog: &Catalog) -> InUse {
        let database = home().and_then(|home| database(&home));
        database.map_or_else(InUse::default, |database| models::in_use(&database, id, catalog))
    }

    fn switch_model(
        &self,
        _session: Option<&str>,
        to: &ModelInUse,
        from: Option<&ModelInUse>,
    ) -> Option<Switch> {
        Some(models::switch(to, from))
    }

    fn form(&self, id: &str) -> Option<Form> {
        let database = home().and_then(|home| database(&home))?;
        let path = rollout(&database, id).ok()??;
        waiting_form(&read_tail(&path, FORM_TAIL)?)
    }

    fn form_keys(&self) -> FormKeys {
        const WRITTEN_NEXT: [KeyInput; 1] = [KeyInput::new(KeyCode::Enter, Modifiers::empty())];
        FormKeys {
            open: Some(Opener {
                key: KeyInput::new(KeyCode::Left, Modifiers::SHIFT),
                open: "shift+→ main prompt",
                waiting: "shift+← to answer",
            }),
            next: KeyInput::new(KeyCode::Tab, Modifiers::empty()),
            // Each question takes its answer by itself, a written one with
            // Enter.
            written_next: &WRITTEN_NEXT,
            review: false,
        }
    }

    fn asks_while_working(&self) -> bool {
        true
    }

    fn export(&self, id: &str) -> io::Result<Snapshot> {
        saved::export_in(&home_dir()?, id)
    }

    fn import(&self, snapshot: &Snapshot, _folder: &Path) -> io::Result<()> {
        // Codex continues a session by its id, in the folder it is
        // started in.
        saved::import_in(&home_dir()?, snapshot)
    }
}

/// [`home`], which there must be.
fn home_dir() -> io::Result<PathBuf> {
    home().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no home folder"))
}

/// The end of a rollout where a question it waits for is: the last lines
/// written.
const FORM_TAIL: u64 = 256 * 1024;

/// The questions of the last `request_user_input_async` call in `tail`,
/// the end of a rollout, while the user has not answered them all: each
/// answer comes in a reply of its own, which names its question.
fn waiting_form(tail: &str) -> Option<Form> {
    let mut asked = None;
    let mut answered = Vec::new();
    for line in json_lines(tail) {
        let payload = &line["payload"];
        match (line["type"].as_str(), payload["type"].as_str()) {
            (Some("response_item"), Some("function_call"))
                if payload["name"] == "request_user_input_async" =>
            {
                asked = Some(payload.clone());
            }
            (Some("response_item"), Some("message")) if payload["role"] == "user" => {
                let texts = payload["content"].as_array().into_iter().flatten();
                let answers = texts
                    .filter_map(|part| reply_answers(part["text"].as_str()?))
                    .flatten()
                    .filter_map(|answer| answer.question);
                answered.extend(answers);
            }
            _ => {}
        }
    }
    let asked = asked?;
    let id = asked["call_id"].as_str()?;
    let arguments: Value = serde_json::from_str(asked["arguments"].as_str()?).ok()?;
    // All or none: an answer names its question by its place.
    let questions = arguments["questions"]
        .as_array()?
        .iter()
        .enumerate()
        .map(|(place, question)| {
            Some(FormQuestion {
                text: question["title"].as_str()?.to_owned(),
                header: None,
                options: form::options(&question["options"])?,
                several: false,
                // Its `Other`.
                own: true,
                answered: answered.iter().any(|(call, at)| call == id && *at == place),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let waiting = questions.iter().any(|question| !question.answered);
    waiting.then(|| Form { id: id.to_owned(), questions })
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
    fn the_question_waiting_for_a_reply_is_read_from_the_rollout() {
        let ask = r#"{"type":"response_item","payload":{"type":"function_call","name":"request_user_input_async","arguments":"{\"questions\":[{\"title\":\"Which color do you prefer?\",\"options\":[\"Red\",\"Green\",\"Blue\"]}]}","call_id":"call_57"}}"#;
        let form = waiting_form(&format!("{ask}\n")).unwrap();
        assert_eq!(form.id, "call_57");
        assert_eq!(form.questions[0].text, "Which color do you prefer?");
        assert_eq!(form.questions[0].options[2].label, "Blue");
        let reply = r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<send_user_message_question_reply>\n[{\"answer\":\"Blue\",\"questionItemId\":\"[\\\"request_user_input_async\\\",\\\"call_57\\\",0]\"}]\n</send_user_message_question_reply>"}]}}"#;
        assert_eq!(waiting_form(&format!("{ask}\n{reply}\n")), None);
    }

    #[test]
    fn each_question_is_answered_by_a_reply_of_its_own() {
        let ask = r#"{"type":"response_item","payload":{"type":"function_call","name":"request_user_input_async","arguments":"{\"questions\":[{\"title\":\"Which color?\",\"options\":[\"Red\",\"Blue\"]},{\"title\":\"Which pet?\",\"options\":[\"Cat\",\"Dog\"]}]}","call_id":"call_9"}}"#;
        let reply = |place: usize| {
            format!(
                r#"{{"type":"response_item","payload":{{"type":"message","role":"user","content":[{{"type":"input_text","text":"<send_user_message_question_reply>\n[{{\"answer\":\"teal\",\"questionItemId\":\"[\\\"request_user_input_async\\\",\\\"call_9\\\",{place}]\"}}]\n</send_user_message_question_reply>"}}]}}}}"#
            )
        };
        let form = waiting_form(&format!("{ask}\n{}\n", reply(0))).unwrap();
        let answered: Vec<bool> = form.questions.iter().map(|question| question.answered).collect();
        assert_eq!(answered, [true, false]);
        assert!(form.questions.iter().all(|question| question.own));
        assert_eq!(waiting_form(&format!("{ask}\n{}\n{}\n", reply(0), reply(1))), None);
    }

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
