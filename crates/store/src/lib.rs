//! Persistence of the user configuration, the workspace, and who syncs
//! sessions.

mod config;
mod state;
mod sync_identity;
mod watch;

pub use config::{
    Config, ConfigError, IconSet, KeyConfig, RemoteConfig, ScreenshotConfig, UiConfig, UpdateConfig,
};
pub use state::{Saved, StateError, StateLock, StateStore};
pub use sync_identity::{
    load_or_create_computer_id, load_or_create_sync_identity, load_sync_identity,
    save_sync_identity,
};
pub use watch::{FileWatcher, watch_file};

use std::path::Path;

/// Writes a file atomically: readers never see a partially written file,
/// and a crash leaves the previous version intact.
pub fn write_atomic(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(contents)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|err| err.error)?;
    // The rename itself is kept only once the folder is written too.
    std::fs::File::open(dir)?.sync_all()?;
    Ok(())
}
