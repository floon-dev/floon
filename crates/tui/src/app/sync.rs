//! Session sync in the interface: a pane's sync menu and button, the
//! versions synced elsewhere continued through the Continue dialog, and
//! pairing this computer with another floon through its link.

use std::sync::Arc;

use guest::{GuestState, Pairing};
use model::{PaneId, ProjectId, TabId};
use protocol::{Command, SyncMode, SyncState};

use super::App;
use crate::{
    actions::{self, Action, PaneSync},
    hit::{Hit, PaneButton},
    views::{self, dialog::Dialog},
};

impl App {
    /// Takes what the engine says of syncing.
    pub(super) fn on_sync(&mut self, sync: Arc<SyncState>) {
        self.sync = sync;
        // The picker's list may have changed.
        let (total, rows) = self.picker_size();
        if let Some(picker) = &mut self.picker {
            picker.clamp(total, rows);
        }
    }

    /// Whether the agent session in `pane` syncs, for its menu.
    pub(super) fn pane_sync(&self, pane: PaneId) -> PaneSync {
        if !self.sync.available {
            return PaneSync::Unavailable;
        }
        let Some((agent, id)) = views::sync::pane_session(&self.snapshot(), pane) else {
            return PaneSync::Unavailable;
        };
        match self.sync.session(agent, id) {
            Some(session) if session.mode.is_on() => PaneSync::On,
            _ => PaneSync::Off,
        }
    }

    /// What the agent session in `pane` offers in its menus.
    pub(super) fn offers(&self, pane: PaneId) -> actions::Offers {
        actions::Offers {
            share: views::share::offered(&self.snapshot(), pane),
            sync: self.pane_sync(pane),
        }
    }

    /// The terminal of `tab`, when it has only one.
    pub(super) fn only_pane(&self, tab: TabId) -> Option<PaneId> {
        let (_, tab) = self.workspace.find_tab(tab)?;
        tab.first_pane().filter(|_| tab.panes().len() == 1)
    }

    /// The tab of `pane`, when that is its only terminal.
    pub(super) fn alone(&self, pane: PaneId) -> Option<TabId> {
        let (_, tab, _) = self.workspace.find_pane(pane)?;
        (tab.panes().len() == 1).then_some(tab.id)
    }

    /// Says what syncing the session in `pane` does, and syncs it once
    /// the user agrees.
    pub(super) fn ask_to_sync(&mut self, pane: PaneId) {
        // What it is for, then the facts, a bold word each.
        let lines = [
            "Continue this conversation on your other computers,",
            "right where you left off.",
            "",
            "When\tAfter each turn",
            "Where\tThe project's git remote, encrypted",
            "Who\tOnly your paired computers can read it",
            "Code\tNot included: push it as usual",
        ]
        .map(str::to_owned)
        .to_vec();
        let sync = Action::Command(Command::SetSync { pane, mode: SyncMode::Private });
        self.dialog = Some(Dialog::ask("Sync", lines, "Sync", sync));
    }

    /// A click on a pane's sync button: a failed sync is tried again,
    /// else its menu opens.
    pub(super) fn on_sync_button(&mut self, pane: PaneId) {
        let state = self.snapshot();
        let failed = views::sync::pane_sync(&state, &self.sync, pane)
            .is_some_and(|session| session.problem.is_some());
        if failed {
            // Set again: tried from the start, should it not have started.
            self.engine.send(Command::SetSync { pane, mode: SyncMode::Private });
            return;
        }
        let entries = actions::sync_menu(pane, self.pane_sync(pane));
        self.open_menu_below(Hit::PaneButton(pane, PaneButton::Sync), 0, entries);
    }

    /// Opens the Continue dialog of `version`, synced to `project`'s
    /// remote.
    pub(super) fn open_continue(&mut self, project: ProjectId, version: &str) {
        let Some(found) = self.sync.version(project, version) else { return };
        let branch = self.snapshot().project_branch(project);
        let lines = views::sync::continue_lines(found, branch, views::unix_now());
        let command = Command::ContinueSynced { project, version: version.to_owned() };
        let action = Action::Command(command);
        self.dialog = Some(Dialog::offer("Continue session", &lines, "Continue", action));
    }

    /// The pairing link typed: pairs, after a word of warning where this
    /// computer has a sync key already. Returns what is wrong with it.
    pub(super) fn pair_link(&mut self, link: &str) -> Option<String> {
        if !guest::is_pair_link(link) {
            return Some("That isn't a link from Devices › Add a computer.".into());
        }
        if self.options.guest.is_none() {
            return Some("Pairing works in the first window.".into());
        }
        if self.sync.has_key {
            let lines = vec![
                "This computer has a sync key already.".to_owned(),
                "Pairing takes the other floon's: sessions synced with this one's".to_owned(),
                "can't be continued here any more.".to_owned(),
            ];
            let action = Action::Pair(link.to_owned());
            self.dialog = Some(Dialog::confirm("Pair with a floon", lines, "Pair", action));
        } else {
            self.start_pairing(link.to_owned());
        }
        None
    }

    /// Pairs through `link`: the other floon's owner is asked.
    pub(super) fn start_pairing(&mut self, link: String) {
        let Some(guest) = &self.options.guest else { return };
        guest.pair(link);
        self.guest.pairing = true;
    }

    /// Stops pairing, or closes what said how it ended.
    pub(super) fn close_pairing(&mut self) {
        if let Some(guest) = &self.options.guest {
            guest.close_pairing();
        }
        self.guest.pairing = false;
    }

    /// Whether the pairing under way, or how it ended, shows.
    pub(super) fn pairing_shown(&self) -> bool {
        self.guest.pairing && self.guest.state.pairing.is_some()
    }

    /// Paired just now: the versions synced on the other computer are
    /// listed at once.
    pub(super) fn on_pairing(&mut self, before: &GuestState) {
        let paired = |state: &GuestState| matches!(state.pairing, Some(Pairing::Paired { .. }));
        if paired(&self.guest.state) && !paired(before) {
            self.engine.send(Command::ListSynced);
        }
    }
}
