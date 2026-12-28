//! The Connect dialog's behaviour: pairing a device, allowing it, letting
//! it in and removing it; following a link from elsewhere; and what
//! changes of the user's devices.

use std::{sync::Arc, time::Instant};

use crossterm::event::{KeyCode, KeyEvent};
use e2e::link::Purpose;
use protocol::{Command, DeviceRequest, Devices};

use super::App;
use crate::{
    desktop,
    hit::{ConnectHit, Hit},
    views::{
        connect::{Adding, ConnectDialog, Focus},
        dialog::Dialog,
        toast::{Toast, ToastKind},
    },
};

impl App {
    /// Opens the Connect dialog; where this window connects nothing, says
    /// why.
    pub(super) fn open_connect(&mut self) {
        if !self.devices.served {
            let lines = [format!(
                "Connecting works in the first {} window. Use that one.",
                meta::APP_DISPLAY_NAME
            )];
            self.dialog = Some(Dialog::notice("Connect", &lines));
            return;
        }
        self.connect = Some(ConnectDialog::default());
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
            && let Some(connect) = &mut self.connect
        {
            connect.adding = None;
        }
        if let Some(asking) = &self.devices.asking
            && !asked
        {
            if self.connect.is_none() {
                self.connect = Some(ConnectDialog::default());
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
        if let Some(connect) = &mut self.connect {
            connect.keep_focus(&self.devices.devices);
        }
    }

    /// Whether the dialog shows how long the link to pair holds.
    pub(super) fn invite_counting_down(&self) -> bool {
        self.connect.is_some() && self.devices.invite.is_some()
    }

    pub(super) fn on_connect_key(&mut self, key: KeyEvent) {
        let Some(connect) = &mut self.connect else { return };
        let devices = &self.devices.devices;
        let hit = match (key.code, connect.adding) {
            (code, _) if self.devices.asking.is_some() => match code {
                KeyCode::Char('y') | KeyCode::Enter => ConnectHit::Allow,
                KeyCode::Char('n') | KeyCode::Esc => ConnectHit::Deny,
                _ => return,
            },
            (KeyCode::Esc, Some(_)) => ConnectHit::StopPairing,
            (KeyCode::Char('c'), Some(_)) | (KeyCode::Enter, Some(Adding::Computer)) => {
                ConnectHit::CopyLink
            }
            (_, Some(_)) => return,
            (KeyCode::Esc, None) => ConnectHit::Close,
            (KeyCode::Up, None) => return connect.step(-1, false, devices),
            (KeyCode::Down, None) => return connect.step(1, false, devices),
            (KeyCode::BackTab, None) => return connect.step(-1, true, devices),
            (KeyCode::Tab, None) => return connect.step(1, true, devices),
            (code, None) => match (connect.focus, code) {
                (Focus::AddPhone, KeyCode::Enter) => ConnectHit::AddPhone,
                (Focus::AddComputer, KeyCode::Enter) => ConnectHit::AddComputer,
                (Focus::Link, KeyCode::Enter) => ConnectHit::FollowLink,
                (Focus::Device(index), KeyCode::Delete | KeyCode::Backspace) => {
                    ConnectHit::Remove(index)
                }
                _ => return connect.type_key(key),
            },
        };
        self.on_connect(hit);
    }

    fn focus_connect(&mut self, focus: Focus) {
        if let Some(connect) = &mut self.connect {
            connect.focus = focus;
        }
    }

    /// A link pasted goes into its field, also while a device is being
    /// added; not while one asks, which waits for its answer.
    pub(super) fn paste_into_connect(&mut self, text: &str) {
        if self.devices.asking.is_some() {
            return;
        }
        if self.connect.as_ref().is_some_and(|connect| connect.adding.is_some()) {
            self.on_connect(ConnectHit::StopPairing);
        }
        if let Some(connect) = &mut self.connect {
            connect.paste(text);
        }
    }

    /// Joins or pairs with the link in the field; says there what is wrong
    /// with it.
    fn follow_link(&mut self) {
        let Some(connect) = &self.connect else { return };
        let link = connect.link.value().trim().to_owned();
        if link.is_empty() {
            return;
        }
        let error = match Purpose::of(&link) {
            Some(Purpose::Join) => self.join_link(&link),
            Some(Purpose::Pair) => self.pair_link(&link),
            None => Some("That isn't a link from floon. Copy it again, all of it.".into()),
        };
        match (error, &mut self.connect) {
            (Some(error), Some(connect)) => connect.error = Some(error),
            // It goes on in a dialog of its own.
            _ => self.connect = None,
        }
    }

    /// A click while the Connect dialog is open.
    pub(super) fn on_connect_press(&mut self, hit: Option<Hit>) {
        match hit {
            Some(Hit::Connect(hit)) => self.on_connect(hit),
            // Outside, it closes, as Esc; a phone that asks keeps it open.
            Some(Hit::Backdrop) if self.devices.asking.is_none() => {
                let hit = if self.connect.as_ref().is_some_and(|connect| connect.adding.is_some()) {
                    ConnectHit::StopPairing
                } else {
                    ConnectHit::Close
                };
                self.on_connect(hit);
            }
            _ => {}
        }
    }

    fn ask_devices(&mut self, request: DeviceRequest) {
        self.engine.send(Command::Device(request));
    }

    fn on_connect(&mut self, hit: ConnectHit) {
        match hit {
            ConnectHit::AddPhone | ConnectHit::AddComputer => {
                if let Some(connect) = &mut self.connect {
                    let kind =
                        if hit == ConnectHit::AddPhone { Adding::Phone } else { Adding::Computer };
                    connect.adding = Some(kind);
                    connect.copied = false;
                    connect.error = None;
                }
                self.ask_devices(DeviceRequest::Pair);
            }
            ConnectHit::StopPairing => {
                self.ask_devices(DeviceRequest::StopPairing);
                if let Some(connect) = &mut self.connect {
                    connect.adding = None;
                    connect.error = None;
                }
            }
            ConnectHit::CopyLink => {
                let Some(invite) = &self.devices.invite else { return };
                let link = invite.link.clone();
                let computer = self.connect.as_ref().and_then(|connect| connect.adding)
                    == Some(Adding::Computer);
                match self.clipboard.copy(&link) {
                    Ok(()) => {
                        if let Some(connect) = &mut self.connect {
                            connect.copied = true;
                        }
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
            ConnectHit::Allow => self.ask_devices(DeviceRequest::Answer { allow: true }),
            ConnectHit::Deny => self.ask_devices(DeviceRequest::Answer { allow: false }),
            ConnectHit::Close => self.connect = None,
            ConnectHit::Select(index) => self.focus_connect(Focus::Device(index)),
            ConnectHit::Link => self.focus_connect(Focus::Link),
            ConnectHit::FollowLink => self.follow_link(),
            ConnectHit::Remove(index) => {
                if let Some(device) = self.devices.devices.get(index) {
                    let device = device.id.clone();
                    self.ask_devices(DeviceRequest::Remove { device });
                }
            }
            ConnectHit::Pause(index) => {
                if let Some(device) = self.devices.devices.get(index) {
                    let (device, paused) = (device.id.clone(), !device.paused);
                    self.ask_devices(DeviceRequest::Pause { device, paused });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crossterm::event::KeyModifiers;
    use protocol::{DeviceId, PairedDevice, Visits};

    use super::*;
    use crate::app::testing::TestApp;

    /// A link of floon's: what it is for, a relay, a key and a secret.
    fn link(path: &str) -> String {
        let relay = "d3NzOi8vcmVsYXkuZXhhbXBsZQ";
        let (key, secret) = ("AQEB".repeat(10) + "AQE", "AgIC".repeat(10) + "AgI");
        format!("https://floon.example/{path}#1.{relay}.{key}.{secret}")
    }

    /// The dialog, opened with phones and computers in turn.
    fn opened(size: (u16, u16), devices: usize) -> TestApp {
        let mut test = TestApp::new(size, &[]);
        let devices = (0..devices)
            .map(|index| PairedDevice {
                id: DeviceId(format!("{index}")),
                name: format!("device {index}"),
                platform: if index % 2 == 0 { "floon" } else { "android" }.into(),
                connected: false,
                seen: None,
                paused: false,
            })
            .collect();
        test.app.on_devices(Arc::new(Devices { served: true, devices, ..Devices::default() }));
        let me = Some("Vera".to_owned());
        test.app.on_visits(Arc::new(Visits { served: true, me, ..Visits::default() }));
        test.app.open_connect();
        test.settle();
        test
    }

    fn focus(test: &TestApp) -> Focus {
        test.app.connect.as_ref().expect("the dialog is open").focus
    }

    #[test]
    fn the_keys_go_through_the_devices_the_ways_and_the_link() {
        let mut test = opened((100, 40), 2);
        assert_eq!(focus(&test), Focus::AddPhone);
        // Phones come first, so the computer is the nearest above.
        test.key(KeyCode::Up);
        assert_eq!(focus(&test), Focus::Device(0));
        test.key(KeyCode::Up);
        test.key(KeyCode::Up);
        assert_eq!(focus(&test), Focus::Device(1));
        test.key(KeyCode::BackTab);
        assert_eq!(focus(&test), Focus::Link);
        test.key(KeyCode::Down);
        assert_eq!(focus(&test), Focus::Link);
        test.key(KeyCode::Tab);
        assert_eq!(focus(&test), Focus::Device(1));
        // The device is gone: the keys stay in the list, then leave it.
        let one = |devices| Arc::new(Devices { served: true, devices, ..Devices::default() });
        test.app.on_devices(one(test.app.devices.devices[..1].to_vec()));
        assert_eq!(focus(&test), Focus::Device(0));
        test.app.on_devices(one(Vec::new()));
        assert_eq!(focus(&test), Focus::AddPhone);
    }

    #[test]
    fn a_link_is_followed_to_where_it_leads() {
        let mut test = opened((100, 40), 0);
        test.app.paste_into_connect("nonsense");
        assert_eq!(focus(&test), Focus::Link);
        test.key(KeyCode::Enter);
        assert!(test.app.connect.as_ref().unwrap().error.is_some());
        // A whole link takes the place of what was there.
        test.app.paste_into_connect(&format!(" {}\n", link("join")));
        assert!(test.app.connect.as_ref().unwrap().error.is_none());
        test.key(KeyCode::Enter);
        assert!(test.app.connect.is_none() && test.app.guest.joining);

        // While a computer is added here, the other's link counts too.
        let mut test = opened((100, 40), 0);
        test.click(Hit::Connect(ConnectHit::AddComputer));
        assert_eq!(test.app.connect.as_ref().unwrap().adding, Some(Adding::Computer));
        test.app.paste_into_connect(&link("pair"));
        assert_eq!(test.app.connect.as_ref().unwrap().adding, None);
        test.settle();
        test.click(Hit::Connect(ConnectHit::FollowLink));
        assert!(test.app.connect.is_none() && test.app.guest.pairing);
    }

    #[test]
    fn typing_goes_to_the_link_but_shortcuts_do_not() {
        let mut test = opened((100, 40), 1);
        test.press(KeyCode::Char('p'), KeyModifiers::ALT);
        test.press(KeyCode::Char('a'), KeyModifiers::CONTROL);
        test.key(KeyCode::Left);
        assert_eq!(focus(&test), Focus::AddPhone);
        test.key(KeyCode::Char('h'));
        assert_eq!(focus(&test), Focus::Link);
        assert_eq!(test.app.connect.as_ref().unwrap().link.value(), "h");
    }

    #[test]
    fn many_devices_leave_room_for_the_rest() {
        let mut test = opened((80, 24), 20);
        let shows = |test: &TestApp, hit| test.app.hits.area_of(Hit::Connect(hit)).is_some();
        for _ in 0..21 {
            for hit in [ConnectHit::AddPhone, ConnectHit::Link, ConnectHit::Close] {
                assert!(shows(&test, hit));
            }
            if let Focus::Device(index) = focus(&test) {
                assert!(shows(&test, ConnectHit::Select(index)), "device {index}");
            }
            test.key(KeyCode::Up);
        }
    }
}
