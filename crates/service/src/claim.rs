//! Which saved workspace this floon works on, and what it holds.

use std::path::{Path, PathBuf};

use store::{Saved, StateError, StateLock, StateStore};

/// Most windows open at once; each has a workspace of its own.
const MAX_WINDOWS: usize = 64;

/// The saved workspace of the first window no other one uses: the first
/// window's is `state.json`, the second's `state-2.json`, … So each window
/// comes back with its own projects and tabs, like browser windows. No
/// other floon takes it while this is held.
#[derive(Debug)]
pub struct Claim {
    store: StateStore,
    /// The window's number, the first being 1.
    window: usize,
    _lock: StateLock,
}

/// Why no workspace could be claimed.
#[derive(Debug, thiserror::Error)]
pub enum ClaimError {
    #[error("{MAX_WINDOWS} windows of {} are open already", meta::APP_DISPLAY_NAME)]
    TooMany,
    #[error(transparent)]
    State(#[from] StateError),
}

impl Claim {
    /// Claims the first workspace that is free.
    pub fn take(paths: &meta::Paths) -> Result<Self, ClaimError> {
        Self::take_in(paths.state_dir())
    }

    /// Claims the first window's workspace, whose floon serves the user's
    /// devices; fails while another floon holds it.
    pub fn first(paths: &meta::Paths) -> Result<Self, ClaimError> {
        Self::window(paths.state_dir(), 1)
    }

    fn window(folder: &Path, window: usize) -> Result<Self, ClaimError> {
        let store = store_of(folder, window);
        let lock = store.lock()?;
        tracing::info!(window, "window started");
        Ok(Self { store, window, _lock: lock })
    }

    fn take_in(folder: &Path) -> Result<Self, ClaimError> {
        for window in 1..=MAX_WINDOWS {
            match Self::window(folder, window) {
                Err(ClaimError::State(StateError::Locked { .. })) => {}
                claimed => return claimed,
            }
        }
        Err(ClaimError::TooMany)
    }

    /// Whether it is the first window's.
    #[must_use]
    pub fn is_first(&self) -> bool {
        self.window == 1
    }

    /// Where the floon that holds it listens for interfaces
    /// ([`listen`](crate::listen)).
    #[must_use]
    pub fn socket(&self) -> PathBuf {
        socket_of(&self.store)
    }

    /// Where it listens while it has a window in its own process
    /// ([`listen_beside_window`](crate::listen_beside_window)).
    #[must_use]
    pub fn socket_beside_window(&self) -> PathBuf {
        beside_window_of(&self.store)
    }

    /// What was saved in it.
    pub(crate) fn restore(&self) -> Restored {
        restore(self.store.clone())
    }
}

/// Whether a floon holds the first window's workspace. Asking keeps none
/// from claiming it meanwhile.
pub fn first_in_use(paths: &meta::Paths) -> Result<bool, StateError> {
    store_of(paths.state_dir(), 1).in_use()
}

/// Whether floon ran here before: it has a saved workspace.
#[must_use]
pub fn used_before(paths: &meta::Paths) -> bool {
    store_of(paths.state_dir(), 1).path().exists()
}

/// Where a service that runs listens: it holds the first window's
/// workspace.
#[must_use]
pub fn socket(paths: &meta::Paths) -> PathBuf {
    socket_of(&store_of(paths.state_dir(), 1))
}

/// Where the floon in the first window listens. Not where a service does:
/// a window opens on a service, but not on another window.
#[must_use]
pub fn socket_beside_window(paths: &meta::Paths) -> PathBuf {
    beside_window_of(&store_of(paths.state_dir(), 1))
}

fn store_of(folder: &Path, window: usize) -> StateStore {
    let name = if window == 1 { "state.json".to_owned() } else { format!("state-{window}.json") };
    StateStore::new(folder.join(name))
}

fn socket_of(store: &StateStore) -> PathBuf {
    store.path().with_extension("sock")
}

fn beside_window_of(store: &StateStore) -> PathBuf {
    store.path().with_extension("window.sock")
}

/// What a start continues from.
pub(crate) struct Restored {
    pub(crate) saved: Saved,
    /// Where changes are saved; `None` where that would overwrite a file
    /// that could be neither read nor set aside.
    pub(crate) store: Option<StateStore>,
    /// What the user should know about it.
    pub(crate) problem: Option<String>,
}

/// The saved state. An unusable file is set aside, so that the start goes
/// on with a fresh workspace; one that cannot be read or set aside is left
/// alone, and nothing is saved over it.
fn restore(store: StateStore) -> Restored {
    let fresh = |store, problem| Restored { saved: Saved::default(), store, problem };
    match store.load() {
        Ok(saved) => {
            Restored { saved: saved.unwrap_or_default(), store: Some(store), problem: None }
        }
        Err(
            err @ (StateError::Format { .. }
            | StateError::Newer { .. }
            | StateError::Unknown { .. }),
        ) => match store.quarantine() {
            Ok(backup) => {
                tracing::warn!(%err, backup = %backup.display(), "saved workspace set aside");
                let problem = format!(
                    "Started fresh: the saved workspace was unusable and is kept as {}",
                    backup.display()
                );
                fresh(Some(store), Some(problem))
            }
            Err(io) => {
                tracing::error!(%err, %io, "saved workspace unusable and not movable");
                fresh(None, Some(not_saving(&err)))
            }
        },
        Err(err) => {
            tracing::error!(%err, "saved workspace unreadable");
            fresh(None, Some(not_saving(&err)))
        }
    }
}

fn not_saving(err: &StateError) -> String {
    // The consequence first: a long path may be cut off.
    format!("Changes are not saved this time: {err}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_window_has_a_workspace_of_its_own_and_the_first_free_is_next() {
        let folder = tempfile::tempdir().unwrap();
        let first = Claim::take_in(folder.path()).unwrap();
        let second = Claim::take_in(folder.path()).unwrap();
        assert!(first.is_first());
        assert_eq!(second.window, 2);
        drop(first);
        assert!(Claim::take_in(folder.path()).unwrap().is_first());
    }

    #[test]
    fn an_unusable_workspace_is_set_aside_and_the_user_told() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("state.json"), "not json").unwrap();
        let restored = Claim::take_in(folder.path()).unwrap().restore();
        assert_eq!(restored.saved.workspace.projects.len(), 0);
        assert!(restored.store.is_some(), "saved again, in a new file");
        assert!(restored.problem.unwrap().starts_with("Started fresh"));
        let kept = std::fs::read_dir(folder.path())
            .unwrap()
            .filter(|file| std::fs::read(file.as_ref().unwrap().path()).unwrap() == b"not json");
        assert_eq!(kept.count(), 1, "kept beside it");
    }
}
