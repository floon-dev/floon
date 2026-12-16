//! What this computer syncs: for each session, its version, how far the
//! remote has it, and whether it is on. One file in floon's data folder,
//! shared by the floons of this computer, so it is changed under a lock.

use std::{io, path::PathBuf};

use model::AgentKind;
use serde::{Deserialize, Serialize};

use crate::file_lock::FileLock;

/// A session this computer syncs, or synced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Synced {
    pub agent: AgentKind,
    /// The agent's id of the session.
    pub agent_session: String,
    /// The session's sync id.
    pub session: String,
    /// This computer's version of it.
    pub version: String,
    /// Where it started, for a version that split from another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<sync::Point>,
    /// The remote it goes to.
    pub remote: String,
    /// Its latest commit the remote has, as far as this computer knows.
    pub base: Option<String>,
    /// Its syncs so far.
    pub turns: u32,
    /// Whether it syncs after each turn.
    pub on: bool,
    /// Why its last sync failed, until one works.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// Its code was not on a remote at its last sync.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub code_not_pushed: bool,
}

impl Synced {
    /// Its ref, for `person`.
    pub(crate) fn reference(&self, person: &str) -> String {
        reference(person, &self.session, &self.version)
    }

    pub(crate) fn is(&self, agent: AgentKind, agent_session: &str) -> bool {
        self.agent == agent && self.agent_session == agent_session
    }
}

/// The ref of `version` of `session`, of `person`.
pub(crate) fn reference(person: &str, session: &str, version: &str) -> String {
    format!("refs/floon/me/{person}/{session}/{version}")
}

/// The file of what this computer syncs.
#[derive(Debug, Clone)]
pub(crate) struct Records {
    path: PathBuf,
}

#[derive(Default, Serialize, Deserialize)]
struct Written {
    sessions: Vec<Synced>,
}

impl Records {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// The sessions as written. Written whole, by a rename, they are read
    /// without the lock.
    pub(crate) fn load(&self) -> io::Result<Vec<Synced>> {
        self.read()
    }

    /// Changes them with `change`, as one step no other floon of this
    /// computer comes between; what `change` gives.
    pub(crate) fn update<T>(&self, change: impl FnOnce(&mut Vec<Synced>) -> T) -> io::Result<T> {
        let _lock = self.lock()?;
        let mut sessions = self.read()?;
        let before = sessions.clone();
        let given = change(&mut sessions);
        if sessions != before {
            let json = serde_json::to_vec_pretty(&Written { sessions })
                .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
            store::write_atomic(&self.path, &json)?;
        }
        Ok(given)
    }

    fn read(&self) -> io::Result<Vec<Synced>> {
        match std::fs::read(&self.path) {
            Ok(bytes) => serde_json::from_slice::<Written>(&bytes)
                .map(|written| written.sessions)
                .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err)),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(err) => Err(err),
        }
    }

    fn lock(&self) -> io::Result<FileLock> {
        FileLock::take(&self.path.with_extension("lock"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synced(id: &str) -> Synced {
        Synced {
            agent: AgentKind::Codex,
            agent_session: id.into(),
            session: sync::new_id(),
            version: sync::new_id(),
            from: None,
            remote: "/r".into(),
            base: None,
            turns: 0,
            on: true,
            problem: None,
            code_not_pushed: false,
        }
    }

    #[test]
    fn records_are_kept_and_changed_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let records = Records::new(dir.path().join("sync/sessions.json"));
        assert_eq!(records.load().unwrap(), []);
        records.update(|sessions| sessions.push(synced("a"))).unwrap();
        records.update(|sessions| sessions.push(synced("b"))).unwrap();
        records.update(|sessions| sessions[0].turns = 3).unwrap();
        let read = Records::new(dir.path().join("sync/sessions.json")).load().unwrap();
        assert_eq!(read.len(), 2);
        assert_eq!((read[0].agent_session.as_str(), read[0].turns), ("a", 3));
    }
}
