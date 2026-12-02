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
}

impl fmt::Display for Managed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Development => f.write_str("this is a development build"),
            Self::Disabled => {
                write!(f, "self-update is disabled by {}", meta::env_var("NO_SELF_UPDATE"))
            }
        }
    }
}

/// Whether the running executable may replace itself; `Err` says why not.
pub fn managed() -> Result<(), Managed> {
    if cfg!(debug_assertions) {
        return Err(Managed::Development);
    }
    if std::env::var_os(meta::env_var("NO_SELF_UPDATE")).is_some() {
        return Err(Managed::Disabled);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_platform_has_releases() {
        assert!(target().is_some());
    }
}
