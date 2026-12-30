//! Claude Code's conversations, from its session files.
//!
//! Every line of a session file with a `uuid` names its `parentUuid`: the
//! conversation is the chain from the last line back. A rewound
//! conversation leaves its abandoned branch in the file, off the chain; a
//! compacted one starts anew with a line whose `logicalParentUuid` leads
//! on. An answer of the API comes in one line per part (thinking, text,
//! each tool call), with the message's id; the results of tool calls come
//! in the user's lines, by the call's id.
//!
//! Session files grow to hundreds of megabytes: they are read from the
//! end, only as far back as the entries shown, then on as they grow.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use protocol::{AgentKind, Content, Conversation, Entry, FileChange, Note, ToolState};
use serde_json::Value;

use super::{command, config_dir, is_switch, tag, unpasted};
use crate::{
    agents::changes::{self, Patch},
    agents::transcript::{
        self, ENTRIES, Grown, Image, LinesFile, MOST_BYTES, MOST_ENTRIES, MOST_IMAGE, PAGE_BYTES,
        Page, Transcript,
    },
    history::{clean, text, unix_millis},
};

/// Bytes read from the end of a session file first; more, up to the
/// most, while that holds too few entries.
const WINDOW: u64 = 4 << 20;
const MOST: u64 = 64 << 20;

/// The file of session `id`: Claude Code keeps it in the folder of the
/// folder it started in, which may not be the pane's any more.
pub(super) fn find(id: &str) -> Option<PathBuf> {
    find_in(&config_dir()?, id)
}

/// The file of session `id` in the configuration folder `config`; the
/// one written last, where a synced session is under two folders.
pub(super) fn find_in(config: &Path, id: &str) -> Option<PathBuf> {
    let projects = config.join("projects");
    let name = format!("{id}.jsonl");
    std::fs::read_dir(projects)
        .ok()?
        .filter_map(Result::ok)
        .map(|folder| folder.path().join(&name))
        .filter_map(|path| {
            let meta = std::fs::metadata(&path).ok().filter(std::fs::Metadata::is_file)?;
            Some((meta.modified().ok()?, path))
        })
        .max_by_key(|(modified, _)| *modified)
        .map(|(_, path)| path)
}

/// Follows a session of Claude Code.
#[derive(Debug)]
pub(super) struct ClaudeTranscript {
    session: String,
    path: PathBuf,
    /// `None` until read, and after the file was written anew.
    file: Option<LinesFile>,
    chain: Chain,
    /// The conversation last read.
    last: Option<Conversation>,
}

impl ClaudeTranscript {
    pub(super) fn new(session: &str, path: PathBuf) -> Self {
        Self { session: session.to_owned(), path, file: None, chain: Chain::default(), last: None }
    }

    /// Reads the file from the end, as far back as it takes to fill the
    /// conversation, or as far as is reasonable.
    fn open(&mut self) -> Option<()> {
        let mut window = WINDOW;
        loop {
            let (file, lines) = LinesFile::open(&self.path, window)
                .inspect_err(|err| tracing::debug!(%err, path = %self.path.display(), "unread"))
                .ok()?;
            self.chain = Chain::default();
            for line in &lines {
                self.chain.add(line);
            }
            let short = self.chain.walk().reaches_beyond && !file.reaches_start();
            self.file = Some(file);
            if !short || window >= MOST {
                return Some(());
            }
            window *= 4;
        }
    }
}

impl Transcript for ClaudeTranscript {
    fn read(&mut self) -> Option<Conversation> {
        match self.file.as_mut().map(LinesFile::grown) {
            None | Some(Ok(Grown::Rewritten)) => self.open()?,
            Some(Ok(Grown::Lines(lines))) if lines.is_empty() => return None,
            Some(Ok(Grown::Lines(lines))) => lines.iter().for_each(|line| self.chain.add(line)),
            Some(Err(err)) => {
                tracing::debug!(%err, path = %self.path.display(), "unread");
                return None;
            }
        }
        let walk = self.chain.walk();
        let conversation = Conversation {
            agent: AgentKind::ClaudeCode,
            session: self.session.clone(),
            entries: walk.entries,
            earlier: walk.earlier,
            waiting: Vec::new(),
        };
        if self.last.as_ref() == Some(&conversation) {
            return None;
        }
        self.last = Some(conversation.clone());
        Some(conversation)
    }

    /// Walks back from `before`; where the chain leads to lines not read
    /// yet, reads further back in the file, more each time, up to
    /// [`MOST`] for one page.
    fn earlier(&mut self, before: &str) -> Option<Page> {
        let mut window = WINDOW;
        let mut read = 0;
        loop {
            let (page, short) = self.chain.page(before)?;
            let Some(file) = self.file.as_mut().filter(|_| short) else { return Some(page) };
            if file.reaches_start() {
                // It leads to a line the file does not hold.
                return Some(Page { earlier: false, ..page });
            }
            if read >= MOST {
                // More next time, from where this read stopped.
                return Some(Page { earlier: true, ..page });
            }
            let lines = file
                .before(window)
                .inspect_err(|err| tracing::debug!(%err, path = %self.path.display(), "unread"))
                .ok()?;
            for line in &lines {
                self.chain.insert(line, false);
            }
            read += window;
            window *= 4;
        }
    }

    /// Looks for the line with the tool's result from the end of the file:
    /// the images asked for are mostly recent.
    fn image(&mut self, tool: &str, index: usize) -> Option<Image> {
        let needle = format!("\"tool_use_id\":{}", serde_json::to_string(tool).ok()?);
        transcript::find_back(&self.path, needle.as_bytes(), |line| image_in(line, tool, index))
            .inspect_err(|err| tracing::debug!(%err, path = %self.path.display(), "unread"))
            .ok()
            .flatten()
    }
}

/// The lines read, linked to their parents.
#[derive(Debug, Default)]
struct Chain {
    nodes: HashMap<String, Node>,
    /// The last line of the main conversation: where the chain ends.
    leaf: Option<String>,
    /// How each tool call went, by its id.
    results: HashMap<String, Outcome>,
    /// Where the conversation shown starts, once it was walked: it grows
    /// from there as long as the chain passes it.
    first: Option<String>,
}

/// A line of the file.
#[derive(Debug)]
struct Node {
    parent: Option<String>,
    /// The API message the line is a part of, for an answer's lines.
    message: Option<String>,
    entries: Vec<Entry>,
    /// About how many bytes its entries are, sent.
    size: usize,
}

/// How a tool call went.
#[derive(Debug, Clone)]
struct Outcome {
    state: ToolState,
    output: Option<String>,
    change: Option<Box<FileChange>>,
    /// How many images it returned.
    images: u32,
    /// About how many bytes it adds to its tool call's entry, sent.
    size: usize,
}

/// The conversation, walked back from the end.
#[derive(Debug, Default)]
struct Walk {
    entries: Vec<Entry>,
    /// Earlier entries were left out.
    earlier: bool,
    /// It went back to a line not read: the file holds more before.
    reaches_beyond: bool,
}

impl Chain {
    /// Adds a line that follows those read.
    fn add(&mut self, line: &Value) {
        self.insert(line, true);
    }

    /// Adds a line, one that follows those read when `last`: the
    /// conversation may end with it then.
    fn insert(&mut self, line: &Value, last: bool) {
        let Some(uuid) = text(line, "uuid") else { return };
        record_results(line, &mut self.results);
        let parent = text(line, "parentUuid").or_else(|| text(line, "logicalParentUuid"));
        let at = text(line, "timestamp").as_deref().and_then(unix_millis);
        let entries = entries(line, &uuid, at);
        let message = text(&line["message"], "id");
        if last && line["isSidechain"] != true {
            self.leaf = Some(uuid.clone());
        }
        let size = serde_json::to_vec(&entries).map_or(0, |json| json.len());
        self.nodes.insert(uuid, Node { parent, message, entries, size });
    }

    /// The conversation from where it was shown first, else its last
    /// [`ENTRIES`] entries. One that no longer passes its first entry, as
    /// it was rewound before it, starts anew.
    fn walk(&mut self) -> Walk {
        let (walk, first) = self
            .walk_from(self.first.as_deref())
            .or_else(|| self.walk_from(None))
            .unwrap_or_default();
        self.first = first;
        walk
    }

    /// The conversation from the leaf back to the line `first`, or to
    /// [`ENTRIES`] entries or [`MOST_BYTES`] without one, and the id of the
    /// line it starts with; `None` if the chain does not pass `first`, or
    /// only beyond [`MOST_ENTRIES`] entries or [`MOST_BYTES`].
    fn walk_from(&self, first: Option<&str>) -> Option<(Walk, Option<String>)> {
        let mut path: Vec<(&str, &Node)> = Vec::new();
        let (mut count, mut size) = (0, 0);
        let mut walk = Walk::default();
        let mut passed = false;
        let mut at = self.leaf.as_deref();
        while let Some(id) = at {
            let Some((id, node)) = self.nodes.get_key_value(id) else {
                walk.reaches_beyond = true;
                walk.earlier = true;
                break;
            };
            path.push((id, node));
            count += node.entries.len();
            size += self.size_of(node);
            let full = size >= MOST_BYTES;
            if first.is_some() && (full || count > MOST_ENTRIES) {
                return None;
            }
            if first.map_or(count >= ENTRIES || full, |first| first == id) {
                passed = true;
                walk.earlier = node.parent.is_some();
                break;
            }
            at = node.parent.as_deref();
        }
        if first.is_some() && !passed {
            return None;
        }
        let first = path.last().map(|(id, _)| (*id).to_owned());
        walk.entries = merge(path.iter().rev().map(|(_, node)| *node), &self.results);
        Some((walk, first))
    }
}

impl Chain {
    /// The entries before the entry `before`, up to [`ENTRIES`] or about
    /// [`PAGE_BYTES`] of them, and whether the chain leads on to lines not
    /// read; `None` when the conversation does not pass `before`.
    fn page(&self, before: &str) -> Option<(Page, bool)> {
        let mut at = self.leaf.as_deref();
        // The line of `before`, and those of its entries that came before it.
        let (mut at, head) = loop {
            let node = self.nodes.get(at?)?;
            if let Some(index) = node.entries.iter().position(|entry| entry.id == before) {
                let head = Node {
                    parent: None,
                    message: node.message.clone(),
                    entries: node.entries[..index].to_vec(),
                    size: 0,
                };
                break (node.parent.as_deref(), head);
            }
            at = node.parent.as_deref();
        };
        let mut path: Vec<&Node> = vec![&head];
        let (mut count, mut size) = (head.entries.len(), 0);
        let mut short = false;
        while let Some(id) = at {
            if count >= ENTRIES || size >= PAGE_BYTES {
                break;
            }
            let Some(node) = self.nodes.get(id) else {
                short = true;
                break;
            };
            path.push(node);
            count += node.entries.len();
            size += self.size_of(node);
            at = node.parent.as_deref();
        }
        let entries = merge(path.into_iter().rev(), &self.results);
        Some((Page { entries, earlier: at.is_some() }, short))
    }

    /// About how many bytes `node`'s entries are, sent with how their tool
    /// calls went.
    fn size_of(&self, node: &Node) -> usize {
        let outcomes = node.entries.iter().filter_map(|entry| self.results.get(&entry.id));
        node.size + outcomes.map(|outcome| outcome.size).sum::<usize>()
    }
}

/// The entries of `nodes`, in order: the parts of one answer's text made
/// one reply, and each tool call with how it went.
fn merge<'a>(
    nodes: impl Iterator<Item = &'a Node>,
    results: &HashMap<String, Outcome>,
) -> Vec<Entry> {
    let mut entries: Vec<Entry> = Vec::new();
    let mut last_message: Option<&str> = None;
    for node in nodes {
        for entry in &node.entries {
            let mut entry = entry.clone();
            if let Content::Tool { state, output, change, images, .. } = &mut entry.content
                && let Some(outcome) = results.get(&entry.id)
            {
                *state = outcome.state;
                output.clone_from(&outcome.output);
                change.clone_from(&outcome.change);
                *images = outcome.images;
            }
            let same_answer = node.message.is_some() && node.message.as_deref() == last_message;
            if same_answer
                && let Content::Reply { text: more } = &entry.content
                && let Some(Entry { content: Content::Reply { text }, .. }) = entries.last_mut()
            {
                text.push_str("\n\n");
                text.push_str(more);
                continue;
            }
            entries.push(entry);
        }
        if !node.entries.is_empty() {
            last_message = node.message.as_deref();
        }
    }
    entries
}

/// The entries a line adds to the conversation.
fn entries(line: &Value, uuid: &str, at: Option<u64>) -> Vec<Entry> {
    let entry = |id: String, content| Entry { id, at, content };
    match line["type"].as_str() {
        Some("user") => {
            user(line).map(|content| entry(uuid.to_owned(), content)).into_iter().collect()
        }
        Some("assistant") if line["isApiErrorMessage"] == true => {
            let content = Content::Note { note: Note::Error, text: answer_text(line) };
            vec![entry(uuid.to_owned(), content)]
        }
        Some("assistant") => parts(&line["message"]["content"])
            .enumerate()
            .filter_map(|(index, part)| {
                let id = || if index == 0 { uuid.to_owned() } else { format!("{uuid}.{index}") };
                match part["type"].as_str()? {
                    "text" => {
                        let text = transcript::capped(part["text"].as_str()?);
                        (!text.is_empty()).then(|| entry(id(), Content::Reply { text }))
                    }
                    "tool_use" => {
                        let tool = Content::Tool {
                            name: shown_name(part["name"].as_str()?),
                            summary: summary(part["name"].as_str()?, &part["input"]),
                            state: ToolState::Running,
                            output: None,
                            change: None,
                            images: 0,
                        };
                        Some(entry(text(part, "id")?, tool))
                    }
                    _ => None,
                }
            })
            .collect(),
        Some("attachment") => {
            queued(line).map(|content| entry(uuid.to_owned(), content)).into_iter().collect()
        }
        Some("system") if line["subtype"] == "compact_boundary" => {
            vec![entry(uuid.to_owned(), Content::Note { note: Note::Compacted, text: None })]
        }
        _ => Vec::new(),
    }
}

/// What the user's line says: a prompt, a command, an interruption; not
/// the tool results, notes and reminders Claude Code sends as the user's.
pub(super) fn user(line: &Value) -> Option<Content> {
    let quiet = ["isMeta", "isCompactSummary", "isVisibleInTranscriptOnly"];
    if quiet.iter().any(|key| line[key] == true) || line["promptSource"] == "system" {
        return None;
    }
    if line["origin"]["kind"].as_str().is_some_and(|kind| kind != "human") {
        return None;
    }
    let content = &line["message"]["content"];
    if parts(content).any(|part| part["type"] == "tool_result") {
        return None;
    }
    let text = match content {
        Value::String(text) => text.clone(),
        _ => parts(content).filter_map(|part| part["text"].as_str()).collect::<Vec<_>>().join("\n"),
    };
    let images = parts(content).filter(|part| part["type"] == "image").count();
    let text = unpasted(&text);
    let text = text.trim();
    if text.starts_with("[Request interrupted by user") {
        return Some(Content::Note { note: Note::Interrupted, text: None });
    }
    let text = if text.starts_with('<') {
        // A command, or the output Claude Code shows of one; a switch of the
        // model is shown by it, not as a prompt.
        command(text)
            .filter(|name| !is_switch(name))
            .map(|name| match tag(text, "command-args").map(str::trim) {
                Some(args) if !args.is_empty() => format!("{name} {args}"),
                _ => name,
            })
            .or_else(|| tag(text, "bash-input").map(|input| format!("!{input}")))?
    } else {
        transcript::capped(text)
    };
    let images = u32::try_from(images).unwrap_or(u32::MAX);
    (!text.is_empty() || images > 0).then_some(Content::Prompt { text, images, files: Vec::new() })
}

/// What the user sent while Claude Code worked, and it took in the middle
/// of its turn: kept as an attachment, not as the user's line.
pub(super) fn queued(line: &Value) -> Option<Content> {
    let queued = &line["attachment"];
    if queued["type"] != "queued_command" {
        return None;
    }
    if queued["origin"]["kind"].as_str().is_some_and(|kind| kind != "human") {
        return None;
    }
    let prompt = &queued["prompt"];
    let text = match prompt {
        Value::String(text) => text.clone(),
        _ => parts(prompt).filter_map(|part| part["text"].as_str()).collect::<Vec<_>>().join("\n"),
    };
    let images = parts(prompt).filter(|part| part["type"] == "image").count();
    let text = transcript::capped(unpasted(&text).trim());
    let text = match queued["commandMode"].as_str() {
        None | Some("prompt") => text,
        Some("bash") => format!("!{text}"),
        Some(_) => return None,
    };
    let images = u32::try_from(images).unwrap_or(u32::MAX);
    (!text.is_empty() || images > 0).then_some(Content::Prompt { text, images, files: Vec::new() })
}

/// The text of an answer, e.g. an error's message.
fn answer_text(line: &Value) -> Option<String> {
    let texts: Vec<&str> =
        parts(&line["message"]["content"]).filter_map(|part| part["text"].as_str()).collect();
    (!texts.is_empty()).then(|| transcript::capped(&texts.join("\n")))
}

/// Takes the results of tool calls a line carries.
fn record_results(line: &Value, results: &mut HashMap<String, Outcome>) {
    if line["type"] != "user" {
        return;
    }
    let calls: Vec<&Value> =
        parts(&line["message"]["content"]).filter(|part| part["type"] == "tool_result").collect();
    // What a tool did, as Claude Code keeps it beside a line's one result.
    let single = calls.len() == 1;
    for part in calls {
        let Some(id) = text(part, "tool_use_id") else { continue };
        let output = match &part["content"] {
            Value::String(text) => text.clone(),
            content => parts(content)
                .filter_map(|part| part["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n"),
        };
        let state = if part["is_error"] != true {
            ToolState::Done
        } else if is_refusal(&output) {
            ToolState::Denied
        } else {
            ToolState::Failed
        };
        let change = (single && state == ToolState::Done)
            .then(|| file_change(&line["toolUseResult"]))
            .flatten()
            .map(Box::new);
        let images = u32::try_from(images_of(part).count()).unwrap_or(u32::MAX);
        let output = transcript::excerpt(&output);
        let size = output.as_ref().map_or(0, String::len)
            + change
                .as_ref()
                .map_or(0, |change| serde_json::to_vec(change).map_or(0, |json| json.len()));
        results.insert(id, Outcome { state, output, change, images, size });
    }
}

/// The images a tool's result holds, as Claude Code keeps them: each with
/// its data in base64 and its type.
fn images_of(result: &Value) -> impl Iterator<Item = &Value> {
    parts(&result["content"]).filter(|part| {
        part["type"] == "image"
            && part["source"]["type"] == "base64"
            && part["source"]["data"].is_string()
    })
}

/// Image `index` of what the tool call `tool` returned, if `line` holds it.
fn image_in(line: &Value, tool: &str, index: usize) -> Option<Image> {
    let result = parts(&line["message"]["content"])
        .find(|part| part["type"] == "tool_result" && part["tool_use_id"] == tool)?;
    let source = &images_of(result).nth(index)?["source"];
    let data = source["data"].as_str()?;
    if data.len() > MOST_IMAGE {
        return None;
    }
    let media_type = source["media_type"].as_str().unwrap_or("image/png").to_owned();
    Some(Image { media_type, data: data.to_owned() })
}

/// What an edit or a write changed, from what Claude Code keeps of it: the
/// patch it made, or for a file it created, the file.
fn file_change(result: &Value) -> Option<FileChange> {
    result["filePath"].as_str()?;
    let created = result["type"] == "create";
    let patches: Vec<Patch> = if created {
        changes::created(result["content"].as_str()?)
    } else {
        result["structuredPatch"]
            .as_array()?
            .iter()
            .filter_map(|hunk| {
                let start = |key: &str| u32::try_from(hunk[key].as_u64()?).ok();
                let lines = hunk["lines"]
                    .as_array()?
                    .iter()
                    .filter_map(|line| line.as_str().map(str::to_owned));
                Some((start("oldStart")?, start("newStart")?, lines.collect()))
            })
            .collect()
    };
    changes::file_change(created, patches)
}

/// Whether a tool's error says the user did not allow it.
fn is_refusal(output: &str) -> bool {
    output.contains("doesn't want to proceed") || output.contains("user rejected")
}

/// A tool's name as shown: Claude Code's own, but `Shell` for its shell,
/// as the other agents' shells show.
fn shown_name(name: &str) -> String {
    if name == "Bash" { "Shell" } else { name }.to_owned()
}

/// What a tool call works on, in a line.
fn summary(name: &str, input: &Value) -> String {
    let field = |key: &str| input[key].as_str().map(str::to_owned);
    let found = match name {
        "Bash" => field("command"),
        "Read" | "Write" | "Edit" | "MultiEdit" => field("file_path"),
        "NotebookEdit" => field("notebook_path"),
        "Grep" | "Glob" => field("pattern"),
        "WebFetch" => field("url"),
        "WebSearch" => field("query"),
        "Task" | "Agent" => field("description"),
        "Skill" => field("skill"),
        "TodoWrite" => input["todos"].as_array().map(|todos| format!("{} tasks", todos.len())),
        _ => None,
    };
    found
        .or_else(|| transcript::first_text(input))
        .and_then(|text| clean(&text))
        .unwrap_or_default()
}

/// The parts of a message's content; none for a plain string.
fn parts(content: &Value) -> impl Iterator<Item = &Value> {
    content.as_array().into_iter().flatten()
}

#[cfg(test)]
mod tests {
    use protocol::LineKind;
    use serde_json::json;

    use super::*;
    use crate::agents::changes::CHANGE_LINES;

    fn line(uuid: &str, parent: Option<&str>, rest: &Value) -> Value {
        let mut line =
            json!({"uuid": uuid, "parentUuid": parent, "timestamp": "1970-01-01T00:00:01.000Z"});
        line.as_object_mut().unwrap().extend(rest.as_object().unwrap().clone());
        line
    }

    fn prompt(uuid: &str, parent: Option<&str>, text: &str) -> Value {
        line(
            uuid,
            parent,
            &json!({"type": "user", "promptSource": "typed", "message": {"content": text}}),
        )
    }

    fn answer(uuid: &str, parent: &str, message: &str, part: &Value) -> Value {
        line(
            uuid,
            Some(parent),
            &json!({"type": "assistant", "message": {"id": message, "content": [part]}}),
        )
    }

    fn result(uuid: &str, parent: &str, call: &str, output: &str, error: bool) -> Value {
        let part = json!({"type": "tool_result", "tool_use_id": call, "content": output, "is_error": error});
        line(uuid, Some(parent), &json!({"type": "user", "message": {"content": [part]}}))
    }

    fn chain(lines: &[Value]) -> Chain {
        let mut chain = Chain::default();
        for line in lines {
            chain.add(line);
        }
        chain
    }

    fn kinds(entries: &[Entry]) -> Vec<String> {
        entries
            .iter()
            .map(|entry| match &entry.content {
                Content::Prompt { text, .. } => format!("prompt {text}"),
                Content::Reply { text } => format!("reply {text}"),
                Content::Tool { name, summary, state, .. } => format!("{name} {summary} {state:?}"),
                Content::Note { note, .. } => format!("{note:?}"),
            })
            .collect()
    }

    #[test]
    fn a_conversation_is_its_prompts_replies_and_tool_calls() {
        let lines = [
            prompt("p", None, "list the files"),
            answer("a1", "p", "m1", &json!({"type": "thinking", "thinking": ""})),
            answer("a2", "a1", "m1", &json!({"type": "text", "text": "Sure."})),
            answer(
                "a3",
                "a2",
                "m1",
                &json!({"type": "tool_use", "id": "t1", "name": "Bash", "input": {"command": "ls -la"}}),
            ),
            result("r", "a3", "t1", "a\nb", false),
            line("h", Some("r"), &json!({"type": "attachment", "attachment": {}})),
            answer("a4", "h", "m2", &json!({"type": "text", "text": "Two files."})),
            answer("a5", "a4", "m2", &json!({"type": "text", "text": "Both small."})),
        ];
        let walk = chain(&lines).walk();
        assert_eq!(
            kinds(&walk.entries),
            [
                "prompt list the files",
                "reply Sure.",
                "Shell ls -la Done",
                "reply Two files.\n\nBoth small."
            ]
        );
        assert!(!walk.earlier);
        let Content::Tool { output, .. } = &walk.entries[2].content else { panic!() };
        assert_eq!(output.as_deref(), Some("a\nb"));
        assert_eq!(walk.entries[0].at, Some(1000));
    }

    #[test]
    fn a_rewound_conversation_follows_the_branch_taken() {
        let lines = [
            prompt("p1", None, "first"),
            answer("a1", "p1", "m1", &json!({"type": "text", "text": "one"})),
            prompt("p2", Some("a1"), "abandoned"),
            answer("a2", "p2", "m2", &json!({"type": "text", "text": "gone"})),
            prompt("p3", Some("a1"), "taken"),
        ];
        let walk = chain(&lines).walk();
        assert_eq!(kinds(&walk.entries), ["prompt first", "reply one", "prompt taken"]);
    }

    #[test]
    fn compacted_conversations_go_on_past_the_summary() {
        let boundary =
            json!({"type": "system", "subtype": "compact_boundary", "logicalParentUuid": "a1"});
        let summary = json!({"type": "user", "isCompactSummary": true, "message": {"content": "This session is being continued"}});
        let lines = [
            prompt("p1", None, "before"),
            answer("a1", "p1", "m1", &json!({"type": "text", "text": "long work"})),
            line("c", None, &boundary),
            line("s", Some("c"), &summary),
            prompt("p2", Some("s"), "after"),
        ];
        let walk = chain(&lines).walk();
        assert_eq!(
            kinds(&walk.entries),
            ["prompt before", "reply long work", "Compacted", "prompt after"]
        );
    }

    #[test]
    fn a_pasted_prompt_is_a_prompt() {
        let pasted = "<pasted_content id=\"0b7b\">\nLine 1\nLine 2\n</pasted_content id=\"0b7b\">";
        let lines = [
            prompt("p1", None, &format!("\n\n{pasted}\n")),
            prompt("p2", Some("p1"), &format!("Look at this:\n{pasted}\nand say why")),
        ];
        let walk = chain(&lines).walk();
        assert_eq!(
            kinds(&walk.entries),
            ["prompt Line 1\nLine 2", "prompt Look at this:\nLine 1\nLine 2\nand say why"]
        );
    }

    #[test]
    fn what_the_user_sent_while_claude_code_worked_is_a_prompt() {
        let queued = |uuid: &str, parent: &str, attachment: Value| {
            line(uuid, Some(parent), &json!({"type": "attachment", "attachment": attachment}))
        };
        let lines = [
            prompt("p1", None, "Run the tests"),
            queued(
                "q1",
                "p1",
                json!({"type": "queued_command", "prompt": "Also fix the docs", "commandMode": "prompt", "origin": {"kind": "human"}}),
            ),
            queued(
                "q2",
                "q1",
                json!({"type": "queued_command", "prompt": "git status", "commandMode": "bash"}),
            ),
            queued(
                "q3",
                "q2",
                json!({"type": "queued_command", "prompt": "Task done", "origin": {"kind": "task-notification"}}),
            ),
            queued("q4", "q3", json!({"type": "hook_success", "content": ""})),
        ];
        let walk = chain(&lines).walk();
        assert_eq!(
            kinds(&walk.entries),
            ["prompt Run the tests", "prompt Also fix the docs", "prompt !git status"]
        );
    }

    #[test]
    fn what_claude_code_sends_as_the_user_is_not_a_prompt() {
        let lines = [
            prompt(
                "p1",
                None,
                "<command-name>/review</command-name>\n<command-args>42</command-args>",
            ),
            prompt("p2", Some("p1"), "<local-command-stdout>Reviewed</local-command-stdout>"),
            line(
                "p3",
                Some("p2"),
                &json!({"type": "user", "isMeta": true, "message": {"content": "Caveat"}}),
            ),
            line(
                "p4",
                Some("p3"),
                &json!({"type": "user", "origin": {"kind": "task-notification"}, "message": {"content": "done"}}),
            ),
            prompt("p5", Some("p4"), "[Request interrupted by user]"),
            prompt("p6", Some("p5"), "<bash-input>git status</bash-input>"),
        ];
        let walk = chain(&lines).walk();
        assert_eq!(
            kinds(&walk.entries),
            ["prompt /review 42", "Interrupted", "prompt !git status"]
        );
    }

    #[test]
    fn switching_the_model_is_not_a_prompt() {
        let lines = [
            prompt(
                "p1",
                None,
                "<command-name>/model</command-name>\n<command-args>haiku</command-args>",
            ),
            prompt(
                "p2",
                Some("p1"),
                "<command-name>/effort</command-name>\n<command-args>low</command-args>",
            ),
            prompt("p3", Some("p2"), "Run the tests"),
        ];
        assert_eq!(kinds(&chain(&lines).walk().entries), ["prompt Run the tests"]);
    }

    #[test]
    fn edits_and_writes_say_what_they_changed() {
        let edit = json!({
            "filePath": "/code/a.rs",
            "structuredPatch": [{"oldStart": 3, "oldLines": 2, "newStart": 3, "newLines": 2, "lines": [" keep", "-old", "+new"]}],
        });
        let change = file_change(&edit).unwrap();
        assert_eq!(
            (change.added, change.removed, change.created, change.cut),
            (1, 1, false, false)
        );
        let lines: Vec<_> = change.hunks[0]
            .lines
            .iter()
            .map(|line| (line.kind, line.old, line.new, line.text.as_str()))
            .collect();
        assert_eq!(
            lines,
            [
                (LineKind::Context, Some(3), Some(3), "keep"),
                (LineKind::Removed, Some(4), None, "old"),
                (LineKind::Added, None, Some(4), "new"),
            ]
        );

        let created = json!({"type": "create", "filePath": "/code/b.txt", "content": "one\ntwo\n", "structuredPatch": []});
        let change = file_change(&created).unwrap();
        assert!(change.created);
        let texts: Vec<_> = change.hunks[0].lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(texts, ["one", "two"]);

        let long: Vec<String> = (0..CHANGE_LINES + 5).map(|n| format!("+{n}")).collect();
        let edit = json!({"filePath": "/c", "structuredPatch": [{"oldStart": 1, "newStart": 1, "lines": long}]});
        let change = file_change(&edit).unwrap();
        assert_eq!(
            (change.added as usize, change.hunks[0].lines.len(), change.cut),
            (CHANGE_LINES + 5, CHANGE_LINES, true)
        );

        // Reads, and results of other tools, change nothing.
        assert_eq!(file_change(&json!({"type": "text", "file": {}})), None);

        // The call shows it once it went well.
        let call = json!({"type": "tool_use", "id": "t1", "name": "Edit", "input": {"file_path": "/code/a.rs"}});
        let mut done = result("r", "a", "t1", "ok", false);
        done["toolUseResult"] = edit;
        let walk = chain(&[prompt("p", None, "fix"), answer("a", "p", "m1", &call), done]).walk();
        let Content::Tool { change, .. } = &walk.entries[1].content else { panic!() };
        assert!(change.as_ref().is_some_and(|change| change.cut));
    }

    #[test]
    fn refused_and_failed_tool_calls_say_so() {
        let call = |id: &str| json!({"type": "tool_use", "id": id, "name": "Edit", "input": {"file_path": "/src/a.rs"}});
        let lines = [
            prompt("p", None, "edit"),
            answer("a1", "p", "m1", &call("t1")),
            answer("a2", "a1", "m1", &call("t2")),
            answer("a3", "a2", "m1", &call("t3")),
            result("r1", "a3", "t1", "The user doesn't want to proceed with this tool use.", true),
            result("r2", "r1", "t2", "File has not been read yet", true),
        ];
        let walk = chain(&lines).walk();
        assert_eq!(
            kinds(&walk.entries),
            [
                "prompt edit",
                "Edit /src/a.rs Denied",
                "Edit /src/a.rs Failed",
                "Edit /src/a.rs Running"
            ]
        );
    }

    #[test]
    fn long_conversations_start_with_their_last_entries_and_grow_from_there() {
        let mut lines = vec![prompt("0", None, "p0")];
        for n in 1..=ENTRIES + 10 {
            lines.push(prompt(&n.to_string(), Some(&(n - 1).to_string()), &format!("p{n}")));
        }
        let mut chain = chain(&lines);
        let walk = chain.walk();
        assert_eq!(walk.entries.len(), ENTRIES);
        assert!(walk.earlier);
        let last = ENTRIES + 10;
        chain.add(&prompt("new", Some(&last.to_string()), "more"));
        let walk = chain.walk();
        assert_eq!(walk.entries.len(), ENTRIES + 1, "grows from the first entry shown");
        // Rewound before the first entry shown: it starts anew.
        chain.add(&prompt("back", Some("3"), "again"));
        let walk = chain.walk();
        assert_eq!(kinds(&walk.entries).last().map(String::as_str), Some("prompt again"));
        assert_eq!(walk.entries.len(), 5);
        assert!(!walk.earlier);
    }

    #[test]
    fn a_watched_conversation_grown_too_long_starts_again_from_its_last_entries() {
        let mut lines = vec![prompt("0", None, "p0")];
        for n in 1..ENTRIES {
            lines.push(prompt(&n.to_string(), Some(&(n - 1).to_string()), &format!("p{n}")));
        }
        let mut chain = chain(&lines);
        assert_eq!(chain.walk().entries.len(), ENTRIES);
        for n in ENTRIES..MOST_ENTRIES {
            chain.add(&prompt(&n.to_string(), Some(&(n - 1).to_string()), &format!("p{n}")));
        }
        assert_eq!(chain.walk().entries.len(), MOST_ENTRIES, "grows while it is watched");
        let last = MOST_ENTRIES - 1;
        chain.add(&prompt(&MOST_ENTRIES.to_string(), Some(&last.to_string()), "one more"));
        let walk = chain.walk();
        assert_eq!(walk.entries.len(), ENTRIES, "starts again from its last entries");
        assert!(walk.earlier);
    }

    #[test]
    fn a_conversation_keeps_no_more_than_its_bytes() {
        let long = "x".repeat(30 * 1024);
        let mut lines = vec![prompt("0", None, &long)];
        for n in 1..ENTRIES {
            lines.push(prompt(&n.to_string(), Some(&(n - 1).to_string()), &long));
        }
        let walk = chain(&lines).walk();
        let size: usize =
            walk.entries.iter().map(|entry| serde_json::to_vec(entry).unwrap().len()).sum();
        assert!(walk.entries.len() < ENTRIES && walk.earlier);
        assert!(size < MOST_BYTES + 64 * 1024, "{size} bytes");
    }

    #[test]
    fn earlier_entries_are_read_page_by_page_back_to_the_start() {
        // More than the first read holds of the file.
        let lines: usize = 1200;
        let long = "x".repeat(5 * 1024);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.jsonl");
        let mut file = String::new();
        for n in 0..lines {
            let parent = n.checked_sub(1).map(|p| p.to_string());
            file.push_str(&prompt(&n.to_string(), parent.as_deref(), &long).to_string());
            file.push('\n');
        }
        assert!(file.len() as u64 > WINDOW);
        std::fs::write(&path, file).unwrap();

        let mut transcript = ClaudeTranscript::new("s", path);
        let conversation = transcript.read().unwrap();
        assert!(conversation.earlier && conversation.entries.len() == ENTRIES);
        let mut ids: Vec<String> = conversation.entries.iter().map(|e| e.id.clone()).collect();
        loop {
            let page = transcript.earlier(&ids[0]).unwrap();
            assert!(!page.entries.is_empty() && page.entries.len() <= ENTRIES);
            ids.splice(0..0, page.entries.into_iter().map(|e| e.id));
            if !page.earlier {
                break;
            }
        }
        let all: Vec<String> = (0..lines).map(|n| n.to_string()).collect();
        assert_eq!(ids, all);
        assert_eq!(transcript.earlier("none"), None);
    }

    #[test]
    fn images_tools_returned_are_counted_and_read_when_asked() {
        let read = json!({"type": "tool_use", "id": "call", "name": "Read", "input": {"file_path": "/tmp/shot.png"}});
        let image = |data: &str| json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": data}});
        let part = json!({"type": "tool_result", "tool_use_id": "call", "content": [image("Zmlyc3Q="), image("c2Vjb25k")]});
        let lines = [
            prompt("1", None, "Take a screenshot"),
            answer("2", "1", "m1", &read),
            line("3", Some("2"), &json!({"type": "user", "message": {"content": [part]}})),
        ];
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.jsonl");
        let file: String = lines.iter().map(|line| line.to_string() + "\n").collect();
        std::fs::write(&path, file).unwrap();

        let mut transcript = ClaudeTranscript::new("s", path);
        let conversation = transcript.read().unwrap();
        let Content::Tool { images, .. } = &conversation.entries[1].content else {
            panic!("not the tool call")
        };
        assert_eq!(*images, 2);
        let second = transcript.image("call", 1).unwrap();
        assert_eq!((second.media_type.as_str(), second.data.as_str()), ("image/png", "c2Vjb25k"));
        assert_eq!(transcript.image("call", 2), None);
        assert_eq!(transcript.image("other", 0), None);
    }

    #[test]
    fn a_page_holds_what_came_before_within_one_line() {
        let call = json!({"type": "tool_use", "id": "call", "name": "Bash", "input": {}});
        let lines = [
            prompt("p", None, "hi"),
            line(
                "a",
                Some("p"),
                &json!({"type": "assistant", "message": {"id": "m", "content": [
                {"type": "text", "text": "Looking."}, call]}}),
            ),
        ];
        let (page, short) = chain(&lines).page("call").unwrap();
        assert!(!short && !page.earlier);
        assert_eq!(kinds(&page.entries), ["prompt hi", "reply Looking."]);
    }

    #[test]
    fn tools_are_summed_up_by_what_they_work_on() {
        assert_eq!(summary("Bash", &json!({"command": "cargo  test\n-p x"})), "cargo test -p x");
        assert_eq!(summary("TodoWrite", &json!({"todos": [1, 2]})), "2 tasks");
        assert_eq!(summary("mcp__x__y", &json!({"n": 1, "query": "who"})), "who");
        assert_eq!(summary("Other", &json!({})), "");
    }

    /// Reads a real session, to compare with what Claude Code shows:
    /// `FLOON_SESSION=<file> cargo test -p engine claude_session -- --ignored --nocapture`.
    #[test]
    #[ignore = "reads a session file named in FLOON_SESSION"]
    fn claude_session() {
        let path = PathBuf::from(std::env::var("FLOON_SESSION").unwrap());
        let id = path.file_stem().unwrap().to_string_lossy().into_owned();
        let conversation = ClaudeTranscript::new(&id, path).read().unwrap();
        for line in kinds(&conversation.entries) {
            println!("{}", line.chars().take(160).collect::<String>().replace('\n', " ⏎ "));
        }
        println!("earlier: {}, entries: {}", conversation.earlier, conversation.entries.len());
    }

    #[test]
    fn sessions_are_found_in_any_folder() {
        let config = tempfile::tempdir().unwrap();
        let folder = config.path().join("projects").join("-code-app");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("ab-1.jsonl"), "").unwrap();
        assert_eq!(find_in(config.path(), "ab-1"), Some(folder.join("ab-1.jsonl")));
        assert_eq!(find_in(config.path(), "ab-2"), None);
    }
}
