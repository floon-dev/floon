//! Product identity.
//!
//! Every user-visible name, path, environment variable and URL is derived from
//! the constants in this crate. Renaming the product means changing
//! [`APP_NAME`], the binary name in `crates/cli/Cargo.toml`, the repository
//! URL in the workspace manifest and the two variables at the top of
//! `install.sh`. Release workflows read the name from the manifest.

use std::path::{Path, PathBuf};

use directories::{ProjectDirs, UserDirs};

/// Machine-readable name: binary, directories, environment variable prefix.
pub const APP_NAME: &str = "nestr";

/// Human-readable name for titles, notifications and help texts.
pub const APP_DISPLAY_NAME: &str = "nestr";

/// One-line description for help texts and listings.
pub const TAGLINE: &str = "Terminal workspace for coding agents";

/// Application version, taken from the workspace manifest.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Source repository, taken from the workspace manifest.
pub const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// Name of an environment variable owned by the application,
/// e.g. `env_var("LOG")` → `NESTR_LOG`.
#[must_use]
pub fn env_var(suffix: &str) -> String {
    format!("{}_{suffix}", APP_NAME.to_ascii_uppercase())
}

/// Errors while resolving application paths.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("could not determine the home directory")]
    NoHomeDirectory,
}

/// Platform-specific directories of the application.
#[derive(Debug, Clone)]
pub struct Paths {
    config: PathBuf,
    data: PathBuf,
    state: PathBuf,
}

impl Paths {
    /// Resolves the directories following platform conventions
    /// (XDG on Linux, `~/Library/Application Support` on macOS).
    pub fn resolve() -> Result<Self, Error> {
        let dirs = ProjectDirs::from("", "", APP_NAME).ok_or(Error::NoHomeDirectory)?;
        let state = dirs.state_dir().unwrap_or_else(|| dirs.data_local_dir()).to_path_buf();
        Ok(Self {
            config: dirs.config_dir().to_path_buf(),
            data: dirs.data_dir().to_path_buf(),
            state,
        })
    }

    /// User configuration (`config.toml`).
    #[must_use]
    pub fn config_dir(&self) -> &Path {
        &self.config
    }

    /// Persistent application data.
    #[must_use]
    pub fn data_dir(&self) -> &Path {
        &self.data
    }

    /// Session state and other machine-local, regenerable files.
    #[must_use]
    pub fn state_dir(&self) -> &Path {
        &self.state
    }

    /// Directory for log files.
    #[must_use]
    pub fn log_dir(&self) -> PathBuf {
        self.state.join("logs")
    }
}

/// Where the icon font is installed: the user's own font folder
/// (`~/.local/share/fonts` on Linux, `~/Library/Fonts` on macOS), which
/// terminals search for symbols their font lacks.
#[must_use]
pub fn icon_font_path() -> Option<PathBuf> {
    let dirs = UserDirs::new()?;
    Some(dirs.font_dir()?.join(format!("{APP_NAME}-icons.ttf")))
}

/// Where the fontconfig rule that ranks the icon font goes (Linux and
/// other fontconfig systems; macOS has no fontconfig): the user's
/// `fontconfig/conf.d`, which the system configuration includes.
#[must_use]
pub fn icon_font_config_path() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        return None;
    }
    let dirs = directories::BaseDirs::new()?;
    Some(dirs.config_dir().join("fontconfig/conf.d").join(format!("50-{APP_NAME}-icons.conf")))
}

/// Whether the icon font is installed.
#[must_use]
pub fn icon_font_installed() -> bool {
    icon_font_path().is_some_and(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_var_uses_uppercase_app_name() {
        assert_eq!(env_var("LOG"), format!("{}_LOG", APP_NAME.to_ascii_uppercase()));
    }
}
