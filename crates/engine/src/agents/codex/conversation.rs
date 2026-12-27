//! A conversation of Codex, from its "rollout": a JSON line a step, each
//! numbered by its `ordinal`, as seen with Codex 0.175.
//!
//! Besides what went to and came from the model, Codex records each step
//! of a turn once it is done (`event_msg` `item_completed`): what the user
//! wrote, its replies, the commands it ran with their output, the files it
//! changed with the patch, the images it looked at. Those show; the calls
//! to the model's tools (`custom_tool_call`, `function_call`) and their
//! outputs only tie an image looked at to the output that holds it.

use std::{collections::BTreeMap, ops::RangeBounds};

use protocol::{AgentKind, Content, Entry, FileChange, Note, ToolState};
use serde_json::Value;

use crate::{
    agents::{
        changes,
        steps::{Lines, Steps},
        transcript::{self, Image, capped, excerpt},
    },
    history::{clean, text, unix_millis},
};

/// The rollout of a session of Codex.
pub(super) struct Rollout;

/// A step, as far as it is shown.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Step {
    Prompt {
        text: String,
        images: u32,
        at: Option<u64>,
    },
    Reply {
        text: String,
        at: Option<u64>,
    },
    /// One step can run several tools: a patch to several files.
    Tools {
        tools: Vec<Tool>,
        at: Option<u64>,
    },
    Note {
        note: Note,
        text: Option<String>,
        at: Option<u64>,
    },
    /// A call to the model's tools; one call can do several steps.
    Call {
        id: String,
    },
    /// What a call returned, with as many images.
    Output {
        call: String,
        images: u32,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Tool {
    name: String,
    summary: String,
    state: ToolState,
    output: Option<String>,
    change: Option<FileChange>,
    images: u32,
}

impl Steps for Rollout {
    type Step = Step;

    type Records = Lines;

    const AGENT: AgentKind = AgentKind::Codex;

    fn step(line: &Value) -> Option<(u64, Step)> {
        let number = line["ordinal"].as_u64()?;
        let payload = &line["payload"];
        let at = text(line, "timestamp").as_deref().and_then(unix_millis);
        let step = match (line["type"].as_str()?, payload["type"].as_str()?) {
            ("event_msg", "item_completed") => item(&payload["item"], payload)?,
            ("event_msg", "turn_aborted") => Step::Note { note: Note::Interrupted, text: None, at },
            ("event_msg", "context_compacted") => {
                Step::Note { note: Note::Compacted, text: None, at }
            }
            ("event_msg", "error") => {
                let text = text(payload, "message").map(|message| capped(&message));
                Step::Note { note: Note::Error, text, at }
            }
            ("response_item", "custom_tool_call" | "function_call") => {
                Step::Call { id: text(payload, "call_id")? }
            }
            ("response_item", "custom_tool_call_output" | "function_call_output") => {
                let images = u32::try_from(images_of(payload).count()).unwrap_or(u32::MAX);
                Step::Output { call: text(payload, "call_id")?, images }
            }
            _ => return None,
        };
        Some((number, step))
    }

    fn entries(steps: &BTreeMap<u64, Step>, range: impl RangeBounds<u64>) -> Vec<(u64, Entry)> {
        let mut entries = Vec::new();
        for (&number, step) in steps.range(range) {
            let entry = |id: String, at, content| (number, Entry { id, at, content });
            match step {
                Step::Prompt { text, images, at } => entries.push(entry(
                    number.to_string(),
                    *at,
                    Content::Prompt { text: text.clone(), images: *images, files: Vec::new() },
                )),
                Step::Reply { text, at } => {
                    entries.push(entry(
                        number.to_string(),
                        *at,
                        Content::Reply { text: text.clone() },
                    ));
                }
                Step::Tools { tools, at } => {
                    for (part, tool) in tools.iter().enumerate() {
                        // One tool keeps its step's number; more are told apart.
                        let id =
                            if part == 0 { number.to_string() } else { format!("{number}.{part}") };
                        entries.push(entry(id, *at, tool.content()));
                    }
                }
                Step::Note { note, text, at } => {
                    entries.push(entry(
                        number.to_string(),
                        *at,
                        Content::Note { note: *note, text: text.clone() },
                    ));
                }
                Step::Call { .. } | Step::Output { .. } => {}
            }
        }
        entries
    }

    /// An image looked at is in the output of the call that looked: the
    /// first output after it, of the call last made before it, as the
    /// how-manieth of the images that call looked at.
    fn image(
        steps: &BTreeMap<u64, Step>,
        records: &mut Lines,
        tool: &str,
        index: usize,
    ) -> Option<Image> {
        let number: u64 = tool.parse().ok()?;
        let (&made, call) = steps.range(..number).rev().find_map(|(at, step)| match step {
            Step::Call { id } => Some((at, id)),
            _ => None,
        })?;
        let before = steps.range(made..number).filter(|(_, step)| looks(step)).count();
        let needle = format!("\"call_id\":{}", serde_json::to_string(call).ok()?);
        transcript::find_back(records.path(), needle.as_bytes(), |line| {
            let payload = &line["payload"];
            let output = payload["type"].as_str().is_some_and(|kind| kind.ends_with("_output"));
            if !output || payload["call_id"] != call.as_str() {
                return None;
            }
            images_of(payload).nth(before + index).and_then(image_in)
        })
        .ok()
        .flatten()
    }
}

impl Tool {
    fn content(&self) -> Content {
        Content::Tool {
            name: self.name.clone(),
            summary: self.summary.clone(),
            state: self.state,
            output: self.output.clone(),
            change: self.change.clone().map(Box::new),
            images: self.images,
        }
    }
}

/// The step a completed item records: `None` for one that shows nothing.
/// The answers of a reply to the agent's questions, as the user gave
/// them, one a line.
fn question_reply(text: &str) -> Option<String> {
    let answers: Vec<String> =
        reply_answers(text)?.into_iter().filter_map(|answer| answer.text).collect();
    (!answers.is_empty()).then(|| answers.join("\n"))
}

/// An answer to one of the agent's questions.
pub(super) struct ReplyAnswer {
    pub text: Option<String>,
    /// The call that asked it, and its place among the questions of
    /// that call.
    pub question: Option<(String, usize)>,
}

/// The answers of a message of the user's that replies to the agent's
/// questions: Codex writes it as JSON in a tag, each answer naming its
/// question as JSON again, `["request_user_input_async", <call>, <place>]`.
pub(super) fn reply_answers(text: &str) -> Option<Vec<ReplyAnswer>> {
    let json = text
        .trim()
        .strip_prefix("<send_user_message_question_reply>")?
        .strip_suffix("</send_user_message_question_reply>")?;
    let answers: Value = serde_json::from_str(json.trim()).ok()?;
    let answer = |answer: &Value| {
        let question = answer["questionItemId"]
            .as_str()
            .and_then(|id| serde_json::from_str::<Value>(id).ok())
            .and_then(|id| {
                let place = usize::try_from(id[2].as_u64()?).ok()?;
                Some((id[1].as_str()?.to_owned(), place))
            });
        ReplyAnswer { text: answer["answer"].as_str().map(str::to_owned), question }
    };
    Some(answers.as_array()?.iter().map(answer).collect())
}

/// What the user wrote, in the item of their message.
pub(super) fn prompt(message: &Value) -> Option<String> {
    match item(message, &Value::Null)? {
        Step::Prompt { text, .. } => Some(text),
        _ => None,
    }
}

fn item(item: &Value, payload: &Value) -> Option<Step> {
    let at = payload["started_at_ms"].as_u64();
    let tool = |tool: Tool| Some(Step::Tools { tools: vec![tool], at });
    match item["type"].as_str()? {
        "UserMessage" => {
            let parts = item["content"].as_array()?;
            let text = parts
                .iter()
                .filter_map(|part| part["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n");
            let images = parts
                .iter()
                .filter(|part| part["type"].as_str().is_some_and(|kind| kind.contains("image")));
            let images = u32::try_from(images.count()).unwrap_or(u32::MAX);
            let text = question_reply(&text).unwrap_or(text);
            let text = capped(text.trim());
            (!text.is_empty() || images > 0).then_some(Step::Prompt { text, images, at })
        }
        "AgentMessage" => {
            let parts = item["content"].as_array()?;
            let text = parts.iter().filter_map(|part| part["text"].as_str()).collect::<String>();
            let text = capped(text.trim());
            (!text.is_empty()).then_some(Step::Reply { text, at })
        }
        "CommandExecution" => tool(command(item)),
        "FileChange" => {
            let state = state(item, ToolState::Done);
            let changes = item["changes"].as_object()?;
            let tools = changes.iter().map(|(path, change)| file(path, change, state)).collect();
            Some(Step::Tools { tools, at })
        }
        "ImageView" => tool(Tool {
            name: "View image".to_owned(),
            summary: shown_path(item["path"].as_str().unwrap_or_default()),
            state: ToolState::Done,
            output: None,
            change: None,
            images: 1,
        }),
        "WebSearch" => tool(Tool {
            name: "Web search".to_owned(),
            summary: item["query"].as_str().and_then(clean).unwrap_or_default(),
            state: state(item, ToolState::Done),
            output: None,
            change: None,
            images: 0,
        }),
        "McpToolCall" => {
            let name = [&item["server"], &item["tool"]]
                .iter()
                .filter_map(|part| part.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            tool(Tool {
                name: if name.is_empty() { "Tool".to_owned() } else { name },
                summary: transcript::first_text(&item["arguments"])
                    .and_then(|text| clean(&text))
                    .unwrap_or_default(),
                state: state(item, ToolState::Done),
                output: item["error"]["message"].as_str().and_then(excerpt),
                change: None,
                images: 0,
            })
        }
        _ => None,
    }
}

/// A command it ran: what it read, listed or searched where Codex tells,
/// else the command itself.
fn command(item: &Value) -> Tool {
    let parsed: Vec<&Value> = item["parsed_cmd"].as_array().into_iter().flatten().collect();
    let (name, summary) = match parsed.as_slice() {
        [one] => match one["type"].as_str() {
            Some("read") => ("Read", text(one, "path").or_else(|| text(one, "name"))),
            Some("list_files") => ("List", text(one, "path").or_else(|| text(one, "cmd"))),
            Some("search") => ("Search", text(one, "query").or_else(|| text(one, "cmd"))),
            _ => ("Shell", None),
        },
        _ => ("Shell", None),
    };
    let summary = summary.or_else(|| {
        let command: Vec<&str> =
            item["command"].as_array()?.iter().filter_map(Value::as_str).collect();
        // `bash -lc <script>`: the script.
        Some(match command.as_slice() {
            [_, flag, script] if flag.starts_with('-') && flag.ends_with('c') => {
                (*script).to_owned()
            }
            all => all.join(" "),
        })
    });
    let failed = item["exit_code"].as_i64().is_some_and(|code| code != 0);
    Tool {
        name: name.to_owned(),
        summary: summary.as_deref().and_then(clean).unwrap_or_default(),
        state: if failed { ToolState::Failed } else { state(item, ToolState::Done) },
        output: item["aggregated_output"].as_str().and_then(excerpt),
        change: None,
        images: 0,
    }
}

/// What a patch did to the file at `path`.
fn file(path: &str, change: &Value, state: ToolState) -> Tool {
    let (name, change) = match change["type"].as_str() {
        Some("add") => (
            "Write",
            change["content"]
                .as_str()
                .and_then(|content| changes::file_change(true, changes::created(content))),
        ),
        Some("delete") => ("Delete", None),
        _ => (
            "Edit",
            change["unified_diff"]
                .as_str()
                .and_then(|diff| changes::file_change(false, changes::unified(diff))),
        ),
    };
    Tool {
        name: name.to_owned(),
        summary: shown_path(path),
        state,
        output: None,
        change,
        images: 0,
    }
}

/// How a step went, by its `status`; `done` while it says nothing.
fn state(item: &Value, done: ToolState) -> ToolState {
    match item["status"].as_str() {
        Some("declined" | "rejected") => ToolState::Denied,
        Some("failed") => ToolState::Failed,
        Some("in_progress") => ToolState::Running,
        _ => done,
    }
}

/// A path as shown: without the `file://` Codex puts before some.
fn shown_path(path: &str) -> String {
    path.strip_prefix("file://").unwrap_or(path).to_owned()
}

/// Whether a step looked at an image.
fn looks(step: &Step) -> bool {
    matches!(step, Step::Tools { tools, .. } if tools.iter().any(|tool| tool.images > 0))
}

/// The images of a call's output.
fn images_of(payload: &Value) -> impl Iterator<Item = &Value> {
    payload["output"].as_array().into_iter().flatten().filter(|part| part["type"] == "input_image")
}

/// An image of an output, given as a `data:` address.
fn image_in(part: &Value) -> Option<Image> {
    transcript::data_image(part["image_url"].as_str()?)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use protocol::Conversation;
    use serde_json::json;

    use super::*;
    use crate::agents::{steps::StepsTranscript, transcript::Transcript};

    #[test]
    fn a_reply_to_the_agents_questions_shows_the_answers() {
        let reply = "<send_user_message_question_reply>\n[{\"answer\":\"green\",\"question\":\"Which color do you prefer?\",\"questionItemId\":\"[\\\"request_user_input_async\\\",\\\"call_1\\\",0]\"}]\n</send_user_message_question_reply>";
        assert_eq!(question_reply(reply).as_deref(), Some("green"));
        assert_eq!(question_reply("Read notes"), None);
    }

    fn write(lines: &[Value]) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rollout.jsonl");
        let mut file = std::fs::File::create(&path).unwrap();
        for line in lines {
            writeln!(file, "{}", serde_json::to_string(line).unwrap()).unwrap();
        }
        (dir, path)
    }

    fn event(ordinal: u64, payload: &Value) -> Value {
        json!({"timestamp": "2026-12-09T21:01:06.000Z", "ordinal": ordinal, "type": "event_msg", "payload": payload})
    }

    fn done(ordinal: u64, item: &Value) -> Value {
        event(ordinal, &json!({"type": "item_completed", "item": item, "started_at_ms": 1000}))
    }

    fn response(ordinal: u64, payload: &Value) -> Value {
        json!({"ordinal": ordinal, "type": "response_item", "payload": payload})
    }

    fn kinds(conversation: &Conversation) -> Vec<String> {
        conversation
            .entries
            .iter()
            .map(|entry| match &entry.content {
                Content::Prompt { text, .. } => format!("prompt {text}"),
                Content::Reply { text } => format!("reply {text}"),
                Content::Tool { name, summary, state, images, .. } => {
                    format!("{name} {summary} {state:?} {images}")
                }
                Content::Note { note, .. } => format!("note {note:?}"),
            })
            .collect()
    }

    #[test]
    fn a_rollout_is_its_prompts_replies_and_steps() {
        let (_dir, path) = write(&[
            json!({"ordinal": 0, "type": "session_meta", "payload": {"id": "s"}}),
            response(1, &json!({"type": "message", "role": "developer", "content": []})),
            done(
                2,
                &json!({"type": "UserMessage", "content": [{"type": "text", "text": "Read notes"}]}),
            ),
            done(
                3,
                &json!({"type": "AgentMessage", "content": [{"type": "Text", "text": "I'll read it.\n"}]}),
            ),
            response(4, &json!({"type": "custom_tool_call", "call_id": "c1", "name": "exec"})),
            done(
                5,
                &json!({"type": "CommandExecution", "command": ["/bin/bash", "-lc", "cat notes.txt"],
                "parsed_cmd": [{"type": "read", "path": "notes.txt"}], "status": "completed",
                "aggregated_output": "hello\n", "exit_code": 0}),
            ),
            done(
                6,
                &json!({"type": "CommandExecution", "command": ["/bin/bash", "-lc", "false"],
                "parsed_cmd": [{"type": "unknown", "cmd": "false"}], "status": "completed", "exit_code": 1}),
            ),
            done(
                7,
                &json!({"type": "FileChange", "status": "completed", "changes": {
                "/p/greet.py": {"type": "update", "unified_diff": "@@ -1 +1,2 @@\n a\n+b\n"},
                "/p/new.py": {"type": "add", "content": "x\n"}}}),
            ),
            response(8, &json!({"type": "custom_tool_call_output", "call_id": "c1", "output": []})),
            event(9, &json!({"type": "turn_aborted", "reason": "interrupted"})),
        ]);
        let mut transcript = StepsTranscript::<Rollout>::new("s", Lines::new(path));
        let conversation = transcript.read().unwrap();
        assert_eq!(
            kinds(&conversation),
            [
                "prompt Read notes",
                "reply I'll read it.",
                "Read notes.txt Done 0",
                "Shell false Failed 0",
                "Edit /p/greet.py Done 0",
                "Write /p/new.py Done 0",
                "note Interrupted",
            ]
        );
        let ids: Vec<&str> = conversation.entries.iter().map(|entry| entry.id.as_str()).collect();
        assert_eq!(ids, ["2", "3", "5", "6", "7", "7.1", "9"]);
        let Content::Tool { change: Some(change), output, .. } = &conversation.entries[4].content
        else {
            panic!("an edit")
        };
        assert_eq!((change.added, change.removed), (1, 0));
        assert_eq!(output, &None);
        assert_eq!(conversation.entries[0].at, Some(1000));
        assert_eq!(transcript.read(), None, "unchanged");
    }

    #[test]
    fn images_looked_at_are_read_from_the_output_of_their_call() {
        let image = |data: &str| json!({"type": "input_image", "image_url": format!("data:image/png;base64,{data}")});
        let view = |path: &str| json!({"type": "ImageView", "path": format!("file:///p/{path}")});
        let (_dir, path) = write(&[
            response(1, &json!({"type": "custom_tool_call", "call_id": "c1"})),
            done(2, &view("a.png")),
            done(3, &view("b.png")),
            response(
                4,
                &json!({"type": "custom_tool_call_output", "call_id": "c1",
                "output": [{"type": "input_text", "text": "ok"}, image("QUFB"), image("QkJC")]}),
            ),
        ]);
        let mut transcript = StepsTranscript::<Rollout>::new("s", Lines::new(path));
        let conversation = transcript.read().unwrap();
        assert_eq!(
            kinds(&conversation),
            ["View image /p/a.png Done 1", "View image /p/b.png Done 1"]
        );
        let second = transcript.image("3", 0).unwrap();
        assert_eq!((second.media_type.as_str(), second.data.as_str()), ("image/png", "QkJC"));
        assert_eq!(transcript.image("2", 0).unwrap().data, "QUFB");
        assert_eq!(transcript.image("2", 2), None);
    }
}
