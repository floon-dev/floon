//! Codex's sessions as files: the rollout, under its own name,
//! `rollout-<started>-<id>.jsonl`.
//!
//! Imported in place of the session's rollout on this computer, else
//! into the folder of the day it started, `sessions/<y>/<m>/<d>`. Codex
//! finds it there by its id and indexes it itself when it continues it.

use std::{
    io,
    path::{Path, PathBuf},
};

use protocol::AgentKind;

use super::{database, rollout};
use crate::agents::saved::{RelPath, SavedFile, Snapshot, invalid, replace_file, whole_lines};

/// The session `id` in Codex's folder `home`.
pub(super) fn export_in(home: &Path, id: &str) -> io::Result<Snapshot> {
    let path = find(home, id)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Codex has no such session"))?;
    let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    let name = RelPath::new(name).filter(|_| started(name, id).is_some());
    let name = name.ok_or_else(|| invalid("an odd name for a rollout"))?;
    let bytes = whole_lines(std::fs::read(&path)?);
    Ok(Snapshot {
        agent: AgentKind::Codex,
        id: id.to_owned(),
        files: vec![SavedFile { path: name, bytes }],
    })
}

/// Puts `snapshot` in Codex's folder `home`.
pub(super) fn import_in(home: &Path, snapshot: &Snapshot) -> io::Result<()> {
    let [file] = snapshot.files.as_slice() else {
        return Err(invalid("a Codex session is one rollout"));
    };
    let name = file.path.as_str();
    let [year, month, day] =
        started(name, &snapshot.id).ok_or_else(|| invalid("an odd name for a rollout"))?;
    let path = find(home, &snapshot.id)
        .unwrap_or_else(|| home.join("sessions").join(year).join(month).join(day).join(name));
    replace_file(&path, &file.bytes)
}

/// The rollout of the session `id`: where Codex's database says, else
/// found by its name.
fn find(home: &Path, id: &str) -> Option<PathBuf> {
    let indexed = database(home).and_then(|database| rollout(&database, id).ok().flatten());
    indexed.filter(|path| path.is_file()).or_else(|| search(home, id))
}

/// The rollout of the session `id` among `sessions/<y>/<m>/<d>`.
fn search(home: &Path, id: &str) -> Option<PathBuf> {
    let suffix = format!("-{id}.jsonl");
    let children = |dir: &Path| -> Vec<PathBuf> {
        let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect();
        // The newest first: a session is mostly continued soon.
        paths.sort_unstable_by(|a, b| b.cmp(a));
        paths
    };
    for year in children(&home.join("sessions")) {
        for month in children(&year) {
            for day in children(&month) {
                let found = children(&day).into_iter().find(|path| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with("rollout-") && name.ends_with(&suffix))
                });
                if found.is_some() {
                    return found;
                }
            }
        }
    }
    None
}

/// The day a rollout named `name` of the session `id` started, as the
/// folders Codex keeps it in: `rollout-2026-12-05T21-51-44-<id>.jsonl`
/// is in `2026/12/05`.
fn started<'a>(name: &'a str, id: &str) -> Option<[&'a str; 3]> {
    let rest = name.strip_prefix("rollout-")?.strip_suffix(".jsonl")?.strip_suffix(id)?;
    let date = rest.get(..10)?;
    let [year, month, day] = [date.get(..4)?, date.get(5..7)?, date.get(8..10)?];
    let digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
    let dashes = date.as_bytes()[4] == b'-' && date.as_bytes()[7] == b'-';
    (dashes && [year, month, day].into_iter().all(digits) && rest.get(10..11) == Some("T"))
        .then_some([year, month, day])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::saved::tests::file;

    const ID: &str = "01a247fa-2023-7792-8e96-119a4a051dc1";

    fn name() -> String {
        format!("rollout-2026-12-05T21-51-44-{ID}.jsonl")
    }

    #[test]
    fn a_rollout_names_the_day_it_started() {
        assert_eq!(started(&name(), ID), Some(["2026", "12", "05"]));
        assert_eq!(started(&name(), "other"), None);
        assert_eq!(started(&format!("rollout-2026-1x-05T21-51-44-{ID}.jsonl"), ID), None);
        assert_eq!(started(&format!("x-2026-12-05T21-51-44-{ID}.jsonl"), ID), None);
        assert_eq!(started(&format!("rollout-{ID}.jsonl"), ID), None);
    }

    #[test]
    fn a_session_goes_to_the_day_it_started_and_is_found_again() {
        let from = tempfile::tempdir().unwrap();
        let day = from.path().join("sessions/2026/12/05");
        std::fs::create_dir_all(&day).unwrap();
        std::fs::write(day.join(name()), "{\"a\":1}\n{\"b\"").unwrap();
        let snapshot = export_in(from.path(), ID).unwrap();
        assert_eq!(snapshot.files, vec![file(&name(), b"{\"a\":1}\n")]);

        let to = tempfile::tempdir().unwrap();
        import_in(to.path(), &snapshot).unwrap();
        assert!(to.path().join("sessions/2026/12/05").join(name()).is_file());
        assert_eq!(export_in(to.path(), ID).unwrap(), snapshot);
    }

    #[test]
    fn an_import_replaces_the_rollout_where_it_is() {
        let home = tempfile::tempdir().unwrap();
        // Moved by hand to another day: it stays there.
        let day = home.path().join("sessions/2026/12/07");
        std::fs::create_dir_all(&day).unwrap();
        std::fs::write(day.join(name()), "1\n").unwrap();
        let snapshot = Snapshot {
            agent: AgentKind::Codex,
            id: ID.to_owned(),
            files: vec![file(&name(), b"1\n2\n")],
        };
        import_in(home.path(), &snapshot).unwrap();
        assert_eq!(std::fs::read(day.join(name())).unwrap(), b"1\n2\n");
        assert!(!home.path().join("sessions/2026/12/05").exists());
    }

    #[test]
    fn a_rollout_of_another_session_is_refused() {
        let home = tempfile::tempdir().unwrap();
        let snapshot = Snapshot {
            agent: AgentKind::Codex,
            id: "other".to_owned(),
            files: vec![file(&name(), b"1\n")],
        };
        assert!(import_in(home.path(), &snapshot).is_err());
        let two = Snapshot {
            agent: AgentKind::Codex,
            id: ID.to_owned(),
            files: vec![file(&name(), b"1\n"), file("x", b"")],
        };
        assert!(import_in(home.path(), &two).is_err());
    }
}
