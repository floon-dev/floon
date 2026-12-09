//! Antigravity CLI (`agy`), which replaced Gemini CLI: reports its state
//! (OSC 7501) once the terminal answers its query, the pending command or
//! question with it, as seen with Antigravity CLI 1.5. It asks its
//! permissions above a numbered list, the chosen option behind `>`.
//!
//! It keeps its files in `~/.gemini/antigravity-cli`: a list of its
//! conversations in `conversation_summaries.db`, with their title, the
//! folders they ran in (as `file://` addresses) and when they changed, and
//! the steps of each in `brain/<id>/.system_generated/logs/transcript.jsonl`,
//! a JSON Lines file. `agy --conversation <id>` continues one.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use protocol::{AgentKind, AgentSession, Content, Conversation, Entry, Note, ToolState};
use serde_json::Value;

use super::{
    Agent, Transcript, option_value,
    transcript::{
        self, ENTRIES, Grown, LinesFile, MOST_BYTES, MOST_ENTRIES, PAGE_BYTES, Page, capped,
        excerpt,
    },
};
use crate::history::{SessionFiles, clean, open_database, text, unix_millis};

/// Bytes read from the end of a transcript first; more, up to the most,
/// while that holds too few entries.
const WINDOW: u64 = 4 << 20;
const MOST: u64 = 64 << 20;

pub(super) struct Antigravity;

impl Agent for Antigravity {
    fn kind(&self) -> AgentKind {
        AgentKind::Antigravity
    }

    fn names(&self) -> &'static [&'static str] {
        &["agy"]
    }

    fn program(&self) -> Option<&'static str> {
        Some("agy")
    }

    fn resume(&self, id: &str) -> Option<String> {
        Some(format!("agy --conversation {id}"))
    }

    fn session_argument(&self, command: &[String]) -> Option<String> {
        option_value(command, &["--conversation", "--resume", "-r"])
    }

    fn sessions(&self, folders: &[PathBuf], _files: &mut SessionFiles) -> Vec<AgentSession> {
        let Some(home) = home() else { return Vec::new() };
        query(&home, folders)
            .inspect_err(|err| tracing::debug!(%err, "cannot read the conversations of agy"))
            .unwrap_or_default()
    }

    fn transcript(&self, id: &str) -> Option<Box<dyn Transcript>> {
        let path = home()?.join("brain").join(id).join(".system_generated/logs/transcript.jsonl");
        path.is_file()
            .then(|| Box::new(AntigravityTranscript::new(id, path)) as Box<dyn Transcript>)
    }
}

/// Where Antigravity CLI keeps its files.
fn home() -> Option<PathBuf> {
    Some(std::env::home_dir()?.join(".gemini").join("antigravity-cli"))
}

/// The conversations the user had in `folders`: not those of its own
/// helpers (subagents), nor those without a step.
fn query(home: &Path, folders: &[PathBuf]) -> rusqlite::Result<Vec<AgentSession>> {
    let Some(connection) = open_database(&home.join("conversation_summaries.db")) else {
        return Ok(Vec::new());
    };
    let mut statement = connection.prepare(
        "SELECT conversation_id, title, preview, last_modified_time, workspace_uris
         FROM conversation_summaries
         WHERE nesting_depth = 0 AND parent_conversation_id = '' AND step_count > 0",
    )?;
    let rows = statement.query_map([], |row| {
        let (id, title, preview): (String, String, String) =
            (row.get(0)?, row.get(1)?, row.get(2)?);
        let (modified, workspaces): (String, String) = (row.get(3)?, row.get(4)?);
        Ok((id, title, preview, modified, workspaces))
    })?;
    // Rows that do not read are left out, rather than all of them.
    Ok(rows
        .filter_map(Result::ok)
        .filter_map(|(id, title, preview, modified, workspaces)| {
            let cwd = folder_in(&workspaces, folders)?;
            let title = clean(&title).or_else(|| clean(&preview))?;
            let size = std::fs::metadata(home.join("conversations").join(format!("{id}.db")))
                .map_or(0, |meta| meta.len());
            Some(AgentSession {
                agent: AgentKind::Antigravity,
                id,
                title,
                cwd,
                branch: None,
                updated: database_time(&modified).map_or(0, |millis| millis / 1000),
                size,
            })
        })
        .collect())
}

/// The first of `folders` among a conversation's workspaces, a JSON array
/// of `file://` addresses.
fn folder_in(workspaces: &str, folders: &[PathBuf]) -> Option<PathBuf> {
    let addresses: Vec<String> = serde_json::from_str(workspaces).ok()?;
    addresses.iter().filter_map(|address| file_path(address)).find(|path| folders.contains(path))
}

/// The path of a `file://` address, its `%xx` escapes decoded.
fn file_path(address: &str) -> Option<PathBuf> {
    let encoded = address.strip_prefix("file://")?.as_bytes();
    let mut bytes = Vec::with_capacity(encoded.len());
    let mut at = 0;
    while at < encoded.len() {
        let hex =
            |at: usize| encoded.get(at..at + 2).and_then(|pair| std::str::from_utf8(pair).ok());
        match (encoded[at], hex(at + 1).and_then(|pair| u8::from_str_radix(pair, 16).ok())) {
            (b'%', Some(byte)) => {
                bytes.push(byte);
                at += 3;
            }
            (byte, _) => {
                bytes.push(byte);
                at += 1;
            }
        }
    }
    Some(PathBuf::from(String::from_utf8(bytes).ok()?))
}

/// Milliseconds since 1970 of a time as the database keeps it,
/// `2026-12-09 19:53:38.7616451+00:00`.
fn database_time(text: &str) -> Option<u64> {
    let utc = text.strip_suffix("+00:00")?;
    unix_millis(&format!("{}Z", utc.replacen(' ', "T", 1)))
}

/// Follows a conversation of Antigravity CLI.
#[derive(Debug)]
struct AntigravityTranscript {
    session: String,
    path: PathBuf,
    /// `None` until read, and after the file was written anew.
    file: Option<LinesFile>,
    /// The steps read, by their index.
    steps: BTreeMap<u64, Step>,
    /// The step the conversation shown starts with, once read: it grows
    /// from there.
    first: Option<u64>,
    /// The conversation last read.
    last: Option<Conversation>,
}

/// A step of a conversation, as far as it is shown.
#[derive(Debug, Clone, PartialEq)]
enum Step {
    /// What the user typed.
    Prompt { text: String, at: Option<u64> },
    /// What the model answered: text, tools to call, or both.
    Answer {
        text: Option<String>,
        calls: Vec<Call>,
        end: Option<Note>,
        error: Option<String>,
        at: Option<u64>,
    },
    /// How a tool call went: the steps after an answer, one per call.
    Outcome { state: ToolState, output: Option<String> },
    /// Anything else.
    Other,
}

/// A tool the model called.
#[derive(Debug, Clone, PartialEq)]
struct Call {
    name: String,
    summary: String,
}

impl AntigravityTranscript {
    fn new(session: &str, path: PathBuf) -> Self {
        Self {
            session: session.to_owned(),
            path,
            file: None,
            steps: BTreeMap::new(),
            first: None,
            last: None,
        }
    }

    /// Reads the file from the end, as far back as it takes to fill the
    /// conversation, or as far as is reasonable.
    fn open(&mut self) -> Option<()> {
        let mut window = WINDOW;
        loop {
            let (file, lines) = LinesFile::open(&self.path, window)
                .inspect_err(|err| tracing::debug!(%err, path = %self.path.display(), "unread"))
                .ok()?;
            self.steps.clear();
            self.first = None;
            self.add(&lines);
            let short = entries(&self.steps, ..).len() < ENTRIES && !file.reaches_start();
            self.file = Some(file);
            if !short || window >= MOST {
                return Some(());
            }
            window *= 4;
        }
    }

    fn add(&mut self, lines: &[Value]) {
        for line in lines {
            if let Some(index) = line["step_index"].as_u64() {
                self.steps.insert(index, step(line));
            }
        }
    }

    /// The conversation from the step it was shown from first, else its
    /// last [`ENTRIES`] entries. Grown beyond [`MOST_ENTRIES`] or
    /// [`MOST_BYTES`], it starts again from its last entries.
    fn walk(&mut self) -> (Vec<Entry>, bool) {
        let grown = self.first.map(|first| entries(&self.steps, first..));
        let shown = match grown {
            Some(shown) if shown.len() <= MOST_ENTRIES && size(&shown) < MOST_BYTES => shown,
            _ => {
                let first = last_steps(&self.steps, ENTRIES, MOST_BYTES);
                self.first = first;
                first.map_or_else(Vec::new, |first| entries(&self.steps, first..))
            }
        };
        let earlier = self.first.is_some_and(|first| self.steps.range(..first).next().is_some())
            || self.file.as_ref().is_some_and(|file| !file.reaches_start());
        (shown.into_iter().map(|(_, entry)| entry).collect(), earlier)
    }
}

impl Transcript for AntigravityTranscript {
    fn read(&mut self) -> Option<Conversation> {
        match self.file.as_mut().map(LinesFile::grown) {
            None | Some(Ok(Grown::Rewritten)) => self.open()?,
            Some(Ok(Grown::Lines(lines))) if lines.is_empty() => return None,
            Some(Ok(Grown::Lines(lines))) => self.add(&lines),
            Some(Err(err)) => {
                tracing::debug!(%err, path = %self.path.display(), "unread");
                return None;
            }
        }
        let (entries, earlier) = self.walk();
        let conversation = Conversation {
            agent: AgentKind::Antigravity,
            session: self.session.clone(),
            entries,
            earlier,
        };
        if self.last.as_ref() == Some(&conversation) {
            return None;
        }
        self.last = Some(conversation.clone());
        Some(conversation)
    }

    /// The steps before the one of `before`, reading further back in the
    /// file while they are too few, more each time, up to [`MOST`].
    fn earlier(&mut self, before: &str) -> Option<Page> {
        let index: u64 = before.split('.').next()?.parse().ok()?;
        let mut window = WINDOW;
        let mut read = 0;
        loop {
            // The entries of its own step that come before it.
            let own: Vec<(u64, Entry)> = entries(&self.steps, index..=index)
                .into_iter()
                .take_while(|(_, entry)| entry.id != before)
                .collect();
            let room = ENTRIES.saturating_sub(own.len());
            let first = last_steps_before(&self.steps, index, room, PAGE_BYTES);
            let file = self.file.as_mut()?;
            let enough = first.is_some_and(|first| self.steps.range(..first).next().is_some());
            if enough || file.reaches_start() || read >= MOST {
                let start = first.unwrap_or(index);
                let earlier = self.steps.range(..start).next().is_some() || !file.reaches_start();
                let mut page: Vec<Entry> = entries(&self.steps, start..index)
                    .into_iter()
                    .map(|(_, entry)| entry)
                    .collect();
                page.extend(own.into_iter().map(|(_, entry)| entry));
                return Some(Page { entries: page, earlier });
            }
            let lines = file
                .before(window)
                .inspect_err(|err| tracing::debug!(%err, path = %self.path.display(), "unread"))
                .ok()?;
            self.add(&lines);
            read += window;
            window *= 4;
        }
    }
}

/// The step `line` records.
fn step(line: &Value) -> Step {
    let at = text(line, "created_at").as_deref().and_then(unix_millis);
    let content = line["content"].as_str().unwrap_or_default();
    let status = line["status"].as_str().unwrap_or_default();
    match (line["type"].as_str(), line["source"].as_str()) {
        (Some("USER_INPUT"), Some("USER_EXPLICIT")) => {
            typed(content).map_or(Step::Other, |text| Step::Prompt { text, at })
        }
        (Some("PLANNER_RESPONSE"), _) => {
            let calls = line["tool_calls"].as_array().into_iter().flatten().map(call).collect();
            let (end, error) = match status {
                "CANCELED" => (Some(Note::Interrupted), None),
                "ERROR" => (Some(Note::Error), text(line, "error")),
                _ => (None, None),
            };
            let text = Some(capped(content)).filter(|text| !text.is_empty());
            Step::Answer { text, calls, end, error, at }
        }
        (Some("GENERIC"), Some("MODEL")) => {
            let state = match status {
                "DONE" => ToolState::Done,
                "ERROR" if line["error"].as_str().is_some_and(is_refusal) => ToolState::Denied,
                "ERROR" | "CANCELED" => ToolState::Failed,
                _ => ToolState::Running,
            };
            Step::Outcome { state, output: excerpt(&output(content)) }
        }
        _ => Step::Other,
    }
}

/// What the user typed: the request, without what Antigravity CLI adds
/// around it (the time, changed settings).
fn typed(content: &str) -> Option<String> {
    let request = match content.split_once("<USER_REQUEST>") {
        Some((_, rest)) => rest.split_once("</USER_REQUEST>").map_or(rest, |(request, _)| request),
        None => content,
    };
    Some(capped(request)).filter(|text| !text.is_empty())
}

/// A tool call, its arguments each a JSON text.
fn call(value: &Value) -> Call {
    let name = value["name"].as_str().unwrap_or("tool").to_owned();
    let args = &value["args"];
    let arg = |key: &str| {
        let raw = args[key].as_str()?;
        Some(serde_json::from_str::<String>(raw).unwrap_or_else(|_| raw.to_owned()))
    };
    let found = [
        "CommandLine",
        "AbsolutePath",
        "TargetFile",
        "Path",
        "File",
        "DirectoryPath",
        "SearchPath",
        "Query",
        "Pattern",
        "Url",
        "toolSummary",
    ]
    .into_iter()
    .find_map(arg)
    .or_else(|| transcript::first_text(args));
    Call { name, summary: found.and_then(|text| clean(&text)).unwrap_or_default() }
}

/// What a tool returned, without the times Antigravity CLI puts first.
fn output(content: &str) -> String {
    content
        .lines()
        .skip_while(|line| line.starts_with("Created At:") || line.starts_with("Completed At:"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether a tool's error says the user did not allow it.
fn is_refusal(error: &str) -> bool {
    error.contains("user denied permission")
}

/// The entries of the steps in `range`, each with its step's index: each
/// tool call with how it went, which the steps right after its answer
/// tell, one per call.
fn entries(
    steps: &BTreeMap<u64, Step>,
    range: impl std::ops::RangeBounds<u64>,
) -> Vec<(u64, Entry)> {
    let mut entries = Vec::new();
    for (&index, step) in steps.range(range) {
        let entry = |id: String, at, content| (index, Entry { id, at, content });
        match step {
            Step::Prompt { text, at } => entries.push(entry(
                index.to_string(),
                *at,
                Content::Prompt { text: text.clone(), images: 0, files: Vec::new() },
            )),
            Step::Answer { text, calls, end, error, at } => {
                if let Some(text) = text {
                    entries.push(entry(
                        index.to_string(),
                        *at,
                        Content::Reply { text: text.clone() },
                    ));
                }
                for (number, call) in (1..).zip(calls) {
                    let outcome = steps.get(&(index + number));
                    let (state, output) = match outcome {
                        Some(Step::Outcome { state, output }) => (*state, output.clone()),
                        _ => (ToolState::Running, None),
                    };
                    entries.push(entry(
                        format!("{index}.{number}"),
                        *at,
                        Content::Tool {
                            name: call.name.clone(),
                            summary: call.summary.clone(),
                            state,
                            output,
                            change: None,
                            images: 0,
                        },
                    ));
                }
                if let Some(note) = end {
                    let content = Content::Note { note: *note, text: error.clone() };
                    entries.push(entry(format!("{index}.end"), *at, content));
                }
            }
            Step::Outcome { .. } | Step::Other => {}
        }
    }
    entries
}

/// About how many bytes `entries` are, sent.
fn size(entries: &[(u64, Entry)]) -> usize {
    entries.iter().map(|(_, entry)| serde_json::to_vec(entry).map_or(0, |json| json.len())).sum()
}

/// The first of the last steps that hold `count` entries, or about `bytes`
/// of them; `None` without any.
fn last_steps(steps: &BTreeMap<u64, Step>, count: usize, bytes: usize) -> Option<u64> {
    last_steps_before(steps, u64::MAX, count, bytes)
}

/// [`last_steps`] of those before the step `before`.
fn last_steps_before(
    steps: &BTreeMap<u64, Step>,
    before: u64,
    count: usize,
    bytes: usize,
) -> Option<u64> {
    let (mut found, mut held, mut size_held) = (None, 0, 0);
    for &index in steps.range(..before).map(|(index, _)| index).rev() {
        if held >= count || size_held >= bytes {
            break;
        }
        let shown = entries(steps, index..=index);
        // Its outcomes show with their call's step.
        if !shown.is_empty() || found.is_none() {
            found = Some(index);
        }
        held += shown.len();
        size_held += size(&shown);
    }
    found
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use rusqlite::Connection;

    use super::*;
    use crate::agents::tests::args;

    #[test]
    fn command_lines_name_the_conversation() {
        let named = |list: &[&str]| Antigravity.session_argument(&args(list));
        assert_eq!(named(&["agy", "--conversation", "4a7e-0b"]).as_deref(), Some("4a7e-0b"));
        assert_eq!(named(&["agy", "-r", "4a7e"]).as_deref(), Some("4a7e"));
        assert_eq!(named(&["agy", "--resume=4a7e"]).as_deref(), Some("4a7e"));
        assert_eq!(named(&["agy", "-c"]), None);
        assert_eq!(Antigravity.resume("4a7e-0b").as_deref(), Some("agy --conversation 4a7e-0b"));
    }

    #[test]
    fn conversations_are_read_from_its_list() {
        let dir = tempfile::tempdir().unwrap();
        let db = Connection::open(dir.path().join("conversation_summaries.db")).unwrap();
        db.execute_batch(
            "CREATE TABLE conversation_summaries (conversation_id TEXT, title TEXT, preview TEXT,
                step_count INTEGER, last_modified_time DATETIME, workspace_uris TEXT,
                parent_conversation_id TEXT, nesting_depth INTEGER);
             INSERT INTO conversation_summaries VALUES
                ('a', 'Fix  login', '', 4, '1970-01-02 00:00:00.5+00:00', '[\"file:///src\"]', '', 0),
                ('b', '', 'add tests', 2, '1970-01-01 00:00:10+00:00', '[\"file:///my%20code\"]', '', 0),
                ('c', 'Helper', '', 3, '1970-01-01 00:00:20+00:00', '[\"file:///src\"]', 'a', 1),
                ('d', 'Empty', '', 0, '1970-01-01 00:00:30+00:00', '[\"file:///src\"]', '', 0),
                ('e', 'Other', '', 1, '1970-01-01 00:00:40+00:00', '[\"file:///elsewhere\"]', '', 0);",
        )
        .unwrap();
        let folders = [PathBuf::from("/src"), PathBuf::from("/my code")];
        let mut found = query(dir.path(), &folders).unwrap();
        found.sort_by(|a, b| a.id.cmp(&b.id));
        let seen: Vec<_> = found
            .iter()
            .map(|s| (s.id.as_str(), s.title.as_str(), s.cwd.to_str().unwrap(), s.updated))
            .collect();
        assert_eq!(seen, [("a", "Fix login", "/src", 86_400), ("b", "add tests", "/my code", 10)]);
    }

    fn line(index: u64, rest: &Value) -> String {
        let mut line = rest.clone();
        line["step_index"] = index.into();
        line["created_at"] = "1970-01-01T00:00:01Z".into();
        line.to_string() + "\n"
    }

    fn prompt(index: u64, text: &str) -> String {
        let content = format!(
            "<USER_REQUEST>\n{text}\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nThe time\n</ADDITIONAL_METADATA>"
        );
        line(
            index,
            &serde_json::json!({"source": "USER_EXPLICIT", "type": "USER_INPUT", "status": "DONE", "content": content}),
        )
    }

    fn answer(index: u64, text: &str, calls: &Value, status: &str) -> String {
        line(
            index,
            &serde_json::json!({"source": "MODEL", "type": "PLANNER_RESPONSE", "status": status,
                "content": text, "thinking": "hm", "tool_calls": calls}),
        )
    }

    fn outcome(index: u64, status: &str, content: &str, error: Option<&str>) -> String {
        line(
            index,
            &serde_json::json!({"source": "MODEL", "type": "GENERIC", "status": status,
                "content": format!("Created At: x\nCompleted At: y\n{content}"), "error": error}),
        )
    }

    fn kinds(conversation: &Conversation) -> Vec<String> {
        conversation
            .entries
            .iter()
            .map(|entry| match &entry.content {
                Content::Prompt { text, .. } => format!("{}: prompt {text}", entry.id),
                Content::Reply { text } => format!("{}: reply {text}", entry.id),
                Content::Tool { name, summary, state, output, .. } => {
                    format!(
                        "{}: {name} {summary} {state:?} {}",
                        entry.id,
                        output.as_deref().unwrap_or("-")
                    )
                }
                Content::Note { note, .. } => format!("{}: {note:?}", entry.id),
            })
            .collect()
    }

    #[test]
    fn a_conversation_is_its_prompts_replies_and_tool_calls() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("transcript.jsonl");
        let run = |command: &str| {
            serde_json::json!([{"name": "run_command",
                "args": {"CommandLine": format!("\"{command}\""), "toolSummary": "\"Run it\""}}])
        };
        let write = serde_json::json!([{"name": "write_file",
            "args": {"Content": "\"hi\"", "Path": "\"/src/hello.txt\""}}]);
        let steps = [
            prompt(0, "Create hello.txt"),
            answer(1, "", &write, "DONE"),
            outcome(2, "DONE", "Created file.", None),
            answer(3, "Created `hello.txt`.", &Value::Null, "DONE"),
            prompt(4, "Run uptime"),
            answer(5, "", &run("uptime"), "DONE"),
            outcome(6, "ERROR", "Encountered error", Some("user denied permission to run command")),
            prompt(7, "A poem"),
            answer(8, "", &Value::Null, "CANCELED"),
            prompt(9, "Run date"),
            answer(10, "", &run("date"), "DONE"),
        ];
        std::fs::write(&path, steps.concat()).unwrap();
        let mut transcript = AntigravityTranscript::new("c", path.clone());
        let conversation = transcript.read().unwrap();
        assert_eq!(
            kinds(&conversation),
            [
                "0: prompt Create hello.txt",
                "1.1: write_file /src/hello.txt Done Created file.",
                "3: reply Created `hello.txt`.",
                "4: prompt Run uptime",
                "5.1: run_command uptime Denied Encountered error",
                "7: prompt A poem",
                "8.end: Interrupted",
                "9: prompt Run date",
                "10.1: run_command date Running -",
            ]
        );
        assert_eq!(conversation.entries[0].at, Some(1000));
        assert!(!conversation.earlier);
        assert_eq!(transcript.read(), None);

        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(outcome(11, "DONE", "Command output:\nMi 9. Dez", None).as_bytes()).unwrap();
        let grown = transcript.read().unwrap();
        assert_eq!(kinds(&grown)[8], "10.1: run_command date Done Command output:\nMi 9. Dez");
    }

    #[test]
    fn long_conversations_start_with_their_last_entries_and_page_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("transcript.jsonl");
        let steps: Vec<String> =
            (0..500).map(|index| prompt(index, &format!("n{index}"))).collect();
        std::fs::write(&path, steps.concat()).unwrap();
        let mut transcript = AntigravityTranscript::new("c", path);
        let conversation = transcript.read().unwrap();
        assert_eq!(conversation.entries.len(), ENTRIES);
        assert_eq!(conversation.entries[0].id, "300");
        assert!(conversation.earlier);
        let page = transcript.earlier("300").unwrap();
        assert_eq!(
            (page.entries.first().unwrap().id.as_str(), page.entries.len()),
            ("100", ENTRIES)
        );
        assert!(page.earlier);
        let page = transcript.earlier("100").unwrap();
        assert_eq!((page.entries[0].id.as_str(), page.entries.len()), ("0", 100));
        assert!(!page.earlier);
    }

    #[test]
    fn only_what_the_user_typed_is_a_prompt() {
        assert_eq!(
            typed("<USER_REQUEST>\nhello\n</USER_REQUEST>\n<X>t</X>").as_deref(),
            Some("hello")
        );
        assert_eq!(typed("plain").as_deref(), Some("plain"));
        assert_eq!(typed("<USER_REQUEST>\n \n</USER_REQUEST>"), None);
        let system = serde_json::json!({"type": "USER_INPUT", "source": "SYSTEM", "content": "x"});
        assert_eq!(step(&system), Step::Other);
    }

    #[test]
    fn file_addresses_are_decoded() {
        assert_eq!(file_path("file:///my%20code/%C3%A4").unwrap(), Path::new("/my code/ä"));
        assert_eq!(file_path("file:///100%"), Some(PathBuf::from("/100%")));
        assert_eq!(file_path("https://x"), None);
        assert_eq!(database_time("1970-01-01 00:00:01.7616451+00:00"), Some(1761));
    }
}
