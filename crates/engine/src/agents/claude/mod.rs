//! Claude Code: reports its state (OSC 7501) once the terminal answers
//! its query, and keeps one JSON Lines file per session in
//! `~/.claude/projects/<folder>`, the folder's path with every character
//! but letters and digits turned into `-`. Its lines carry the folder, the
//! git branch, the titles Claude gives the session and the prompts.

mod conversation;
mod models;
mod prompts;
mod saved;
mod work;

use std::{
    collections::HashSet,
    io,
    path::{Path, PathBuf},
};

use protocol::{AgentKind, AgentSession, ModelInUse};
use serde_json::Value;

use super::{
    Agent, Form, Snapshot, Transcript,
    form::{self},
    models::{Catalog, InUse, Switch},
    option_value, search_path,
    work::{LinesReader, WorkReader},
};
use crate::history::{SessionFiles, clean, json_lines, read_tail, session_files, text, unix_time};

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

    /// It reads those agents share only within a project.
    fn skills(&self) -> Option<PathBuf> {
        config_dir().map(|config| config.join("skills"))
    }

    fn program(&self) -> &'static str {
        "claude"
    }

    fn prompts(&self) -> &'static dyn term::Prompts {
        &prompts::ClaudePrompts
    }

    fn start_with(&self, prompt: &str) -> String {
        format!("claude -- {prompt}")
    }

    fn resume(&self, id: &str) -> String {
        format!("claude --resume {id}")
    }

    fn session_argument(&self, command: &[String]) -> Option<String> {
        option_value(command, &["--resume", "-r", "--session-id"])
    }

    fn running(&self, pid: u32, started: u64) -> Option<String> {
        running_in(&config_dir()?, pid, started)
    }

    fn sessions(&self, folders: &[PathBuf], files: &mut SessionFiles) -> Vec<AgentSession> {
        config_dir().map_or_else(Vec::new, |config| sessions_in(&config, folders, files))
    }

    fn transcript(&self, id: &str) -> Option<Box<dyn Transcript>> {
        let path = conversation::find(id)?;
        Some(Box::new(conversation::ClaudeTranscript::new(id, path)))
    }

    fn work(&self, id: &str) -> Option<Box<dyn WorkReader>> {
        let path = conversation::find(id)?;
        let helpers = path.clone();
        Some(Box::new(LinesReader::<work::Lines>::new(path, move || work::helpers(&helpers))))
    }

    fn models(&self, cwd: &Path) -> io::Result<Option<Catalog>> {
        let Some(program) = super::program_path("claude") else { return Ok(None) };
        models::catalog(&program, &search_path::get(), cwd, &config()?).map(Some)
    }

    fn model_in_use(&self, id: &str, catalog: &Catalog) -> InUse {
        conversation::find(id).map_or_else(InUse::default, |path| models::in_use(&path, catalog))
    }

    fn switch_model(
        &self,
        _session: Option<&str>,
        to: &ModelInUse,
        from: Option<&ModelInUse>,
    ) -> Option<Switch> {
        Some(models::switch(to, from))
    }

    fn form(&self, id: &str) -> Option<Form> {
        waiting_form(&read_tail(&conversation::find(id)?, FORM_TAIL)?)
    }

    fn export(&self, id: &str) -> io::Result<Snapshot> {
        saved::export_in(&config()?, id)
    }

    fn import(&self, snapshot: &Snapshot, folder: &Path) -> io::Result<()> {
        saved::import_in(&config()?, snapshot, folder)
    }
}

/// [`config_dir`], which there must be.
fn config() -> io::Result<PathBuf> {
    config_dir().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no home folder"))
}

/// The end of a session's file where a question it waits for is: the
/// last lines written.
const FORM_TAIL: u64 = 256 * 1024;

/// The questions of the last `AskUserQuestion` in `tail`, the end of a
/// session's file, where no result answers it yet.
fn waiting_form(tail: &str) -> Option<Form> {
    let mut asked = None;
    let mut answered = HashSet::new();
    for line in json_lines(tail) {
        for part in line["message"]["content"].as_array().into_iter().flatten() {
            match part["type"].as_str() {
                Some("tool_use") if part["name"] == "AskUserQuestion" => asked = Some(part.clone()),
                Some("tool_result") => {
                    answered.extend(part["tool_use_id"].as_str().map(str::to_owned));
                }
                _ => {}
            }
        }
    }
    let asked = asked?;
    let id = asked["id"].as_str()?;
    if answered.contains(id) {
        return None;
    }
    let questions = form::questions(&asked["input"]["questions"], "multiSelect")?;
    Some(Form { id: id.to_owned(), questions })
}

/// Where Claude Code keeps its configuration and sessions.
fn config_dir() -> Option<PathBuf> {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|home| home.join(".claude")))
}

/// The session the process `pid` works on, of the record Claude Code keeps
/// of each that runs. One that moved its conversation to the background
/// shows it from there, under an id of its own.
fn running_in(config: &Path, pid: u32, started: u64) -> Option<String> {
    let read = |path: PathBuf| -> Option<Value> {
        serde_json::from_slice(&std::fs::read(path).ok()?).ok()
    };
    let record = read(config.join(format!("sessions/{pid}.json")))?;
    // One from before is of another process that had the same id.
    if record["startedAt"].as_u64()? / 1000 + 2 < started {
        return None;
    }
    let moved = record["parkedJobId"]
        .as_str()
        .filter(|job| super::is_plain(job))
        .and_then(|job| read(config.join(format!("jobs/{job}/state.json"))))
        .and_then(|job| Some(job["sessionId"].as_str()?.to_owned()));
    moved.or_else(|| Some(record["sessionId"].as_str()?.to_owned()))
}

/// The sessions of `folders` in the configuration folder `config`. A
/// session belongs to the folder Claude Code keeps it under, where
/// `claude --resume` lists it; the folder it records can lead elsewhere:
/// one renamed since, or one the session went into.
fn sessions_in(config: &Path, folders: &[PathBuf], files: &mut SessionFiles) -> Vec<AgentSession> {
    let mut found = Vec::new();
    for folder in folders {
        let dir = sessions_dir(config, folder);
        for path in session_files(&dir, "jsonl") {
            let read = files.read(&path, |head, tail, updated| parse(&path, head, tail, updated));
            let Some(mut session) = read else { continue };
            if sessions_dir(config, &session.cwd) != dir {
                session.cwd.clone_from(folder);
            }
            found.push(session);
        }
    }
    found
}

/// Where Claude Code keeps the sessions of `folder`.
fn sessions_dir(config: &Path, folder: &Path) -> PathBuf {
    // Without a trailing `/`, as Claude names it.
    let folder: PathBuf = folder.components().collect();
    let name: String = folder
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    config.join("projects").join(name)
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
    let mut switched = false;
    for line in json_lines(head) {
        if text(&line, "entrypoint").is_some_and(|entry| entry.starts_with("sdk")) {
            return None;
        }
        cwd = cwd.or_else(|| text(&line, "cwd"));
        branch = branch.or_else(|| text(&line, "gitBranch"));
        if prompt.is_none() {
            prompt = typed_prompt(&line);
        }
        match typed_command(&line) {
            Some(name) if is_switch(&name) => switched = true,
            found => slash_command = slash_command.or(found),
        }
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
    // Where only the model was switched, nothing names it yet: it keeps the
    // agent's name, and stays found, as which model it uses is read from it.
    let unnamed = switched.then(|| AgentKind::ClaudeCode.name().to_owned());
    let title = clean(&custom.or(generated).or(prompt).or(slash_command).or(unnamed)?)?;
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
    let text = unpasted(&text);
    is_prompt(&text).then_some(text)
}

/// The slash command the user ran in a line, like `/model`: what names a
/// session in which nothing else was typed.
fn typed_command(line: &Value) -> Option<String> {
    if line["type"] != "user" || line["isMeta"] == true || line["isSidechain"] == true {
        return None;
    }
    command(line["message"]["content"].as_str()?)
}

/// The slash command a message runs, like `/compact`.
fn command(text: &str) -> Option<String> {
    tag(text, "command-name").map(str::to_owned).filter(|name| name.starts_with('/'))
}

/// Whether `command` switches the model or its effort, as floon does when
/// asked to: not something said in the conversation, nor a session's name.
fn is_switch(command: &str) -> bool {
    matches!(command, "/model" | "/effort")
}

/// What a message holds between `<name>` and `</name>`: Claude Code sends
/// commands and their output in tags.
fn tag<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let start = text.find(&format!("<{name}>"))? + name.len() + 2;
    let end = start + text[start..].find(&format!("</{name}>"))?;
    Some(&text[start..end])
}

/// A message with what was pasted in it as it was pasted: Claude Code keeps
/// a paste between `<pasted_content id="…">` and `</pasted_content id="…">`.
fn unpasted(text: &str) -> String {
    const OPEN: &str = "<pasted_content id=\"";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(OPEN) {
        let after = &rest[start + OPEN.len()..];
        let Some(quote) = after.find("\">") else { break };
        let id = &after[..quote];
        let body = &after[quote + 2..];
        let close = format!("</pasted_content id=\"{id}\">");
        let Some(end) = body.find(&close) else { break };
        out.push_str(&rest[..start]);
        let pasted = &body[..end];
        let pasted = pasted.strip_prefix('\n').unwrap_or(pasted);
        out.push_str(pasted.strip_suffix('\n').unwrap_or(pasted));
        rest = &body[end + close.len()..];
    }
    out.push_str(rest);
    out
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
    fn the_question_waiting_for_an_answer_is_read_from_the_session() {
        let ask = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"toolu_1","name":"AskUserQuestion","input":{"questions":[{"question":"Which fruits do you like?","header":"Fruits","multiSelect":true,"options":[{"label":"Apple","description":"Crisp and sweet."},{"label":"Pear","description":"Soft and juicy."}]}]}}]}}"#;
        let form = waiting_form(&format!("cut off line\n{ask}\n")).unwrap();
        assert_eq!(form.id, "toolu_1");
        let question = &form.questions[0];
        assert_eq!(question.text, "Which fruits do you like?");
        assert_eq!(question.header.as_deref(), Some("Fruits"));
        assert!(question.several);
        assert_eq!(question.options[1].description.as_deref(), Some("Soft and juicy."));
        // Once answered, it waits no more.
        let answer = r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"toolu_1","content":"Apple"}]}}"#;
        assert_eq!(waiting_form(&format!("{ask}\n{answer}\n")), None);
    }

    #[test]
    fn a_pasted_prompt_names_the_session() {
        let line = serde_json::json!({
            "type": "user",
            "message": {"content": "<pasted_content id=\"1\">\nFix the bug\n</pasted_content id=\"1\">"},
        });
        assert_eq!(typed_prompt(&line).as_deref(), Some("Fix the bug"));
        let half = "<pasted_content id=\"1\">\nno end";
        assert_eq!(unpasted(half), half);
    }

    #[test]
    fn a_process_is_known_by_its_record() {
        let config = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| {
            let path = config.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        let running = |started| running_in(config.path(), 7, started);
        assert_eq!(running(100), None);
        write("sessions/7.json", r#"{"sessionId":"a","startedAt":101500}"#);
        assert_eq!(running(100).as_deref(), Some("a"));
        assert_eq!(running(500), None, "of a process before");

        // Moved to the background.
        let parked = r#"{"sessionId":"a","startedAt":101500,"parkedJobId":"j1"}"#;
        write("sessions/7.json", parked);
        assert_eq!(running(100).as_deref(), Some("a"), "the job is not there yet");
        write("jobs/j1/state.json", r#"{"sessionId":"b"}"#);
        assert_eq!(running(100).as_deref(), Some("b"));
    }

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
        let head = r#"{"type":"user","message":{"content":"<command-name>/init</command-name>\n<command-args></command-args>"},"cwd":"/src"}"#;
        let session = parse(Path::new("/x/a.jsonl"), head, head, 0).unwrap();
        assert_eq!(session.title, "/init");
    }

    #[test]
    fn sessions_whose_model_was_only_switched_keep_the_agents_name() {
        let line = |command: &str| {
            format!(
                r#"{{"type":"user","message":{{"content":"<command-name>{command}</command-name>\n<command-args>x</command-args>"}},"cwd":"/src"}}"#
            )
        };
        let head = [line("/model"), line("/effort")].join("\n");
        let session = parse(Path::new("/x/a.jsonl"), &head, &head, 0).unwrap();
        assert_eq!(session.title, "Claude Code");
        let head = [line("/model"), line("/init")].join("\n");
        assert_eq!(parse(Path::new("/x/a.jsonl"), &head, &head, 0).unwrap().title, "/init");
    }

    #[test]
    fn folders_are_named_after_the_path() {
        let config = Path::new("/c");
        let dir = sessions_dir(config, Path::new("/home/me/allaoui.com"));
        assert_eq!(dir, Path::new("/c/projects/-home-me-allaoui-com"));
        let dir = sessions_dir(config, Path::new("/home/me/"));
        assert_eq!(dir, Path::new("/c/projects/-home-me"));
    }

    #[test]
    fn sessions_belong_to_the_folder_they_are_kept_under() {
        let config = tempfile::tempdir().unwrap();
        let dir = sessions_dir(config.path(), Path::new("/code/floon"));
        std::fs::create_dir_all(&dir).unwrap();
        let session = |cwd: &str| {
            format!(r#"{{"type":"user","message":{{"content":"hi"}},"cwd":"{cwd}"}}"#) + "\n"
        };
        // Started before the folder was renamed, and one that went into a
        // folder below.
        std::fs::write(dir.join("renamed.jsonl"), session("/code/nestr")).unwrap();
        std::fs::write(dir.join("below.jsonl"), session("/code/floon/src")).unwrap();
        std::fs::write(dir.join("here.jsonl"), session("/code/floon")).unwrap();
        let mut files = SessionFiles::default();
        let folders = [PathBuf::from("/code/floon")];
        let mut found = sessions_in(config.path(), &folders, &mut files);
        found.sort_by(|a, b| a.id.cmp(&b.id));
        let cwds: Vec<_> = found.iter().map(|s| (s.id.as_str(), s.cwd.to_str().unwrap())).collect();
        assert_eq!(
            cwds,
            [("below", "/code/floon"), ("here", "/code/floon"), ("renamed", "/code/floon")]
        );
    }
}
