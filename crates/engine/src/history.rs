//! Saved sessions of coding agents, so that one can be continued in a new
//! tab. Each agent's handler finds its own ([`Agent::sessions`]), in the
//! files or the database the agent keeps; this gathers them by project,
//! and holds what handlers share: [`SessionFiles`], which reads a session
//! file once and again only when it changes, and [`open_database`].

use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use model::ProjectId;
use protocol::AgentSession;
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;

use crate::agents;
#[cfg(doc)]
use crate::agents::Agent;

/// Bytes read from the start and from the end of a session file.
const HEAD: u64 = 128 * 1024;
const TAIL: u64 = 256 * 1024;

/// Characters a title keeps.
const TITLE_LENGTH: usize = 120;

/// How long a query waits for an agent writing its database.
const BUSY_TIMEOUT: Duration = Duration::from_millis(200);

/// Saved sessions found so far.
#[derive(Debug, Default)]
pub(crate) struct History {
    files: SessionFiles,
}

impl History {
    /// The sessions of each project, most recent first: those any agent
    /// ran in any of the project's `folders` (its root, and the folders
    /// its terminals are in).
    pub(crate) fn scan(
        &mut self,
        projects: &[(ProjectId, Vec<PathBuf>)],
    ) -> HashMap<ProjectId, Vec<AgentSession>> {
        let projects: Vec<(ProjectId, Vec<PathBuf>)> =
            projects.iter().map(|(project, folders)| (*project, both_paths(folders))).collect();
        let mut folders: Vec<PathBuf> = Vec::new();
        for folder in projects.iter().flat_map(|(_, folders)| folders) {
            if !folders.contains(folder) {
                folders.push(folder.clone());
            }
        }
        self.files.seen.clear();
        let mut found: HashMap<ProjectId, Vec<AgentSession>> = HashMap::new();
        for session in agents::all().flat_map(|agent| agent.sessions(&folders, &mut self.files)) {
            let cwd = plain(&session.cwd);
            for (project, folders) in &projects {
                if folders.contains(&cwd) {
                    found.entry(*project).or_default().push(session.clone());
                }
            }
        }
        self.files.forget_unseen();
        for sessions in found.values_mut() {
            sessions.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| a.id.cmp(&b.id)));
            sessions.dedup_by(|a, b| a.agent == b.agent && a.id == b.id);
        }
        found
    }
}

/// `folders`, plain, each also by its real path when a symbolic link
/// leads there: agents keep a session under the path they ran in, which
/// may be either.
fn both_paths(folders: &[PathBuf]) -> Vec<PathBuf> {
    let mut both: Vec<PathBuf> = Vec::new();
    for folder in folders {
        let real = std::fs::canonicalize(folder).ok();
        for folder in std::iter::once(plain(folder)).chain(real) {
            if !both.contains(&folder) {
                both.push(folder);
            }
        }
    }
    both
}

/// A folder without a trailing `/` or `.` parts, to compare it.
pub(crate) fn plain(folder: &Path) -> PathBuf {
    folder.components().collect()
}

/// What a session file held, kept until the file changes.
#[derive(Debug, Clone)]
struct Cached {
    modified: SystemTime,
    len: u64,
    /// `None` for files that are no session to continue, e.g. empty ones.
    session: Option<AgentSession>,
}

/// Session files read so far; those not asked for in a scan are
/// forgotten after it.
#[derive(Debug, Default)]
pub(crate) struct SessionFiles {
    files: HashMap<PathBuf, Cached>,
    seen: HashSet<PathBuf>,
}

impl SessionFiles {
    /// The session in `path`, which `parse` reads from the start and the
    /// end of the file and when it last changed, in seconds since 1970;
    /// from the cache unless the file changed. Its size is the file's.
    pub(crate) fn read(
        &mut self,
        path: &Path,
        parse: impl FnOnce(&str, &str, u64) -> Option<AgentSession>,
    ) -> Option<AgentSession> {
        self.seen.insert(path.to_owned());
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
            .and_then(|(head, tail)| parse(&head, &tail, updated))
            .map(|session| AgentSession { size: meta.len(), ..session });
        self.files.insert(path.to_owned(), Cached { modified, len: meta.len(), session });
        self.files.get(path).and_then(|cached| cached.session.clone())
    }

    fn forget_unseen(&mut self) {
        let seen = &self.seen;
        self.files.retain(|path, _| seen.contains(path));
    }
}

/// The files in `dir` with the extension `extension`.
pub(crate) fn session_files(dir: &Path, extension: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == extension) && path.is_file())
        .collect()
}

/// An agent's SQLite database, opened to read only; `None` if there is
/// none. The agent may write it meanwhile: its readers never block it.
pub(crate) fn open_database(path: &Path) -> Option<Connection> {
    if !path.is_file() {
        return None;
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = Connection::open_with_flags(path, flags)
        .inspect_err(|err| tracing::debug!(%err, path = %path.display(), "cannot open"))
        .ok()?;
    connection.busy_timeout(BUSY_TIMEOUT).ok()?;
    Some(connection)
}

/// `folders` as a JSON array, for queries to compare with
/// `IN (SELECT value FROM json_each(?))`.
pub(crate) fn folder_list(folders: &[PathBuf]) -> String {
    let folders: Vec<String> =
        folders.iter().filter_map(|folder| folder.to_str()).map(str::to_owned).collect();
    serde_json::to_string(&folders).unwrap_or_else(|_| "[]".to_owned())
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

/// The last `bytes` of a file, or all of it where it is shorter; a line
/// cut at the start does not parse as JSON, and is skipped by
/// [`json_lines`].
pub(crate) fn read_tail(path: &Path, bytes: u64) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len > bytes {
        file.seek(SeekFrom::End(-i64::try_from(bytes).ok()?)).ok()?;
    }
    let mut tail = Vec::new();
    file.read_to_end(&mut tail).ok()?;
    Some(String::from_utf8_lossy(&tail).into_owned())
}

/// The JSON values of the complete lines of `text`; cut lines at the
/// edges of a partial read do not parse and are skipped.
pub(crate) fn json_lines(text: &str) -> impl Iterator<Item = Value> + '_ {
    text.lines().filter_map(|line| serde_json::from_str(line).ok())
}

/// Seconds since 1970 of a UTC time like `2026-11-30T08:53:06.281Z`.
pub(crate) fn unix_time(text: &str) -> Option<u64> {
    unix_millis(text).map(|millis| millis / 1000)
}

/// Milliseconds since 1970 of a UTC time like `2026-11-30T08:53:06.281Z`;
/// digits past the milliseconds are left out.
pub(crate) fn unix_millis(text: &str) -> Option<u64> {
    let number = |range: std::ops::Range<usize>| text.get(range)?.parse::<u64>().ok();
    if text.get(10..11) != Some("T") || !text.ends_with('Z') {
        return None;
    }
    let fraction = match text.get(19..text.len() - 1)? {
        "" => 0,
        digits => {
            let digits = digits.strip_prefix('.')?;
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let millis: String = digits.chars().chain("00".chars()).take(3).collect();
            millis.parse::<u64>().ok()?
        }
    };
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
    Some((days * 86_400 + hour * 3_600 + minute * 60 + second) * 1000 + fraction)
}

/// A string field of a JSON object.
pub(crate) fn text(value: &Value, key: &str) -> Option<String> {
    value[key].as_str().map(str::to_owned)
}

/// A title on one line, without repeated spaces, cut to a readable length.
pub(crate) fn clean(text: &str) -> Option<String> {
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

    #[cfg(unix)]
    #[test]
    fn folders_reached_through_a_link_are_also_read_by_their_real_path() {
        let dir = tempfile::tempdir().unwrap();
        let real = std::fs::canonicalize(dir.path()).unwrap().join("floon");
        std::fs::create_dir(&real).unwrap();
        let link = real.with_file_name("nestr");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert_eq!(both_paths(std::slice::from_ref(&link)), [link, real.clone()]);
        assert_eq!(both_paths(&[real.join("."), real.clone()]), [real]);
    }

    #[test]
    fn times_are_read_as_seconds_since_1970() {
        assert_eq!(unix_time("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(unix_time("2000-03-01T00:00:00.000Z"), Some(951_868_800));
        assert_eq!(unix_time("2026-11-30T08:53:06.281Z"), Some(1_796_028_786));
        assert_eq!(unix_time("2026-11-30 08:53"), None);
        assert_eq!(unix_millis("2026-11-30T08:53:06.281Z"), Some(1_796_028_786_281));
        assert_eq!(unix_millis("1970-01-01T00:00:01.5Z"), Some(1_500));
        assert_eq!(unix_millis("1970-01-01T00:00:01.123456Z"), Some(1_123));
        assert_eq!(unix_millis("1970-01-01T00:00:01Z"), Some(1_000));
        assert_eq!(unix_millis("1970-01-01T00:00:01.Z"), None);
    }

    #[test]
    fn titles_are_one_line_of_readable_length() {
        assert_eq!(clean("fix the  login\nbug").as_deref(), Some("fix the login bug"));
        assert_eq!(clean("  \n "), None);
        let long = "word ".repeat(40);
        assert!(clean(&long).unwrap().ends_with('…'));
    }
}
