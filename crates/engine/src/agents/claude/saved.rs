//! Claude Code's sessions as files: `session.jsonl`, its record, and
//! `files/…`, the folder of the same name beside it (tool results,
//! subagents, the title it was given).
//!
//! Imported into the folder Claude Code keeps the pane's folder's
//! sessions in, where `claude --resume` finds them. Writing them makes
//! them new to Claude, which deletes sessions untouched for 30 days.

use std::{io, path::Path};

use protocol::AgentKind;

use super::{conversation, sessions_dir};
use crate::agents::saved::{
    RelPath, SavedFile, Snapshot, invalid, read_tree, replace_dir, replace_file, whole_lines,
};

/// The record's name in a snapshot.
const SESSION: &str = "session.jsonl";
/// The folder beside the record.
const FILES: &str = "files";

/// The session `id` in the configuration folder `config`.
pub(super) fn export_in(config: &Path, id: &str) -> io::Result<Snapshot> {
    let record = conversation::find_in(config, id).ok_or_else(|| {
        io::Error::new(io::ErrorKind::NotFound, "Claude Code has no such session")
    })?;
    let bytes = whole_lines(std::fs::read(&record)?);
    let mut files = vec![SavedFile { path: name(SESSION), bytes }];
    for file in read_tree(&record.with_extension(""))? {
        let path = file.path.within(FILES).ok_or_else(|| invalid("an odd file name"))?;
        files.push(SavedFile { path, bytes: file.bytes });
    }
    Ok(Snapshot { agent: AgentKind::ClaudeCode, id: id.to_owned(), files })
}

/// Puts `snapshot` among the sessions of `folder` in `config`.
pub(super) fn import_in(config: &Path, snapshot: &Snapshot, folder: &Path) -> io::Result<()> {
    let dir = sessions_dir(config, folder);
    let record = snapshot.required(SESSION)?;
    // The folder first: Claude Code finds a session by its record.
    replace_dir(&dir.join(&snapshot.id), &snapshot.folder(FILES))?;
    replace_file(&dir.join(format!("{}.jsonl", snapshot.id)), &record.bytes)
}

fn name(path: &str) -> RelPath {
    RelPath::new(path).expect("a plain name")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::saved::tests::file;

    #[test]
    fn a_session_moves_to_another_folder_with_its_files() {
        let from = tempfile::tempdir().unwrap();
        let dir = sessions_dir(from.path(), Path::new("/home/a/project"));
        std::fs::create_dir_all(dir.join("s1/tool-results")).unwrap();
        std::fs::write(dir.join("s1.jsonl"), "{\"a\":1}\n{\"b\":").unwrap();
        std::fs::write(dir.join("s1/tool-results/t.txt"), "out").unwrap();
        std::fs::write(dir.join("other.jsonl"), "{}\n").unwrap();

        let snapshot = export_in(from.path(), "s1").unwrap();
        assert_eq!(
            snapshot.files,
            vec![file("session.jsonl", b"{\"a\":1}\n"), file("files/tool-results/t.txt", b"out")]
        );

        let to = tempfile::tempdir().unwrap();
        let folder = Path::new("/Users/b/code/project");
        import_in(to.path(), &snapshot, folder).unwrap();
        let dir = sessions_dir(to.path(), folder);
        assert_eq!(std::fs::read(dir.join("s1.jsonl")).unwrap(), b"{\"a\":1}\n");
        assert_eq!(std::fs::read(dir.join("s1/tool-results/t.txt")).unwrap(), b"out");
        assert_eq!(export_in(to.path(), "s1").unwrap(), snapshot);
    }

    #[test]
    fn an_import_replaces_the_earlier_copy() {
        let config = tempfile::tempdir().unwrap();
        let folder = Path::new("/p");
        let snapshot = |files| Snapshot { agent: AgentKind::ClaudeCode, id: "s".to_owned(), files };
        import_in(
            config.path(),
            &snapshot(vec![file(SESSION, b"1\n"), file("files/x", b"x")]),
            folder,
        )
        .unwrap();
        import_in(config.path(), &snapshot(vec![file(SESSION, b"1\n2\n")]), folder).unwrap();
        assert_eq!(
            export_in(config.path(), "s").unwrap(),
            snapshot(vec![file(SESSION, b"1\n2\n")])
        );
    }

    #[test]
    fn a_snapshot_without_its_record_is_refused() {
        let config = tempfile::tempdir().unwrap();
        let snapshot =
            Snapshot { agent: AgentKind::ClaudeCode, id: "s".to_owned(), files: Vec::new() };
        assert!(import_in(config.path(), &snapshot, Path::new("/p")).is_err());
        assert!(export_in(config.path(), "missing").is_err());
    }
}
