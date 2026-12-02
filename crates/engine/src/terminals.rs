//! Running terminals by pane, shared with user interfaces for screen access.

use std::{
    collections::HashMap,
    sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard},
};

use model::PaneId;
use protocol::ScreenSource;
use term::{Screen, TerminalHandle};

#[derive(Debug, Default)]
pub(crate) struct Terminals(RwLock<HashMap<PaneId, TerminalHandle>>);

impl Terminals {
    pub(crate) fn get(&self, pane: PaneId) -> Option<TerminalHandle> {
        self.read().get(&pane).cloned()
    }

    pub(crate) fn insert(&self, pane: PaneId, handle: TerminalHandle) {
        self.write().insert(pane, handle);
    }

    pub(crate) fn remove(&self, pane: PaneId) -> Option<TerminalHandle> {
        self.write().remove(&pane)
    }

    pub(crate) fn ids(&self) -> Vec<PaneId> {
        self.read().keys().copied().collect()
    }

    pub(crate) fn handles(&self) -> Vec<(PaneId, TerminalHandle)> {
        self.read().iter().map(|(id, handle)| (*id, handle.clone())).collect()
    }

    // A poisoned lock only means a reader panicked; the map is still valid.
    fn read(&self) -> RwLockReadGuard<'_, HashMap<PaneId, TerminalHandle>> {
        self.0.read().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn write(&self) -> RwLockWriteGuard<'_, HashMap<PaneId, TerminalHandle>> {
        self.0.write().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl ScreenSource for Terminals {
    fn screen(&self, pane: PaneId) -> Option<Arc<Screen>> {
        self.read().get(&pane).map(TerminalHandle::screen)
    }
}
