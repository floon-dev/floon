//! Antigravity CLI's conversations as files: `conversation.db`, the
//! conversation's own database, and `brain/…`, its folder in `brain`.
//! The shared list of conversations is left alone: Antigravity adds a
//! conversation to it itself when it continues one.
//!
//! The database runs in WAL mode: what was written last may still be in
//! its `-wal` file. It is exported with `VACUUM INTO`, a whole copy as of
//! one moment, and imported without the old `-wal` and `-shm` files,
//! which belong to the copy it replaces.

use std::{io, path::Path};

use protocol::AgentKind;
use rusqlite::{Connection, OpenFlags};

use crate::agents::saved::{
    RelPath, SavedFile, Snapshot, invalid, read_tree, replace_dir, replace_file,
};

/// The database's name in a snapshot.
const DATABASE: &str = "conversation.db";
/// The conversation's folder in `brain`.
const BRAIN: &str = "brain";

/// The conversation `id` in Antigravity's folder `home`.
pub(super) fn export_in(home: &Path, id: &str) -> io::Result<Snapshot> {
    let database = home.join("conversations").join(format!("{id}.db"));
    if !database.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "Antigravity has no such conversation",
        ));
    }
    let mut files = vec![SavedFile { path: name(DATABASE), bytes: copy(&database)? }];
    for file in read_tree(&home.join(BRAIN).join(id))? {
        let path = file.path.within(BRAIN).ok_or_else(|| invalid("an odd file name"))?;
        files.push(SavedFile { path, bytes: file.bytes });
    }
    Ok(Snapshot { agent: AgentKind::Antigravity, id: id.to_owned(), files })
}

/// Puts `snapshot` in Antigravity's folder `home`.
pub(super) fn import_in(home: &Path, snapshot: &Snapshot) -> io::Result<()> {
    let database = snapshot.required(DATABASE)?;
    if !database.bytes.starts_with(b"SQLite format 3\0") {
        return Err(invalid("the conversation's database is not one"));
    }
    replace_dir(&home.join(BRAIN).join(&snapshot.id), &snapshot.folder(BRAIN))?;
    let path = home.join("conversations").join(format!("{}.db", snapshot.id));
    for side in ["-wal", "-shm"] {
        let mut name = path.clone().into_os_string();
        name.push(side);
        match std::fs::remove_file(name) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
            _ => {}
        }
    }
    replace_file(&path, &database.bytes)
}

/// The database at `path`, whole, as of now; read only.
fn copy(path: &Path) -> io::Result<Vec<u8>> {
    let dir = tempfile::tempdir()?;
    let copy = dir.path().join(DATABASE);
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = Connection::open_with_flags(path, flags).map_err(io::Error::other)?;
    connection.busy_timeout(std::time::Duration::from_secs(5)).map_err(io::Error::other)?;
    let target = copy.to_str().ok_or_else(|| invalid("an odd temporary folder"))?;
    connection.execute("VACUUM INTO ?1", [target]).map_err(io::Error::other)?;
    std::fs::read(copy)
}

fn name(path: &str) -> RelPath {
    RelPath::new(path).expect("a plain name")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::saved::tests::file;

    const ID: &str = "d9e9b7b1-e489-4a68-9587-809a3811dfaa";

    /// A conversation's database in WAL mode, its last step still in the
    /// `-wal` file while the connection is open.
    fn database(home: &Path, steps: i64) -> Connection {
        let dir = home.join("conversations");
        std::fs::create_dir_all(&dir).unwrap();
        let connection = Connection::open(dir.join(format!("{ID}.db"))).unwrap();
        connection.pragma_update(None, "journal_mode", "wal").unwrap();
        connection.execute("CREATE TABLE IF NOT EXISTS steps (n INTEGER)", []).unwrap();
        for n in 0..steps {
            connection.execute("INSERT INTO steps VALUES (?1)", [n]).unwrap();
        }
        connection
    }

    fn steps(path: &Path) -> i64 {
        let connection = Connection::open(path).unwrap();
        connection.query_row("SELECT count(*) FROM steps", [], |row| row.get(0)).unwrap()
    }

    #[test]
    fn a_conversation_moves_with_what_is_still_in_its_wal() {
        let from = tempfile::tempdir().unwrap();
        let _open = database(from.path(), 3);
        let brain = from.path().join("brain").join(ID).join(".system_generated/logs");
        std::fs::create_dir_all(&brain).unwrap();
        std::fs::write(brain.join("transcript.jsonl"), "{}\n").unwrap();

        let snapshot = export_in(from.path(), ID).unwrap();
        assert_eq!(
            snapshot.files[1],
            file("brain/.system_generated/logs/transcript.jsonl", b"{}\n")
        );

        // An older copy here, left with a `-wal` of its own.
        let older = tempfile::tempdir().unwrap();
        let _open = database(older.path(), 1);
        let to = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(to.path().join("conversations")).unwrap();
        for side in ["", "-wal", "-shm"] {
            let name = format!("{ID}.db{side}");
            let from = older.path().join("conversations").join(&name);
            std::fs::copy(from, to.path().join("conversations").join(&name)).unwrap();
        }
        import_in(to.path(), &snapshot).unwrap();
        let path = to.path().join("conversations").join(format!("{ID}.db"));
        assert_eq!(steps(&path), 3);
        assert!(
            to.path()
                .join("brain")
                .join(ID)
                .join(".system_generated/logs/transcript.jsonl")
                .is_file()
        );
    }

    #[test]
    fn what_is_not_a_database_is_refused() {
        let home = tempfile::tempdir().unwrap();
        let snapshot = Snapshot {
            agent: AgentKind::Antigravity,
            id: ID.to_owned(),
            files: vec![file(DATABASE, b"not a database")],
        };
        assert!(import_in(home.path(), &snapshot).is_err());
        assert!(export_in(home.path(), ID).is_err());
    }
}
