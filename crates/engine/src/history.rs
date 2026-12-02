//! Saved sessions of coding agents, read from the files the agents keep,
//! so that one can be continued in a new tab. Claude Code for now.
//!
//! Claude Code keeps one JSON Lines file per session in
//! `~/.claude/projects/<folder>`, the folder's path with every character
//! but letters and digits turned into `-`. Its lines carry the folder, the
//! git branch, the titles Claude gives the session and the prompts.
//!
//! Files are read once and again only when they change. Only their start
//! and end are read: titles and branches are near the end, the folder and
//! first prompt near the start.

use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use model::ProjectId;
use protocol::{AgentKind, AgentSession};
use serde_json::Value;

/// Bytes read from the start and from the end of a session file.
const HEAD: u64 = 128 * 1024;
const TAIL: u64 = 256 * 1024;

/// Characters a title keeps.
const TITLE_LENGTH: usize = 120;

/// What a scan found for a file, kept until the file changes.
#[derive(Debug, Clone)]
struct Cached {
    modified: SystemTime,
    len: u64,
    /// `None` for files that are no session to continue, e.g. empty ones.
    session: Option<AgentSession>,
}

/// Session files read so far.
#[derive(Debug, Default)]
pub(crate) struct History {
    files: HashMap<PathBuf, Cached>,
}

impl History {
    /// The sessions of each project, most recent first: those Claude Code
    /// keeps for any of the project's `folders` (its root, and the folders
    /// its terminals are in).
    pub(crate) fn scan(
        &mut self,
        projects: &[(ProjectId, Vec<PathBuf>)],
    ) -> HashMap<ProjectId, Vec<AgentSession>> {
        let mut seen = HashSet::new();
        let mut found: HashMap<ProjectId, Vec<AgentSession>> = HashMap::new();
        for (project, folders) in projects {
            for dir in folders.iter().filter_map(|folder| claude_dir(folder)) {
                for path in session_files(&dir) {
                    if let Some(session) = self.read(&path) {
                        found.entry(*project).or_default().push(session);
                    }
                    seen.insert(path);
                }
            }
        }
        self.files.retain(|path, _| seen.contains(path));
        for sessions in found.values_mut() {
            sessions.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| a.id.cmp(&b.id)));
            sessions.dedup_by(|a, b| a.agent == b.agent && a.id == b.id);
        }
        found
    }

    /// The session in `path`, from the cache unless the file changed.
    fn read(&mut self, path: &Path) -> Option<AgentSession> {
        let meta = std::fs::metadata(path).ok()?;
        let modified = meta.modified().ok()?;
        if let Some(cached) = self.files.get(path)
            && cached.modified == modified
            && cached.len == meta.len()
        {
            return cached.session.clone();
        }
        let updated = modified.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let session = read_ends(path, meta.len())
            .and_then(|(head, tail)| parse_claude(path, &head, &tail, updated))
            .map(|session| AgentSession { size: meta.len(), ..session });
        self.files.insert(path.to_owned(), Cached { modified, len: meta.len(), session });
        self.files.get(path).and_then(|cached| cached.session.clone())
    }
}

/// Where Claude Code keeps the sessions of `folder`.
fn claude_dir(folder: &Path) -> Option<PathBuf> {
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

/// The `.jsonl` files in `dir`.
fn session_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "jsonl") && path.is_file())
        .collect()
}

/// The start of a file and, if it is longer, its end; the whole file once
/// if it is short.
fn read_ends(path: &Path, len: u64) -> Option<(String, String)> {
    let mut file = File::open(path).ok()?;
    if len <= HEAD + TAIL {
        // As bytes: a file read while it is written may end within a
        // character.
        let mut all = Vec::new();
        file.read_to_end(&mut all).ok()?;
        let all = String::from_utf8_lossy(&all).into_owned();
        return Some((all.clone(), all));
    }
    let mut head = vec![0; usize::try_from(HEAD).ok()?];
    file.read_exact(&mut head).ok()?;
    file.seek(SeekFrom::End(-i64::try_from(TAIL).ok()?)).ok()?;
    let mut tail = Vec::new();
    file.read_to_end(&mut tail).ok()?;
    Some((String::from_utf8_lossy(&head).into_owned(), String::from_utf8_lossy(&tail).into_owned()))
}

/// The JSON values of the complete lines of `text`; cut lines at the
/// edges of a partial read do not parse and are skipped.
fn lines(text: &str) -> impl Iterator<Item = Value> + '_ {
    text.lines().filter_map(|line| serde_json::from_str(line).ok())
}

/// A Claude Code session: titles near the end, folder and first prompt near
/// the start. Like `claude --resume`, it leaves out sessions run through the
/// SDK (`claude -p`, scripts) and those without anything typed.
fn parse_claude(path: &Path, head: &str, tail: &str, updated: u64) -> Option<AgentSession> {
    let id = path.file_stem()?.to_string_lossy().into_owned();
    let mut cwd = None;
    let mut branch = None;
    let mut prompt = None;
    let mut slash_command = None;
    for line in lines(head) {
        if text(&line, "entrypoint").is_some_and(|entry| entry.starts_with("sdk")) {
            return None;
        }
        cwd = cwd.or_else(|| text(&line, "cwd"));
        branch = branch.or_else(|| text(&line, "gitBranch"));
        if prompt.is_none() {
            prompt = claude_prompt(&line);
        }
        slash_command = slash_command.or_else(|| claude_command(&line));
    }
    // The latest title of each kind; a name the user gave wins over a
    // generated one, which Claude Code writes right after it.
    let (mut custom, mut generated, mut last_message) = (None, None, None);
    for line in lines(tail) {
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

/// Seconds since 1970 of a UTC time like `2026-11-30T08:53:06.281Z`.
fn unix_time(text: &str) -> Option<u64> {
    let number = |range: std::ops::Range<usize>| text.get(range)?.parse::<u64>().ok();
    if text.get(10..11) != Some("T") || !text.ends_with('Z') {
        return None;
    }
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
    if !(1970..10_000).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Days since 1970 of the civil date (Howard Hinnant's algorithm), with
    // the year starting in March so that leap days come last.
    let (year, month) = if month <= 2 { (year - 1, month + 9) } else { (year, month - 3) };
    let era = year / 400;
    let year_of_era = year % 400;
    let day_of_year = (153 * month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = (era * 146_097 + day_of_era).checked_sub(719_468)?;
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

/// The text of a prompt the user typed, from a Claude Code line; not of
/// commands, tool results or notes the program adds.
fn claude_prompt(line: &Value) -> Option<String> {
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

/// The slash command the user ran in a Claude Code line, like `/model`:
/// what names a session in which nothing else was typed.
fn claude_command(line: &Value) -> Option<String> {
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

/// A string field of a JSON object.
fn text(value: &Value, key: &str) -> Option<String> {
    value[key].as_str().map(str::to_owned)
}

/// A title on one line, without repeated spaces, cut to a readable length.
fn clean(text: &str) -> Option<String> {
    let line: Vec<&str> = text.split_whitespace().collect();
    if line.is_empty() {
        return None;
    }
    let line = line.join(" ");
    Some(if line.chars().count() > TITLE_LENGTH {
        let cut: String = line.chars().take(TITLE_LENGTH - 1).collect();
        format!("{}…", cut.trim_end())
    } else {
        line
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_sessions_have_a_title_folder_and_branch() {
        let head = concat!(
            r#"{"type":"user","isMeta":true,"message":{"content":"<command-name>/clear</command-name>"},"cwd":"/src/app","gitBranch":"main"}"#,
            "\n",
            r#"{"type":"user","message":{"content":[{"type":"text","text":"fix the  login\nbug"}]},"cwd":"/src/app","gitBranch":"main"}"#,
            "\n",
        );
        let path = Path::new("/x/0a19c2ee-c23b.jsonl");
        let session = parse_claude(path, head, head, 7).unwrap();
        assert_eq!(session.id, "0a19c2ee-c23b");
        assert_eq!(session.title, "fix the login bug");
        assert_eq!(session.cwd, PathBuf::from("/src/app"));
        assert_eq!(session.branch.as_deref(), Some("main"));

        let tail = concat!(
            r#"{"type":"ai-title","aiTitle":"Fix login","sessionId":"x"}"#,
            "\n",
            r#"{"type":"assistant","gitBranch":"fix/login","cwd":"/src/app"}"#,
        );
        let session = parse_claude(path, head, tail, 7).unwrap();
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
        let session = parse_claude(Path::new("/x/a.jsonl"), head, &tail, 0).unwrap();
        assert_eq!(session.title, "ebics-banking-setup");
    }

    #[test]
    fn sessions_date_from_their_last_message() {
        assert_eq!(unix_time("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(unix_time("2000-03-01T00:00:00.000Z"), Some(951_868_800));
        assert_eq!(unix_time("2026-11-30T08:53:06.281Z"), Some(1_796_028_786));
        assert_eq!(unix_time("2026-11-30 08:53"), None);
        let head = r#"{"type":"user","message":{"content":"hi"},"cwd":"/src","timestamp":"1970-01-02T00:00:00Z"}"#;
        let session = parse_claude(Path::new("/x/a.jsonl"), head, head, 5).unwrap();
        assert_eq!(session.updated, 86_400);
    }

    #[test]
    fn sdk_sessions_are_left_out() {
        let head = r#"{"type":"user","entrypoint":"sdk-cli","message":{"content":"name it"},"cwd":"/src"}"#;
        assert!(parse_claude(Path::new("/x/a.jsonl"), head, head, 0).is_none());
    }

    #[test]
    fn claude_sessions_without_prompts_are_left_out() {
        let head = r#"{"type":"user","isMeta":true,"message":{"content":"x"},"cwd":"/src"}"#;
        assert!(parse_claude(Path::new("/x/a.jsonl"), head, head, 0).is_none());
    }

    #[test]
    fn sessions_of_only_commands_are_named_after_them() {
        let head = r#"{"type":"user","message":{"content":"<command-name>/model</command-name>\n<command-args></command-args>"},"cwd":"/src"}"#;
        let session = parse_claude(Path::new("/x/a.jsonl"), head, head, 0).unwrap();
        assert_eq!(session.title, "/model");
    }

    #[test]
    fn claude_folders_are_named_after_the_path() {
        let dir = claude_dir(Path::new("/home/me/allaoui.com")).unwrap();
        assert!(dir.ends_with("projects/-home-me-allaoui-com"));
        let dir = claude_dir(Path::new("/home/me/")).unwrap();
        assert!(dir.ends_with("projects/-home-me"));
    }
}
