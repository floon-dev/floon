//! The daily background check for new releases.
//!
//! Its result is stored so the next start can show it immediately, without
//! waiting for the network.

use std::{
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use semver::Version;
use serde::{Deserialize, Serialize};

use crate::{current_version, install, latest, managed};

/// Time between two checks.
const INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

/// What a check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    /// A newer release exists and can be installed.
    Available(Version),
}

/// What the last check found, kept between starts.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Record {
    /// Seconds since the Unix epoch.
    checked_at: u64,
    latest: Option<Version>,
}

/// Runs and remembers update checks.
#[derive(Debug, Clone)]
pub struct Checker {
    path: PathBuf,
}

impl Checker {
    #[must_use]
    pub fn new(state_dir: &std::path::Path) -> Self {
        Self { path: state_dir.join("update.json") }
    }

    /// What the last check found that is still relevant; never touches the network.
    #[must_use]
    pub fn last(&self) -> Option<Check> {
        let latest = self.load().latest?;
        (latest > current_version()).then_some(Check::Available(latest))
    }

    /// Checks in a background thread when the last check is older than a day.
    /// With `auto_install`, a newer release is installed and used from the next start.
    #[must_use = "the check runs detached when the handle is dropped"]
    pub fn spawn_if_due(self, auto_install: bool) -> Option<std::thread::JoinHandle<()>> {
        let elapsed = now().saturating_sub(self.load().checked_at);
        if elapsed < INTERVAL.as_secs() {
            return None;
        }
        let thread = std::thread::Builder::new().name("update-check".into()).spawn(move || {
            if let Err(err) = self.run(auto_install) {
                tracing::info!(%err, "update check failed");
            }
        });
        thread.inspect_err(|err| tracing::warn!(%err, "update check not started")).ok()
    }

    fn run(&self, auto_install: bool) -> crate::Result<()> {
        // Recorded first, so a failing check (e.g. offline) is retried a day later,
        // not on every start.
        let previous = self.load().latest;
        self.save(&Record { checked_at: now(), latest: previous })?;
        let release = latest()?;
        self.save(&Record { checked_at: now(), latest: Some(release.version.clone()) })?;
        if release.is_newer() && auto_install && managed().is_ok() {
            install(&release)?;
        }
        Ok(())
    }

    fn load(&self) -> Record {
        std::fs::read(&self.path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    fn save(&self, record: &Record) -> std::io::Result<()> {
        let json = serde_json::to_vec_pretty(record).map_err(std::io::Error::other)?;
        store::write_atomic(&self.path, &json)
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_newer_releases_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        let checker = Checker::new(dir.path());
        assert_eq!(checker.last(), None);

        let newer = Version::new(999, 0, 0);
        checker.save(&Record { checked_at: now(), latest: Some(newer.clone()) }).unwrap();
        assert_eq!(checker.last(), Some(Check::Available(newer)));
        assert!(checker.clone().spawn_if_due(false).is_none(), "checked recently");

        checker.save(&Record { checked_at: now(), latest: Some(current_version()) }).unwrap();
        assert_eq!(checker.last(), None);
    }
}
