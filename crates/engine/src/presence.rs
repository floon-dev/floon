//! Whether the user is at the computer: at the window of any interface.
//! They see there what an agent asks or did, and no phone is told.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use protocol::WindowUse;

use crate::ClientId;

/// How long after the user last used a window, while it has the focus,
/// they count as at the computer. A window keeps the focus when the user
/// walks away or the screen locks; they are away once this passed.
const AT_THE_COMPUTER_FOR: Duration = Duration::from_secs(120);

/// How the user is at one interface's window.
#[derive(Debug, Default)]
struct Window {
    unfocused: bool,
    /// When they last used it.
    used: Option<Instant>,
}

/// The windows of the interfaces, shared with the parts of floon that
/// hold something back while the user is there.
#[derive(Debug, Clone, Default)]
pub(crate) struct Presence(Arc<Mutex<HashMap<ClientId, Window>>>);

impl Presence {
    fn windows(&self) -> MutexGuard<'_, HashMap<ClientId, Window>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn note(&self, client: ClientId, change: WindowUse, now: Instant) {
        let mut windows = self.windows();
        let window = windows.entry(client).or_default();
        match change {
            WindowUse::Used => window.used = Some(now),
            WindowUse::Focused => window.unfocused = false,
            WindowUse::Left => window.unfocused = true,
        }
    }

    pub(crate) fn forget(&self, client: ClientId) {
        self.windows().remove(&client);
    }

    pub(crate) fn at_the_computer(&self, now: Instant) -> bool {
        self.windows().values().any(|window| {
            let used = window
                .used
                .is_some_and(|used| now.saturating_duration_since(used) < AT_THE_COMPUTER_FOR);
            used && !window.unfocused
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TERMINAL: ClientId = ClientId(1);
    const DESKTOP: ClientId = ClientId(2);

    #[test]
    fn the_user_is_at_the_computer_while_they_use_its_focused_window() {
        let (presence, now) = (Presence::default(), Instant::now());
        // Not before they used it: floon may have started on its own.
        assert!(!presence.at_the_computer(now));
        presence.note(TERMINAL, WindowUse::Used, now);
        assert!(presence.at_the_computer(now));
        presence.note(TERMINAL, WindowUse::Left, now);
        assert!(!presence.at_the_computer(now));
        presence.note(TERMINAL, WindowUse::Focused, now);
        assert!(presence.at_the_computer(now));
        // Gone for a while, though the window kept the focus.
        assert!(!presence.at_the_computer(now + AT_THE_COMPUTER_FOR));
    }

    #[test]
    fn at_any_window_and_at_none_that_closed() {
        let (presence, now) = (Presence::default(), Instant::now());
        presence.note(TERMINAL, WindowUse::Left, now);
        presence.note(DESKTOP, WindowUse::Used, now);
        assert!(presence.at_the_computer(now));
        presence.forget(DESKTOP);
        assert!(!presence.at_the_computer(now));
    }
}
