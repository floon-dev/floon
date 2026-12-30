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

mod models;
mod prompts;
mod saved;
mod work;

use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
};

use protocol::{AgentKind, AgentSession, Content, Entry, ModelInUse, Note, ToolState};
use serde_json::Value;

use super::{
    Agent, Form, FormKeys, Snapshot, Transcript,
    form::{self, FormQuestion},
    models::{Catalog, InUse, Switch},
    option_value, search_path,
    steps::{Lines, Steps, StepsTranscript},
    transcript::{self, Image, capped, excerpt},
    work::{LinesReader, WorkReader},
};
use crate::history::{
    SessionFiles, clean, json_lines, open_database, read_tail, text, unix_millis,
};

pub(super) struct Antigravity;

impl Agent for Antigravity {
    fn kind(&self) -> AgentKind {
        AgentKind::Antigravity
    }

    fn names(&self) -> &'static [&'static str] {
        &["agy"]
    }

    fn program(&self) -> &'static str {
        "agy"
    }

    fn prompts(&self) -> &'static dyn term::Prompts {
        &prompts::AntigravityPrompts
    }

    fn start_with(&self, prompt: &str) -> String {
        format!("agy --prompt-interactive={prompt}")
    }

    fn resume(&self, id: &str) -> String {
        format!("agy --conversation {id}")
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
        path.is_file().then(|| {
            Box::new(StepsTranscript::<Record>::new(id, Lines::new(path))) as Box<dyn Transcript>
        })
    }

    fn work(&self, id: &str) -> Option<Box<dyn WorkReader>> {
        let path = home()?.join("brain").join(id).join(".system_generated/logs/transcript.jsonl");
        // A helper's conversation is not among those the user had, and what
        // it took is not told.
        path.is_file().then(|| {
            Box::new(LinesReader::<work::Lines>::new(path, Vec::new)) as Box<dyn WorkReader>
        })
    }

    fn models(&self, _cwd: &Path) -> io::Result<Option<Catalog>> {
        let Some(program) = super::program_path("agy") else { return Ok(None) };
        models::catalog(&program, &search_path::get(), &home_dir()?).map(Some)
    }

    fn model_in_use(&self, id: &str, catalog: &Catalog) -> InUse {
        let Some(home) = home() else { return InUse::default() };
        let path = home.join("brain").join(id).join(".system_generated/logs/transcript.jsonl");
        models::in_use(&path, catalog)
    }

    fn switch_model(
        &self,
        _session: Option<&str>,
        to: &ModelInUse,
        _from: Option<&ModelInUse>,
    ) -> Option<Switch> {
        Some(models::switch(to))
    }

    fn effort_rereads(&self) -> bool {
        true
    }

    fn form(&self, id: &str) -> Option<Form> {
        let path = home()?.join("brain").join(id).join(".system_generated/logs/transcript.jsonl");
        waiting_form(&read_tail(&path, FORM_TAIL)?)
    }

    fn export(&self, id: &str) -> io::Result<Snapshot> {
        saved::export_in(&home_dir()?, id)
    }

    fn import(&self, snapshot: &Snapshot, _folder: &Path) -> io::Result<()> {
        // Antigravity continues a conversation by its id, in the folder
        // it is started in.
        saved::import_in(&home_dir()?, snapshot)
    }

    fn form_keys(&self) -> FormKeys {
        use term::{KeyCode, KeyInput, Modifiers};
        const WRITTEN_NEXT: [KeyInput; 1] = [KeyInput::new(KeyCode::Enter, Modifiers::empty())];
        // Each question shows by itself; → moves on, and Enter submits all.
        // Enter closes a written answer and moves on as well.
        FormKeys {
            open: None,
            next: KeyInput::new(KeyCode::Right, Modifiers::empty()),
            written_next: &WRITTEN_NEXT,
            review: false,
        }
    }
}

/// The end of a transcript where a question it waits for is: the last
/// steps written.
const FORM_TAIL: u64 = 64 * 1024;

/// The questions of an `ask_question` call in the last step of `tail`, the
/// end of a transcript: the answers come in the step after it.
fn waiting_form(tail: &str) -> Option<Form> {
    let last = json_lines(tail).last()?;
    let call = last["tool_calls"].as_array()?.iter().find(|call| call["name"] == "ask_question")?;
    // The questions come as JSON in a string.
    let questions: Value = match &call["args"]["questions"] {
        Value::String(questions) => serde_json::from_str(questions).ok()?,
        questions => questions.clone(),
    };
    // All or none: the keys that answer one depend on those after it.
    let questions = questions
        .as_array()?
        .iter()
        .map(|question| {
            Some(FormQuestion {
                text: question["question"].as_str()?.to_owned(),
                header: None,
                options: form::options(&question["options"])?,
                several: question["is_multi_select"].as_bool().unwrap_or(false),
                // Its `Write-in...`.
                own: true,
                answered: false,
            })
        })
        .collect::<Option<Vec<FormQuestion>>>()?;
    let id = last["step_index"].as_u64()?.to_string();
    (!questions.is_empty()).then_some(Form { id, questions })
}

/// Where Antigravity CLI keeps its files.
fn home() -> Option<PathBuf> {
    Some(std::env::home_dir()?.join(".gemini").join("antigravity-cli"))
}

/// [`home`], which there must be.
fn home_dir() -> io::Result<PathBuf> {
    home().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no home folder"))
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

/// A step of a conversation, as far as it is shown.
#[derive(Debug, Clone, PartialEq)]
enum Step {
    /// What the user typed, and how many images they pasted with it.
    Prompt { text: String, images: usize, at: Option<u64> },
    /// What the model answered: text, tools to call, or both.
    Answer {
        text: Option<String>,
        calls: Vec<Call>,
        end: Option<Note>,
        error: Option<String>,
        at: Option<u64>,
    },
    /// How a tool call went: the steps after an answer, one per call,
    /// with the images it returned.
    Outcome { state: ToolState, output: Option<String>, images: Vec<Media> },
    /// Anything else.
    Other,
}

/// An image a tool returned: a file Antigravity CLI keeps beside the
/// transcript, in `media`.
#[derive(Debug, Clone, PartialEq)]
struct Media {
    media_type: String,
    path: PathBuf,
}

/// A tool the model called.
#[derive(Debug, Clone, PartialEq)]
struct Call {
    name: String,
    summary: String,
}

/// Its transcript: a step a line, numbered by `step_index`.
struct Record;

impl Steps for Record {
    type Step = Step;

    type Records = Lines;

    const AGENT: AgentKind = AgentKind::Antigravity;

    fn step(line: &Value) -> Option<(u64, Step)> {
        Some((line["step_index"].as_u64()?, step(line)))
    }

    fn entries(
        steps: &BTreeMap<u64, Step>,
        range: impl std::ops::RangeBounds<u64>,
    ) -> Vec<(u64, Entry)> {
        entries(steps, range)
    }

    /// The images of a call are in the step of its outcome, `tool` being
    /// `<answer>.<call>`.
    fn image(
        steps: &BTreeMap<u64, Step>,
        records: &mut Lines,
        tool: &str,
        index: usize,
    ) -> Option<Image> {
        let (answer, call) = tool.split_once('.')?;
        let outcome = answer.parse::<u64>().ok()? + call.parse::<u64>().ok()?;
        let Some(Step::Outcome { images, .. }) = steps.get(&outcome) else { return None };
        let media = images.get(index)?;
        transcript::file_image(&media.path, &media.media_type, records.path().parent()?)
    }
}

/// The step `line` records.
fn step(line: &Value) -> Step {
    let at = text(line, "created_at").as_deref().and_then(unix_millis);
    let content = line["content"].as_str().unwrap_or_default();
    let status = line["status"].as_str().unwrap_or_default();
    match (line["type"].as_str(), line["source"].as_str()) {
        (Some("USER_INPUT"), Some("USER_EXPLICIT")) => typed(content)
            .map_or(Step::Other, |text| Step::Prompt { text, images: media(line).len(), at }),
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
            Step::Outcome { state, output: excerpt(&output(content)), images: media(line) }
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
    let name = transcript::tool_name(value["name"].as_str().unwrap_or("tool"));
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

/// The images a step holds: those a tool returned, as `file://`
/// addresses; those the user pasted, as paths.
fn media(line: &Value) -> Vec<Media> {
    line["media"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|media| {
            let media_type =
                media["mime_type"].as_str().filter(|kind| kind.starts_with("image/"))?;
            let uri = media["uri"].as_str()?;
            let path = uri.strip_prefix("file://").unwrap_or(uri);
            Some(Media { media_type: media_type.to_owned(), path: PathBuf::from(path) })
        })
        .collect()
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
            Step::Prompt { text, images, at } => entries.push(entry(
                index.to_string(),
                *at,
                Content::Prompt {
                    text: text.clone(),
                    images: u32::try_from(*images).unwrap_or(u32::MAX),
                    files: Vec::new(),
                },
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
                    let (state, output, images) = match outcome {
                        Some(Step::Outcome { state, output, images }) => {
                            (*state, output.clone(), images.len())
                        }
                        _ => (ToolState::Running, None, 0),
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
                            images: u32::try_from(images).unwrap_or(u32::MAX),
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

#[cfg(test)]
mod tests {
    use std::io::Write;

    use protocol::Conversation;
    use rusqlite::Connection;

    use super::*;
    use crate::agents::{tests::args, transcript::ENTRIES};

    #[test]
    fn the_question_of_the_last_step_waits_for_its_answers() {
        let ask = r#"{"step_index":5,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","tool_calls":[{"name":"ask_question","args":{"questions":"[{\"is_multi_select\":false,\"options\":[\"Cat\",\"Dog\",\"Fish\"],\"question\":\"Which pet do you prefer?\"},{\"is_multi_select\":true,\"options\":[\"Tea\",\"Coffee\"],\"question\":\"Which drinks do you like?\"}]"}}]}"#;
        let form = waiting_form(&format!("{ask}\n")).unwrap();
        assert_eq!(form.id, "5");
        assert_eq!(form.questions.len(), 2);
        assert_eq!(form.questions[0].options[1].label, "Dog");
        assert!(form.questions[1].several);
        let answered = r#"{"step_index":6,"source":"MODEL","type":"GENERIC","status":"DONE","content":"A1: Dog\nA2: Tea"}"#;
        assert_eq!(waiting_form(&format!("{ask}\n{answered}\n")), None);
    }

    #[test]
    fn command_lines_name_the_conversation() {
        let named = |list: &[&str]| Antigravity.session_argument(&args(list));
        assert_eq!(named(&["agy", "--conversation", "4a7e-0b"]).as_deref(), Some("4a7e-0b"));
        assert_eq!(named(&["agy", "-r", "4a7e"]).as_deref(), Some("4a7e"));
        assert_eq!(named(&["agy", "--resume=4a7e"]).as_deref(), Some("4a7e"));
        assert_eq!(named(&["agy", "-c"]), None);
        assert_eq!(Antigravity.resume("4a7e-0b"), "agy --conversation 4a7e-0b");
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
        let mut transcript = StepsTranscript::<Record>::new("c", Lines::new(path.clone()));
        let conversation = transcript.read().unwrap();
        assert_eq!(
            kinds(&conversation),
            [
                "0: prompt Create hello.txt",
                "1.1: Write File /src/hello.txt Done Created file.",
                "3: reply Created `hello.txt`.",
                "4: prompt Run uptime",
                "5.1: Run Command uptime Denied Encountered error",
                "7: prompt A poem",
                "8.end: Interrupted",
                "9: prompt Run date",
                "10.1: Run Command date Running -",
            ]
        );
        assert_eq!(conversation.entries[0].at, Some(1000));
        assert!(!conversation.earlier);
        assert_eq!(transcript.read(), None);

        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(outcome(11, "DONE", "Command output:\nMi 9. Dez", None).as_bytes()).unwrap();
        let grown = transcript.read().unwrap();
        assert_eq!(kinds(&grown)[8], "10.1: Run Command date Done Command output:\nMi 9. Dez");
    }

    #[test]
    fn images_tools_returned_are_read_from_beside_the_transcript() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("transcript.jsonl");
        std::fs::create_dir(dir.path().join("media")).unwrap();
        let shown = dir.path().join("media/step_2_media_0.png");
        std::fs::write(&shown, b"AAA").unwrap();
        let read = serde_json::json!([{"name": "read_file", "args": {"Path": "\"/src/a.png\""}}]);
        let media = |uri: String| serde_json::json!({"mime_type": "image/png", "uri": uri});
        let steps = [
            prompt(0, "Look at a.png"),
            answer(1, "", &read, "DONE"),
            line(
                2,
                &serde_json::json!({"source": "MODEL", "type": "GENERIC", "status": "DONE",
                    "content": "Showing binary file of type image/png",
                    "media": [media(format!("file://{}", shown.display())),
                        media("file:///etc/passwd".to_owned())]}),
            ),
        ];
        std::fs::write(&path, steps.concat()).unwrap();
        let mut transcript = StepsTranscript::<Record>::new("c", Lines::new(path));
        let conversation = transcript.read().unwrap();
        let Content::Tool { images, .. } = &conversation.entries[1].content else { panic!() };
        assert_eq!(*images, 2);
        let image = transcript.image("1.1", 0).unwrap();
        assert_eq!((image.media_type.as_str(), image.data.as_str()), ("image/png", "QUFB"));
        // Only files beside the transcript are read.
        assert_eq!(transcript.image("1.1", 1), None);
        assert_eq!(transcript.image("1.2", 0), None);
    }

    #[test]
    fn images_pasted_with_a_prompt_are_counted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("transcript.jsonl");
        let pasted = line(
            0,
            &serde_json::json!({"source": "USER_EXPLICIT", "type": "USER_INPUT",
                "content": "<USER_REQUEST>\nWhat is it?\n</USER_REQUEST>",
                "media": [{"mime_type": "image/png", "uri": "/b/.user_uploaded/u.png"}]}),
        );
        std::fs::write(&path, pasted).unwrap();
        let mut transcript = StepsTranscript::<Record>::new("c", Lines::new(path));
        let conversation = transcript.read().unwrap();
        let Content::Prompt { text, images, .. } = &conversation.entries[0].content else {
            panic!("no prompt")
        };
        assert_eq!((text.as_str(), *images), ("What is it?", 1));
    }

    #[test]
    fn long_conversations_start_with_their_last_entries_and_page_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("transcript.jsonl");
        let steps: Vec<String> =
            (0..500).map(|index| prompt(index, &format!("n{index}"))).collect();
        std::fs::write(&path, steps.concat()).unwrap();
        let mut transcript = StepsTranscript::<Record>::new("c", Lines::new(path));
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
