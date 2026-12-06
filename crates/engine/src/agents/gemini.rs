//! Gemini CLI: reports no state, but shows it in the window title, as
//! seen with Gemini CLI 0.72: `◇  Ready (folder)`, `✦  Working… (folder)`
//! (or the subject it thinks about), `⏲  Working…` while a command runs
//! quietly, and `✋  Action Required (folder)`. Users can turn that off
//! (`ui.dynamicWindowTitle`, `ui.hideWindowTitle`); its screen tells then.
//! It runs on Node: its process is `node` running its script.
//!
//! It keeps a JSON Lines file per session in `~/.gemini/tmp/<project>/chats`
//! (`~` being `$GEMINI_CLI_HOME` where set), the project's short name
//! found in `~/.gemini/projects.json`, which maps folders to them. The
//! files hold no folder; their first line has the session's id, later
//! ones the messages and updates such as `{"$set": {"summary": …}}`.
//! `gemini --resume <id>` continues one.

use std::path::{Path, PathBuf};

use protocol::{AgentKind, AgentSession, AgentState};
use serde_json::Value;

use super::{Agent, Signs, option_value};
use crate::history::{SessionFiles, clean, json_lines, session_files, text, unix_time};

pub(super) struct Gemini;

impl Agent for Gemini {
    fn kind(&self) -> AgentKind {
        AgentKind::Gemini
    }

    fn names(&self) -> &'static [&'static str] {
        &["gemini"]
    }

    fn markers(&self) -> &'static [&'static str] {
        &["gemini-cli", "@google/gemini"]
    }

    fn program(&self) -> Option<&'static str> {
        Some("gemini")
    }

    fn resume(&self, id: &str) -> Option<String> {
        Some(format!("gemini --resume {id}"))
    }

    fn session_argument(&self, command: &[String]) -> Option<String> {
        // Only an id: `latest` and list numbers name no session for good.
        option_value(command, &["--resume", "-r"]).filter(|value| value.contains('-'))
    }

    fn state(&self, signs: &Signs<'_>) -> Option<AgentState> {
        signs.reported().or_else(|| from_title(signs.title))
    }

    fn sessions(&self, folders: &[PathBuf], files: &mut SessionFiles) -> Vec<AgentSession> {
        let Some(home) = home() else { return Vec::new() };
        let Some(projects) = projects(&home) else { return Vec::new() };
        let mut found = Vec::new();
        for folder in folders {
            let Some(name) = folder.to_str().and_then(|folder| projects[folder].as_str()) else {
                continue;
            };
            let chats = home.join("tmp").join(name).join("chats");
            for path in session_files(&chats, "jsonl") {
                let parse = |head: &str, tail: &str, updated| parse(folder, head, tail, updated);
                found.extend(files.read(&path, parse));
            }
        }
        found
    }
}

/// Where Gemini CLI keeps its files.
fn home() -> Option<PathBuf> {
    let home =
        std::env::var_os("GEMINI_CLI_HOME").map(PathBuf::from).or_else(std::env::home_dir)?;
    Some(home.join(".gemini"))
}

/// Its map of folders to the short names of their projects.
fn projects(home: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(home.join("projects.json")).ok()?;
    let map: Value = serde_json::from_str(&text).ok()?;
    Some(map["projects"].clone()).filter(Value::is_object)
}

/// A session run in `folder`: its id on the first line, a summary Gemini
/// wrote, else the first prompt typed. Sessions of its own helpers, and
/// those without a prompt, are left out.
fn parse(folder: &Path, head: &str, tail: &str, updated: u64) -> Option<AgentSession> {
    let mut lines = json_lines(head);
    let first = lines.next()?;
    if first["kind"].as_str().is_some_and(|kind| kind != "main") {
        return None;
    }
    let id = text(&first, "sessionId")?;
    let prompt = lines.find_map(|line| typed_prompt(&line));
    let (mut summary, mut last) = (text(&first, "summary"), None);
    for line in json_lines(tail) {
        let set = &line["$set"];
        summary = text(set, "summary").or(summary);
        last = text(set, "lastUpdated").as_deref().and_then(unix_time).or(last);
    }
    let title = clean(&summary.or(prompt)?)?;
    Some(AgentSession {
        agent: AgentKind::Gemini,
        id,
        title,
        cwd: folder.to_owned(),
        branch: None,
        updated: last.unwrap_or(updated),
        size: 0,
    })
}

/// The text the user typed in a message, not the context Gemini adds
/// (`<session_context>…`) or what tools answered.
fn typed_prompt(line: &Value) -> Option<String> {
    if line["type"] != "user" {
        return None;
    }
    let text = match &line["content"] {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().find_map(|part| part["text"].as_str())?.to_owned(),
        _ => return None,
    };
    let typed = text.trim_start();
    (!typed.is_empty() && !typed.starts_with('<')).then_some(text)
}

/// The state the title shows, by the symbol it starts with.
fn from_title(title: &str) -> Option<AgentState> {
    match title.trim_start().chars().next()? {
        '✋' => Some(AgentState::NeedsInput),
        '✦' | '⏲' => Some(AgentState::Working),
        '◇' => Some(AgentState::Idle),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use term::ProgramStatus;

    use super::*;

    fn state(title: &str) -> Option<AgentState> {
        Gemini.state(&Signs { reported: None, title })
    }

    #[test]
    fn the_title_tells_the_state() {
        assert_eq!(state("◇  Ready (shop)        "), Some(AgentState::Idle));
        assert_eq!(state("✦  Working… (shop)"), Some(AgentState::Working));
        assert_eq!(state("✦  Reading the tests (shop)"), Some(AgentState::Working));
        assert_eq!(state("⏲  Working… (shop)"), Some(AgentState::Working));
        assert_eq!(state("✋  Action Required (shop)"), Some(AgentState::NeedsInput));
    }

    #[test]
    fn a_plain_title_tells_nothing() {
        assert_eq!(state("Gemini CLI (shop)"), None);
        assert_eq!(state(""), None);
    }

    #[test]
    fn sessions_are_named_by_their_summary_or_first_prompt() {
        let head = concat!(
            r#"{"sessionId":"4d12-a2","projectHash":"e5d7","kind":"main"}"#,
            "\n",
            r#"{"type":"user","content":[{"text":"<session_context>\nThis is the Gemini CLI."}]}"#,
            "\n",
            r#"{"type":"user","content":[{"functionResponse":{"name":"read_file"}}]}"#,
            "\n",
            r#"{"type":"user","content":[{"text":"create a  file"}]}"#,
            "\n",
            r#"{"$set":{"lastUpdated":"1970-01-02T00:00:00.000Z"}}"#,
        );
        let session = parse(Path::new("/src"), head, head, 5).unwrap();
        assert_eq!((session.id.as_str(), session.title.as_str()), ("4d12-a2", "create a file"));
        assert_eq!((session.cwd.as_path(), session.updated), (Path::new("/src"), 86_400));

        let tail = r#"{"$set":{"summary":"Create hello.txt"}}"#;
        assert_eq!(parse(Path::new("/src"), head, tail, 5).unwrap().title, "Create hello.txt");
    }

    #[test]
    fn helpers_and_empty_sessions_are_left_out() {
        let helper =
            "{\"sessionId\":\"a\",\"kind\":\"subagent\"}\n{\"type\":\"user\",\"content\":\"hi\"}";
        assert!(parse(Path::new("/src"), helper, helper, 0).is_none());
        let empty = r#"{"sessionId":"a","kind":"main"}"#;
        assert!(parse(Path::new("/src"), empty, empty, 0).is_none());
    }

    #[test]
    fn command_lines_name_only_ids() {
        let named = |list: &[&str]| Gemini.session_argument(&crate::agents::tests::args(list));
        assert_eq!(named(&["node", "gemini", "--resume", "4d12-a2"]).as_deref(), Some("4d12-a2"));
        assert_eq!(named(&["node", "gemini", "--resume", "latest"]), None);
        assert_eq!(named(&["node", "gemini", "-r", "5"]), None);
    }

    #[test]
    fn a_report_wins_over_the_title() {
        let signs = Signs { reported: Some(ProgramStatus::Blocked), title: "◇  Ready (shop)" };
        assert_eq!(Gemini.state(&signs), Some(AgentState::NeedsInput));
    }
}
