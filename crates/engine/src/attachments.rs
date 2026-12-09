//! Files that come with a prompt from a client in another process, such as
//! a phone's photos: kept in a folder of floon's, each prompt's in a
//! folder of its own, and named in the prompt where the agent reads them,
//! as a file dropped into the terminal would be. Kept a week.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use protocol::{Attachment, Content, Entry, PromptFile, wire::AttachmentLimits};

/// What a prompt brings at most, as floon tells the clients that bring
/// files when they connect.
pub const LIMITS: AttachmentLimits =
    AttachmentLimits { files: 10, bytes: 10 * 1024 * 1024, total: Some(TOTAL) };

/// All files together take at most 11 MB: in Base64 a third more, they
/// fit in one message of 16 MB (`remote`'s `MAX_PLAIN`) with the prompt.
const TOTAL: u32 = 11 * 1024 * 1024;

/// What all files of one prompt take together, decoded.
const MAX_TOTAL_BYTES: usize = TOTAL as usize;

/// The most files one prompt brings.
const MAX_ATTACHMENTS: usize = LIMITS.files as usize;

/// The largest file, decoded.
const MAX_ATTACHMENT_BYTES: usize = LIMITS.bytes as usize;

/// How long attachments are kept: long enough for the agent to look at
/// them again later in its session.
const KEEP_FOR: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// What all kept attachments may take on disk; to keep more, the oldest
/// go first, so that no device fills the disk.
const MAX_KEPT_BYTES: u64 = 1024 * 1024 * 1024;

/// The longest name kept, in characters.
const MAX_NAME: usize = 100;

/// Tells apart the folders of prompts in the same millisecond.
static NEXT: AtomicU64 = AtomicU64::new(0);

/// Keeps `attachments` in `folder` and returns `text` with their paths
/// before it. Nothing is kept unless all can be.
pub(crate) fn attach(
    folder: &Path,
    attachments: &[Attachment],
    text: &str,
) -> Result<String, String> {
    if attachments.len() > MAX_ATTACHMENTS {
        return Err(format!("At most {MAX_ATTACHMENTS} files come with a prompt"));
    }
    let decoded = attachments
        .iter()
        .map(|attachment| {
            let data = STANDARD
                .decode(attachment.data.as_bytes())
                .map_err(|_| format!("{} did not arrive whole", attachment.name))?;
            if data.len() > MAX_ATTACHMENT_BYTES {
                return Err(format!(
                    "{} is larger than {} MB",
                    attachment.name,
                    MAX_ATTACHMENT_BYTES / 1024 / 1024
                ));
            }
            Ok((file_name(&attachment.name), data))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let together: usize = decoded.iter().map(|(_, data)| data.len()).sum();
    if together > MAX_TOTAL_BYTES {
        return Err(format!(
            "The files together are larger than {} MB",
            MAX_TOTAL_BYTES / 1024 / 1024
        ));
    }
    let incoming = together as u64;
    prune(folder, incoming, MAX_KEPT_BYTES);
    let paths =
        keep(folder, &decoded).map_err(|err| format!("The files could not be kept: {err}"))?;
    let mut prompt = String::new();
    for path in &paths {
        prompt.push_str(&protocol::shell::quote(&path.to_string_lossy()));
        prompt.push(' ');
    }
    prompt.push_str(text);
    Ok(prompt)
}

/// Takes the paths of kept files out of the prompts of a conversation's
/// `entries`, naming the files instead: the agent read them, the user
/// sees them.
pub(crate) fn name_files(entries: &mut [Entry]) {
    for entry in entries {
        if let Content::Prompt { text, files, .. } = &mut entry.content {
            let (named, rest) = split_prompt(text);
            if !named.is_empty() {
                *files = named;
                *text = rest.to_owned();
            }
        }
    }
}

/// The kept files `text` starts with, and the rest of it.
fn split_prompt(text: &str) -> (Vec<PromptFile>, &str) {
    let mut names = Vec::new();
    let mut rest = text;
    while let Some((word, after)) = shell_word(rest.trim_start()) {
        let Some(name) = kept_file(&word) else { break };
        names.push(name);
        rest = after;
    }
    let rest = if names.is_empty() { text } else { rest.trim_start() };
    (names, rest)
}

/// The file at `path` if it is one kept here: in a prompt's folder in
/// `remote/attachments`.
fn kept_file(path: &str) -> Option<PromptFile> {
    let path = Path::new(path);
    let own = path.parent()?;
    let attachments = own.parent()?;
    let remote = attachments.parent()?;
    let named = |dir: &Path, name: &str| dir.file_name().is_some_and(|own| own == name);
    if !path.is_absolute() || !named(attachments, "attachments") || !named(remote, "remote") {
        return None;
    }
    let prompt_folder = own.file_name()?.to_str()?;
    let name = path.file_name()?.to_str()?;
    let id = format!("{prompt_folder}/{name}");
    split_id(&id).is_some().then(|| PromptFile { name: name.to_owned(), id })
}

/// The prompt's folder and the file's name a [`PromptFile::id`] names, if
/// it is one: nothing in it leads elsewhere.
fn split_id(id: &str) -> Option<(&str, &str)> {
    let (prompt_folder, name) = id.split_once('/')?;
    let (millis, count) = prompt_folder.split_once('-')?;
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    (digits(millis) && digits(count) && file_name(name) == name).then_some((prompt_folder, name))
}

/// Reads the kept file `id` names, in base64.
pub(crate) fn read(folder: &Path, id: &str) -> Result<String, String> {
    let gone = || "The file is no longer kept".to_owned();
    let (prompt_folder, name) = split_id(id).ok_or_else(gone)?;
    let path = folder.join(prompt_folder).join(name);
    // Only files floon wrote: never one a link leads to.
    let meta = fs::symlink_metadata(&path).map_err(|_| gone())?;
    if !meta.is_file() || meta.len() > MAX_ATTACHMENT_BYTES as u64 {
        return Err(gone());
    }
    fs::read(&path).map(|data| STANDARD.encode(data)).map_err(|_| gone())
}

/// The first word of `text` as [`protocol::shell::quote`] writes one, and
/// what follows it.
fn shell_word(text: &str) -> Option<(String, &str)> {
    let mut word = String::new();
    let mut quoted = false;
    let mut escaped = false;
    let mut end = text.len();
    for (at, c) in text.char_indices() {
        match c {
            // `'\''` writes an apostrophe within quotes: the escaped one counts.
            c if escaped => {
                word.push(c);
                escaped = false;
            }
            '\\' if !quoted => escaped = true,
            '\'' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                end = at;
                break;
            }
            c => word.push(c),
        }
    }
    (!word.is_empty()).then(|| (word, &text[end..]))
}

/// Writes the files into a new folder of their own, readable by the user
/// alone.
fn keep(folder: &Path, files: &[(String, Vec<u8>)]) -> std::io::Result<Vec<PathBuf>> {
    let millis = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    let own = folder.join(format!("{millis}-{}", NEXT.fetch_add(1, Ordering::Relaxed)));
    private_folder(folder)?;
    private_folder(&own)?;
    let mut paths: Vec<PathBuf> = Vec::with_capacity(files.len());
    for (name, data) in files {
        let mut path = own.join(name);
        // Two files of the same name: the later one is numbered.
        let mut count = 1;
        while paths.contains(&path) {
            count += 1;
            path = own.join(numbered(name, count));
        }
        let written = private_file(&path).and_then(|mut file| file.write_all(data));
        if let Err(err) = written {
            let _ = fs::remove_dir_all(&own);
            return Err(err);
        }
        paths.push(path);
    }
    Ok(paths)
}

/// Deletes the folders of prompts older than [`KEEP_FOR`], and then the
/// oldest others until `incoming` more bytes fit within `most`.
fn prune(folder: &Path, incoming: u64, most: u64) {
    let Ok(entries) = fs::read_dir(folder) else { return };
    let now = SystemTime::now();
    let mut kept = Vec::new();
    for entry in entries.flatten() {
        let modified = entry.metadata().and_then(|meta| meta.modified()).unwrap_or(now);
        if now.duration_since(modified).unwrap_or_default() > KEEP_FOR {
            let _ = fs::remove_dir_all(entry.path());
        } else {
            kept.push((modified, size(&entry.path()), entry.path()));
        }
    }
    kept.sort_by_key(|(modified, _, _)| *modified);
    let mut total: u64 = kept.iter().map(|(_, bytes, _)| bytes).sum();
    for (_, bytes, path) in kept {
        if total + incoming <= most {
            break;
        }
        if fs::remove_dir_all(&path).is_ok() {
            total -= bytes;
        }
    }
}

/// The bytes of the files in a prompt's folder.
fn size(folder: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(folder) else { return 0 };
    entries.flatten().filter_map(|entry| entry.metadata().ok()).map(|meta| meta.len()).sum()
}

/// A name the file may have on any system: the last part of what the
/// client said, without what would make it hidden, a path or a control.
fn file_name(given: &str) -> String {
    let last = given.rsplit(['/', '\\']).next().unwrap_or_default();
    let cleaned: String = last
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .collect();
    let cleaned = cleaned.trim().trim_start_matches('.').trim();
    if cleaned.is_empty() {
        return "attachment".to_owned();
    }
    if cleaned.chars().count() <= MAX_NAME {
        return cleaned.to_owned();
    }
    // Too long: shortened before its extension, which says what it is.
    let (stem, extension) = split_extension(cleaned);
    let keep = MAX_NAME.saturating_sub(extension.chars().count());
    format!("{}{extension}", stem.chars().take(keep).collect::<String>())
}

/// `name` with ` (count)` before its extension.
fn numbered(name: &str, count: usize) -> String {
    let (stem, extension) = split_extension(name);
    format!("{stem} ({count}){extension}")
}

fn split_extension(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(at) if at > 0 && name.len() - at <= 10 => name.split_at(at),
        _ => (name, ""),
    }
}

#[cfg(unix)]
fn private_folder(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    fs::DirBuilder::new().recursive(true).mode(0o700).create(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
fn private_folder(path: &Path) -> std::io::Result<()> {
    fs::create_dir_all(path)
}

#[cfg(unix)]
fn private_file(path: &Path) -> std::io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)
}

#[cfg(not(unix))]
fn private_file(path: &Path) -> std::io::Result<fs::File> {
    fs::OpenOptions::new().write(true).create_new(true).open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attachment(name: &str, data: &[u8]) -> Attachment {
        Attachment { name: name.into(), data: STANDARD.encode(data) }
    }

    #[test]
    fn files_are_kept_and_named_before_the_prompt() {
        let dir = tempfile::tempdir().unwrap();
        let files = [attachment("photo.jpg", b"jpeg"), attachment("photo.jpg", b"again")];
        let prompt = attach(dir.path(), &files, "what is this?").unwrap();
        let words: Vec<&str> = prompt.split(' ').collect();
        let first = PathBuf::from(words[0]);
        assert_eq!(fs::read(&first).unwrap(), b"jpeg");
        assert!(first.ends_with("photo.jpg"));
        assert!(prompt.contains('\'') && prompt.contains("photo (2).jpg"), "{prompt}");
        assert!(prompt.ends_with(" what is this?"));
    }

    #[test]
    fn prompts_name_the_files_they_came_with() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("remote").join("attachments");
        let files = [attachment("it's here.png", b"png"), attachment("notes.txt", b"n")];
        let text = attach(&folder, &files, "what is this?").unwrap();
        let (files, rest) = split_prompt(&text);
        let names: Vec<_> = files.iter().map(|file| file.name.as_str()).collect();
        assert_eq!(names, ["it's here.png", "notes.txt"]);
        assert_eq!(rest, "what is this?");
        assert_eq!(read(&folder, &files[1].id), Ok(STANDARD.encode(b"n")));
        // Paths elsewhere stay what the user wrote.
        assert_eq!(split_prompt("/etc/hosts look").0, []);
        assert_eq!(
            split_prompt("/x/remote/attachments/abc/a.png hi").1,
            "/x/remote/attachments/abc/a.png hi"
        );
    }

    #[test]
    fn only_kept_files_are_read() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("attachments");
        fs::create_dir_all(folder.join("1-0")).unwrap();
        fs::write(dir.path().join("secret"), b"s").unwrap();
        fs::write(folder.join("1-0").join("a.txt"), b"a").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.path().join("secret"), folder.join("1-0").join("link"))
            .unwrap();
        assert!(read(&folder, "1-0/a.txt").is_ok());
        for id in [
            "../secret",
            "1-0/../../secret",
            "1-0/link",
            "x-0/a.txt",
            "1-0",
            "/1-0/a.txt",
            "1-0/.a",
        ] {
            assert!(read(&folder, id).is_err(), "{id}");
        }
    }

    #[test]
    fn names_cannot_leave_the_folder_or_hide() {
        assert_eq!(file_name("../../.ssh/authorized_keys"), "authorized_keys");
        assert_eq!(file_name("C:\\Users\\x\\..\\a.png"), "a.png");
        assert_eq!(file_name(".bashrc"), "bashrc");
        assert_eq!(file_name("..."), "attachment");
        assert_eq!(file_name("a\u{0}b\nc.txt"), "abc.txt");
        let long = format!("{}.png", "x".repeat(300));
        assert_eq!(file_name(&long).chars().count(), MAX_NAME);
        assert!(Path::new(&file_name(&long)).extension().is_some_and(|ext| ext == "png"));
    }

    #[test]
    fn too_many_too_large_or_broken_files_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let many = vec![attachment("a.txt", b"a"); MAX_ATTACHMENTS + 1];
        assert!(attach(dir.path(), &many, "").is_err());
        let large = vec![attachment("big.bin", &vec![0; MAX_ATTACHMENT_BYTES + 1])];
        assert!(attach(dir.path(), &large, "").is_err());
        let half = vec![0; MAX_TOTAL_BYTES / 2 + 1];
        let together = vec![attachment("a.bin", &half), attachment("b.bin", &half)];
        assert!(attach(dir.path(), &together, "").is_err());
        let broken = vec![Attachment { name: "x".into(), data: "not base64!".into() }];
        assert!(attach(dir.path(), &broken, "").is_err());
        // Nothing of a refused prompt is kept.
        assert_eq!(fs::read_dir(dir.path()).map_or(0, Iterator::count), 0);
    }

    #[test]
    fn the_oldest_go_to_make_room() {
        let dir = tempfile::tempdir().unwrap();
        let first = keep(dir.path(), &[("a.bin".into(), vec![0; 600])]).unwrap();
        // Folders made in one go share a time: told apart by when they were made.
        std::thread::sleep(Duration::from_millis(20));
        let second = keep(dir.path(), &[("b.bin".into(), vec![0; 300])]).unwrap();
        prune(dir.path(), 200, 1000);
        assert!(!first[0].exists());
        assert!(second[0].exists());
        // What fits stays.
        prune(dir.path(), 700, 1000);
        assert!(second[0].exists());
    }

    #[cfg(unix)]
    #[test]
    fn only_the_user_reads_them() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("attachments");
        let prompt = attach(&folder, &[attachment("a.txt", b"a")], "").unwrap();
        let path = PathBuf::from(prompt.trim());
        assert_eq!(fs::metadata(&folder).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }
}
