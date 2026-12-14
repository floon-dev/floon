//! The devices paired with floon, kept in floon's data folder: the
//! owner's, and the guests' that joined a shared session.

use std::path::{Path, PathBuf};

use model::PersonId;
use protocol::{Grant, wire::PushAddress};
use relay::wire::Key;
use serde::{Deserialize, Serialize};

/// A paired device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub key: Key,
    /// As the device calls itself, e.g. "Pixel 9".
    pub name: String,
    /// `ios`, `android`, …
    pub platform: String,
    /// The guest it belongs to; none for the owner's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guest: Option<PersonId>,
    /// When it paired, in seconds since 1970.
    pub paired: u64,
    /// When it was last connected, in seconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<u64>,
    /// Disconnected by the user: it stays paired but may not connect until
    /// the user lets it in again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paused: bool,
    /// Where its push service reaches it, for notifications while its app
    /// is not open; as the device last said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<PushAddress>,
}

impl Device {
    /// What it may do: everything for the owner's, a guest's sessions for
    /// a guest's.
    #[must_use]
    pub fn grant(&self) -> Grant {
        self.guest.map_or(Grant::Owner, Grant::Guest)
    }
}

/// The paired devices, and where they are kept.
#[derive(Debug)]
pub struct Devices {
    path: PathBuf,
    list: Vec<Device>,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    devices: Vec<Device>,
}

impl Devices {
    /// The devices kept at `path`; none if there is no file yet.
    pub fn load(path: &Path) -> std::io::Result<Self> {
        let list = match std::fs::read(path) {
            Ok(bytes) => {
                serde_json::from_slice::<Saved>(&bytes)
                    .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?
                    .devices
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(err) => return Err(err),
        };
        Ok(Self { path: path.to_owned(), list })
    }

    #[must_use]
    pub fn list(&self) -> &[Device] {
        &self.list
    }

    #[must_use]
    pub fn get(&self, key: Key) -> Option<&Device> {
        self.list.iter().find(|device| device.key == key)
    }

    /// The keys of the devices that may connect: all but those paused,
    /// and of the guests' only those `in_a_session` says are in one.
    #[must_use]
    pub fn allowed(&self, in_a_session: impl Fn(PersonId) -> bool) -> Vec<Key> {
        self.list
            .iter()
            .filter(|device| !device.paused && device.guest.is_none_or(&in_a_session))
            .map(|device| device.key)
            .collect()
    }

    /// Adds `device`, in place of an earlier pairing of the same key.
    pub fn add(&mut self, device: Device) -> std::io::Result<()> {
        self.list.retain(|known| known.key != device.key);
        self.list.push(device);
        self.save()
    }

    /// Removes the device with `key`; whether there was one.
    pub fn remove(&mut self, key: Key) -> std::io::Result<bool> {
        let before = self.list.len();
        self.list.retain(|known| known.key != key);
        if self.list.len() == before {
            return Ok(false);
        }
        self.save().map(|()| true)
    }

    /// Keeps the device with `key` from connecting, or lets it in again.
    pub fn pause(&mut self, key: Key, paused: bool) -> std::io::Result<()> {
        let Some(device) = self.list.iter_mut().find(|device| device.key == key) else {
            return Ok(());
        };
        if device.paused == paused {
            return Ok(());
        }
        device.paused = paused;
        self.save()
    }

    /// Keeps where the device with `key` is reached with notifications.
    pub fn set_push(&mut self, key: Key, push: Option<PushAddress>) -> std::io::Result<()> {
        let Some(device) = self.list.iter_mut().find(|device| device.key == key) else {
            return Ok(());
        };
        if device.push == push {
            return Ok(());
        }
        device.push = push;
        self.save()
    }

    /// Notes that the device with `key` was connected at `now`.
    pub fn seen(&mut self, key: Key, now: u64) -> std::io::Result<()> {
        let Some(device) = self.list.iter_mut().find(|device| device.key == key) else {
            return Ok(());
        };
        device.seen = Some(now);
        self.save()
    }

    fn save(&self) -> std::io::Result<()> {
        let saved = Saved { devices: self.list.clone() };
        let json = serde_json::to_vec_pretty(&saved).expect("devices serialize");
        store::write_atomic(&self.path, &json)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn device(key: u8) -> Device {
        Device {
            key: Key([key; 32]),
            name: "Pixel".into(),
            platform: "android".into(),
            guest: None,
            paired: 1,
            seen: None,
            paused: false,
            push: None,
        }
    }

    #[test]
    fn devices_paired_before_guests_are_the_owners() {
        let json = r#"{"devices":[{"key":"AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE","name":"Pixel","platform":"android","person":"owner","role":"owner","scope":{"kind":"all"},"paired":1}]}"#;
        let saved: Saved = serde_json::from_str(json).unwrap();
        assert_eq!(saved.devices[0].grant(), Grant::Owner);
    }

    #[test]
    fn a_guests_device_may_connect_while_they_are_in_a_session() {
        let dir = tempfile::tempdir().unwrap();
        let mut devices = Devices::load(&dir.path().join("devices.json")).unwrap();
        let ana = PersonId::new();
        devices.add(device(1)).unwrap();
        devices.add(Device { guest: Some(ana), ..device(2) }).unwrap();
        assert_eq!(devices.get(Key([2; 32])).unwrap().grant(), Grant::Guest(ana));
        assert_eq!(devices.allowed(|person| person == ana), [Key([1; 32]), Key([2; 32])]);
        assert_eq!(devices.allowed(|_| false), [Key([1; 32])]);
    }

    #[test]
    fn devices_are_kept_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("devices.json");
        let mut devices = Devices::load(&path).unwrap();
        devices.add(device(1)).unwrap();
        devices.add(device(2)).unwrap();
        devices.seen(Key([2; 32]), 5).unwrap();
        let loaded = Devices::load(&path).unwrap();
        assert_eq!(loaded.allowed(|_| true), [Key([1; 32]), Key([2; 32])]);
        assert_eq!(loaded.get(Key([2; 32])).unwrap().seen, Some(5));
        assert!(devices.remove(Key([1; 32])).unwrap());
        assert!(!devices.remove(Key([1; 32])).unwrap());
        assert_eq!(Devices::load(&path).unwrap().allowed(|_| true), [Key([2; 32])]);
    }

    #[test]
    fn paused_devices_stay_paired_but_are_not_allowed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("devices.json");
        let mut devices = Devices::load(&path).unwrap();
        devices.add(device(1)).unwrap();
        devices.add(device(2)).unwrap();
        devices.pause(Key([1; 32]), true).unwrap();
        let loaded = Devices::load(&path).unwrap();
        assert_eq!(loaded.list().len(), 2);
        assert_eq!(loaded.allowed(|_| true), [Key([2; 32])]);
        devices.pause(Key([1; 32]), false).unwrap();
        assert_eq!(Devices::load(&path).unwrap().allowed(|_| true), [Key([1; 32]), Key([2; 32])]);
    }
}
