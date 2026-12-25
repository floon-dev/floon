//! Watching a file for changes (configuration hot reload).

use std::path::{Path, PathBuf};

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};

/// Keeps watching while alive.
pub type FileWatcher = RecommendedWatcher;

/// Calls `on_change` whenever `path` is created, modified or replaced.
///
/// The parent directory is watched, because editors often save by writing a
/// new file and renaming it over the old one.
pub fn watch_file(
    path: &Path,
    on_change: impl Fn() + Send + 'static,
) -> notify::Result<FileWatcher> {
    let target: PathBuf = path.to_owned();
    let dir = path.parent().unwrap_or_else(|| Path::new(".")).to_owned();
    std::fs::create_dir_all(&dir).map_err(notify::Error::io)?;

    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let Ok(event) = event else { return };
        let relevant = matches!(
            event.kind,
            EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
        );
        if relevant && event.paths.iter().any(|p| p == &target) {
            on_change();
        }
    })?;
    watcher.watch(&dir, RecursiveMode::NonRecursive)?;
    Ok(watcher)
}

#[cfg(test)]
mod tests {
    use std::{sync::mpsc, time::Duration};

    use super::*;

    #[test]
    fn reports_changes_of_the_file_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let (tx, rx) = mpsc::channel();
        let _watcher = watch_file(&path, move || {
            let _ = tx.send(());
        })
        .unwrap();

        std::fs::write(dir.path().join("other.toml"), "x").unwrap();
        std::fs::write(&path, "[ui]\n").unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok());
    }
}
