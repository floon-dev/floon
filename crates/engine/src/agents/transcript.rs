//! Reading agents' conversations: what the handlers share. A handler
//! follows a session with its own [`Transcript`], as each agent keeps its
//! record in a format of its own; [`LinesFile`] reads the JSON Lines files
//! most of them write, from the end, and on as they grow.

use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use protocol::{Conversation, Entry};
use serde_json::Value;

/// How many entries a conversation starts with; it grows from there while
/// it is watched.
pub(crate) const ENTRIES: usize = 200;

/// How far a conversation grows while watched: beyond as many entries, or
/// about as many bytes of them, it starts again from its last [`ENTRIES`],
/// so that what a client is sent of it stays quick to send and to show.
pub(crate) const MOST_ENTRIES: usize = 1000;
pub(crate) const MOST_BYTES: usize = 2 * 1024 * 1024;

/// About as many bytes of entries as floon sends of a conversation's
/// earlier entries at once, at most [`ENTRIES`] of them.
pub(crate) const PAGE_BYTES: usize = 1024 * 1024;

/// Characters an entry's text keeps: a reply is cut after them.
const TEXT_LENGTH: usize = 32 * 1024;

/// The largest image floon sends, in base64: with its message, it fits in
/// what a device takes at once.
pub(crate) const MOST_IMAGE: usize = 12 * 1024 * 1024;

/// How far back in a file an image is looked for: one further back is no
/// longer at hand.
const IMAGES_WITHIN: u64 = 256 * 1024 * 1024;

/// Bytes read at once while looking back through a file.
const LOOK_BACK: u64 = 4 * 1024 * 1024;

/// Lines and characters a tool's output keeps.
const OUTPUT_LINES: usize = 12;
const OUTPUT_LENGTH: usize = 1200;

/// Follows the conversation of one session of an agent.
pub(crate) trait Transcript: Send {
    /// The conversation as it is now, when it changed since the last
    /// read; `None` while it did not, or cannot be read. Reads the file
    /// system: called from a background worker.
    fn read(&mut self) -> Option<Conversation>;

    /// The entries that came before the entry `before`, as many as are
    /// sent at once; `None` when the conversation does not hold `before`.
    /// Reads the file system: called from a background worker.
    fn earlier(&mut self, before: &str) -> Option<Page> {
        let _ = before;
        None
    }

    /// Image `index` of what the tool call `tool` returned; `None` when
    /// the conversation does not hold it (any more). Reads the file
    /// system: called from a background worker.
    fn image(&mut self, tool: &str, index: usize) -> Option<Image> {
        let _ = (tool, index);
        None
    }
}

/// An image a tool returned, as the agent saw it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Image {
    /// E.g. `image/png`.
    pub(crate) media_type: String,
    /// In base64.
    pub(crate) data: String,
}

/// The image a `data:` address holds in base64, within [`MOST_IMAGE`].
pub(crate) fn data_image(address: &str) -> Option<Image> {
    let (head, data) = address.strip_prefix("data:")?.split_once(',')?;
    let media_type = head.strip_suffix(";base64")?;
    (data.len() <= MOST_IMAGE)
        .then(|| Image { media_type: media_type.to_owned(), data: data.to_owned() })
}

/// The image in the file at `path`, of `media_type`, within
/// [`MOST_IMAGE`] once in base64: only one in the folder `within`, where
/// the agent keeps its own, whatever its record names.
pub(crate) fn file_image(path: &Path, media_type: &str, within: &Path) -> Option<Image> {
    let path = path.canonicalize().ok()?;
    if !path.starts_with(within.canonicalize().ok()?) {
        return None;
    }
    let mut file = File::open(&path).ok()?;
    // Base64 takes 4 bytes for every 3.
    let most = MOST_IMAGE as u64 / 4 * 3;
    if file.metadata().ok()?.len() > most {
        return None;
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    Some(Image { media_type: media_type.to_owned(), data: STANDARD.encode(bytes) })
}

/// Looks back from the end of the file at `path`, within
/// [`IMAGES_WITHIN`], through the lines that contain `needle`, the last
/// first, for one that `take` takes something of.
pub(crate) fn find_back<T>(
    path: &Path,
    needle: &[u8],
    take: impl FnMut(&Value) -> Option<T>,
) -> io::Result<Option<T>> {
    find_back_by(path, needle, LOOK_BACK, take)
}

/// [`find_back`], reading `chunk` bytes at once.
fn find_back_by<T>(
    path: &Path,
    needle: &[u8],
    chunk: u64,
    mut take: impl FnMut(&Value) -> Option<T>,
) -> io::Result<Option<T>> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let mut end = len;
    // What follows the bytes read, up to the end of its line.
    let mut rest: Vec<u8> = Vec::new();
    while end > 0 && len - end < IMAGES_WITHIN {
        let start = end.saturating_sub(chunk);
        file.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::with_capacity(usize::try_from(end - start).unwrap_or(0) + rest.len());
        file.by_ref().take(end - start).read_to_end(&mut bytes)?;
        bytes.append(&mut rest);
        // Whole lines are those after a line break, and the first at the start.
        let first = if start == 0 {
            0
        } else {
            let Some(at) = bytes.iter().position(|&b| b == b'\n') else {
                // Within one line still.
                rest = bytes;
                end = start;
                continue;
            };
            at + 1
        };
        for line in bytes[first..].split(|&b| b == b'\n').rev() {
            if contains(line, needle)
                && let Ok(value) = serde_json::from_slice::<Value>(line)
                && let Some(found) = take(&value)
            {
                return Ok(Some(found));
            }
        }
        bytes.truncate(first);
        rest = bytes;
        end = start;
    }
    Ok(None)
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    needle.is_empty() || haystack.windows(needle.len()).any(|window| window == needle)
}

/// Entries of a conversation that came before those a client has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Page {
    /// In the order they happened.
    pub(crate) entries: Vec<Entry>,
    /// More came before them.
    pub(crate) earlier: bool,
}

/// A JSON Lines file, read from its end and then on as it grows.
#[derive(Debug)]
pub(crate) struct LinesFile {
    path: PathBuf,
    /// Where reading started: 0 when it holds the whole file.
    start: u64,
    /// Where the next line starts, after the last whole line read.
    end: u64,
}

/// What a file gained since it was last read.
#[derive(Debug)]
pub(crate) enum Grown {
    /// Lines added at its end, maybe none.
    Lines(Vec<Value>),
    /// It was written anew, shorter: to read again from the end.
    Rewritten,
}

impl LinesFile {
    /// Opens `path` and reads the lines of its last `window` bytes, the
    /// first of them whole.
    pub(crate) fn open(path: &Path, window: u64) -> io::Result<(Self, Vec<Value>)> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        // From the byte before the window: a window that begins within a
        // line skips to the next one, one that begins with a line keeps it.
        let before = len.saturating_sub(window).saturating_sub(1);
        file.seek(SeekFrom::Start(before))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        let skip = if len <= window {
            0
        } else {
            bytes.iter().position(|&b| b == b'\n').map_or(bytes.len(), |at| at + 1)
        };
        let mut lines = Self { path: path.to_owned(), start: before + skip as u64, end: 0 };
        lines.end = lines.start;
        let values = lines.take(&bytes[skip..]);
        Ok((lines, values))
    }

    /// The lines of up to `window` bytes before those read so far, the
    /// first of them whole; reading starts from there since.
    pub(crate) fn before(&mut self, window: u64) -> io::Result<Vec<Value>> {
        if self.start == 0 {
            return Ok(Vec::new());
        }
        let mut file = File::open(&self.path)?;
        // From the byte before the window, as `open` reads.
        let from = self.start.saturating_sub(window).saturating_sub(1);
        file.seek(SeekFrom::Start(from))?;
        let mut bytes = Vec::new();
        file.by_ref().take(self.start - from).read_to_end(&mut bytes)?;
        // From the file's start, the first line is whole.
        let skip = if from == 0 {
            0
        } else {
            bytes.iter().position(|&b| b == b'\n').map_or(bytes.len(), |at| at + 1)
        };
        self.start = from + skip as u64;
        Ok(bytes[skip..]
            .split(|&b| b == b'\n')
            .filter(|line| !line.is_empty())
            .filter_map(|line| serde_json::from_slice(line).ok())
            .collect())
    }

    /// Whether the lines read reach back to the start of the file.
    pub(crate) fn reaches_start(&self) -> bool {
        self.start == 0
    }

    /// The lines added since the last read.
    pub(crate) fn grown(&mut self) -> io::Result<Grown> {
        let mut file = File::open(&self.path)?;
        let len = file.metadata()?.len();
        if len < self.end {
            return Ok(Grown::Rewritten);
        }
        if len == self.end {
            return Ok(Grown::Lines(Vec::new()));
        }
        file.seek(SeekFrom::Start(self.end))?;
        let mut bytes = Vec::new();
        file.by_ref().take(len - self.end).read_to_end(&mut bytes)?;
        Ok(Grown::Lines(self.take(&bytes)))
    }

    /// The values of the whole lines of `bytes`, read from `end`; a line
    /// still being written is left for the next read.
    fn take(&mut self, bytes: &[u8]) -> Vec<Value> {
        let whole = bytes.iter().rposition(|&b| b == b'\n').map_or(0, |at| at + 1);
        self.end += whole as u64;
        bytes[..whole]
            .split(|&b| b == b'\n')
            .filter(|line| !line.is_empty())
            .filter_map(|line| serde_json::from_slice(line).ok())
            .collect()
    }
}

/// `text` cut to the length an entry keeps.
pub(crate) fn capped(text: &str) -> String {
    cut(text.trim(), TEXT_LENGTH)
}

/// The start of a tool's output: its first lines, cut to a short length.
pub(crate) fn excerpt(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let lines: Vec<&str> = text.lines().take(OUTPUT_LINES).collect();
    let mut excerpt = cut(&lines.join("\n"), OUTPUT_LENGTH);
    if lines.len() < text.lines().count() && !excerpt.ends_with('…') {
        excerpt.push('…');
    }
    Some(excerpt)
}

/// `text` cut after `length` characters, marked with `…`.
fn cut(text: &str, length: usize) -> String {
    match text.char_indices().nth(length) {
        Some((at, _)) => format!("{}…", text[..at].trim_end()),
        None => text.to_owned(),
    }
}

/// A tool's name as shown, from the one an agent gives it: its words
/// capitalised, `read_file` shown `Read File`.
pub(crate) fn tool_name(name: &str) -> String {
    name.split('_')
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut chars = word.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().chain(chars).collect())
                .unwrap_or_default()
        })
        .collect::<Vec<String>>()
        .join(" ")
}

/// The first string among the values of `input`, a tool's arguments: what
/// a tool works on, where nothing better is known.
pub(crate) fn first_text(input: &Value) -> Option<String> {
    input.as_object()?.values().find_map(Value::as_str).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn a_file_is_read_from_its_end_and_on_as_it_grows() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.jsonl");
        std::fs::write(&path, "{\"n\":1}\n{\"n\":2}\n{\"n\":3}\n{\"n\":").unwrap();
        // A window that starts with the third line keeps it; one that
        // starts within it skips it.
        let (_, values) = LinesFile::open(&path, 13).unwrap();
        assert_eq!(values, [serde_json::json!({"n": 3})]);
        let (mut lines, values) = LinesFile::open(&path, 12).unwrap();
        assert_eq!(values, Vec::<Value>::new());
        assert!(!lines.reaches_start());

        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        write!(file, "4}}\n{{\"n\":5}}\n").unwrap();
        let Grown::Lines(grown) = lines.grown().unwrap() else { panic!("not grown") };
        assert_eq!(grown, [serde_json::json!({"n": 4}), serde_json::json!({"n": 5})]);
        let Grown::Lines(grown) = lines.grown().unwrap() else { panic!("not grown") };
        assert_eq!(grown, Vec::<Value>::new());

        std::fs::write(&path, "{}\n").unwrap();
        assert!(matches!(lines.grown().unwrap(), Grown::Rewritten));
        let (lines, values) = LinesFile::open(&path, 1 << 20).unwrap();
        assert!(lines.reaches_start());
        assert_eq!(values.len(), 1);
    }

    #[test]
    fn a_file_is_read_further_back_as_asked() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.jsonl");
        std::fs::write(&path, "{\"n\":1}\n{\"n\":2}\n{\"n\":3}\n{\"n\":4}\n").unwrap();
        let (mut lines, values) = LinesFile::open(&path, 8).unwrap();
        assert_eq!(values, [serde_json::json!({"n": 4})]);
        // Lines of 8 bytes: a window of 9 holds the third whole, one of 12
        // the second only in part.
        assert_eq!(lines.before(8).unwrap(), [serde_json::json!({"n": 3})]);
        assert_eq!(lines.before(12).unwrap(), [serde_json::json!({"n": 2})]);
        assert_eq!(lines.before(100).unwrap(), [serde_json::json!({"n": 1})]);
        assert!(lines.reaches_start());
        assert_eq!(lines.before(100).unwrap(), Vec::<Value>::new());
    }

    #[test]
    fn lines_are_found_from_the_end_however_long() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.jsonl");
        let long = "x".repeat(100);
        let lines = [
            format!(r#"{{"id":"a","n":1,"pad":"{long}"}}"#),
            format!(r#"{{"id":"b","n":2,"pad":"{long}"}}"#),
            format!(r#"{{"id":"a","n":3,"pad":"{long}"}}"#),
            r#"{"id":"c","n":4}"#.to_owned(),
        ];
        std::fs::write(&path, lines.join("\n") + "\n").unwrap();
        let n = |id: &'static str| {
            move |line: &Value| (line["id"] == id).then(|| line["n"].as_u64().unwrap())
        };
        // Read 7 bytes at once: every line spans several reads.
        for chunk in [7, 64, 4096] {
            assert_eq!(find_back_by(&path, b"\"a\"", chunk, n("a")).unwrap(), Some(3));
            assert_eq!(find_back_by(&path, b"\"b\"", chunk, n("b")).unwrap(), Some(2));
            assert_eq!(find_back_by(&path, b"\"d\"", chunk, n("d")).unwrap(), None);
        }
        // Lines that hold the needle but are not taken are passed over.
        let first = |line: &Value| (line["n"] == 1).then_some(1);
        assert_eq!(find_back_by(&path, b"\"a\"", 7, first).unwrap(), Some(1));
    }

    #[test]
    fn image_files_are_read_only_where_the_agent_keeps_them() {
        let dir = tempfile::tempdir().unwrap();
        let logs = dir.path().join("logs");
        std::fs::create_dir(&logs).unwrap();
        std::fs::write(logs.join("a.png"), b"AAA").unwrap();
        std::fs::write(dir.path().join("b.png"), b"BBB").unwrap();
        let image = file_image(&logs.join("a.png"), "image/png", &logs).unwrap();
        assert_eq!((image.media_type.as_str(), image.data.as_str()), ("image/png", "QUFB"));
        assert_eq!(file_image(&logs.join("../b.png"), "image/png", &logs), None);
        assert_eq!(file_image(&logs.join("c.png"), "image/png", &logs), None);
    }

    #[test]
    fn tool_names_show_as_words() {
        assert_eq!(tool_name("read_file"), "Read File");
        assert_eq!(tool_name("run_command"), "Run Command");
        assert_eq!(tool_name("read"), "Read");
        assert_eq!(tool_name("_x__y"), "X Y");
    }

    #[test]
    fn outputs_keep_their_first_lines() {
        assert_eq!(excerpt("  \n"), None);
        assert_eq!(excerpt("ok\n").as_deref(), Some("ok"));
        let long = (1..=20).map(|n| n.to_string()).collect::<Vec<_>>().join("\n");
        let shown = excerpt(&long).unwrap();
        assert!(shown.starts_with("1\n2\n") && shown.ends_with("12…"));
        assert_eq!(cut("abcdef", 3), "abc…");
        assert_eq!(cut("abc", 3), "abc");
    }
}
