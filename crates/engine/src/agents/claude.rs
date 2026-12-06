//! Claude Code: reports its state (OSC 7501) once the terminal answers
//! its query, and keeps one JSON Lines file per session in
//! `~/.claude/projects/<folder>`, the folder's path with every character
//! but letters and digits turned into `-`. Its lines carry the folder, the
//! git branch, the titles Claude gives the session and the prompts.

use std::path::{Path, PathBuf};

use protocol::{AgentKind, AgentSession};
use serde_json::Value;

use super::{Agent, option_value};
use crate::history::{SessionFiles, clean, json_lines, session_files, text, unix_time};

pub(super) struct Claude;

impl Agent for Claude {
    fn kind(&self) -> AgentKind {
        AgentKind::ClaudeCode
    }

    fn names(&self) -> &'static [&'static str] {
        &["claude"]
    }

    fn markers(&self) -> &'static [&'static str] {
        &["claude-code", "@anthropic-ai"]
    }

    fn program(&self) -> Option<&'static str> {
        Some("claude")
    }

    fn resume(&self, id: &str) -> Option<String> {
        Some(format!("claude --resume {id}"))
    }

    fn session_argument(&self, command: &[String]) -> Option<String> {
        option_value(command, &["--resume", "-r", "--session-id"])
    }

    fn sessions(&self, folders: &[PathBuf], files: &mut SessionFiles) -> Vec<AgentSession> {
        let paths = folders.iter().filter_map(|folder| sessions_dir(folder));
        paths
            .flat_map(|dir| session_files(&dir, "jsonl"))
            .filter_map(|path| {
                files.read(&path, |head, tail, updated| parse(&path, head, tail, updated))
            })
            .collect()
    }
}

/// Where Claude Code keeps the sessions of `folder`.
fn sessions_dir(folder: &Path) -> Option<PathBuf> {
    let base = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|home| home.join(".claude")))?;
    // Without a trailing `/`, as Claude names it.
    let folder: PathBuf = folder.components().collect();
    let name: String = folder
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    Some(base.join("projects").join(name))
}

/// A session: titles near the end, folder and first prompt near the start.
/// Like `claude --resume`, it leaves out sessions run through the SDK
/// (`claude -p`, scripts) and those without anything typed.
fn parse(path: &Path, head: &str, tail: &str, updated: u64) -> Option<AgentSession> {
    let id = path.file_stem()?.to_string_lossy().into_owned();
    let mut cwd = None;
    let mut branch = None;
    let mut prompt = None;
    let mut slash_command = None;
    for line in json_lines(head) {
        if text(&line, "entrypoint").is_some_and(|entry| entry.starts_with("sdk")) {
            return None;
        }
        cwd = cwd.or_else(|| text(&line, "cwd"));
        branch = branch.or_else(|| text(&line, "gitBranch"));
        if prompt.is_none() {
            prompt = typed_prompt(&line);
        }
        slash_command = slash_command.or_else(|| command(&line));
    }
    // The latest title of each kind; a name the user gave wins over a
    // generated one, which Claude Code writes right after it.
    let (mut custom, mut generated, mut last_message) = (None, None, None);
    for line in json_lines(tail) {
        if let Some(found) = text(&line, "customTitle") {
            custom = Some(found);
        } else if let Some(found) = text(&line, "aiTitle")
            .or_else(|| (line["type"] == "summary").then(|| text(&line, "summary")).flatten())
        {
            generated = Some(found);
        }
        if let Some(found) = text(&line, "gitBranch") {
            branch = Some(found);
        }
        cwd = cwd.or_else(|| text(&line, "cwd"));
        // When the last message was sent: Claude Code adds titles to old
        // files, which makes their modification time misleading.
        if let Some(time) = text(&line, "timestamp").as_deref().and_then(unix_time) {
            last_message = Some(time);
        }
    }
    let title = clean(&custom.or(generated).or(prompt).or(slash_command)?)?;
    Some(AgentSession {
        agent: AgentKind::ClaudeCode,
        id,
        title,
        cwd: PathBuf::from(cwd?),
        branch: branch.filter(|branch| !branch.is_empty() && branch != "HEAD"),
        updated: last_message.unwrap_or(updated),
        size: 0,
    })
}

/// The text of a prompt the user typed, from a line; not of commands, tool
/// results or notes the program adds.
fn typed_prompt(line: &Value) -> Option<String> {
    if line["type"] != "user" || line["isMeta"] == true || line["isSidechain"] == true {
        return None;
    }
    let content = &line["message"]["content"];
    let text = match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .find(|part| part["type"] == "text")
            .and_then(|part| part["text"].as_str())?
            .to_owned(),
        _ => return None,
    };
    is_prompt(&text).then_some(text)
}

/// The slash command the user ran in a line, like `/model`: what names a
/// session in which nothing else was typed.
fn command(line: &Value) -> Option<String> {
    if line["type"] != "user" || line["isMeta"] == true || line["isSidechain"] == true {
        return None;
    }
    let content = line["message"]["content"].as_str()?;
    let start = content.find("<command-name>")? + "<command-name>".len();
    let end = start + content[start..].find("</command-name>")?;
    Some(content[start..end].to_owned()).filter(|name| name.starts_with('/'))
}

/// Text the user typed rather than what the program sends along, which
/// comes in tags like `<command-name>` or as a caveat.
fn is_prompt(text: &str) -> bool {
    let text = text.trim_start();
    !text.is_empty() && !text.starts_with('<') && !text.starts_with("Caveat:")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::tests::args;

    #[test]
    fn command_lines_name_the_session() {
        let claude = Claude;
        let named = |list: &[&str]| claude.session_argument(&args(list));
        assert_eq!(named(&["claude", "--resume", "ab-1"]).as_deref(), Some("ab-1"));
        assert_eq!(named(&["node", "cli.js", "--resume=ab"]).as_deref(), Some("ab"));
        assert_eq!(named(&["claude", "-c"]), None);
    }

    #[test]
    fn sessions_have_a_title_folder_and_branch() {
        let head = concat!(
            r#"{"type":"user","isMeta":true,"message":{"content":"<command-name>/clear</command-name>"},"cwd":"/src/app","gitBranch":"main"}"#,
            "\n",
            r#"{"type":"user","message":{"content":[{"type":"text","text":"fix the  login\nbug"}]},"cwd":"/src/app","gitBranch":"main"}"#,
            "\n",
        );
        let path = Path::new("/x/0a19c2ee-c23b.jsonl");
        let session = parse(path, head, head, 7).unwrap();
        assert_eq!(session.id, "0a19c2ee-c23b");
        assert_eq!(session.title, "fix the login bug");
        assert_eq!(session.cwd, PathBuf::from("/src/app"));
        assert_eq!(session.branch.as_deref(), Some("main"));

        let tail = concat!(
            r#"{"type":"ai-title","aiTitle":"Fix login","sessionId":"x"}"#,
            "\n",
            r#"{"type":"assistant","gitBranch":"fix/login","cwd":"/src/app"}"#,
        );
        let session = parse(path, head, tail, 7).unwrap();
        assert_eq!(session.title, "Fix login");
        assert_eq!(session.branch.as_deref(), Some("fix/login"));
    }

    #[test]
    fn names_the_user_gave_win_over_generated_titles() {
        let head = r#"{"type":"user","message":{"content":"set up banking"},"cwd":"/src"}"#;
        let tail = [
            r#"{"type":"custom-title","customTitle":"ebics-banking-setup"}"#,
            r#"{"type":"ai-title","aiTitle":"CAMT parser necessity"}"#,
        ]
        .join("\n");
        let session = parse(Path::new("/x/a.jsonl"), head, &tail, 0).unwrap();
        assert_eq!(session.title, "ebics-banking-setup");
    }

    #[test]
    fn sessions_date_from_their_last_message() {
        let head = r#"{"type":"user","message":{"content":"hi"},"cwd":"/src","timestamp":"1970-01-02T00:00:00Z"}"#;
        let session = parse(Path::new("/x/a.jsonl"), head, head, 5).unwrap();
        assert_eq!(session.updated, 86_400);
    }

    #[test]
    fn sdk_sessions_are_left_out() {
        let head = r#"{"type":"user","entrypoint":"sdk-cli","message":{"content":"name it"},"cwd":"/src"}"#;
        assert!(parse(Path::new("/x/a.jsonl"), head, head, 0).is_none());
    }

    #[test]
    fn sessions_without_prompts_are_left_out() {
        let head = r#"{"type":"user","isMeta":true,"message":{"content":"x"},"cwd":"/src"}"#;
        assert!(parse(Path::new("/x/a.jsonl"), head, head, 0).is_none());
    }

    #[test]
    fn sessions_of_only_commands_are_named_after_them() {
        let head = r#"{"type":"user","message":{"content":"<command-name>/model</command-name>\n<command-args></command-args>"},"cwd":"/src"}"#;
        let session = parse(Path::new("/x/a.jsonl"), head, head, 0).unwrap();
        assert_eq!(session.title, "/model");
    }

    #[test]
    fn folders_are_named_after_the_path() {
        let dir = sessions_dir(Path::new("/home/me/allaoui.com")).unwrap();
        assert!(dir.ends_with("projects/-home-me-allaoui-com"));
        let dir = sessions_dir(Path::new("/home/me/")).unwrap();
        assert!(dir.ends_with("projects/-home-me"));
    }
}
