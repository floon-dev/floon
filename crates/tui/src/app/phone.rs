//! The phone dialog's behaviour: pairing a phone, allowing it,
//! disconnecting and removing phones; and what changes of the user's
//! devices.

use std::{sync::Arc, time::Instant};

use crossterm::event::{KeyCode, KeyEvent};
use protocol::{Command, DeviceRequest, Devices};

use super::App;
use crate::{
    desktop,
    hit::{Hit, PhoneHit},
    views::{
        self,
        dialog::Dialog,
        phone::{Adding, PhoneDialog},
        toast::{Toast, ToastKind},
    },
    widgets::TextInput,
};

impl App {
    /// Opens the phone dialog; where this window serves no phones, says
    /// why.
    pub(super) fn open_phone(&mut self) {
        if !self.devices.served {
            let lines = [format!(
                "Devices work with the first {} window. Use that one to pair.",
                meta::APP_DISPLAY_NAME
            )];
            self.dialog = Some(Dialog::notice("Devices", &lines));
            return;
        }
        self.phone = Some(PhoneDialog::default());
    }

    /// Takes how the devices are now. A phone that asks opens
    /// the dialog: it waits for the user.
    pub(super) fn on_devices(&mut self, devices: Arc<Devices>) {
        let asked = self.devices.asking.is_some();
        let paired = self.devices.devices.len();
        let pairing = |devices: &Devices| devices.invite.is_some() || devices.asking.is_some();
        let was_pairing = pairing(&self.devices);
        self.devices = devices;
        // The link expired, or the device was answered: back to the devices.
        if was_pairing
            && !pairing(&self.devices)
            && let Some(phone) = &mut self.phone
        {
            phone.adding = None;
        }
        if let Some(asking) = &self.devices.asking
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
        if self.devices.devices.len() > paired
            && let Some(device) = self.devices.devices.last()
        {
            let text = format!("{} is paired", device.name);
            self.toasts.push(Toast::new(text, ToastKind::Info));
        }
        if let Some(phone) = &mut self.phone {
            phone.selected = phone.selected.min(self.devices.devices.len().saturating_sub(1));
        }
    }

    /// Whether the dialog shows how long the link to pair holds.
    pub(super) fn phone_counting_down(&self) -> bool {
        self.phone.is_some() && self.devices.invite.is_some()
    }

    pub(super) fn on_phone_key(&mut self, key: KeyEvent) {
        let asking = self.devices.asking.is_some();
        let adding = self.phone.as_ref().and_then(|phone| phone.adding);
        // The other computer's link is typed or pasted here.
        if !asking
            && adding == Some(Adding::Computer)
            && let Some(phone) = &mut self.phone
            && !matches!(key.code, KeyCode::Esc | KeyCode::Enter)
        {
            if phone.link.handle_key(key) {
                phone.error = None;
            }
            return;
        }
        let selected = self.phone.as_ref().map_or(0, |phone| phone.selected);
        let order = views::phone::listed(&self.devices.devices);
        let at = order.iter().position(|index| *index == selected).unwrap_or(0);
        let hit = match key.code {
            KeyCode::Char('y') | KeyCode::Enter if asking => PhoneHit::Allow,
            KeyCode::Char('n') | KeyCode::Esc if asking => PhoneHit::Deny,
            _ if asking => return,
            KeyCode::Esc if adding.is_some() => PhoneHit::StopPairing,
            KeyCode::Enter if adding == Some(Adding::Computer) => PhoneHit::PairLink,
            KeyCode::Char('c') if adding == Some(Adding::Phone) => PhoneHit::CopyLink,
            _ if adding.is_some() => return,
            KeyCode::Esc | KeyCode::Char('q') => PhoneHit::Close,
            KeyCode::Enter | KeyCode::Char('p') => PhoneHit::AddPhone,
            KeyCode::Char('a') => PhoneHit::AddComputer,
            KeyCode::Up | KeyCode::Char('k') => {
                PhoneHit::Select(order.get(at.saturating_sub(1)).copied().unwrap_or(0))
            }
            KeyCode::Down | KeyCode::Char('j') => PhoneHit::Select(
                order.get((at + 1).min(order.len().saturating_sub(1))).copied().unwrap_or(0),
            ),
            KeyCode::Delete | KeyCode::Backspace => PhoneHit::Remove(selected),
            _ => return,
        };
        self.on_phone(hit);
    }

    /// The other computer's link, pasted while adding a computer.
    pub(super) fn paste_into_phone(&mut self, text: &str) {
        if let Some(phone) = &mut self.phone
            && phone.adding == Some(Adding::Computer)
        {
            phone.link.insert(text.trim());
            phone.error = None;
        }
    }

    /// A click while the phone dialog is open.
    pub(super) fn on_phone_press(&mut self, hit: Option<Hit>) {
        match hit {
            Some(Hit::Phone(hit)) => self.on_phone(hit),
            // Outside, it closes, as Esc; a phone that asks keeps it open.
            Some(Hit::Backdrop) if self.devices.asking.is_none() => {
                let hit = if self.phone.as_ref().is_some_and(|phone| phone.adding.is_some()) {
                    PhoneHit::StopPairing
                } else {
                    PhoneHit::Close
                };
                self.on_phone(hit);
            }
            _ => {}
        }
    }

    fn ask_devices(&mut self, request: DeviceRequest) {
        self.engine.send(Command::Device(request));
    }

    fn on_phone(&mut self, hit: PhoneHit) {
        match hit {
            PhoneHit::AddPhone | PhoneHit::AddComputer => {
                if let Some(phone) = &mut self.phone {
                    let kind =
                        if hit == PhoneHit::AddPhone { Adding::Phone } else { Adding::Computer };
                    phone.adding = Some(kind);
                    phone.link = TextInput::default();
                    phone.error = None;
                }
                self.ask_devices(DeviceRequest::Pair);
            }
            PhoneHit::PairLink => {
                let typed = self.phone.as_ref().map(|phone| phone.link.value().trim());
                let Some(link) = typed.filter(|link| !link.is_empty()).map(String::from) else {
                    return;
                };
                if let Some(error) = self.pair_link(&link) {
                    if let Some(phone) = &mut self.phone {
                        phone.error = Some(error);
                    }
                } else {
                    // Pairing goes on in its own dialog.
                    self.ask_devices(DeviceRequest::StopPairing);
                    self.phone = None;
                }
            }
            PhoneHit::StopPairing => {
                self.ask_devices(DeviceRequest::StopPairing);
                if let Some(phone) = &mut self.phone {
                    phone.adding = None;
                    phone.error = None;
                }
            }
            PhoneHit::CopyLink => {
                let Some(invite) = &self.devices.invite else { return };
                let link = invite.link.clone();
                let computer =
                    self.phone.as_ref().and_then(|phone| phone.adding) == Some(Adding::Computer);
                match self.clipboard.copy(&link) {
                    Ok(()) => {
                        let text = if computer {
                            "Link copied: paste it on your other computer"
                        } else {
                            "Link copied: open it on your phone"
                        };
                        self.toast(text, ToastKind::Info);
                    }
                    Err(err) => self.toast(format!("Copy failed: {err}"), ToastKind::Error),
                }
            }
            PhoneHit::Allow => self.ask_devices(DeviceRequest::Answer { allow: true }),
            PhoneHit::Deny => self.ask_devices(DeviceRequest::Answer { allow: false }),
            PhoneHit::Close => self.phone = None,
            PhoneHit::Select(index) => {
                if let Some(phone) = &mut self.phone {
                    phone.selected = index;
                }
            }
            PhoneHit::Remove(index) => {
                if let Some(device) = self.devices.devices.get(index) {
                    let device = device.id.clone();
                    self.ask_devices(DeviceRequest::Remove { device });
                }
            }
            PhoneHit::Pause(index) => {
                if let Some(device) = self.devices.devices.get(index) {
                    let (device, paused) = (device.id.clone(), !device.paused);
                    self.ask_devices(DeviceRequest::Pause { device, paused });
                }
            }
        }
    }
}
