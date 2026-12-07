//! Which build to download, and whether this installation updates itself.

use std::fmt;

/// Release target of the running executable, if releases exist for it.
#[must_use]
pub fn target() -> Option<&'static str> {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("x86_64-unknown-linux-musl")
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some("aarch64-unknown-linux-musl")
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Some("x86_64-apple-darwin")
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("aarch64-apple-darwin")
    } else {
        None
    }
}

/// Why an installation does not update itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Managed {
    /// A development build.
    Development,
    /// Disabled through the environment.
    Disabled,
    /// Installed by a package manager, which updates it.
    PackageManager(&'static str),
}

impl fmt::Display for Managed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Development => f.write_str("this is a development build"),
            Self::Disabled => {
                write!(f, "self-update is disabled by {}", meta::env_var("NO_SELF_UPDATE"))
            }
            Self::PackageManager(name) => write!(f, "it was installed with {name}"),
        }
    }
}

/// Where the running executable is.
///
/// On Linux, once the file was replaced (an update installed while this
/// process kept running), the system names it `<path> (deleted)`; the path
/// itself is where the new executable now is, and is what is meant.
pub fn executable() -> std::io::Result<std::path::PathBuf> {
    let exe = std::env::current_exe()?;
    if cfg!(target_os = "linux") && !exe.exists() {
        let name = exe.to_string_lossy();
        if let Some(path) = name.strip_suffix(" (deleted)") {
            return Ok(path.into());
        }
    }
    Ok(exe)
}

/// Whether the running executable may replace itself; `Err` says why not.
pub fn managed() -> Result<(), Managed> {
    if cfg!(debug_assertions) {
        return Err(Managed::Development);
    }
    if std::env::var_os(meta::env_var("NO_SELF_UPDATE")).is_some() {
        return Err(Managed::Disabled);
    }
    if let Some(name) = executable().ok().as_deref().and_then(package_manager) {
        return Err(Managed::PackageManager(name));
    }
    Ok(())
}

/// The package manager that installed the executable at `path`, by where
/// they put what they install: replaced, it would no longer be theirs.
fn package_manager(path: &std::path::Path) -> Option<&'static str> {
    let path = path.to_string_lossy();
    [("/.cargo/bin/", "cargo"), ("/Cellar/", "Homebrew"), ("/nix/store/", "Nix")]
        .into_iter()
        .find(|(place, _)| path.contains(place))
        .map(|(_, name)| name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn executables_of_package_managers_are_theirs() {
        let of = |path: &str| package_manager(std::path::Path::new(path));
        assert_eq!(of("/home/me/.cargo/bin/floon"), Some("cargo"));
        assert_eq!(of("/opt/homebrew/Cellar/floon/0.2.0/bin/floon"), Some("Homebrew"));
        assert_eq!(of("/home/me/.local/bin/floon"), None);
    }

    #[test]
    fn this_platform_has_releases() {
        assert!(target().is_some());
    }
}
