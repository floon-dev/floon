//! The phone dialog's behaviour: pairing a phone, allowing it,
//! disconnecting and removing phones; and what changes in the remote
//! service show.

use std::{sync::Arc, time::Instant};

use crossterm::event::{KeyCode, KeyEvent};

use super::App;
use crate::{
    desktop,
    hit::{Hit, PhoneHit},
    views::{
        dialog::Dialog,
        phone::PhoneDialog,
        toast::{Toast, ToastKind},
    },
};

impl App {
    /// Opens the phone dialog; where this window serves no phones, says
    /// why.
    pub(super) fn open_phone(&mut self) {
        if self.options.remote.is_none() {
            let lines = [format!(
                "Devices work with the first {} window. Use that one to pair.",
                meta::APP_DISPLAY_NAME
            )];
            self.dialog = Some(Dialog::notice("Devices", &lines));
            return;
        }
        self.phone = Some(PhoneDialog::default());
    }

    /// Takes what the remote service shows now. A phone that asks opens
    /// the dialog: it waits for the user.
    pub(super) fn on_remote_state(&mut self, state: Arc<remote::RemoteState>) {
        let asked = self.remote.asking.is_some();
        let paired = self.remote.devices.len();
        self.remote = state;
        if let Some(asking) = &self.remote.asking
            && !asked
        {
            if self.phone.is_none() {
                self.phone = Some(PhoneDialog::default());
                self.popped_up = Some(Instant::now());
            }
            if !self.window_focused {
                desktop::notify(&format!("{} wants to pair", asking.name), "Allow it in floon");
            }
        }
        if self.remote.devices.len() > paired
            && let Some(device) = self.remote.devices.last()
        {
            let text = format!("{} is paired", device.name);
            self.toasts.push(Toast::new(text, ToastKind::Info));
        }
        if let Some(phone) = &mut self.phone {
            phone.selected = phone.selected.min(self.remote.devices.len().saturating_sub(1));
        }
    }

    /// Whether the dialog shows how long the code to scan is valid.
    pub(super) fn phone_counting_down(&self) -> bool {
        self.phone.is_some() && self.remote.invite.is_some()
    }

    pub(super) fn on_phone_key(&mut self, key: KeyEvent) {
        let asking = self.remote.asking.is_some();
        let pairing = self.remote.invite.is_some();
        let hit = match key.code {
            KeyCode::Char('y') | KeyCode::Enter if asking => PhoneHit::Allow,
            KeyCode::Char('n') | KeyCode::Esc if asking => PhoneHit::Deny,
            KeyCode::Esc if pairing => PhoneHit::StopPairing,
            KeyCode::Char('c') if pairing => PhoneHit::CopyLink,
            _ if asking || pairing => return,
            KeyCode::Esc | KeyCode::Char('q') => PhoneHit::Close,
            KeyCode::Enter | KeyCode::Char('p') => PhoneHit::Pair,
            KeyCode::Char('l') => PhoneHit::PasteLink,
            KeyCode::Up | KeyCode::Char('k') => {
                let selected = self.phone.as_ref().map_or(0, |phone| phone.selected);
                PhoneHit::Select(selected.saturating_sub(1))
            }
            KeyCode::Down | KeyCode::Char('j') => {
                let selected = self.phone.as_ref().map_or(0, |phone| phone.selected);
                PhoneHit::Select((selected + 1).min(self.remote.devices.len().saturating_sub(1)))
            }
            KeyCode::Delete | KeyCode::Backspace => {
                PhoneHit::Remove(self.phone.as_ref().map_or(0, |phone| phone.selected))
            }
            KeyCode::Char('d') => {
                PhoneHit::Pause(self.phone.as_ref().map_or(0, |phone| phone.selected))
            }
            _ => return,
        };
        self.on_phone(hit);
    }

    /// A click while the phone dialog is open.
    pub(super) fn on_phone_press(&mut self, hit: Option<Hit>) {
        match hit {
            Some(Hit::Phone(hit)) => self.on_phone(hit),
            // Outside, it closes, as Esc; a phone that asks keeps it open.
            Some(Hit::Backdrop) if self.remote.asking.is_none() => {
                let hit = if self.remote.invite.is_some() {
                    PhoneHit::StopPairing
                } else {
                    PhoneHit::Close
                };
                self.on_phone(hit);
            }
            _ => {}
        }
    }

    fn on_phone(&mut self, hit: PhoneHit) {
        if hit == PhoneHit::PasteLink {
            self.phone = None;
            self.open_pair_link();
            return;
        }
        let Some(remote) = &self.options.remote else { return };
        match hit {
            PhoneHit::Pair => remote.pair(),
            PhoneHit::PasteLink => {}
            PhoneHit::StopPairing => remote.stop_pairing(),
            PhoneHit::CopyLink => {
                let Some(invite) = &self.remote.invite else { return };
                let link = invite.link.clone();
                match self.clipboard.copy(&link) {
                    Ok(()) => {
                        let text =
                            "Link copied: paste it in the app, or in floon on your other computer";
                        self.toast(text, ToastKind::Info);
                    }
                    Err(err) => self.toast(format!("Copy failed: {err}"), ToastKind::Error),
                }
            }
            PhoneHit::Allow => remote.decide(true),
            PhoneHit::Deny => remote.decide(false),
            PhoneHit::Close => self.phone = None,
            PhoneHit::Select(index) => {
                if let Some(phone) = &mut self.phone {
                    phone.selected = index;
                }
            }
            PhoneHit::Remove(index) => {
                if let Some(device) = self.remote.devices.get(index) {
                    remote.remove(device.key);
                }
            }
            PhoneHit::Pause(index) => {
                if let Some(device) = self.remote.devices.get(index) {
                    remote.pause(device.key, !device.paused);
                }
            }
        }
    }
}
