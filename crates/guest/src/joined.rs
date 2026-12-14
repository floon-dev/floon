//! What the guest keeps of the floons it joined: where each is, what it
//! is called and the sessions left while it was away, and the name the
//! guest goes by, in `joined.json`.

use std::path::{Path, PathBuf};

use model::PaneId;
use relay::wire::Key;
use serde::{Deserialize, Serialize};

/// A floon the guest joined.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinedFloon {
    /// The relay it is reached through.
    pub relay: String,
    /// Its key, as text.
    pub key: String,
    /// What it calls itself: its computer's name.
    pub name: String,
    /// The sessions the guest left while it was away: its floon is told
    /// once it is back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub leaving: Vec<PaneId>,
}

impl JoinedFloon {
    /// Its key, if what was kept is one.
    #[must_use]
    pub fn key(&self) -> Option<Key> {
        Key::from_text(&self.key)
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Kept {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    me: Option<String>,
    #[serde(default)]
    floons: Vec<JoinedFloon>,
}

/// The floons joined, kept in a file.
#[derive(Debug)]
pub struct Joined {
    path: PathBuf,
    kept: Kept,
}

impl Joined {
    /// What is kept at `path`; nothing yet if there is no file.
    pub fn load(path: &Path) -> std::io::Result<Self> {
        let kept = match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Kept::default(),
            Err(err) => return Err(err),
        };
        Ok(Self { path: path.to_owned(), kept })
    }

    #[must_use]
    pub fn floons(&self) -> &[JoinedFloon] {
        &self.kept.floons
    }

    /// The name the guest goes by, as they gave it last.
    #[must_use]
    pub fn me(&self) -> Option<&str> {
        self.kept.me.as_deref()
    }

    pub fn set_me(&mut self, name: &str) -> std::io::Result<()> {
        self.kept.me = Some(name.to_owned());
        self.save()
    }

    /// Keeps `floon`, in place of what was kept of it but the sessions
    /// still to leave.
    pub fn add(&mut self, mut floon: JoinedFloon) -> std::io::Result<()> {
        if let Some(index) = self.kept.floons.iter().position(|known| known.key == floon.key) {
            let known = self.kept.floons.remove(index);
            floon.leaving = known.leaving;
        }
        self.kept.floons.push(floon);
        self.save()
    }

    /// The sessions of `key` left while it was away.
    #[must_use]
    pub fn leaving(&self, key: Key) -> &[PaneId] {
        let key = key.to_text();
        self.kept.floons.iter().find(|known| known.key == key).map_or(&[], |known| &known.leaving)
    }

    /// Keeps that the guest left `key`'s `pane`, or, `left` false, that
    /// its floon knows.
    pub fn set_leaving(&mut self, key: Key, pane: PaneId, left: bool) -> std::io::Result<()> {
        let key = key.to_text();
        let Some(known) = self.kept.floons.iter_mut().find(|known| known.key == key) else {
            return Ok(());
        };
        let had = known.leaving.contains(&pane);
        if had == left {
            return Ok(());
        }
        if left {
            known.leaving.push(pane);
        } else {
            known.leaving.retain(|each| *each != pane);
        }
        self.save()
    }

    pub fn remove(&mut self, key: Key) -> std::io::Result<()> {
        let key = key.to_text();
        self.kept.floons.retain(|known| known.key != key);
        self.save()
    }

    fn save(&self) -> std::io::Result<()> {
        let json = serde_json::to_vec_pretty(&self.kept).expect("joined floons serialize");
        store::write_atomic(&self.path, &json)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joined_floons_are_kept_and_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("joined.json");
        let mut joined = Joined::load(&path).unwrap();
        assert_eq!(joined.floons(), []);
        let floon = JoinedFloon {
            relay: "wss://relay.example".into(),
            key: Key([4; 32]).to_text(),
            name: "jo-laptop".into(),
            leaving: Vec::new(),
        };
        joined.add(floon.clone()).unwrap();
        joined.set_me("Ana").unwrap();
        let mut joined = Joined::load(&path).unwrap();
        assert_eq!(joined.floons(), std::slice::from_ref(&floon));
        assert_eq!(joined.me(), Some("Ana"));
        assert_eq!(joined.floons()[0].key(), Some(Key([4; 32])));
        let pane = PaneId::new();
        joined.set_leaving(Key([4; 32]), pane, true).unwrap();
        // Joined again, the sessions still to leave are kept.
        joined.add(floon.clone()).unwrap();
        let mut joined = Joined::load(&path).unwrap();
        assert_eq!(joined.leaving(Key([4; 32])), [pane]);
        joined.set_leaving(Key([4; 32]), pane, false).unwrap();
        assert_eq!(joined.leaving(Key([4; 32])), []);
        joined.remove(Key([4; 32])).unwrap();
        assert_eq!(Joined::load(&path).unwrap().floons(), []);
    }
}
