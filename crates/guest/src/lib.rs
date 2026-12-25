//! floon reaching other floons through the relay, as a phone does, with
//! a key of its own:
//!
//! - As a guest of someone else's shared sessions: it joins through the
//!   session's [link](e2e::link), asks to join, and once the owner lets
//!   it in, speaks the protocol of [`protocol::wire`] with the grant of a
//!   guest, and comes back later without the link. See
//!   `docs/design/sharing.md`.
//! - As one of the person's computers, paired with floon on another
//!   ([`pairing`]): it is given the sync key, and keeps that floon, to
//!   reach it again. See `docs/design/sync.md`.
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
pub use pairing::{KeepSyncKey, PairedFloon};
pub use relay::wire::Key;
pub use relay_link::RelayLink;
pub use service::{Guest, Options, start};
