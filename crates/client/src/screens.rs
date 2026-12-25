//! Screens kept up to date from what another process tells of them.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use model::PaneId;
use protocol::ScreenUpdate;
use screen::Screen;

use crate::ScreenSource;

/// The screens told of, each as last told.
#[derive(Debug, Default)]
pub struct Screens(Mutex<HashMap<PaneId, Arc<Screen>>>);

impl Screens {
    // A poisoned lock only means a reader panicked; the map is still valid.
    fn lock(&self) -> MutexGuard<'_, HashMap<PaneId, Arc<Screen>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Brings the screen of `pane` up to date.
    pub fn update(&self, pane: PaneId, update: &ScreenUpdate) {
        // Worked out without the lock: a frame drawn meanwhile does not wait.
        let before = self.screen(pane);
        let screen = Arc::new(update.apply(before.as_deref()));
        self.lock().insert(pane, screen);
    }

    /// Forgets the screen of `pane`; whether there was one.
    pub fn forget(&self, pane: PaneId) -> bool {
        self.lock().remove(&pane).is_some()
    }

    /// Keeps only the screens of panes that `stay`.
    pub fn retain(&self, stay: impl Fn(PaneId) -> bool) {
        self.lock().retain(|pane, _| stay(*pane));
    }
}

impl ScreenSource for Screens {
    fn screen(&self, pane: PaneId) -> Option<Arc<Screen>> {
        self.lock().get(&pane).cloned()
    }
}
