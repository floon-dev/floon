//! Finding, verifying and installing new releases.
//!
//! Releases are GitHub releases of [`meta::REPOSITORY`]. Each carries one
//! archive per platform, `<app>-<target>.tar.gz` holding the executable,
//! next to a `.sha256` file with its checksum. The same layout is used by
//! the install script, so both always agree.

mod check;
mod install;
mod platform;

pub use check::{CHECK_EVERY, Checker};
pub use install::{Step, install, install_with};
pub use platform::{executable, managed, target};

use protocol::Managed;
use semver::Version;

/// Errors while looking for or installing updates.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("network request failed")]
    Http(#[from] ureq::Error),
    #[error("no release has been published yet")]
    NoRelease,
    #[error("unexpected response from the release server: {0}")]
    Response(String),
    #[error("downloaded file is corrupt (checksum mismatch)")]
    Checksum,
    #[error("no release is available for this platform")]
    UnsupportedPlatform,
    #[error("updates are managed elsewhere: {}", platform::why(.0))]
    NotManaged(Managed),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// A published release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    tag: String,
    /// Whether its archive for this platform is published: builds are
    /// uploaded one by one, and one may have failed.
    built: bool,
}

impl Release {
    /// Whether this release is newer than the running executable.
    #[must_use]
    pub fn is_newer(&self) -> bool {
        self.version > current_version()
    }
}

/// Version of the running executable.
#[must_use]
pub fn current_version() -> Version {
    Version::parse(meta::VERSION).expect("the package version is valid semver")
}

/// Asks the release server for the latest release.
pub fn latest() -> Result<Release> {
    #[derive(serde::Deserialize)]
    struct GithubRelease {
        tag_name: String,
        #[serde(default)]
        assets: Vec<Asset>,
    }
    #[derive(serde::Deserialize)]
    struct Asset {
        name: String,
    }

    let url = format!("https://api.github.com/repos/{}/releases/latest", repository_slug());
    let mut response =
        match agent().get(&url).header("Accept", "application/vnd.github+json").call() {
            Err(ureq::Error::StatusCode(404)) => return Err(Error::NoRelease),
            result => result?,
        };
    let release: GithubRelease = response.body_mut().read_json()?;
    let version = Version::parse(release.tag_name.trim_start_matches('v'))
        .map_err(|err| Error::Response(format!("tag {}: {err}", release.tag_name)))?;
    let archive = target().map(archive_name);
    let built = release.assets.iter().any(|asset| Some(&asset.name) == archive.as_ref());
    Ok(Release { version, tag: release.tag_name, built })
}

/// The name of a release's archive for `target`.
pub(crate) fn archive_name(target: &str) -> String {
    format!("{}-{target}.tar.gz", meta::APP_NAME)
}

/// `owner/name` of the repository.
fn repository_slug() -> &'static str {
    meta::REPOSITORY.trim_start_matches("https://github.com/").trim_end_matches('/')
}

/// HTTP client with timeouts and a generic user agent (no personal data).
fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(60)))
        .user_agent(format!("{}-updater/{}", meta::APP_NAME, meta::VERSION))
        .build()
        .into()
}
