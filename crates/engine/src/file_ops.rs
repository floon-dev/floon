//! Changes to files and folders that file browsers ask for. They run off
//! the engine's task, since a disk may be slow and trashing a big folder
//! takes a while; the folder watcher shows the result, and a failure comes
//! back as [`Event::Error`].

use std::{fs, io, path::Path};

use protocol::{ErrorCode, FileOp};

use crate::{Engine, Route};

impl Engine {
    pub(crate) fn file_op(&self, route: Route, op: FileOp) {
        let outbox = self.clients.outbox().clone();
        tokio::task::spawn_blocking(move || {
            if let Err(message) = apply(&op) {
                outbox.error(route, ErrorCode::CannotChangeFile, message);
            }
        });
    }
}

/// Carries out `op`; says what went wrong if it failed.
fn apply(op: &FileOp) -> Result<(), String> {
    let (doing, path, result) = match op {
        FileOp::CreateFile { path } => ("create", path, create_file(path)),
        FileOp::CreateFolder { path } => ("create", path, create_folder(path)),
        FileOp::Rename { from, to } => ("rename", from, rename(from, to)),
        FileOp::Trash { path } => ("move to the trash", path, trash(path)),
    };
    result.map_err(|err| {
        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
        tracing::warn!(%err, path = %path.display(), "could not {doing}");
        format!("Could not {doing} “{name}”: {err}")
    })
}

/// Whether `path` holds text, for an editor, rather than an image or
/// another binary file, for the app the system chose for it. Like git, a
/// zero byte near the start says binary. What cannot be read counts as
/// text: the editor then says why.
#[must_use]
pub fn is_text(path: &Path) -> bool {
    use io::Read;
    let mut start = Vec::with_capacity(8000);
    match fs::File::open(path).and_then(|file| file.take(8000).read_to_end(&mut start)) {
        Ok(_) => !start.contains(&0),
        Err(_) => true,
    }
}

fn create_file(path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::File::create_new(path).map(drop)
}

fn create_folder(path: &Path) -> io::Result<()> {
    if path.symlink_metadata().is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::create_dir_all(path)
}

/// Renames `from`, never replacing what is at `to` (which
/// [`fs::rename`] would do): where the system can, in one step, so that
/// nothing written to `to` meanwhile is lost either.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    if let Ok(there) = to.symlink_metadata() {
        // Only its name's case changes, on a system that ignores case.
        if !same_entry(&from.symlink_metadata()?, &there) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        return fs::rename(from, to);
    }
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    match rename_exclusive(from, to) {
        Some(result) => result,
        None => fs::rename(from, to),
    }
}

/// Renames without replacing, as one step; `None` where the system or
/// the file system cannot.
#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
fn rename_exclusive(from: &Path, to: &Path) -> Option<io::Result<()>> {
    use rustix::{
        fs::{CWD, RenameFlags, renameat_with},
        io::Errno,
    };
    match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        Ok(()) => Some(Ok(())),
        Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) => None,
        Err(err) => Some(Err(err.into())),
    }
}

#[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
fn rename_exclusive(_: &Path, _: &Path) -> Option<io::Result<()>> {
    None
}

/// Whether two entries are one and the same, e.g. one name in two cases.
#[cfg(unix)]
fn same_entry(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    (a.dev(), a.ino()) == (b.dev(), b.ino())
}

#[cfg(not(unix))]
fn same_entry(_: &fs::Metadata, _: &fs::Metadata) -> bool {
    false
}

/// Moves `path` to the trash. Where there is none (some network or
/// removable disks), it fails rather than deleting for good.
fn trash(path: &Path) -> io::Result<()> {
    trash::delete(path).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_and_renames_without_replacing() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("src/a.rs");
        apply(&FileOp::CreateFile { path: file.clone() }).unwrap();
        assert!(file.is_file());
        let error = apply(&FileOp::CreateFile { path: file.clone() }).unwrap_err();
        assert!(error.starts_with("Could not create “a.rs”"), "{error}");

        let folder = dir.path().join("docs/notes");
        apply(&FileOp::CreateFolder { path: folder.clone() }).unwrap();
        assert!(folder.is_dir());
        assert!(apply(&FileOp::CreateFolder { path: folder.clone() }).is_err());

        let renamed = dir.path().join("src/b.rs");
        apply(&FileOp::Rename { from: file.clone(), to: renamed.clone() }).unwrap();
        assert!(renamed.is_file() && !file.exists());
        // What is there already stays.
        fs::write(&file, "keep").unwrap();
        assert!(apply(&FileOp::Rename { from: renamed.clone(), to: file.clone() }).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "keep");
        assert!(renamed.is_file());
    }

    #[test]
    fn binary_files_are_told_from_text() {
        let dir = tempfile::tempdir().unwrap();
        let text = dir.path().join("notes.md");
        fs::write(&text, "# Notes\nÄpfel\n").unwrap();
        let image = dir.path().join("logo.png");
        fs::write(&image, b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR").unwrap();
        let empty = dir.path().join("empty");
        fs::write(&empty, "").unwrap();
        assert!(is_text(&text));
        assert!(!is_text(&image));
        assert!(is_text(&empty));
        assert!(is_text(&dir.path().join("gone.txt")));
    }
}
