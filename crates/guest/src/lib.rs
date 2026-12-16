//! floon reaching other floons through the relay, as a phone does, with
//! a key of its own:
//!
//! - As a guest of someone else's shared sessions: it joins through the
//!   session's [link](e2e::link), asks to join, and once the owner lets
//!   it in, speaks the protocol of [`protocol::wire`] with the grant of a
//!   guest, and comes back later without the link. See
//!   `docs/sharing.md`.
//! - As one of the person's computers, paired with floon on another
//!   ([`pairing`]): it is given the sync key, and keeps that floon, to
//!   reach it again. See `docs/sync.md`.
//!
//! All its connections through one relay share one [`RelayLink`].

mod connection;
mod joined;
mod key;
mod pairing;
mod relay_link;
mod service;
mod tunnel;
mod web_app;

pub use connection::{Connection, End, Incoming, Paired, Running, Sender, To, pair};
pub use key::GuestKey;
pub use pairing::{KeepSyncKey, PairedFloon, Pairing};
pub use relay::wire::Key;
pub use relay_link::RelayLink;
pub use service::{
    GuestHandle, GuestState, Joining, Notice, Options, OwnerFloon, Screens, WebAppHere, start,
};

/// Whether `text` is a link to join a shared session.
#[must_use]
pub fn is_join_link(text: &str) -> bool {
    e2e::link::Link::read(text).is_some_and(|link| link.purpose == e2e::link::Purpose::Join)
}

/// Whether `text` is a link to pair with a floon.
#[must_use]
pub fn is_pair_link(text: &str) -> bool {
    e2e::link::Link::read(text).is_some_and(|link| link.purpose == e2e::link::Purpose::Pair)
}
