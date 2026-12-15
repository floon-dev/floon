//! What a version is: whose, from where, how far, and the code it was
//! on. Sealed into each sync's commit message, so that listing versions
//! needs only commits.

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};

use crate::{Error, FORMAT, Kind, Sealing};

/// Characters of a version's message at most: a version is small.
const MOST_MESSAGE: usize = 64 << 10;

/// One line of a session, of one person, at one sync.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    /// The format it was written in.
    pub format: u32,
    /// The version's id.
    pub id: String,
    /// The session's sync id, the same in all its versions.
    pub session: String,
    /// Whose it is.
    pub person: String,
    /// The computer that synced it last: its id, and its name.
    pub computer: String,
    pub computer_name: String,
    /// Where it started, in another version; `None` for a first one.
    pub from: Option<Point>,
    /// The agent, as floon names it, e.g. `claude`, and its id of the
    /// session.
    pub agent: String,
    pub agent_session: String,
    pub title: Option<String>,
    /// The code at this sync: the branch and its commit, and whether the
    /// commit was on the remote.
    pub branch: Option<String>,
    pub commit: Option<String>,
    pub pushed: bool,
    /// Syncs of it so far, its first included.
    pub turns: u32,
    /// When it synced, in seconds since 1970.
    pub at: u64,
}

/// Only a document's format: read first, so a newer one is told as such.
#[derive(Deserialize)]
struct Format {
    format: u32,
}

/// A point of a version: after its `turn`th sync.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Point {
    pub version: String,
    pub turn: u32,
}

impl Version {
    /// It as a commit message, sealed for `place`, its ref.
    #[must_use]
    pub fn seal(&self, sealing: &Sealing, place: &str) -> String {
        let json = serde_json::to_vec(self).expect("a version is JSON");
        STANDARD.encode(sealing.seal_document(Kind::Version, place, &json))
    }

    /// The version a commit `message` holds, kept at `place`.
    pub fn open(message: &str, sealing: &Sealing, place: &str) -> Result<Self, Error> {
        let malformed = || Error::Malformed("the version".into());
        let message = message.trim();
        if message.len() > MOST_MESSAGE {
            return Err(malformed());
        }
        let sealed = STANDARD.decode(message).map_err(|_| malformed())?;
        let json = sealing.open_document(Kind::Version, place, &sealed)?;
        let format: Format = serde_json::from_slice(&json).map_err(|_| malformed())?;
        if format.format > FORMAT {
            return Err(Error::Format(format.format));
        }
        let version: Self = serde_json::from_slice(&json).map_err(|_| malformed())?;
        let plain = crate::is_id(&version.id)
            && crate::is_id(&version.session)
            && crate::is_id(&version.person)
            && version.from.as_ref().is_none_or(|from| crate::is_id(&from.version));
        if plain { Ok(version) } else { Err(malformed()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SyncKey, new_id};

    fn version() -> Version {
        Version {
            format: FORMAT,
            id: new_id(),
            session: new_id(),
            person: new_id(),
            computer: new_id(),
            computer_name: "laptop".into(),
            from: None,
            agent: "claude".into(),
            agent_session: "4f1c".into(),
            title: Some("Fix the login".into()),
            branch: Some("main".into()),
            commit: Some("a".repeat(40)),
            pushed: true,
            turns: 3,
            at: 1_800_000_000,
        }
    }

    #[test]
    fn a_version_opens_where_it_was_sealed_only() {
        let sealing = Sealing::private(&SyncKey::generate());
        let version = version();
        let message = version.seal(&sealing, "refs/floon/me/a");
        assert!(!message.contains("Fix the login"));
        assert_eq!(Version::open(&message, &sealing, "refs/floon/me/a").unwrap(), version);
        assert!(Version::open(&message, &sealing, "refs/floon/me/b").is_err());
        let other = Sealing::private(&SyncKey::generate());
        assert!(Version::open(&message, &other, "refs/floon/me/a").is_err());
        assert!(Version::open("nonsense", &sealing, "refs/floon/me/a").is_err());
    }

    #[test]
    fn a_newer_format_is_told() {
        let sealing = Sealing::private(&SyncKey::generate());
        let newer = Version { format: FORMAT + 1, ..version() };
        let message = newer.seal(&sealing, "r");
        assert!(matches!(Version::open(&message, &sealing, "r"), Err(Error::Format(_))));
    }
}
