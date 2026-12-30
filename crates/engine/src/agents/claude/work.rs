//! When Claude Code worked, from a session's file. Each part of an answer
//! has a line of its own, all with what the whole request took so far; what
//! its subagents did is in files beside it, `<session>/subagents/*.jsonl`.

use std::{
    borrow::Cow,
    collections::HashMap,
    path::{Path, PathBuf},
};

use protocol::{Content, WorkTokens};
use serde::Deserialize;
use serde_json::{Value, value::RawValue};

use super::conversation;
use crate::{
    agents::work::{CommitRun, Ledger, LineFormat, commit_folders},
    history::unix_millis,
};

/// Its lines, read so far.
#[derive(Debug, Default)]
pub(super) struct Lines {
    /// The requests, by the id of their answer.
    requests: HashMap<String, usize>,
    /// The commands that may commit and still run: when each began, and the
    /// folders it may do it in.
    runs: HashMap<String, (u64, Vec<PathBuf>)>,
    /// The edits not done yet, each with its file.
    edits: HashMap<String, PathBuf>,
    /// The entries since the last summary, and when each came: the next one
    /// keeps the last of them as they are.
    entries: HashMap<String, u64>,
}

#[derive(Deserialize)]
struct Line<'a> {
    #[serde(borrow, rename = "type")]
    kind: Cow<'a, str>,
    subtype: Option<String>,
    timestamp: Option<String>,
    uuid: Option<String>,
    #[serde(rename = "compactMetadata")]
    summary: Option<Summary>,
    #[serde(rename = "gitBranch")]
    branch: Option<String>,
    cwd: Option<PathBuf>,
    #[serde(borrow)]
    message: Option<Message<'a>>,
    #[serde(borrow)]
    attachment: Option<&'a RawValue>,
    #[serde(default, rename = "isSidechain")]
    of_a_helper: bool,
}

#[derive(Deserialize)]
struct Summary {
    #[serde(rename = "preservedSegment")]
    kept: Option<Kept>,
}

/// The entries that stay as they are, by the first one.
#[derive(Deserialize)]
struct Kept {
    #[serde(rename = "headUuid")]
    from: String,
}

#[derive(Deserialize)]
struct Message<'a> {
    id: Option<String>,
    model: Option<String>,
    usage: Option<Usage>,
    #[serde(borrow)]
    content: Option<&'a RawValue>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Usage {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    cache_read_input_tokens: Option<u64>,
    cache_creation_input_tokens: Option<u64>,
    cache_creation: Option<Cached>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Cached {
    ephemeral_1h_input_tokens: Option<u64>,
}

#[derive(Deserialize)]
struct Part<'a> {
    #[serde(borrow, rename = "type")]
    kind: Cow<'a, str>,
    id: Option<String>,
    name: Option<String>,
    #[serde(borrow)]
    input: Option<&'a RawValue>,
    text: Option<String>,
    tool_use_id: Option<String>,
    #[serde(default)]
    is_error: bool,
}

#[derive(Deserialize)]
struct Edit {
    #[serde(alias = "notebook_path")]
    file_path: PathBuf,
}

#[derive(Deserialize)]
struct Shell {
    command: String,
}

/// The model's name in lines Claude Code wrote itself, such as errors.
const NO_MODEL: &str = "<synthetic>";

impl LineFormat for Lines {
    fn line(&mut self, bytes: &[u8], ledger: &mut Ledger) {
        let Ok(line) = serde_json::from_slice::<Line<'_>>(bytes) else { return };
        let Some(at) = line.timestamp.as_deref().and_then(unix_millis) else { return };
        if let Some(id) = &line.uuid {
            self.entries.insert(id.clone(), at);
        }
        match (&*line.kind, &line.message) {
            ("assistant", Some(message)) => {
                ledger.on_branch(line.branch.as_deref());
                self.answer(at, &line, message, ledger);
            }
            ("user", Some(message)) => {
                ledger.on_branch(line.branch.as_deref());
                let results: Vec<(String, bool)> = parts(message.content)
                    .into_iter()
                    .filter(|part| part.kind == "tool_result")
                    .filter_map(|part| Some((part.tool_use_id?, part.is_error)))
                    .collect();
                if !results.is_empty() {
                    ledger.works(at);
                    for (id, failed) in &results {
                        if let Some((from, folders)) = self.runs.remove(id) {
                            ledger.ran_commit(CommitRun { from, to: at, folders });
                        }
                        if let Some(file) = self.edits.remove(id).filter(|_| !failed) {
                            ledger.edited(at, file);
                        }
                    }
                } else if !line.of_a_helper {
                    said(at, bytes, conversation::user, ledger);
                }
            }
            ("system", _) if line.subtype.as_deref() == Some("turn_duration") => ledger.rests(at),
            ("system", _) if line.subtype.as_deref() == Some("compact_boundary") => {
                let kept = line.summary.and_then(|summary| summary.kept);
                let kept = kept.and_then(|kept| self.entries.get(&kept.from).copied());
                let kept = kept.unwrap_or(at);
                ledger.summarized(at, kept);
                self.entries.retain(|_, came| *came >= kept);
            }
            ("attachment", _) => {
                let queued = |raw: &RawValue| raw.get().contains("\"queued_command\"");
                if line.attachment.is_some_and(queued) {
                    said(at, bytes, conversation::queued, ledger);
                }
            }
            _ => {}
        }
    }
}

impl Lines {
    fn answer(&mut self, at: u64, line: &Line<'_>, message: &Message<'_>, ledger: &mut Ledger) {
        let model = message.model.as_deref().unwrap_or_default();
        if model == NO_MODEL {
            return ledger.rests(at);
        }
        ledger.works(at);
        if let Some(usage) = &message.usage {
            let took = tokens(model, usage);
            if let Some(place) = message.id.as_ref().and_then(|id| self.requests.get(id)) {
                ledger.set_request(*place, took);
            } else {
                let place = ledger.request(at, took);
                self.requests.extend(message.id.clone().map(|id| (id, place)));
            }
        }
        for part in parts(message.content) {
            if let Some(text) = part.text.as_deref().filter(|_| part.kind == "text") {
                ledger.answered(at, text);
            }
            match part.name.as_deref().filter(|_| part.kind == "tool_use") {
                Some("AskUserQuestion") => ledger.rests(at),
                Some("Edit" | "MultiEdit" | "Write" | "NotebookEdit") => {
                    let edit = part.input.and_then(|input| serde_json::from_str(input.get()).ok());
                    self.edits.extend(part.id.zip(edit.map(|edit: Edit| edit.file_path)));
                }
                Some("Bash") => {
                    let command = part.input.and_then(|input| {
                        serde_json::from_str::<Shell>(input.get()).ok().map(|shell| shell.command)
                    });
                    let folders =
                        command.and_then(|command| commit_folders(&command, line.cwd.as_deref()));
                    self.runs.extend(part.id.zip(folders.map(|folders| (at, folders))));
                }
                _ => {}
            }
        }
    }
}

fn tokens(model: &str, usage: &Usage) -> WorkTokens {
    let kept = usage.cache_creation.as_ref().and_then(|kept| kept.ephemeral_1h_input_tokens);
    WorkTokens {
        model: model.to_owned(),
        provider: None,
        requests: 1,
        input: usage.input_tokens.unwrap_or(0),
        cache_read: usage.cache_read_input_tokens.unwrap_or(0),
        cache_write: usage.cache_creation_input_tokens.unwrap_or(0),
        cache_write_hour: kept.unwrap_or(0),
        output: usage.output_tokens.unwrap_or(0),
        cost: None,
    }
}

/// The parts of a message; none where it is only text.
fn parts(content: Option<&RawValue>) -> Vec<Part<'_>> {
    let content = content.map(RawValue::get).filter(|content| content.starts_with('['));
    content.and_then(|content| serde_json::from_str(content).ok()).unwrap_or_default()
}

/// Notes what the user said in a line, as `read` finds it.
fn said(at: u64, line: &[u8], read: fn(&Value) -> Option<Content>, ledger: &mut Ledger) {
    let content = serde_json::from_slice(line).ok().and_then(|line| read(&line));
    match content {
        Some(Content::Prompt { text, .. }) => ledger.prompt(at, &text),
        // They interrupted it.
        Some(_) => ledger.rests(at),
        None => {}
    }
}

/// The files of the subagents of the session in `path`.
pub(super) fn helpers(path: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![path.with_extension("").join("subagents")];
    while let Some(folder) = folders.pop() {
        let entries = std::fs::read_dir(folder).into_iter().flatten().filter_map(Result::ok);
        for entry in entries {
            let path = entry.path();
            // Not one a link leads to, which could go round in circles.
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                folders.push(path);
            } else if path.extension().is_some_and(|extension| extension == "jsonl") {
                found.push(path);
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::agents::work::tests::told;

    fn line(minute: u64, kind: &str, message: &Value) -> Value {
        let timestamp = format!("1970-01-01T{:02}:{:02}:00.000Z", minute / 60, minute % 60);
        json!({"type": kind, "timestamp": timestamp, "gitBranch": "main", "cwd": "/src",
            "message": message})
    }

    fn answer(minute: u64, id: &str, output: u64, part: &Value) -> Value {
        let usage = json!({"input_tokens": 1, "output_tokens": output, "cache_read_input_tokens": 10,
            "cache_creation_input_tokens": 5, "cache_creation": {"ephemeral_1h_input_tokens": 4}});
        line(
            minute,
            "assistant",
            &json!({"id": id, "model": "claude", "usage": usage, "content": [part]}),
        )
    }

    #[test]
    fn headings_are_read_and_edits_once_they_are_done() {
        let edit = |id: &str, name: &str, key: &str| json!({"type": "tool_use", "id": id, "name": name, "input": {key: format!("/src/{id}")}});
        let result = |id: &str, failed: bool| {
            let part = json!({"type": "tool_result", "tool_use_id": id, "is_error": failed});
            json!({"content": [part]})
        };
        let (stretches, _) = told::<Lines>(&[
            line(0, "user", &json!({"content": "Go"})),
            answer(1, "m1", 3, &edit("a.rs", "Edit", "file_path")),
            answer(1, "m2", 3, &edit("b.rs", "Write", "file_path")),
            answer(1, "m3", 3, &edit("c.ipynb", "NotebookEdit", "notebook_path")),
            answer(1, "m4", 3, &edit("d.rs", "Read", "file_path")),
            answer(2, "m5", 3, &json!({"type": "text", "text": "Done.\n\n## What is new\nA lot"})),
            line(2, "user", &result("a.rs", false)),
            line(2, "user", &result("b.rs", true)),
            line(2, "user", &result("c.ipynb", false)),
            line(2, "user", &result("d.rs", false)),
        ]);
        assert_eq!(stretches[0].files, [PathBuf::from("/src/a.rs"), "/src/c.ipynb".into()]);
        assert_eq!(stretches[0].headings, ["What is new"]);
    }

    #[test]
    fn an_agent_started_after_a_summary_shows_what_came_since() {
        let entry = |minute: u64, id: &str| {
            let mut line = line(minute, "user", &json!({"content": "Go"}));
            line["uuid"] = id.into();
            line
        };
        let summary = |minute: u64, kept: Option<&str>| {
            let mut line = entry(minute, "s");
            line["type"] = "system".into();
            line["subtype"] = "compact_boundary".into();
            line["compactMetadata"] = json!({"trigger": "auto"});
            if let Some(kept) = kept {
                line["compactMetadata"]["preservedSegment"] = json!({"headUuid": kept});
            }
            line
        };
        let (_, ledger) = told::<Lines>(&[
            entry(1, "a"),
            summary(2, None),
            entry(3, "b"),
            entry(4, "c"),
            summary(5, Some("c")),
        ]);
        let minute = 60_000;
        let since = |started: u64| ledger.shown_since(started * minute).map(|at| at / minute);
        assert_eq!([since(1), since(3), since(6)], [None, Some(2), Some(4)]);
    }

    #[test]
    fn turns_questions_and_commits_are_read() {
        let text = json!({"type": "text", "text": "ok"});
        let run = json!({"type": "tool_use", "id": "t1", "name": "Bash",
            "input": {"command": "git commit -qm x"}});
        let ask = json!({"type": "tool_use", "id": "t2", "name": "AskUserQuestion", "input": {}});
        let result = |id: &str| json!({"content": [{"type": "tool_result", "tool_use_id": id}]});
        let (stretches, ledger) = told::<Lines>(&[
            line(0, "user", &json!({"content": "Fix the login"})),
            // Two lines of one answer.
            answer(1, "m1", 3, &text),
            answer(2, "m1", 7, &run),
            line(3, "user", &result("t1")),
            answer(4, "m2", 2, &ask),
            line(60, "user", &result("t2")),
            answer(61, "m3", 1, &text),
            json!({"type": "system", "subtype": "turn_duration", "timestamp": "1970-01-01T01:02:00Z"}),
            // Claude Code's own note, not the user's.
            json!({"type": "user", "isMeta": true, "timestamp": "1970-01-01T01:30:00Z",
                "message": {"content": "note"}}),
        ]);
        let minutes: Vec<_> =
            stretches.iter().map(|s| (s.began / 60_000, s.ended / 60_000)).collect();
        assert_eq!(minutes, [(0, 4), (60, 62)]);
        assert_eq!(stretches[0].prompt.as_deref(), Some("Fix the login"));
        assert_eq!(stretches[0].branch.as_deref(), Some("main"));
        let took = &stretches[0].tokens[0];
        assert_eq!((took.requests, took.output), (2, 9));
        assert_eq!((took.cache_write, took.cache_write_hour), (10, 8));
        let run = &ledger.commit_runs()[0];
        assert_eq!((run.from, run.to), (120_000, 180_000));
        assert_eq!(run.folders, [PathBuf::from("/src")]);
    }
}
