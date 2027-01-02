//! The Mac's Dock: its apps are the list `persistent-apps` in its settings,
//! which it reads when it starts.

use std::{
    path::Path,
    process::{Command, Stdio},
};

use miette::miette;

const DOCK: &str = "com.apple.dock";
const APPS: &str = ":persistent-apps";
/// More than any Dock holds.
const MOST_APPS: usize = 500;

fn run(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).stderr(Stdio::null()).output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// A copy of the Dock's settings: the system keeps the file itself in
/// memory, and would overwrite a change made to it.
struct Settings(tempfile::NamedTempFile);

impl Settings {
    fn read() -> Option<Self> {
        let file = tempfile::NamedTempFile::new().ok()?;
        run("defaults", &["export", DOCK, file.path().to_str()?])?;
        Some(Self(file))
    }

    fn edit(&self, command: &str) -> Option<String> {
        run("/usr/libexec/PlistBuddy", &["-c", command, self.0.path().to_str()?])
    }

    /// The address of each app in the Dock; a spacer has an empty one.
    fn apps(&self) -> Vec<String> {
        (0..MOST_APPS)
            .map_while(|at| {
                self.edit(&format!("Print {APPS}:{at}"))?;
                let address = format!("Print {APPS}:{at}:tile-data:file-data:_CFURLString");
                Some(self.edit(&address).unwrap_or_default())
            })
            .collect()
    }

    fn position(&self, path: &Path) -> Option<usize> {
        self.apps().iter().position(|address| is_at(address, path))
    }

    fn insert(&self, at: usize, path: &Path) -> Option<()> {
        let data = format!("{APPS}:{at}:tile-data:file-data");
        // 0: a plain path. The Dock turns it into an address of its own.
        self.edit(&format!("Add {data}:_CFURLStringType integer 0"))?;
        self.edit(&format!("Add {data}:_CFURLString string {}", path.display())).map(drop)
    }

    fn remove(&self, at: usize) -> Option<()> {
        self.edit(&format!("Delete {APPS}:{at}")).map(drop)
    }

    /// Hands the settings back, and starts the Dock again to read them.
    fn store(&self) -> Option<()> {
        run("defaults", &["import", DOCK, self.0.path().to_str()?])?;
        run("killall", &["Dock"]).map(drop)
    }
}

/// Whether `address`, a path or a `file://` address, is that of `path`.
fn is_at(address: &str, path: &Path) -> bool {
    let address = address.trim().trim_end_matches('/');
    let address = address.strip_prefix("file://").unwrap_or(address).replace("%20", " ");
    Path::new(&address) == path
}

/// Pins the app, at the end of the Dock's apps.
pub(super) fn pin() -> miette::Result<()> {
    let path = super::location()?;
    let settings = Settings::read().ok_or_else(|| miette!("could not read the Dock's settings"))?;
    let apps = settings.apps();
    if apps.iter().any(|address| is_at(address, &path)) {
        return Ok(());
    }
    settings
        .insert(apps.len(), &path)
        .and_then(|()| settings.store())
        .ok_or_else(|| miette!("could not pin to the Dock"))
}

/// Unpins the app, if it is pinned.
pub(super) fn unpin() {
    if let Ok(path) = super::location()
        && let Some(settings) = Settings::read()
        && let Some(at) = settings.position(&path)
    {
        let _ = settings.remove(at).and_then(|()| settings.store());
    }
}

/// Puts the product `new` where `old` is pinned; returns whether `old` was.
pub(super) fn replace(old: &str, new: &str) -> bool {
    let (Ok(old), Ok(new)) = (super::location_of(old), super::location_of(new)) else {
        return false;
    };
    let Some(settings) = Settings::read() else { return false };
    let Some(at) = settings.position(&old) else { return false };
    settings
        .remove(at)
        .and_then(|()| match settings.position(&new) {
            Some(_) => Some(()),
            None => settings.insert(at, &new),
        })
        .and_then(|()| settings.store())
        .is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_is_found_by_its_path_and_by_its_address() {
        let path = Path::new("/Users/me and you/Applications/floon.app");
        assert!(is_at("/Users/me and you/Applications/floon.app\n", path));
        assert!(is_at("file:///Users/me%20and%20you/Applications/floon.app/", path));
        assert!(!is_at("file:///System/Applications/Mail.app/", path));
    }
}
