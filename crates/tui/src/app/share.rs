//! The Share dialog's behaviour: opening a link to join a session,
//! answering who asks to join or to write, letting guests write and
//! removing them; and what the engine says of sharing.

use std::{sync::Arc, time::Instant};

use crossterm::event::{KeyCode, KeyEvent};
use model::{PaneId, PersonId};
use protocol::{Ask, AskId, AskKind, Command, Invite, Presence};

use super::App;
use crate::{
    actions::Action,
    desktop,
    hit::{Hit, ShareHit},
    sharing::{Sharing, asker},
    views::{
        dialog::Dialog,
        share::ShareDialog,
        toast::{Toast, ToastKind},
    },
};

impl App {
    /// Opens the Share dialog of `pane`; a session not shared yet gets a
    /// link to join at once. Where this window serves no guests, says why.
    pub(super) fn open_share(&mut self, pane: PaneId) {
        if self.options.remote.is_none() {
            let lines = [format!(
                "Sharing works with the first {} window. Use that one to share.",
                meta::APP_DISPLAY_NAME
            )];
            self.dialog = Some(Dialog::notice("Share", &lines));
            return;
        }
        let shared = self.workspace.find_pane(pane).is_some_and(|(_, _, p)| p.share.is_some());
        if !shared && self.sharing.invite(pane).is_none() {
            self.engine.send(Command::Share { pane });
        }
        self.share = Some(ShareDialog { pane, selected: 0 });
    }

    /// Takes what the engine says of sharing now. Something new asked
    /// opens the dialog: it waits for the user.
    pub(super) fn on_sharing(
        &mut self,
        invites: Arc<Vec<Invite>>,
        asks: Arc<Vec<Ask>>,
        presence: Arc<Presence>,
    ) {
        let new: Vec<Ask> = asks
            .iter()
            .filter(|ask| !self.sharing.asks.iter().any(|known| known.id == ask.id))
            .cloned()
            .collect();
        self.sharing = Sharing { invites, asks, presence };
        let Some(ask) = new.first() else { return };
        if self.share.is_none() && self.phone.is_none() {
            self.share = Some(ShareDialog { pane: ask.pane, selected: 0 });
            self.popped_up = Some(Instant::now());
        }
        if !self.window_focused {
            let who = asker(ask, &self.workspace);
            let title = match ask.kind {
                AskKind::Join { .. } => format!("{who} wants to join"),
                AskKind::Write { .. } => format!("{who} asks to write"),
            };
            desktop::notify(&title, "Answer in floon");
        }
    }

    /// The owner let someone in: says who.
    pub(super) fn on_joined(&mut self, ask: AskId, person: Option<PersonId>) {
        let Some(person) = person else { return };
        let name = self.workspace.person(person).map(|person| person.name.clone()).or_else(|| {
            let ask = self.sharing.asks.iter().find(|known| known.id == ask)?;
            Some(asker(ask, &self.workspace))
        });
        let text = format!("{} joined", name.as_deref().unwrap_or("A guest"));
        self.toasts.push(Toast::new(text, ToastKind::Info));
    }

    /// Whether the dialog shows how long a link holds.
    pub(super) fn share_counting_down(&self) -> bool {
        self.share.as_ref().is_some_and(|share| self.sharing.invite(share.pane).is_some())
    }

    /// Closes the dialog of a session closed.
    pub(super) fn forget_closed_share(&mut self) {
        if let Some(share) = &self.share
            && self.workspace.find_pane(share.pane).is_none()
        {
            self.share = None;
        }
    }

    pub(super) fn on_share_key(&mut self, key: KeyEvent) {
        let Some(share) = &self.share else { return };
        let pane = share.pane;
        let selected = share.selected;
        let guests = self.sharing.guests(&self.workspace, pane).len();
        let asking = self.sharing.asks(pane).next().is_some();
        let linked = self.sharing.invite(pane).is_some_and(|invite| invite.link.is_some());
        let hit = match key.code {
            KeyCode::Char('y') | KeyCode::Enter if asking => ShareHit::Allow,
            KeyCode::Char('n') if asking => ShareHit::Deny,
            KeyCode::Esc | KeyCode::Char('q') => ShareHit::Close,
            _ if asking => return,
            KeyCode::Enter | KeyCode::Char('c') if linked => ShareHit::CopyLink,
            KeyCode::Enter | KeyCode::Char('i') => ShareHit::Invite,
            KeyCode::Up | KeyCode::Char('k') => ShareHit::Select(selected.saturating_sub(1)),
            KeyCode::Down | KeyCode::Char('j') => {
                ShareHit::Select((selected + 1).min(guests.saturating_sub(1)))
            }
            KeyCode::Char('w') if guests > 0 => ShareHit::Writing(selected),
            KeyCode::Char('a') if guests > 0 => ShareHit::WebApp,
            KeyCode::Delete | KeyCode::Backspace if guests > 0 => ShareHit::Remove(selected),
            _ => return,
        };
        self.on_share(hit);
    }

    /// A click while the Share dialog is open; outside, it closes.
    pub(super) fn on_share_press(&mut self, hit: Option<Hit>) {
        match hit {
            Some(Hit::Share(hit)) => self.on_share(hit),
            Some(Hit::Backdrop) => self.on_share(ShareHit::Close),
            _ => {}
        }
    }

    fn on_share(&mut self, hit: ShareHit) {
        let Some(share) = &mut self.share else { return };
        let pane = share.pane;
        let guests = self.sharing.guests(&self.workspace, pane);
        let command = match hit {
            ShareHit::Invite => Command::Share { pane },
            ShareHit::CopyLink => {
                let Some(link) = self.sharing.invite(pane).and_then(|i| i.link.clone()) else {
                    return;
                };
                match self.clipboard.copy(&link) {
                    Ok(()) => self.toast("Link copied", ToastKind::Info),
                    Err(err) => self.toast(format!("Copy failed: {err}"), ToastKind::Error),
                }
                return;
            }
            ShareHit::Allow | ShareHit::Deny => {
                let Some(ask) = self.sharing.asks(pane).next() else { return };
                let id = ask.id;
                if hit == ShareHit::Deny {
                    Command::Deny { ask: id }
                } else if let AskKind::Write { person } = ask.kind {
                    self.let_write(person, Command::Allow { ask: id });
                    return;
                } else {
                    Command::Allow { ask: id }
                }
            }
            ShareHit::Select(index) => {
                share.selected = index;
                return;
            }
            ShareHit::Writing(index) => {
                let Some(guest) = guests.get(index) else { return };
                if guest.writes {
                    Command::TakeWriting { pane }
                } else {
                    let person = guest.person;
                    self.let_write(person, Command::GiveWriting { pane, person });
                    return;
                }
            }
            ShareHit::Remove(index) => {
                let Some(guest) = guests.get(index) else { return };
                share.selected = index.min(guests.len().saturating_sub(2));
                Command::RemoveGuest { pane, person: guest.person }
            }
            ShareHit::StopSharing => {
                // Its invite ends with it.
                self.share = None;
                Command::StopSharing { pane }
            }
            ShareHit::WebApp => {
                let Some((_, shared)) = Sharing::web_app(&self.workspace, pane) else { return };
                Command::ShareWebApp { pane, shared: !shared }
            }
            ShareHit::Close => {
                self.share = None;
                return;
            }
        };
        self.engine.send(command);
    }

    /// Lets `person` write with `command`. The first time, the user is
    /// told what that means and confirms: writing runs commands on this
    /// computer, as the user.
    fn let_write(&mut self, person: PersonId, command: Command) {
        if !self.told_of_writing.insert(person) {
            self.engine.send(command);
            return;
        }
        let name = self.workspace.person(person).map_or("They", |person| person.name.as_str());
        let lines = vec![
            format!("{name} can then type in this session and answer the agent."),
            "That runs commands on this computer, as you.".to_owned(),
            "You can take writing back at any time.".to_owned(),
        ];
        let action = Action::Command(command);
        self.dialog = Some(Dialog::confirm("Let write?", lines, "Let write", action));
    }
}
