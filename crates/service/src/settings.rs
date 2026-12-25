//! The service's own part of `config.toml`, followed while floon runs. The
//! relay and updates apply from the next start.

use std::path::{Path, PathBuf};

use config::{Config, ScreenshotConfig};
use engine::EngineHandle;
use tokio::sync::mpsc;

/// Applies `config`, read from `path`, and what changes in it later.
pub(crate) fn follow(engine: &EngineHandle, path: PathBuf, config: &Config) {
    let mut applied = config.screenshots.clone();
    watch_screenshots(engine, &applied);
    let (sender, mut changes) = mpsc::unbounded_channel();
    let watcher = match config::watch_file(&path, move || {
        let _ = sender.send(());
    }) {
        Ok(watcher) => watcher,
        Err(err) => {
            tracing::warn!(%err, "the service's settings are not followed");
            return;
        }
    };
    let engine = engine.clone();
    tokio::spawn(async move {
        // Watches as long as it lives.
        let _watcher = watcher;
        while changes.recv().await.is_some() {
            // An editor saves in several steps, which arrive together.
            while changes.try_recv().is_ok() {}
            match Config::load(&path) {
                Ok(config) if config.screenshots != applied => {
                    applied = config.screenshots;
                    watch_screenshots(&engine, &applied);
                }
                Ok(_) => {}
                Err(err) => tracing::warn!(%err, "settings not applied"),
            }
        }
    });
}

/// Watches the folder configured for screenshots, else where the system
/// saves them.
fn watch_screenshots(engine: &EngineHandle, config: &ScreenshotConfig) {
    let folder = config.folder.trim();
    let folder = (!folder.is_empty()).then(|| engine::expand_home(Path::new(folder)));
    engine.watch_screenshots(folder);
}
