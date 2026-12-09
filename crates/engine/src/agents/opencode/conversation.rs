//! A conversation of `OpenCode`, from its database, as seen with `OpenCode`
//! 2.5: the messages of a session (`session_message`), numbered by their
//! `seq`, and the parts of each (`session_part`), by their `ordinal`.
//!
//! A message is what the user wrote (`user`), a command they ran
//! (`shell`), a step of the agent (`assistant`), whose parts are its
//! replies, tool calls and reasoning, a summary of what came before
//! (`compaction`), or the end of a turn (`idle`), which says how it went.
//! Parts change in place while the agent works, as a tool call runs and
//! is done: a message is read again, with its parts, when one changes.

use std::{
    collections::{BTreeMap, HashMap},
    io,
    ops::RangeBounds,
    path::PathBuf,
};

use protocol::{AgentKind, Content, Entry, FileChange, Note, ToolState};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::{
    agents::{
        changes,
        steps::{Records, Steps},
        transcript::{self, Grown, Image, capped, excerpt, first_text},
    },
    history::open_database,
};

/// The conversation of a session of `OpenCode`.
pub(super) struct Session;

/// What a message shows: its entries.
type Shown = Vec<Shows>;

/// An entry a message shows.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Shows {
    /// The part it comes from; none for the message itself.
    part: Option<u64>,
    /// When it began, in milliseconds.
    at: Option<u64>,
    content: Content,
}

impl Steps for Session {
    type Step = Shown;
    type Records = Messages;

    const AGENT: AgentKind = AgentKind::OpenCode;

    fn step(record: &Value) -> Option<(u64, Shown)> {
        Some((record["seq"].as_u64()?, message(record)?))
    }

    /// An entry's id is its message's number, and its part's after a `.`.
    fn entries(steps: &BTreeMap<u64, Shown>, range: impl RangeBounds<u64>) -> Vec<(u64, Entry)> {
        steps
            .range(range)
            .flat_map(|(&seq, shown)| {
                shown.iter().map(move |shows| {
                    let id =
                        shows.part.map_or_else(|| seq.to_string(), |part| format!("{seq}.{part}"));
                    (seq, Entry { id, at: shows.at, content: shows.content.clone() })
                })
            })
            .collect()
    }

    /// Images a tool returned are in its part, as `data:` addresses.
    fn image(
        _steps: &BTreeMap<u64, Shown>,
        records: &mut Messages,
        tool: &str,
        index: usize,
    ) -> Option<Image> {
        let (seq, ordinal) = tool.split_once('.')?;
        let part = records
            .part(seq.parse().ok()?, ordinal.parse().ok()?)
            .inspect_err(|err| tracing::debug!(%err, "cannot read a part of OpenCode"))
            .ok()??;
        images_of(&part["state"]["content"])
            .nth(index)
            .and_then(|file| transcript::data_image(file["uri"].as_str()?))
    }
}

/// What a message record shows; `None` for a kind that shows nothing.
fn message(record: &Value) -> Option<Shown> {
    let data = &record["data"];
    let alone = |content| Some(vec![Shows { part: None, at: record["created"].as_u64(), content }]);
    match record["type"].as_str()? {
        "user" => {
            let images = images_of(&data["files"]).count();
            alone(Content::Prompt {
                text: capped(data["text"].as_str().unwrap_or_default()),
                images: u32::try_from(images).unwrap_or(u32::MAX),
                files: Vec::new(),
            })
        }
        "assistant" => Some(record["parts"].as_array()?.iter().filter_map(part).collect()),
        "shell" => alone(shell(data)),
        "compaction" => match data["status"].as_str() {
            Some("completed") => alone(Content::Note { note: Note::Compacted, text: None }),
            Some("failed") => alone(error(data)),
            _ => Some(Vec::new()),
        },
        // How a turn ended.
        "idle" => match data["outcome"].as_str() {
            Some("interrupted") => alone(Content::Note { note: Note::Interrupted, text: None }),
            Some("failed") => alone(error(data)),
            _ => Some(Vec::new()),
        },
        _ => None,
    }
}

/// What a part of the agent's message shows: a reply, or a tool call;
/// its reasoning does not show.
fn part(part: &Value) -> Option<Shows> {
    let data = &part["data"];
    let content = match data["type"].as_str()? {
        "text" => {
            let text = capped(data["text"].as_str()?);
            if text.is_empty() {
                return None;
            }
            Content::Reply { text }
        }
        "tool" => tool(data),
        _ => return None,
    };
    Some(Shows { part: part["ordinal"].as_u64(), at: part["created"].as_u64(), content })
}

/// The names `OpenCode`'s tools show with; others, their own as words.
const NAMES: [(&str, &str); 6] = [
    ("bash", "Shell"),
    ("apply_patch", "Patch"),
    ("webfetch", "WebFetch"),
    ("websearch", "WebSearch"),
    ("todowrite", "TodoWrite"),
    ("multiedit", "MultiEdit"),
];

/// What a tool works on, by the first of these arguments it has.
const SUMMARIES: [&str; 7] =
    ["command", "path", "filePath", "pattern", "url", "query", "description"];

/// A tool call, as far as it went.
fn tool(data: &Value) -> Content {
    let name = data["name"].as_str().unwrap_or_default();
    let state = &data["state"];
    let input = &state["input"];
    let summary = SUMMARIES
        .iter()
        .find_map(|key| input[key].as_str().map(str::to_owned))
        .or_else(|| first_text(input))
        .unwrap_or_default();
    let mut shown = match state["status"].as_str() {
        Some("completed") => ToolState::Done,
        Some("error") if state["error"]["type"] == "permission.rejected" => ToolState::Denied,
        Some("error") => ToolState::Failed,
        // Its input still streams, or it runs.
        _ => ToolState::Running,
    };
    if shown == ToolState::Done && state["metadata"]["exit"].as_i64().is_some_and(|exit| exit != 0)
    {
        shown = ToolState::Failed;
    }
    let text: Vec<&str> = state["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|content| content["type"] == "text")
        .filter_map(|content| content["text"].as_str())
        .collect();
    let output =
        excerpt(&text.join("\n")).or_else(|| state["error"]["message"].as_str().and_then(excerpt));
    Content::Tool {
        name: NAMES
            .iter()
            .find(|(own, _)| *own == name)
            .map_or_else(|| transcript::tool_name(name), |(_, shown)| (*shown).to_owned()),
        summary,
        state: shown,
        output,
        change: change(name, input, state).map(Box::new),
        images: u32::try_from(images_of(&state["content"]).count()).unwrap_or(u32::MAX),
    }
}

/// What a tool changed in a file: the patch `OpenCode` keeps of an edit,
/// else all a file written holds.
fn change(name: &str, input: &Value, state: &Value) -> Option<FileChange> {
    let patched = state["metadata"]["files"].as_array().and_then(|files| files.first());
    if let Some(file) = patched
        && let Some(patch) = file["patch"].as_str()
    {
        return changes::file_change(file["status"] == "added", changes::unified(patch));
    }
    let content = input["content"].as_str().filter(|_| name == "write")?;
    changes::file_change(true, changes::created(content))
}

/// A command the user ran (`!`), as a tool call.
fn shell(data: &Value) -> Content {
    let state = match data["exit"].as_i64() {
        Some(0) => ToolState::Done,
        Some(_) => ToolState::Failed,
        None if data["time"]["completed"].is_u64() => ToolState::Done,
        None => ToolState::Running,
    };
    Content::Tool {
        name: "Shell".to_owned(),
        summary: data["command"].as_str().unwrap_or_default().to_owned(),
        state,
        output: data["output"]["output"].as_str().and_then(excerpt),
        change: None,
        images: 0,
    }
}

/// A turn, or a summary, that failed, with why.
fn error(data: &Value) -> Content {
    Content::Note { note: Note::Error, text: data["error"]["message"].as_str().map(capped) }
}

/// The images among files: those a prompt came with, or a tool returned.
fn images_of(files: &Value) -> impl Iterator<Item = &Value> {
    files.as_array().into_iter().flatten().filter(|file| {
        file["type"] != "text"
            && file["mime"].as_str().is_some_and(|mime| mime.starts_with("image/"))
    })
}

/// The messages of a session in `OpenCode`'s database, read from the last
/// back. Each is a record with its parts:
/// `{"seq", "type", "created", "data", "parts": [{"ordinal", "created", "data"}]}`.
#[derive(Debug)]
pub(super) struct Messages {
    database: PathBuf,
    session: String,
    /// Open once read.
    connection: Option<Connection>,
    /// Since read: the first message read and the last, by their `seq`.
    read: Option<(i64, i64)>,
    /// How many messages were read: fewer since means some were taken
    /// away, as when the user went back to an earlier prompt.
    count: i64,
    /// Whether the first message read is the session's first.
    start: bool,
    /// The database's `data_version` when last read: it changes as
    /// `OpenCode` writes.
    version: Option<i64>,
    /// When the latest change read was made, in milliseconds.
    updated: i64,
}

impl Messages {
    pub(super) fn new(database: PathBuf, session: &str) -> Self {
        Self {
            database,
            session: session.to_owned(),
            connection: None,
            read: None,
            count: 0,
            start: false,
            version: None,
            updated: 0,
        }
    }

    fn connection(&mut self) -> io::Result<&Connection> {
        if self.connection.is_none() {
            self.connection = open_database(&self.database);
        }
        self.connection.as_ref().ok_or_else(|| io::Error::other("cannot open the database"))
    }

    /// Part `ordinal` of message `seq`.
    fn part(&mut self, seq: i64, ordinal: i64) -> io::Result<Option<Value>> {
        let session = self.session.clone();
        let data: Option<String> = self
            .connection()?
            .query_row(
                "SELECT p.data FROM session_part AS p
                 JOIN session_message AS m ON m.id = p.message_id
                 WHERE p.session_id = ?1 AND m.seq = ?2 AND p.ordinal = ?3",
                params![session, seq, ordinal],
                |row| row.get(0),
            )
            .optional()
            .map_err(io::Error::other)?;
        Ok(data.and_then(|data| serde_json::from_str(&data).ok()))
    }

    /// The first of the last `count` messages before `before`.
    fn first_of_last(&mut self, before: i64, count: u64) -> io::Result<Option<i64>> {
        let session = self.session.clone();
        self.connection()?
            .query_row(
                "SELECT min(seq) FROM (SELECT seq FROM session_message
                 WHERE session_id = ?1 AND seq < ?2 ORDER BY seq DESC LIMIT ?3)",
                params![session, before, i64::try_from(count).unwrap_or(i64::MAX)],
                |row| row.get(0),
            )
            .map_err(io::Error::other)
    }

    /// Reads the messages from `from` up to before `to`, notes what was
    /// read, and gives their records: from `from` on, it reads them all,
    /// those it had and those new; else those before it had.
    fn take(&mut self, from: i64, to: i64) -> io::Result<Vec<Value>> {
        let session = self.session.clone();
        let (first, read_last) = match self.read {
            Some((first, read_last)) if from >= first => (first, read_last),
            Some((_, read_last)) => (from, read_last),
            None => (from, from - 1),
        };
        let connection = self.connection()?;
        let (records, updated) =
            messages(connection, &session, from, to).map_err(io::Error::other)?;
        let last = records.last().and_then(|record| record["seq"].as_i64());
        if first == from {
            self.start = !connection
                .query_row(
                    "SELECT EXISTS (SELECT 1 FROM session_message
                     WHERE session_id = ?1 AND seq < ?2)",
                    params![session, from],
                    |row| row.get(0),
                )
                .map_err(io::Error::other)?;
        }
        self.read = Some((first, last.map_or(read_last, |last| last.max(read_last))));
        self.updated = self.updated.max(updated);
        Ok(records)
    }
}

impl Records for Messages {
    /// In messages.
    const WINDOW: u64 = 200;
    const MOST: u64 = 12_800;

    fn open(&mut self, window: u64) -> io::Result<Vec<Value>> {
        let connection = self.connection()?;
        // Before reading: what is written meanwhile is read next.
        let version = data_version(connection)?;
        let first = self.first_of_last(i64::MAX, window)?.unwrap_or(0);
        (self.read, self.updated, self.version) = (None, 0, Some(version));
        let records = self.take(first, i64::MAX)?;
        self.count = i64::try_from(records.len()).unwrap_or(i64::MAX);
        Ok(records)
    }

    fn grown(&mut self) -> io::Result<Grown> {
        let Some((first, last)) = self.read else { return Ok(Grown::Rewritten) };
        let (session, updated, read_version, read_count) =
            (self.session.clone(), self.updated, self.version, self.count);
        let connection = self.connection()?;
        let version = data_version(connection)?;
        if read_version == Some(version) {
            return Ok(Grown::Lines(Vec::new()));
        }
        // How many there are now, how many of them are new, and the first
        // that changed since the latest change read, or with it.
        let (count, new, changed): (i64, i64, Option<i64>) = connection
            .query_row(
                "SELECT count(*), count(*) FILTER (WHERE seq > ?3),
                    min(seq) FILTER (WHERE time_updated >= ?4 OR id IN (SELECT message_id
                        FROM session_part WHERE session_id = ?1 AND time_updated >= ?4))
                 FROM session_message WHERE session_id = ?1 AND seq >= ?2",
                params![session, first, last, updated],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .map_err(io::Error::other)?;
        if count != read_count + new {
            return Ok(Grown::Rewritten);
        }
        self.version = Some(version);
        self.count = count;
        match changed {
            Some(changed) => self.take(changed, i64::MAX).map(Grown::Lines),
            None => Ok(Grown::Lines(Vec::new())),
        }
    }

    fn before(&mut self, window: u64) -> io::Result<Vec<Value>> {
        let Some((first, _)) = self.read else { return Ok(Vec::new()) };
        let Some(from) = self.first_of_last(first, window)? else {
            self.start = true;
            return Ok(Vec::new());
        };
        let records = self.take(from, first)?;
        self.count += i64::try_from(records.len()).unwrap_or(i64::MAX);
        Ok(records)
    }

    fn reaches_start(&self) -> bool {
        self.start
    }
}

/// What changes as another connection writes to the database.
fn data_version(connection: &Connection) -> io::Result<i64> {
    connection.query_row("PRAGMA data_version", [], |row| row.get(0)).map_err(io::Error::other)
}

/// The records of the messages of `session` from `from` up to before `to`,
/// and when the latest of them, or of their parts, changed.
fn messages(
    connection: &Connection,
    session: &str,
    from: i64,
    to: i64,
) -> rusqlite::Result<(Vec<Value>, i64)> {
    let parse = |data: String| serde_json::from_str::<Value>(&data).unwrap_or(Value::Null);
    let mut updated = 0;
    let mut statement = connection.prepare(
        "SELECT id, seq, type, time_created, time_updated, data FROM session_message
         WHERE session_id = ?1 AND seq >= ?2 AND seq < ?3 ORDER BY seq",
    )?;
    // Where each message is among the records, by its id.
    let mut at = HashMap::new();
    let mut records: Vec<Value> = statement
        .query_map(params![session, from, to], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, String>(5)?,
            ))
        })?
        .filter_map(Result::ok)
        .map(|(id, seq, kind, created, changed, data)| {
            updated = updated.max(changed);
            at.insert(id, at.len());
            json!({"seq": seq, "type": kind, "created": created, "data": parse(data), "parts": []})
        })
        .collect();
    let mut statement = connection.prepare(
        "SELECT p.message_id, p.ordinal, p.time_created, p.time_updated, p.data
         FROM session_part AS p JOIN session_message AS m ON m.id = p.message_id
         WHERE p.session_id = ?1 AND m.seq >= ?2 AND m.seq < ?3 ORDER BY p.ordinal",
    )?;
    let parts = statement.query_map(params![session, from, to], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, i64>(2)?,
            row.get::<_, i64>(3)?,
            row.get::<_, String>(4)?,
        ))
    })?;
    for (message, ordinal, created, changed, data) in parts.filter_map(Result::ok) {
        updated = updated.max(changed);
        let Some(&index) = at.get(&message) else { continue };
        if let Some(parts) = records[index]["parts"].as_array_mut() {
            parts.push(json!({"ordinal": ordinal, "created": created, "data": parse(data)}));
        }
    }
    Ok((records, updated))
}

#[cfg(test)]
mod tests {
    use protocol::{Conversation, LineKind};

    use super::*;
    use crate::agents::{
        steps::StepsTranscript,
        transcript::{ENTRIES, Transcript},
    };

    /// A database with a session's tables, as `OpenCode` makes them.
    fn database() -> (tempfile::TempDir, PathBuf, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("opencode.db");
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE session_message (id TEXT PRIMARY KEY, session_id TEXT, type TEXT,
                seq INTEGER, time_created INTEGER, time_updated INTEGER, data TEXT);
             CREATE TABLE session_part (message_id TEXT, session_id TEXT, ordinal INTEGER,
                type TEXT, call_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);",
        )
        .unwrap();
        (dir, path, db)
    }

    fn add_message(db: &Connection, seq: i64, kind: &str, at: i64, data: &Value) {
        db.execute(
            "INSERT INTO session_message VALUES (?1, 'ses', ?2, ?3, ?4, ?4, ?5)",
            params![format!("msg{seq}"), kind, seq, at, data.to_string()],
        )
        .unwrap();
    }

    fn set_part(db: &Connection, seq: i64, ordinal: i64, at: i64, data: &Value) {
        db.execute(
            "DELETE FROM session_part WHERE message_id = ?1 AND ordinal = ?2",
            params![format!("msg{seq}"), ordinal],
        )
        .unwrap();
        db.execute(
            "INSERT INTO session_part VALUES (?1, 'ses', ?2, ?3, NULL, ?4, ?4, ?5)",
            params![format!("msg{seq}"), ordinal, data["type"].as_str(), at, data.to_string()],
        )
        .unwrap();
    }

    fn transcript(path: PathBuf) -> StepsTranscript<Session> {
        StepsTranscript::new("ses", Messages::new(path, "ses"))
    }

    fn kinds(conversation: &Conversation) -> Vec<String> {
        conversation
            .entries
            .iter()
            .map(|entry| match &entry.content {
                Content::Prompt { text, images, .. } => {
                    format!("{} prompt {text} {images}", entry.id)
                }
                Content::Reply { text } => format!("{} reply {text}", entry.id),
                Content::Tool { name, summary, state, images, .. } => {
                    format!("{} {name} {summary} {state:?} {images}", entry.id)
                }
                Content::Note { note, text } => format!("{} {note:?} {text:?}", entry.id),
            })
            .collect()
    }

    fn tool(name: &str, state: &Value) -> Value {
        json!({"type": "tool", "id": "c", "name": name, "state": state})
    }

    /// A turn after the first: an edit, an image read, a write the user
    /// did not allow, a reply; then it is stopped, a command of the user's
    /// fails, and a turn fails.
    fn add_turn(db: &Connection, png: &Value) {
        add_message(db, 4, "assistant", 7, &json!({"content": []}));
        set_part(
            db,
            4,
            0,
            8,
            &tool(
                "edit",
                &json!({"status": "completed", "input": {"path": "/p/a.py"},
                    "metadata": {"files": [{"file": "a.py", "status": "modified",
                        "patch": "--- a.py\n+++ a.py\n@@ -1,1 +1,1 @@\n-print(1)\n+print(2)\n"}]}}),
            ),
        );
        set_part(
            db,
            4,
            1,
            9,
            &tool(
                "read",
                &json!({"status": "completed", "input": {"path": "/p/s.png"},
                    "content": [{"type": "text", "text": "Image read"}, png]}),
            ),
        );
        set_part(
            db,
            4,
            2,
            10,
            &tool(
                "write",
                &json!({"status": "error", "input": {"path": "/p/b"},
                    "error": {"type": "permission.rejected", "message": "No"}}),
            ),
        );
        set_part(db, 4, 3, 11, &json!({"type": "text", "text": "Done."}));
        add_message(db, 5, "idle", 12, &json!({"outcome": "interrupted"}));
        add_message(
            db,
            6,
            "shell",
            13,
            &json!({"command": "pwd", "exit": 1,
            "output": {"output": "nope"}, "time": {"created": 13, "completed": 14}}),
        );
        add_message(
            db,
            7,
            "idle",
            15,
            &json!({"outcome": "failed",
            "error": {"type": "provider", "message": "Overloaded"}}),
        );
    }

    #[test]
    fn a_session_is_its_prompts_replies_and_tool_calls() {
        let (_dir, path, db) = database();
        let png = json!({"type": "file", "mime": "image/png", "uri": "data:image/png;base64,QUFB"});
        add_message(&db, 1, "model-selected", 1, &json!({}));
        add_message(&db, 2, "user", 2, &json!({"text": "Look", "files": [png]}));
        add_message(&db, 3, "assistant", 3, &json!({"content": []}));
        set_part(&db, 3, 0, 4, &json!({"type": "reasoning", "text": "Hm"}));
        set_part(
            &db,
            3,
            1,
            5,
            &tool("shell", &json!({"status": "running", "input": {"command": "ls"}})),
        );
        let mut transcript = transcript(path);
        let conversation = transcript.read().unwrap();
        assert_eq!(kinds(&conversation), ["2 prompt Look 1", "3.1 Shell ls Running 0"]);
        assert_eq!(conversation.entries[1].at, Some(5));
        assert!(!conversation.earlier);
        assert_eq!(transcript.read(), None);

        // The call is done; the agent goes on, and the turn ends.
        set_part(
            &db,
            3,
            1,
            6,
            &tool(
                "shell",
                &json!({"status": "completed", "input": {"command": "ls"},
                    "content": [{"type": "text", "text": "a.txt\n"}],
                    "metadata": {"exit": 0}}),
            ),
        );
        add_turn(&db, &png);
        let conversation = transcript.read().unwrap();
        assert!(!conversation.earlier);
        assert_eq!(
            kinds(&conversation),
            [
                "2 prompt Look 1",
                "3.1 Shell ls Done 0",
                "4.0 Edit /p/a.py Done 0",
                "4.1 Read /p/s.png Done 1",
                "4.2 Write /p/b Denied 0",
                "4.3 reply Done.",
                "5 Interrupted None",
                "6 Shell pwd Failed 0",
                "7 Error Some(\"Overloaded\")",
            ]
        );
        let Content::Tool { output, .. } = &conversation.entries[1].content else { panic!() };
        assert_eq!(output.as_deref(), Some("a.txt"));
        let Content::Tool { change: Some(change), .. } = &conversation.entries[2].content else {
            panic!("no change")
        };
        assert_eq!((change.added, change.removed, change.created), (1, 1, false));
        assert_eq!(change.hunks[0].lines[0].kind, LineKind::Removed);

        let image = transcript.image("4.1", 0).unwrap();
        assert_eq!((image.media_type.as_str(), image.data.as_str()), ("image/png", "QUFB"));
        assert_eq!(transcript.image("4.1", 1), None);

        // Going back to an earlier prompt takes later messages away.
        db.execute("DELETE FROM session_message WHERE seq > 3", []).unwrap();
        assert_eq!(transcript.read().unwrap().entries.len(), 2);
    }

    #[test]
    fn earlier_messages_are_read_as_asked() {
        let (_dir, path, db) = database();
        let total = Messages::WINDOW + 50;
        for seq in 1..=i64::try_from(total).unwrap() {
            add_message(&db, seq, "user", seq, &json!({"text": format!("p{seq}")}));
        }
        let mut transcript = transcript(path);
        let conversation = transcript.read().unwrap();
        assert_eq!(conversation.entries.len(), ENTRIES);
        assert!(conversation.earlier);
        let first = conversation.entries[0].id.clone();
        assert_eq!(first, "51");
        let page = transcript.earlier(&first).unwrap();
        assert_eq!(page.entries.len(), 50);
        assert_eq!(page.entries[0].id, "1");
        assert!(!page.earlier);
    }
}
