//! A saved session as files, apart from where its agent keeps it: what
//! session sync sends to another computer and puts back there.
//!
//! Each agent exports its session as a [`Snapshot`] under names of its
//! own choosing (`session.jsonl`, `brain/…`) and imports it again from
//! them. The names come from another computer: [`RelPath`] lets through
//! only plain relative paths, so a snapshot never writes outside the
//! session's own place.

use std::{
    fmt, io,
    path::{Path, PathBuf},
};

use protocol::AgentKind;

/// A session of an agent, as files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Snapshot {
    pub agent: AgentKind,
    /// The agent's id of the session: a plain id.
    pub id: String,
    pub files: Vec<SavedFile>,
}

/// A file of a [`Snapshot`].
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SavedFile {
    pub path: RelPath,
    pub bytes: Vec<u8>,
}

impl fmt::Debug for SavedFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SavedFile")
            .field("path", &self.path)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

impl Snapshot {
    /// The file named `path`.
    pub(crate) fn file(&self, path: &str) -> Option<&SavedFile> {
        self.files.iter().find(|file| file.path.as_str() == path)
    }

    /// The files under the folder `folder`, named within it.
    pub(crate) fn folder(&self, folder: &str) -> Vec<SavedFile> {
        self.files
            .iter()
            .filter_map(|file| {
                let path = file.path.as_str().strip_prefix(folder)?.strip_prefix('/')?;
                Some(SavedFile { path: RelPath::new(path)?, bytes: file.bytes.clone() })
            })
            .collect()
    }

    /// The file named `path`, which must be there.
    pub(crate) fn required(&self, path: &str) -> io::Result<&SavedFile> {
        self.file(path).ok_or_else(|| invalid(format!("the session has no {path}")))
    }
}

/// A relative path of plain names joined by `/`: no `.` or `..`, no
/// empty parts, no `\` or NUL.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct RelPath(String);

impl RelPath {
    pub(crate) fn new(path: &str) -> Option<Self> {
        let plain = |name: &str| {
            !name.is_empty() && name != "." && name != ".." && !name.contains(['\\', '\0'])
        };
        (path.split('/').all(plain)).then(|| Self(path.to_owned()))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    /// `self` under `base`.
    pub(crate) fn under(&self, base: &Path) -> PathBuf {
        self.0.split('/').fold(base.to_path_buf(), |path, name| path.join(name))
    }

    /// `self` under the folder `folder`.
    pub(crate) fn within(&self, folder: &str) -> Option<Self> {
        Self::new(&format!("{folder}/{}", self.0))
    }
}

/// `bytes` up to its last whole line: a line the agent is still writing
/// is left for the next sync.
pub(crate) fn whole_lines(mut bytes: Vec<u8>) -> Vec<u8> {
    let end = bytes.iter().rposition(|&byte| byte == b'\n').map_or(0, |at| at + 1);
    bytes.truncate(end);
    bytes
}

/// An error about a snapshot's content.
pub(crate) fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

/// The files in `dir` and its folders, named within `dir`; none if there
/// is no `dir`. Links are left out: a session's files are its own.
pub(crate) fn read_tree(dir: &Path) -> io::Result<Vec<SavedFile>> {
    let mut files = Vec::new();
    if dir.is_dir() {
        read_into(dir, "", &mut files)?;
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

fn read_into(dir: &Path, prefix: &str, files: &mut Vec<SavedFile>) -> io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else { continue };
        let path = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
        let Some(rel) = RelPath::new(&path) else { continue };
        if kind.is_dir() {
            read_into(&entry.path(), &path, files)?;
        } else if kind.is_file() {
            files.push(SavedFile { path: rel, bytes: std::fs::read(entry.path())? });
        }
    }
    Ok(())
}

/// Writes `bytes` to `path` whole or not at all: into a file beside it
/// first, then put in its place.
pub(crate) fn replace_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path.parent().ok_or_else(|| invalid("a file needs a folder"))?;
    std::fs::create_dir_all(parent)?;
    let temporary = beside(path, "new");
    let written = std::fs::write(&temporary, bytes).and_then(|()| {
        std::fs::File::open(&temporary)?.sync_all()?;
        std::fs::rename(&temporary, path)
    });
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written
}

/// Makes `dir` hold exactly `files`: written into a folder beside it
/// first, which then takes its place. No `dir` where there are no files.
pub(crate) fn replace_dir(dir: &Path, files: &[SavedFile]) -> io::Result<()> {
    let parent = dir.parent().ok_or_else(|| invalid("a folder needs a parent"))?;
    std::fs::create_dir_all(parent)?;
    let new = beside(dir, "new");
    let old = beside(dir, "old");
    let _ = std::fs::remove_dir_all(&new);
    let written = files.iter().try_for_each(|file| {
        let path = file.path.under(&new);
        std::fs::create_dir_all(path.parent().unwrap_or(&new))?;
        std::fs::write(path, &file.bytes)
    });
    if let Err(err) = written {
        let _ = std::fs::remove_dir_all(&new);
        return Err(err);
    }
    let _ = std::fs::remove_dir_all(&old);
    if dir.exists() {
        std::fs::rename(dir, &old)?;
    }
    if !files.is_empty()
        && let Err(err) = std::fs::rename(&new, dir)
    {
        // Back as it was.
        let _ = std::fs::rename(&old, dir);
        return Err(err);
    }
    let _ = std::fs::remove_dir_all(&new);
    let _ = std::fs::remove_dir_all(&old);
    Ok(())
}

/// A path beside `path` for floon's own use while it writes, e.g.
/// `x.jsonl.floon-new`.
fn beside(path: &Path, what: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".floon-{what}"));
    path.with_file_name(name)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn file(path: &str, bytes: &[u8]) -> SavedFile {
        SavedFile { path: RelPath::new(path).unwrap(), bytes: bytes.to_vec() }
    }

    #[test]
    fn only_plain_relative_paths_are_taken() {
        for good in ["a", "a/b.json", ".system_generated/logs/x", "a..b"] {
            assert!(RelPath::new(good).is_some(), "{good}");
        }
        for bad in ["", "/a", "a/", "a//b", "..", "a/../b", "./a", "a\\b", "a\0b"] {
            assert!(RelPath::new(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_tree_is_read_with_its_folders_and_without_links() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("x/y")).unwrap();
        std::fs::write(dir.path().join("a"), "1").unwrap();
        std::fs::write(dir.path().join("x/y/b"), "2").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("/etc/passwd", dir.path().join("link")).unwrap();
        assert_eq!(read_tree(dir.path()).unwrap(), vec![file("a", b"1"), file("x/y/b", b"2")]);
        assert_eq!(read_tree(&dir.path().join("missing")).unwrap(), Vec::new());
    }

    #[test]
    fn a_folder_is_replaced_whole() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("brain");
        std::fs::create_dir_all(target.join("old")).unwrap();
        std::fs::write(target.join("old/stale"), "x").unwrap();
        replace_dir(&target, &[file("a/b", b"new")]).unwrap();
        assert_eq!(read_tree(&target).unwrap(), vec![file("a/b", b"new")]);
        replace_dir(&target, &[]).unwrap();
        assert!(!target.exists());
        let names: Vec<_> = std::fs::read_dir(dir.path()).unwrap().collect();
        assert!(names.is_empty(), "nothing is left beside it");
    }

    #[test]
    fn a_file_is_replaced_whole() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deep/s.jsonl");
        replace_file(&path, b"one").unwrap();
        replace_file(&path, b"two").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn a_folder_of_a_snapshot_is_named_within_it() {
        let snapshot = Snapshot {
            agent: AgentKind::ClaudeCode,
            id: "s".to_owned(),
            files: vec![file("session.jsonl", b"1"), file("files/a/b", b"2"), file("filesx", b"3")],
        };
        assert_eq!(snapshot.folder("files"), vec![file("a/b", b"2")]);
        assert!(snapshot.required("session.jsonl").is_ok());
        assert!(snapshot.required("missing").is_err());
    }
}
