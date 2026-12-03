//! Takes over what the product left under its former name,
//! [`meta::LEGACY_APP_NAME`]: the configuration, the saved workspace and the
//! logs move to the new folders, and an installed icon font and launcher
//! entry are replaced by new ones. Each happens once, as nothing is left in
//! the old places, and nothing in the new places is ever overwritten.

use std::path::Path;

/// Moves and replaces what is left; returns what was done, for the log,
/// which only starts after the move.
pub fn take_over() -> Vec<String> {
    let mut done = Vec::new();
    let (Ok(old), Ok(new)) = (meta::Paths::legacy(), meta::Paths::resolve()) else {
        return done;
    };
    // An old instance that still runs keeps its files until the next start.
    // Locked only where it saved something: a lock would create the folder.
    let lock = old
        .state_dir()
        .is_dir()
        .then(|| store::StateStore::new(old.state_dir().join("state.json")).lock());
    if matches!(lock, Some(Err(store::StateError::Locked { .. }))) {
        done.push(format!(
            "{} still runs; its files move on the next start",
            meta::LEGACY_APP_NAME
        ));
        return done;
    }
    let pairs = [
        (old.config_dir(), new.config_dir()),
        (old.data_dir(), new.data_dir()),
        (old.state_dir(), new.state_dir()),
    ];
    for (from, to) in pairs {
        match move_dir(from, to) {
            Ok(true) => done.push(format!("moved {} to {}", from.display(), to.display())),
            Ok(false) => {}
            Err(err) => done.push(format!("could not move {}: {err}", from.display())),
        }
    }
    drop(lock);
    match crate::font::take_over_legacy() {
        Ok(true) => done.push("replaced the old icon font".to_owned()),
        Ok(false) => {}
        Err(err) => done.push(format!("could not replace the old icon font: {err}")),
    }
    match crate::launcher::take_over_legacy() {
        Ok(true) => done.push("replaced the old launcher entry".to_owned()),
        Ok(false) => {}
        Err(err) => done.push(format!("could not replace the old launcher entry: {err}")),
    }
    done
}

/// Moves the folder `from` to `to`, unless there is nothing to move or
/// `to` exists already; returns whether it moved. On macOS the
/// configuration and the data share a folder, which moves with the first.
fn move_dir(from: &Path, to: &Path) -> std::io::Result<bool> {
    if !from.is_dir() || to.exists() {
        return Ok(false);
    }
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::rename(from, to)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_moves_once_and_never_over_another() {
        let dir = tempfile::tempdir().unwrap();
        let (from, to) = (dir.path().join("old"), dir.path().join("deep/new"));
        std::fs::create_dir(&from).unwrap();
        std::fs::write(from.join("config.toml"), "x").unwrap();
        assert!(move_dir(&from, &to).unwrap());
        assert_eq!(std::fs::read_to_string(to.join("config.toml")).unwrap(), "x");
        // Nothing left to move.
        assert!(!move_dir(&from, &to).unwrap());
        // A new folder is never replaced.
        std::fs::create_dir(&from).unwrap();
        assert!(!move_dir(&from, &to).unwrap());
        assert!(from.exists());
    }
}
