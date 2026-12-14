//! Who is connected and who may reach whom: the relay's whole state, kept
//! in memory only. A floon says which devices may reach it each time it
//! connects, so nothing needs to outlive the process.
//!
//! Two keys are linked when a floon allows a device that watches it, or a
//! device paired with one of the floon's invites and is still connected. Each change
//! returns what to tell whom; sending it is the caller's.

use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use crate::wire::{FromRelay, Key, RelayError, Token};

/// How long an invite to pair can be used, from when the floon registered
/// it last: at least as long as floon keeps one open (`protocol`'s
/// `INVITE_FOR`), which registers it again when it keeps it longer.
pub const INVITE_FOR: Duration = Duration::from_secs(5 * 60);

/// Invites a floon may have open at once.
pub const MAX_INVITES: usize = 4;

/// Keys a floon may allow, and a device watch.
pub const MAX_LINKS: usize = 256;

/// What to tell whom.
pub type Notices = Vec<(Key, FromRelay)>;

/// A connected key, and where its messages go.
#[derive(Debug)]
struct Peer<Out> {
    /// Tells this connection from an earlier one of the same key.
    connection: u64,
    out: Out,
    /// Of a floon: the devices it allows.
    allows: HashSet<Key>,
    /// Of a floon: the devices that paired with an invite, while they
    /// stay connected.
    guests: HashSet<Key>,
    /// Of a floon: its open invites, and when each was made.
    invites: HashMap<Token, Instant>,
    /// Of a device: the floons it works with.
    watching: HashSet<Key>,
}

/// The connected keys.
#[derive(Debug)]
pub struct Peers<Out> {
    peers: HashMap<Key, Peer<Out>>,
    /// The devices watching each floon, online or not.
    watchers: HashMap<Key, HashSet<Key>>,
}

impl<Out> Default for Peers<Out> {
    fn default() -> Self {
        Self { peers: HashMap::new(), watchers: HashMap::new() }
    }
}

impl<Out> Peers<Out> {
    /// Connects `key`. An earlier connection of the same key is replaced:
    /// its out is returned, to end it.
    pub fn join(&mut self, key: Key, connection: u64, out: Out) -> (Option<Out>, Notices) {
        let mut notices = Vec::new();
        let replaced = self.peers.contains_key(&key).then(|| {
            notices = self.leave_now(key);
            self.peers.remove(&key).map(|peer| peer.out)
        });
        let peer = Peer {
            connection,
            out,
            allows: HashSet::new(),
            guests: HashSet::new(),
            invites: HashMap::new(),
            watching: HashSet::new(),
        };
        self.peers.insert(key, peer);
        (replaced.flatten(), notices)
    }

    /// Disconnects `key`, if `connection` is still its own.
    pub fn leave(&mut self, key: Key, connection: u64) -> Notices {
        if self.peers.get(&key).is_none_or(|peer| peer.connection != connection) {
            return Vec::new();
        }
        let notices = self.leave_now(key);
        self.peers.remove(&key);
        notices
    }

    /// Tells the linked keys that `key` leaves, and forgets what it
    /// watched and who were its guests.
    fn leave_now(&mut self, key: Key) -> Notices {
        let Some(peer) = self.peers.get(&key) else { return Vec::new() };
        // Only these can be linked with it.
        let near: HashSet<Key> = peer
            .allows
            .iter()
            .chain(&peer.guests)
            .chain(&peer.watching)
            .chain(self.watchers.get(&key).into_iter().flatten())
            .copied()
            .collect();
        let notices = near
            .into_iter()
            .filter(|other| self.peers.contains_key(other) && self.linked(key, *other))
            .map(|other| (other, FromRelay::Offline { key }))
            .collect();
        let Some(peer) = self.peers.get_mut(&key) else { return notices };
        let watching = std::mem::take(&mut peer.watching);
        peer.guests.clear();
        for floon in watching {
            self.unwatch(key, floon);
            // Where it paired, it is a stranger again.
            if let Some(floon) = self.peers.get_mut(&floon) {
                floon.guests.remove(&key);
            }
        }
        notices
    }

    /// Sets the devices `floon` allows.
    pub fn allow(&mut self, floon: Key, keys: Vec<Key>) -> Result<Notices, RelayError> {
        if keys.len() > MAX_LINKS {
            return Err(RelayError::TooMuch);
        }
        if !self.peers.contains_key(&floon) {
            return Ok(Vec::new());
        }
        let before = self.linked_devices(floon);
        if let Some(peer) = self.peers.get_mut(&floon) {
            peer.allows = keys.into_iter().collect();
        }
        let after = self.linked_devices(floon);
        let mut notices = Vec::new();
        for device in after.difference(&before) {
            notices.push((floon, FromRelay::Online { key: *device }));
            notices.push((*device, FromRelay::Online { key: floon }));
        }
        for device in before.difference(&after) {
            notices.push((floon, FromRelay::Offline { key: *device }));
            notices.push((*device, FromRelay::Offline { key: floon }));
        }
        Ok(notices)
    }

    /// The devices that are online, watch `floon` and are linked with it.
    fn linked_devices(&self, floon: Key) -> HashSet<Key> {
        self.watchers
            .get(&floon)
            .into_iter()
            .flatten()
            .copied()
            .filter(|device| self.peers.contains_key(device) && self.linked(floon, *device))
            .collect()
    }

    /// Opens an invite of `floon`'s, or keeps one open longer.
    pub fn invite(&mut self, floon: Key, token: Token, now: Instant) -> Result<(), RelayError> {
        let Some(peer) = self.peers.get_mut(&floon) else { return Ok(()) };
        peer.invites.retain(|_, made| now.duration_since(*made) < INVITE_FOR);
        if peer.invites.len() >= MAX_INVITES && !peer.invites.contains_key(&token) {
            return Err(RelayError::TooMuch);
        }
        peer.invites.insert(token, now);
        Ok(())
    }

    /// Links `device` with `floon` for as long as it stays connected, if
    /// the floon invited with `token`. The invite is used up.
    pub fn pair(
        &mut self,
        device: Key,
        floon: Key,
        token: Token,
        now: Instant,
    ) -> Result<Notices, RelayError> {
        let invited = self.peers.get_mut(&floon).and_then(|peer| peer.invites.remove(&token));
        if invited.is_none_or(|made| now.duration_since(made) >= INVITE_FOR) || device == floon {
            return Err(RelayError::InviteUnknown);
        }
        if let Some(peer) = self.peers.get_mut(&floon) {
            peer.guests.insert(device);
        }
        if let Some(peer) = self.peers.get_mut(&device) {
            peer.watching.insert(floon);
        }
        self.watchers.entry(floon).or_default().insert(device);
        Ok(vec![
            (floon, FromRelay::Online { key: device }),
            (device, FromRelay::Online { key: floon }),
        ])
    }

    /// Sets the floons `device` watches; says whether each newly watched
    /// one is online.
    pub fn watch(&mut self, device: Key, keys: Vec<Key>) -> Result<Notices, RelayError> {
        if keys.len() > MAX_LINKS {
            return Err(RelayError::TooMuch);
        }
        let keys: HashSet<Key> = keys.into_iter().collect();
        // Floons it no longer watches are no longer linked with it.
        let Some(peer) = self.peers.get(&device) else { return Ok(Vec::new()) };
        let lost: Vec<Key> = peer
            .watching
            .iter()
            .copied()
            .filter(|floon| !keys.contains(floon) && self.linked(*floon, device))
            .filter(|floon| {
                self.peers.get(floon).is_some_and(|peer| !peer.guests.contains(&device))
            })
            .collect();
        let Some(peer) = self.peers.get_mut(&device) else { return Ok(Vec::new()) };
        let before = std::mem::take(&mut peer.watching);
        // Floons it paired with stay watched while it is connected.
        let guest_of: Vec<Key> = before
            .iter()
            .copied()
            .filter(|floon| self.peers.get(floon).is_some_and(|peer| peer.guests.contains(&device)))
            .collect();
        for floon in before.difference(&keys) {
            self.unwatch(device, *floon);
        }
        // What it watches links it: recorded before asking who is linked.
        let watching: HashSet<Key> = keys.into_iter().chain(guest_of).collect();
        if let Some(peer) = self.peers.get_mut(&device) {
            peer.watching.clone_from(&watching);
        }
        let mut notices = Vec::new();
        for floon in lost {
            notices.push((device, FromRelay::Offline { key: floon }));
            notices.push((floon, FromRelay::Offline { key: device }));
        }
        for floon in &watching {
            let new = self.watchers.entry(*floon).or_default().insert(device);
            if !new {
                continue;
            }
            // Each floon newly watched is either: the device need not wait
            // to hear.
            if self.peers.contains_key(floon) && self.linked(*floon, device) {
                notices.push((device, FromRelay::Online { key: *floon }));
                notices.push((*floon, FromRelay::Online { key: device }));
            } else {
                notices.push((device, FromRelay::Offline { key: *floon }));
            }
        }
        Ok(notices)
    }

    fn unwatch(&mut self, device: Key, floon: Key) {
        if let Some(watchers) = self.watchers.get_mut(&floon) {
            watchers.remove(&device);
            if watchers.is_empty() {
                self.watchers.remove(&floon);
            }
        }
    }

    /// Where a frame from `from` to `to` goes, if they are linked and `to`
    /// is connected.
    pub fn route(&self, from: Key, to: Key) -> Result<&Out, RelayError> {
        match self.peers.get(&to) {
            Some(peer) if self.linked(from, to) => Ok(&peer.out),
            _ => Err(RelayError::Unreachable),
        }
    }

    /// Whether `floon`, connected, allows `device`: whom it may send push
    /// notifications to, connected or not.
    pub fn allows(&self, floon: Key, device: Key) -> bool {
        self.peers.get(&floon).is_some_and(|peer| peer.allows.contains(&device))
    }

    /// Where messages to `key` go, if it is connected.
    pub fn out(&self, key: Key) -> Option<&Out> {
        self.peers.get(&key).map(|peer| &peer.out)
    }

    /// Whether one of the two, a floon, allows the other or has it as a
    /// guest, and the other, a device, watches it. Both must want it: a
    /// stranger who allows a floon, whose key is in every invite, does not
    /// reach it by that.
    fn linked(&self, a: Key, b: Key) -> bool {
        let links = |floon: Key, device: Key| {
            self.peers
                .get(&floon)
                .is_some_and(|peer| peer.allows.contains(&device) || peer.guests.contains(&device))
                && self.peers.get(&device).is_some_and(|peer| peer.watching.contains(&floon))
        };
        links(a, b) || links(b, a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(n: u8) -> Key {
        Key([n; 32])
    }

    const FLOON: u8 = 1;
    const PHONE: u8 = 2;
    const STRANGER: u8 = 3;

    fn joined(keys: &[u8]) -> Peers<u8> {
        let mut peers = Peers::default();
        for &k in keys {
            peers.join(key(k), u64::from(k), k);
        }
        peers
    }

    #[test]
    fn only_allowed_devices_reach_a_floon_and_back() {
        let mut peers = joined(&[FLOON, PHONE, STRANGER]);
        assert_eq!(peers.route(key(PHONE), key(FLOON)), Err(RelayError::Unreachable));
        let notices = peers.allow(key(FLOON), vec![key(PHONE)]).unwrap();
        // The phone does not watch the floon yet: no one is told, nothing
        // goes through.
        assert_eq!(notices, Notices::new());
        assert_eq!(peers.route(key(PHONE), key(FLOON)), Err(RelayError::Unreachable));
        peers.watch(key(PHONE), vec![key(FLOON)]).unwrap();
        assert_eq!(peers.route(key(PHONE), key(FLOON)), Ok(&FLOON));
        assert_eq!(peers.route(key(FLOON), key(PHONE)), Ok(&PHONE));
        assert_eq!(peers.route(key(STRANGER), key(FLOON)), Err(RelayError::Unreachable));
        assert_eq!(peers.route(key(FLOON), key(STRANGER)), Err(RelayError::Unreachable));
    }

    #[test]
    fn a_device_that_stops_watching_a_floon_is_offline_to_it() {
        let mut peers = joined(&[FLOON, PHONE]);
        peers.allow(key(FLOON), vec![key(PHONE)]).unwrap();
        peers.watch(key(PHONE), vec![key(FLOON)]).unwrap();
        let notices = peers.watch(key(PHONE), vec![]).unwrap();
        assert!(notices.contains(&(key(FLOON), FromRelay::Offline { key: key(PHONE) })));
        assert!(notices.contains(&(key(PHONE), FromRelay::Offline { key: key(FLOON) })));
        assert_eq!(peers.route(key(PHONE), key(FLOON)), Err(RelayError::Unreachable));
    }

    #[test]
    fn a_stranger_who_allows_a_floon_does_not_reach_it() {
        let mut peers = joined(&[FLOON, STRANGER]);
        // The floon's key is in every invite: anyone may know it.
        peers.allow(key(STRANGER), vec![key(FLOON)]).unwrap();
        peers.watch(key(STRANGER), vec![key(FLOON)]).unwrap();
        assert_eq!(peers.route(key(STRANGER), key(FLOON)), Err(RelayError::Unreachable));
        assert_eq!(peers.route(key(FLOON), key(STRANGER)), Err(RelayError::Unreachable));
    }

    #[test]
    fn watching_devices_hear_of_their_floons() {
        let mut peers = joined(&[PHONE]);
        let offline = vec![(key(PHONE), FromRelay::Offline { key: key(FLOON) })];
        assert_eq!(peers.watch(key(PHONE), vec![key(FLOON)]).unwrap(), offline);
        peers.join(key(FLOON), 1, FLOON);
        let notices = peers.allow(key(FLOON), vec![key(PHONE)]).unwrap();
        assert!(notices.contains(&(key(PHONE), FromRelay::Online { key: key(FLOON) })));
        assert!(notices.contains(&(key(FLOON), FromRelay::Online { key: key(PHONE) })));
        let notices = peers.leave(key(FLOON), 1);
        assert_eq!(notices, [(key(PHONE), FromRelay::Offline { key: key(FLOON) })]);
        // Removed from the floon's devices: offline to each other.
        peers.join(key(FLOON), 4, FLOON);
        peers.allow(key(FLOON), vec![key(PHONE)]).unwrap();
        let notices = peers.allow(key(FLOON), vec![]).unwrap();
        assert!(notices.contains(&(key(PHONE), FromRelay::Offline { key: key(FLOON) })));
        assert_eq!(peers.route(key(PHONE), key(FLOON)), Err(RelayError::Unreachable));
    }

    #[test]
    fn an_invite_links_one_device_once_while_it_stays() {
        let mut peers = joined(&[FLOON, PHONE, STRANGER]);
        let now = Instant::now();
        let token = Token([9; 32]);
        peers.invite(key(FLOON), token, now).unwrap();
        assert_eq!(
            peers.pair(key(PHONE), key(FLOON), Token([8; 32]), now),
            Err(RelayError::InviteUnknown)
        );
        let notices = peers.pair(key(PHONE), key(FLOON), token, now).unwrap();
        assert_eq!(notices.len(), 2);
        assert_eq!(peers.route(key(PHONE), key(FLOON)), Ok(&FLOON));
        assert_eq!(
            peers.pair(key(STRANGER), key(FLOON), token, now),
            Err(RelayError::InviteUnknown)
        );
        // A watch list without the floon keeps the pairing going.
        peers.watch(key(PHONE), vec![]).unwrap();
        assert_eq!(peers.route(key(PHONE), key(FLOON)), Ok(&FLOON));
        // Gone and back, the guest is a stranger again.
        peers.leave(key(PHONE), u64::from(PHONE));
        peers.join(key(PHONE), 10, PHONE);
        assert_eq!(peers.route(key(PHONE), key(FLOON)), Err(RelayError::Unreachable));
    }

    #[test]
    fn a_floon_keeps_a_few_invites_open_and_registers_them_again() {
        let mut peers = joined(&[FLOON, PHONE]);
        let now = Instant::now();
        for n in 0..MAX_INVITES {
            peers.invite(key(FLOON), Token([u8::try_from(n).unwrap(); 32]), now).unwrap();
        }
        assert_eq!(peers.invite(key(FLOON), Token([99; 32]), now), Err(RelayError::TooMuch));
        // Registered again, one stays open longer.
        let later = now + INVITE_FOR / 2;
        peers.invite(key(FLOON), Token([0; 32]), later).unwrap();
        let late = now + INVITE_FOR;
        peers.pair(key(PHONE), key(FLOON), Token([0; 32]), late).unwrap();
        assert_eq!(
            peers.pair(key(PHONE), key(FLOON), Token([1; 32]), late),
            Err(RelayError::InviteUnknown)
        );
    }

    #[test]
    fn invites_expire() {
        let mut peers = joined(&[FLOON, PHONE]);
        let made = Instant::now();
        peers.invite(key(FLOON), Token([9; 32]), made).unwrap();
        let late = made + INVITE_FOR;
        assert_eq!(
            peers.pair(key(PHONE), key(FLOON), Token([9; 32]), late),
            Err(RelayError::InviteUnknown)
        );
    }

    #[test]
    fn a_new_connection_replaces_the_old_one() {
        let mut peers = joined(&[FLOON]);
        let (replaced, _) = peers.join(key(FLOON), 99, 42);
        assert_eq!(replaced, Some(FLOON));
        // The old connection ending does not end the new one.
        peers.leave(key(FLOON), u64::from(FLOON));
        assert_eq!(peers.out(key(FLOON)), Some(&42));
    }
}
