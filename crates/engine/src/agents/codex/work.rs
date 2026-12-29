//! When Codex worked, from the rollout of a session. It records what each
//! request took (`token_usage_record`); older versions only counted
//! (`token_count`). Its helpers are sessions of their own.

use std::{
    borrow::Cow,
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Duration,
};

use protocol::WorkTokens;
use serde::Deserialize;
use serde_json::{Value, value::RawValue};

use super::conversation::prompt;
use crate::{
    agents::work::{CommitRun, Ledger, LineFormat, commit_folders},
    history::{open_database, unix_millis},
};

/// Its lines, read so far.
#[derive(Debug, Default)]
pub(super) struct Lines {
    model: String,
    /// It records each request: what is counted besides says the same.
    records: bool,
    /// The tokens of the whole session when last counted.
    counted: u64,
}

#[derive(Deserialize)]
struct Line<'a> {
    #[serde(borrow, rename = "type")]
    kind: Cow<'a, str>,
    timestamp: String,
    #[serde(borrow)]
    payload: Payload<'a>,
}

#[derive(Deserialize)]
struct Payload<'a> {
    #[serde(borrow, default, rename = "type")]
    kind: Cow<'a, str>,
    git: Option<Git>,
    model: Option<String>,
    usage: Option<Usage>,
    info: Option<Info>,
    #[serde(borrow)]
    item: Option<&'a RawValue>,
    started_at_ms: Option<u64>,
    completed_at_ms: Option<u64>,
}

#[derive(Deserialize)]
struct Git {
    branch: Option<String>,
}

#[derive(Deserialize)]
struct Info {
    total_token_usage: Usage,
    last_token_usage: Usage,
}

#[derive(Default, Deserialize)]
#[serde(default)]
#[expect(clippy::struct_field_names, reason = "as Codex names them")]
struct Usage {
    /// Those from the cache and those put there included.
    input_tokens: u64,
    cached_input_tokens: u64,
    cache_write_input_tokens: u64,
    output_tokens: u64,
    total_tokens: u64,
}

#[derive(Deserialize)]
struct Item<'a> {
    #[serde(borrow, rename = "type")]
    kind: Cow<'a, str>,
    command: Option<Command>,
    /// An address, `file://…`.
    cwd: Option<String>,
    duration: Option<Duration>,
    /// Of an edit: what it did to each file.
    changes: Option<BTreeMap<PathBuf, Value>>,
    #[serde(borrow, default)]
    status: Cow<'a, str>,
    /// Of an answer.
    #[serde(default)]
    content: Vec<Part>,
}

#[derive(Deserialize)]
struct Part {
    #[serde(default)]
    text: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Command {
    Words(Vec<String>),
    Text(String),
}

impl LineFormat for Lines {
    fn line(&mut self, line: &[u8], ledger: &mut Ledger) {
        let Ok(line) = serde_json::from_slice::<Line<'_>>(line) else { return };
        let Some(at) = unix_millis(&line.timestamp) else { return };
        let payload = line.payload;
        match (&*line.kind, &*payload.kind) {
            ("session_meta", _) => {
                ledger.on_branch(payload.git.and_then(|git| git.branch).as_deref());
            }
            ("turn_context", _) => self.model = payload.model.unwrap_or_default(),
            ("token_usage_record", _) => {
                self.records = true;
                let model = payload.model.as_ref().unwrap_or(&self.model);
                if let Some(usage) = &payload.usage {
                    ledger.works(at);
                    ledger.request(at, tokens(model, usage));
                }
            }
            ("event_msg", "token_count") if !self.records => {
                let Some(info) = &payload.info else { return };
                // It is told more than once.
                if info.total_token_usage.total_tokens != self.counted {
                    self.counted = info.total_token_usage.total_tokens;
                    ledger.works(at);
                    ledger.request(at, tokens(&self.model, &info.last_token_usage));
                }
            }
            ("event_msg", "item_completed") => {
                let from = payload.started_at_ms.unwrap_or(at);
                let to = payload.completed_at_ms.unwrap_or(at).max(from);
                if let Some(raw) = payload.item {
                    item(from, to, raw.get(), ledger);
                }
            }
            ("event_msg", "task_complete" | "turn_aborted") => ledger.rests(at),
            _ => {}
        }
    }
}

/// A step it completed.
fn item(from: u64, to: u64, raw: &str, ledger: &mut Ledger) {
    let Ok(item) = serde_json::from_str::<Item<'_>>(raw) else { return };
    if item.kind == "UserMessage" {
        let text = serde_json::from_str::<Value>(raw).ok().and_then(|item| prompt(&item));
        return ledger.prompt(from, &text.unwrap_or_default());
    }
    ledger.works(from);
    // It may have waited for a permission before.
    let took = item.duration.and_then(|took| u64::try_from(took.as_millis()).ok());
    ledger.runs(took.map_or(to, |took| to.saturating_sub(took).max(from)), to);
    if item.kind == "AgentMessage" {
        for part in item.content {
            ledger.answered(to, &part.text);
        }
    }
    if item.kind == "FileChange" && item.status == "completed" {
        for file in item.changes.unwrap_or_default().into_keys() {
            ledger.edited(to, file);
        }
    }
    let command = match item.command {
        Some(Command::Words(words)) => words.join(" "),
        Some(Command::Text(text)) => text,
        None => return,
    };
    let folder =
        item.cwd.as_deref().map(|cwd| Path::new(cwd.strip_prefix("file://").unwrap_or(cwd)));
    if let Some(folders) = commit_folders(&command, folder) {
        ledger.ran_commit(CommitRun { from, to, folders });
    }
}

fn tokens(model: &str, usage: &Usage) -> WorkTokens {
    let cached = usage.cached_input_tokens + usage.cache_write_input_tokens;
    WorkTokens {
        model: model.to_owned(),
        requests: 1,
        input: usage.input_tokens.saturating_sub(cached),
        cache_read: usage.cached_input_tokens,
        cache_write: usage.cache_write_input_tokens,
        output: usage.output_tokens,
        ..WorkTokens::default()
    }
}

/// The rollouts of the sessions the session `id` started, and of theirs.
pub(super) fn helpers(database: &Path, id: &str) -> rusqlite::Result<Vec<PathBuf>> {
    let Some(connection) = open_database(database) else { return Ok(Vec::new()) };
    let mut statement = connection.prepare(
        "WITH RECURSIVE helpers(id) AS (
             SELECT child_thread_id FROM thread_spawn_edges WHERE parent_thread_id = ?1
             UNION
             SELECT child_thread_id FROM thread_spawn_edges
             JOIN helpers ON parent_thread_id = helpers.id)
         SELECT rollout_path FROM threads JOIN helpers USING (id)
         WHERE rollout_path IS NOT NULL AND id <> ?1",
    )?;
    let paths = statement.query_map([id], |row| row.get::<_, String>(0))?;
    Ok(paths.filter_map(Result::ok).map(PathBuf::from).collect())
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;
    use serde_json::json;

    use super::*;
    use crate::agents::work::tests::told;

    const MINUTE: u64 = 60_000;

    fn line(minute: u64, kind: &str, payload: &Value) -> Value {
        json!({"type": kind, "timestamp": format!("1970-01-01T00:{minute:02}:00Z"), "payload": payload})
    }

    fn done(from: u64, to: u64, item: &Value) -> Value {
        line(
            to,
            "event_msg",
            &json!({"type": "item_completed", "item": item,
            "started_at_ms": from * MINUTE, "completed_at_ms": to * MINUTE}),
        )
    }

    #[test]
    fn requests_commands_and_turns_are_read() {
        let usage = json!({"input_tokens": 100, "cached_input_tokens": 70,
            "cache_write_input_tokens": 10, "output_tokens": 5, "total_tokens": 105});
        let command = json!({"type": "CommandExecution", "cwd": "file:///src",
            "command": ["bash", "-lc", "git commit -m x"], "duration": {"secs": 2400, "nanos": 0}});
        let says =
            json!({"type": "AgentMessage", "content": [{"type": "Text", "text": "# New\nA lot"}]});
        let edit = json!({"type": "FileChange", "status": "completed",
            "changes": {"/src/b": {"type": "update"}, "/src/a": {"type": "add"}}});
        let prompt = json!({"type": "UserMessage", "content": [{"type": "text", "text": "Go"}]});
        let count = line(
            2,
            "event_msg",
            &json!({"type": "token_count",
            "info": {"total_token_usage": usage, "last_token_usage": usage}}),
        );
        let head = [
            line(0, "session_meta", &json!({"git": {"branch": "dev"}})),
            line(0, "turn_context", &json!({"model": "gpt"})),
            done(1, 1, &prompt),
        ];
        let record = line(2, "token_usage_record", &json!({"model": "gpt", "usage": usage}));
        let rest = [
            done(2, 2, &edit),
            done(2, 2, &says),
            done(3, 43, &command),
            line(44, "event_msg", &json!({"type": "task_complete"})),
        ];
        for middle in [vec![record, count.clone()], vec![count.clone(), count]] {
            let (stretches, ledger) = told::<Lines>(&[&head[..], &middle, &rest].concat());
            let [stretch] = &stretches[..] else { panic!("{stretches:?}") };
            assert_eq!((stretch.began / MINUTE, stretch.ended / MINUTE), (1, 44));
            assert_eq!(stretch.prompt.as_deref(), Some("Go"));
            assert_eq!(stretch.branch.as_deref(), Some("dev"));
            let took = &stretch.tokens[0];
            assert_eq!((took.model.as_str(), took.requests), ("gpt", 1));
            assert_eq!((took.input, took.cache_read, took.cache_write), (20, 70, 10));
            assert_eq!(ledger.commit_runs()[0].folders, [PathBuf::from("/src")]);
            assert_eq!(stretch.headings, ["New"]);
            assert_eq!(stretch.files, [PathBuf::from("/src/a"), "/src/b".into()]);
        }
    }

    #[test]
    fn helpers_of_helpers_are_found() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state_5.sqlite");
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE threads (id TEXT, rollout_path TEXT);
             CREATE TABLE thread_spawn_edges (parent_thread_id TEXT, child_thread_id TEXT);
             INSERT INTO threads VALUES ('a', '/a'), ('b', '/b'), ('c', '/c'), ('d', '/d');
             INSERT INTO thread_spawn_edges VALUES ('a', 'b'), ('b', 'c');",
        )
        .unwrap();
        let mut found = helpers(&path, "a").unwrap();
        found.sort();
        assert_eq!(found, [PathBuf::from("/b"), PathBuf::from("/c")]);
    }
}
