//! When Antigravity CLI worked, from the transcript of a conversation: a
//! model's answer says what it took, and the steps right after it, one per
//! tool it called, when each was done.

use std::{collections::VecDeque, path::PathBuf};

use protocol::WorkTokens;
use serde::Deserialize;
use serde_json::Value;

use super::typed;
use crate::{
    agents::work::{CommitRun, Ledger, LineFormat, commit_folders},
    history::unix_millis,
};

/// Its steps, read so far.
#[derive(Debug, Default)]
pub(super) struct Lines {
    /// The tools of the last answer that are not done, in order: for one
    /// that may commit, since when and the folders it may do it in.
    calls: VecDeque<Option<(u64, Vec<PathBuf>)>>,
}

#[derive(Deserialize)]
struct Line {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    source: String,
    created_at: String,
    #[serde(default)]
    content: String,
    #[serde(default)]
    tool_calls: Vec<Call>,
    model: Option<String>,
    /// Those from the cache are not among them.
    input_tokens: Option<u64>,
    cache_read_tokens: Option<u64>,
    output_tokens: Option<u64>,
}

#[derive(Deserialize)]
struct Call {
    #[serde(default)]
    name: String,
    #[serde(default)]
    args: Value,
}

impl Call {
    /// An argument: each is a JSON text.
    fn arg(&self, key: &str) -> Option<String> {
        let raw = self.args[key].as_str()?;
        Some(serde_json::from_str(raw).unwrap_or_else(|_| raw.to_owned()))
    }
}

impl LineFormat for Lines {
    fn line(&mut self, line: &[u8], ledger: &mut Ledger) {
        let Ok(line) = serde_json::from_slice::<Line>(line) else { return };
        let Some(at) = unix_millis(&line.created_at) else { return };
        match (line.kind.as_str(), line.source.as_str()) {
            ("USER_INPUT", "USER_EXPLICIT") => {
                self.calls.clear();
                ledger.prompt(at, &typed(&line.content).unwrap_or_default());
            }
            ("PLANNER_RESPONSE", _) => {
                ledger.works(at);
                if let Some(model) = &line.model {
                    ledger.request(
                        at,
                        WorkTokens {
                            model: model.clone(),
                            requests: 1,
                            input: line.input_tokens.unwrap_or(0),
                            cache_read: line.cache_read_tokens.unwrap_or(0),
                            output: line.output_tokens.unwrap_or(0),
                            ..WorkTokens::default()
                        },
                    );
                }
                if line.tool_calls.iter().any(|call| call.name == "ask_question") {
                    ledger.rests(at);
                }
                let commits = |call: &Call| {
                    let folder = call.arg("Cwd").map(PathBuf::from);
                    let folders = commit_folders(&call.arg("CommandLine")?, folder.as_deref())?;
                    Some((at, folders))
                };
                self.calls = line.tool_calls.iter().map(commits).collect();
            }
            ("GENERIC", _) => {
                ledger.works(at);
                if let Some((from, folders)) = self.calls.pop_front().flatten() {
                    ledger.ran_commit(CommitRun { from, to: at, folders });
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::agents::work::tests::told;

    #[test]
    fn answers_tools_and_questions_are_read() {
        let step = |minute: u64, kind: &str, rest: Value| {
            let mut step = rest;
            step["type"] = kind.into();
            step["created_at"] = format!("1970-01-01T00:{minute:02}:00Z").into();
            step
        };
        let call = |name: &str, args: Value| json!({"name": name, "args": args});
        let run =
            call("run_command", json!({"CommandLine": "\"git commit -m x\"", "Cwd": "\"/src\""}));
        let (stretches, ledger) = told::<Lines>(&[
            step(
                0,
                "USER_INPUT",
                json!({"source": "USER_EXPLICIT",
                "content": "<USER_REQUEST>\nGo\n</USER_REQUEST>"}),
            ),
            step(
                1,
                "PLANNER_RESPONSE",
                json!({"model": "gemini", "input_tokens": 3,
                "cache_read_tokens": 4, "output_tokens": 5,
                "tool_calls": [call("read_file", json!({})), run]}),
            ),
            step(2, "GENERIC", json!({"source": "MODEL"})),
            step(3, "GENERIC", json!({"source": "MODEL"})),
            step(4, "PLANNER_RESPONSE", json!({"tool_calls": [call("ask_question", json!({}))]})),
            step(12, "GENERIC", json!({"source": "MODEL"})),
            step(13, "PLANNER_RESPONSE", json!({})),
        ]);
        let minutes: Vec<_> =
            stretches.iter().map(|s| (s.began / 60_000, s.ended / 60_000)).collect();
        assert_eq!(minutes, [(0, 4), (12, 13)]);
        assert_eq!(stretches[0].prompt.as_deref(), Some("Go"));
        let took = &stretches[0].tokens[0];
        assert_eq!((took.input, took.cache_read, took.output), (3, 4, 5));
        let run = &ledger.commit_runs()[0];
        assert_eq!((run.from, run.to), (60_000, 180_000));
        assert_eq!(run.folders, [PathBuf::from("/src")]);
    }
}
