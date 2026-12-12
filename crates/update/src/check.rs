//! The check for new releases on every start, which can install them too,
//! telling the user interface how far it got.
//!
//! Several instances may start at once: they check and install one after
//! the other, and the later ones find the release installed already. On
//! start, the release server is asked at most once an hour: it limits how
//! often it answers each address. A check the user asks for asks it always.

use std::{
    fs::File,
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use semver::Version;
use serde::{Deserialize, Serialize};

use crate::{Managed, Release, Step, current_version, install_with, latest, managed};

/// How long what the release server said holds.
const CHECK_EVERY: Duration = Duration::from_secs(60 * 60);

/// How far a check got, for the user interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    /// Asking the release server.
    Checking,
    /// The running version is the latest.
    UpToDate,
    /// A newer release exists and is not installed: automatic installs are
    /// off, or this installation does not update itself (`why`).
    Available { version: Version, why: Option<Managed> },
    /// Downloading the release; `percent` once the size is known.
    Downloading { version: Version, percent: Option<u8> },
    /// Verifying and putting the new executable in place.
    Installing { version: Version },
    /// Installed; it runs from the next start.
    Installed { from: Version, to: Version },
    /// The check or the install failed; the next start tries again.
    Failed { installing: bool, error: String },
}

/// What the last check found, kept between starts.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Record {
    /// Seconds since the Unix epoch.
    checked_at: u64,
    /// The latest release that can be installed here.
    latest: Option<Version>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    latest_tag: Option<String>,
    /// The version an instance installed and that has not run yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    installed: Option<Version>,
    /// The executable it replaced: another copy is not updated by it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    installed_as: Option<PathBuf>,
}

impl Record {
    /// The release found less than [`CHECK_EVERY`] ago.
    fn recent(&self, now: u64) -> Option<Release> {
        let fresh = now.saturating_sub(self.checked_at) < CHECK_EVERY.as_secs();
        let (version, tag) = (self.latest.clone()?, self.latest_tag.clone()?);
        fresh.then_some(Release { version, tag, built: true })
    }

    /// The release found within the hour, unless the user `asked`: then the
    /// release server is asked again, as it may have published since.
    fn trusted(&self, now: u64, asked: bool) -> Option<Release> {
        if asked { None } else { self.recent(now) }
    }

    /// Whether this executable was replaced by `version` or a newer one.
    fn installed_here(&self, version: &Version) -> bool {
        self.installed.as_ref().is_some_and(|installed| installed >= version)
            && self.installed_as.as_deref() == crate::executable().ok().as_deref()
    }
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

    /// Looks for a newer release and, with `auto_install`, installs it,
    /// telling `report` each step. Blocks: run it on a thread of its own.
    /// `asked`: the user asked, and the release server is asked again,
    /// rather than what it said within the hour trusted.
    pub fn run(&self, auto_install: bool, asked: bool, report: &mut dyn FnMut(Progress)) {
        let current = current_version();
        report(Progress::Checking);
        // One instance at a time; the others wait, then find it checked,
        // or installed.
        let _lock = self.lock();
        let mut record = self.load();
        let remembered = record.trusted(now(), asked);
        let release = match remembered.clone() {
            Some(release) => release,
            None => match latest() {
                Ok(release) => release,
                Err(err) => {
                    tracing::info!(%err, "update check failed");
                    report(Progress::Failed { installing: false, error: err.to_string() });
                    return;
                }
            },
        };
        // What was installed runs now (or something newer): forgotten.
        if record.installed.as_ref().is_some_and(|installed| *installed <= current) {
            record.installed = None;
            record.installed_as = None;
        }
        if remembered.is_none() {
            record.checked_at = now();
            // A release not built for here yet is looked for again next time.
            (record.latest, record.latest_tag) = if release.built {
                (Some(release.version.clone()), Some(release.tag.clone()))
            } else {
                (None, None)
            };
        }
        self.save_logged(&record);
        let version = release.version.clone();
        if !release.is_newer() || !release.built {
            if release.is_newer() {
                tracing::info!(%version, "release not built for this platform yet");
            }
            report(Progress::UpToDate);
            return;
        }
        if !auto_install {
            report(Progress::Available { version, why: None });
            return;
        }
        if let Err(why) = managed() {
            report(Progress::Available { version, why: Some(why) });
            return;
        }
        if record.installed_here(&version) {
            report(Progress::Installed { from: current, to: version });
            return;
        }
        report(Progress::Downloading { version: version.clone(), percent: None });
        let result = install_with(&release, &mut |step| match step {
            Step::Downloading { done, total } => {
                let percent = total
                    .filter(|total| *total > 0)
                    .map(|total| u8::try_from((done.min(total) * 100) / total).unwrap_or(100));
                report(Progress::Downloading { version: version.clone(), percent });
            }
            Step::Downloaded { .. } | Step::Verified => {
                report(Progress::Installing { version: version.clone() });
            }
        });
        match result {
            Ok(()) => {
                record.installed = Some(version.clone());
                record.installed_as = crate::executable().ok();
                self.save_logged(&record);
                report(Progress::Installed { from: current, to: version });
            }
            Err(err) => {
                tracing::warn!(%err, "update not installed");
                report(Progress::Failed { installing: true, error: err.to_string() });
            }
        }
    }

    /// Held while installing; `None` if the lock file cannot be used, which
    /// leaves installs unordered but still working.
    fn lock(&self) -> Option<File> {
        let path = self.path.with_extension("lock");
        let file = File::options().create(true).truncate(false).write(true).open(&path);
        let file = file.inspect_err(|err| tracing::warn!(%err, "update lock not used")).ok()?;
        file.lock().inspect_err(|err| tracing::warn!(%err, "update lock not taken")).ok()?;
        Some(file)
    }

    fn load(&self) -> Record {
        std::fs::read(&self.path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    fn save_logged(&self, record: &Record) {
        if let Err(err) = self.save(record) {
            tracing::warn!(%err, "update check not recorded");
        }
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
    fn records_written_before_installs_were_noted_are_read() {
        let dir = tempfile::tempdir().unwrap();
        let checker = Checker::new(dir.path());
        std::fs::write(dir.path().join("update.json"), r#"{"checked_at": 5, "latest": "1.2.3"}"#)
            .unwrap();
        let record = checker.load();
        assert_eq!((&record.latest, &record.installed), (&Some(Version::new(1, 2, 3)), &None));
        checker.save(&Record { installed: Some(Version::new(2, 0, 0)), ..record }).unwrap();
        assert_eq!(checker.load().installed, Some(Version::new(2, 0, 0)));
    }

    #[test]
    fn a_check_holds_for_an_hour() {
        let record = Record {
            checked_at: 1_000,
            latest: Some(Version::new(1, 2, 3)),
            latest_tag: Some("v1.2.3".into()),
            ..Record::default()
        };
        let found = record.recent(1_000 + 60).map(|release| release.version);
        assert_eq!(found, Some(Version::new(1, 2, 3)));
        assert!(record.recent(1_000 + CHECK_EVERY.as_secs()).is_none());
    }

    #[test]
    fn a_check_the_user_asks_for_asks_the_release_server_again() {
        let record = Record {
            checked_at: 1_000,
            latest: Some(Version::new(1, 2, 3)),
            latest_tag: Some("v1.2.3".into()),
            ..Record::default()
        };
        assert!(record.trusted(1_000 + 60, false).is_some());
        assert!(record.trusted(1_000 + 60, true).is_none());
    }

    #[test]
    fn an_install_counts_only_for_the_executable_it_replaced() {
        let mut record = Record { installed: Some(Version::new(2, 0, 0)), ..Record::default() };
        record.installed_as = Some(PathBuf::from("/elsewhere/floon"));
        assert!(!record.installed_here(&Version::new(2, 0, 0)));
        record.installed_as = crate::executable().ok();
        assert!(record.installed_here(&Version::new(2, 0, 0)));
        assert!(!record.installed_here(&Version::new(2, 1, 0)));
    }
}
