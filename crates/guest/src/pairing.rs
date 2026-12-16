//! This computer pairing with floon on another of the person's
//! computers, through the link that floon shows: like a phone, it
//! becomes one of that floon's devices, and is given the sync key.
//!
//! The floons paired with are kept, with their keys, so that this one
//! can reach them again ([`To::Back`](crate::To)): working in their
//! sessions from here will. Where the sync key is kept is the sync's
//! business, not the guest's: it is handed over ([`KeepSyncKey`]).

use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use relay::wire::Key;
use serde::{Deserialize, Serialize};

/// Where pairing this computer with another floon is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pairing {
    Connecting,
    /// The other floon's owner is asked; the code both screens show.
    Asking {
        code: String,
    },
    /// Paired with the floon of the computer named: its sessions sync
    /// here.
    Paired {
        floon: String,
    },
    /// It did not work: why.
    Failed(String),
}

/// Keeps the sync key a pairing gave, where this computer's sync reads
/// it.
#[derive(Clone)]
pub struct KeepSyncKey(Arc<Keep>);

/// What keeps a sync key.
type Keep = dyn Fn(&sync::Identity) -> io::Result<()> + Send + Sync;

impl KeepSyncKey {
    pub fn new(keep: impl Fn(&sync::Identity) -> io::Result<()> + Send + Sync + 'static) -> Self {
        Self(Arc::new(keep))
    }

    fn keep(&self, identity: &sync::Identity) -> io::Result<()> {
        (self.0)(identity)
    }
}

impl std::fmt::Debug for KeepSyncKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("KeepSyncKey")
    }
}

/// A floon on another of the person's computers, paired with: this
/// computer is one of its devices.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairedFloon {
    /// The relay it is reached through.
    pub relay: String,
    /// Its key, as text.
    pub key: String,
    /// What it calls itself: its computer's name.
    pub name: String,
}

impl PairedFloon {
    /// Its key, if what was kept is one.
    #[must_use]
    pub fn key(&self) -> Option<Key> {
        Key::from_text(&self.key)
    }
}

/// The floons paired with, kept in a file.
#[derive(Debug)]
pub(crate) struct PairedFloons {
    path: PathBuf,
    floons: Vec<PairedFloon>,
}

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    #[serde(default)]
    floons: Vec<PairedFloon>,
}

impl PairedFloons {
    /// What is kept at `path`; nothing yet if there is no file.
    pub(crate) fn load(path: &Path) -> io::Result<Self> {
        let kept: Kept = match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?,
            Err(err) if err.kind() == io::ErrorKind::NotFound => Kept::default(),
            Err(err) => return Err(err),
        };
        Ok(Self { path: path.to_owned(), floons: kept.floons })
    }

    #[cfg(test)]
    fn floons(&self) -> &[PairedFloon] {
        &self.floons
    }

    /// Keeps `floon`, in place of what was kept of it before.
    pub(crate) fn add(&mut self, floon: PairedFloon) -> io::Result<()> {
        self.floons.retain(|kept| kept.key != floon.key);
        self.floons.push(floon);
        let kept = Kept { floons: self.floons.clone() };
        let json = serde_json::to_vec_pretty(&kept)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        store::write_atomic(&self.path, &json)
    }
}

/// A pairing under way.
#[derive(Debug)]
struct UnderWay {
    number: u64,
    relay: String,
    task: tokio::task::AbortHandle,
}

/// The pairing under way, or how the last one ended.
#[derive(Debug, Default)]
pub(crate) struct PairingState {
    shown: Option<Pairing>,
    under_way: Option<UnderWay>,
}

impl PairingState {
    /// Where it is, for the interface.
    pub(crate) fn shown(&self) -> Option<&Pairing> {
        self.shown.as_ref()
    }

    /// The relay of the pairing under way: kept connected meanwhile.
    pub(crate) fn relay(&self) -> Option<&str> {
        self.under_way.as_ref().map(|under_way| under_way.relay.as_str())
    }

    /// Pairing `number` started, through `relay`, as `task`.
    pub(crate) fn start(&mut self, number: u64, relay: String, task: tokio::task::AbortHandle) {
        self.close();
        self.under_way = Some(UnderWay { number, relay, task });
        self.shown = Some(Pairing::Connecting);
    }

    /// Stops the pairing under way, or forgets how it ended; whether one
    /// was under way.
    pub(crate) fn close(&mut self) -> bool {
        self.shown = None;
        let under_way = self.under_way.take();
        if let Some(under_way) = &under_way {
            under_way.task.abort();
        }
        under_way.is_some()
    }

    /// Pairing `number`, if still under way, is asked, with this code.
    pub(crate) fn asking(&mut self, number: u64, code: String) {
        if self.is_under_way(number) {
            self.shown = Some(Pairing::Asking { code });
        }
    }

    /// Pairing `number` ended: the relay it went through, if it was the
    /// one under way.
    pub(crate) fn ended(&mut self, number: u64) -> Option<String> {
        if !self.is_under_way(number) {
            return None;
        }
        self.under_way.take().map(|under_way| under_way.relay)
    }

    /// Shows how it went.
    pub(crate) fn show(&mut self, pairing: Pairing) {
        self.shown = Some(pairing);
    }

    fn is_under_way(&self, number: u64) -> bool {
        self.under_way.as_ref().is_some_and(|under_way| under_way.number == number)
    }
}

/// Keeps what a pairing gave: the sync key, through `keep`, and the
/// floon paired with, among `floons`. How it went, to show.
pub(crate) fn keep(
    paired: &crate::Paired,
    relay: String,
    keep: &KeepSyncKey,
    floons: &mut PairedFloons,
) -> Pairing {
    if let Err(err) = keep.keep(&paired.identity) {
        return Pairing::Failed(format!("Could not keep the sync key: {err}"));
    }
    let floon = PairedFloon { relay, key: paired.floon.to_text(), name: paired.name.clone() };
    if let Err(err) = floons.add(floon) {
        tracing::warn!(%err, "could not keep the floon paired with");
    }
    Pairing::Paired { floon: paired.name.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floons_paired_with_are_kept_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("paired.json");
        let mut floons = PairedFloons::load(&path).unwrap();
        let floon = |name: &str| PairedFloon {
            relay: "wss://relay".into(),
            key: "k1".into(),
            name: name.into(),
        };
        floons.add(floon("laptop")).unwrap();
        floons.add(floon("laptop, renamed")).unwrap();
        let read = PairedFloons::load(&path).unwrap();
        assert_eq!(read.floons(), [floon("laptop, renamed")]);
    }
}
