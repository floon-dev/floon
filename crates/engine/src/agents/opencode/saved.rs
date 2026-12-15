//! `OpenCode`'s sessions as files: `session.json`, as its own
//! `opencode session export` writes it and `opencode session import`
//! reads it. floon never writes into its database itself.
//!
//! Its import keeps a session's id but refuses one it has already, so an
//! import deletes the copy on this computer first; that copy was synced
//! before, so nothing is lost if the import then fails. Both run with
//! `--standalone`: on the database of floon's environment, the one floon
//! reads, not through a background service started elsewhere.

use std::{ffi::OsStr, io, path::Path, process::Command, time::Duration};

use protocol::AgentKind;
use rusqlite::OptionalExtension;
use serde_json::Value;

use crate::{
    agents::saved::{RelPath, SavedFile, Snapshot, invalid},
    history::open_database,
};

/// The session's name in a snapshot.
const SESSION: &str = "session.json";

/// How long `OpenCode` may take to export or import a session.
const TIMEOUT: Duration = Duration::from_secs(60);

/// The session `id`, exported by `program`.
pub(super) fn export_with(program: &Path, path: &OsStr, id: &str) -> io::Result<Snapshot> {
    let bytes = run(program, path, &["session", "export", "--standalone", id])?;
    check(&bytes, id)?;
    let file = SavedFile { path: RelPath::new(SESSION).expect("a plain name"), bytes };
    Ok(Snapshot { agent: AgentKind::OpenCode, id: id.to_owned(), files: vec![file] })
}

/// Imports `snapshot` for `folder` with `program`, in place of the copy
/// in `database`, if there is one.
pub(super) fn import_with(
    program: &Path,
    path: &OsStr,
    database: &Path,
    snapshot: &Snapshot,
    folder: &Path,
) -> io::Result<()> {
    let session = snapshot.required(SESSION)?;
    check(&session.bytes, &snapshot.id)?;
    let mut file = tempfile::Builder::new().suffix(".json").tempfile()?;
    io::Write::write_all(&mut file, &session.bytes)?;
    if has(database, &snapshot.id).map_err(io::Error::other)? {
        run(program, path, &["session", "delete", "--standalone", &snapshot.id])?;
    }
    let folder = folder.to_str().ok_or_else(|| invalid("an odd folder name"))?;
    let file = file.path().to_str().ok_or_else(|| invalid("an odd temporary folder"))?;
    let printed =
        run(program, path, &["session", "import", "--standalone", "--directory", folder, file])?;
    // It says when it has the session already, and ends well all the same.
    let printed = String::from_utf8_lossy(&printed);
    if printed.contains(&format!("Imported session: {}", snapshot.id)) {
        Ok(())
    } else {
        Err(io::Error::other(format!("OpenCode did not import the session: {}", printed.trim())))
    }
}

/// Whether `database` has the session `id`.
fn has(database: &Path, id: &str) -> rusqlite::Result<bool> {
    let Some(connection) = open_database(database) else { return Ok(false) };
    connection
        .query_row("SELECT 1 FROM session_v2 WHERE id = ?1", [id], |_| Ok(()))
        .optional()
        .map(|found| found.is_some())
}

/// Whether `bytes` is an export of the session `id`.
fn check(bytes: &[u8], id: &str) -> io::Result<()> {
    let session: Value =
        serde_json::from_slice(bytes).map_err(|err| invalid(format!("not a session: {err}")))?;
    if session["info"]["id"] == id && session["messages"].is_array() {
        Ok(())
    } else {
        Err(invalid("an export of another session"))
    }
}

/// Runs `program` with `args`, with the `PATH` `path`; what it printed,
/// if it succeeded.
fn run(program: &Path, path: &OsStr, args: &[&str]) -> io::Result<Vec<u8>> {
    let mut command = Command::new(program);
    command.args(args).env("PATH", path).env("NO_COLOR", "1");
    let finished = crate::child::run(command, TIMEOUT)?;
    if finished.status.success() {
        return Ok(finished.stdout);
    }
    let stderr = String::from_utf8_lossy(&finished.stderr);
    let said = stderr.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
    Err(io::Error::other(format!("opencode {} failed: {said}", args.join(" "))))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::agents::saved::tests::file;

    const ID: &str = "ses_da3a7fd6dffeJuVT26JJofn4Xd";

    fn session() -> Vec<u8> {
        format!("{{\"info\":{{\"id\":\"{ID}\"}},\"messages\":[]}}").into_bytes()
    }

    /// A stand-in for `opencode` that notes its arguments in `calls`, and
    /// prints what an export or import prints.
    fn program(dir: &Path) -> PathBuf {
        let path = dir.join("opencode");
        let script = format!(
            "#!/bin/sh\necho \"$*\" >> '{calls}'\ncase \"$2\" in\n  export) printf '%s' '{session}' ;;\n  import) echo \"Imported session: {ID}\" ;;\nesac\n",
            calls = dir.join("calls").display(),
            session = String::from_utf8(session()).unwrap(),
        );
        std::fs::write(&path, script).unwrap();
        executable(&path);
        path
    }

    fn executable(path: &Path) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn calls(dir: &Path) -> Vec<String> {
        let calls = std::fs::read_to_string(dir.join("calls")).unwrap_or_default();
        calls.lines().map(|line| line.split(" /").next().unwrap().to_owned()).collect()
    }

    fn database(dir: &Path, ids: &[&str]) -> PathBuf {
        let path = dir.join("opencode.db");
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection.execute("CREATE TABLE session_v2 (id TEXT)", []).unwrap();
        for id in ids {
            connection.execute("INSERT INTO session_v2 VALUES (?1)", [id]).unwrap();
        }
        path
    }

    #[test]
    fn a_session_is_exported_by_opencode_itself() {
        let dir = tempfile::tempdir().unwrap();
        let snapshot = export_with(&program(dir.path()), "/bin".as_ref(), ID).unwrap();
        assert_eq!(snapshot.files, vec![file(SESSION, &session())]);
        assert_eq!(calls(dir.path()), [format!("session export --standalone {ID}")]);
        assert!(export_with(&program(dir.path()), "/bin".as_ref(), "ses_other").is_err());
    }

    #[test]
    fn an_import_deletes_the_copy_here_first() {
        let dir = tempfile::tempdir().unwrap();
        let snapshot = Snapshot {
            agent: AgentKind::OpenCode,
            id: ID.to_owned(),
            files: vec![file(SESSION, &session())],
        };
        let program = program(dir.path());
        let folder = Path::new("/home/a/project");

        import_with(&program, "/bin".as_ref(), &database(dir.path(), &[]), &snapshot, folder)
            .unwrap();
        assert_eq!(calls(dir.path()), ["session import --standalone --directory"]);

        std::fs::remove_file(dir.path().join("calls")).unwrap();
        std::fs::remove_file(dir.path().join("opencode.db")).unwrap();
        import_with(&program, "/bin".as_ref(), &database(dir.path(), &[ID]), &snapshot, folder)
            .unwrap();
        assert_eq!(
            calls(dir.path()),
            [
                format!("session delete --standalone {ID}"),
                "session import --standalone --directory".to_owned()
            ]
        );
    }

    #[test]
    fn an_import_that_opencode_refuses_fails() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("opencode");
        std::fs::write(&program, "#!/bin/sh\necho 'Session already exists'\n").unwrap();
        executable(&program);
        let snapshot = Snapshot {
            agent: AgentKind::OpenCode,
            id: ID.to_owned(),
            files: vec![file(SESSION, &session())],
        };
        let database = database(dir.path(), &[]);
        let err = import_with(&program, "/bin".as_ref(), &database, &snapshot, Path::new("/p"))
            .unwrap_err();
        assert!(err.to_string().contains("Session already exists"), "{err}");
    }
}
