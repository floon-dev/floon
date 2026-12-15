//! An invite to pair, or to join a shared session: a secret, shown as a
//! [link](e2e::link) in a QR code. The relay learns only a [token](relay::wire::pairing_token) made from
//! the secret, so that it can let one device through once, without
//! learning the secret that proves the device saw the code.

use std::time::Instant;

use e2e::link::Link;
pub use e2e::link::Purpose;
use relay::wire::{Key, Token, pairing_token};
use zeroize::Zeroizing;

/// An open invite.
pub struct Invite {
    purpose: Purpose,
    secret: Zeroizing<[u8; 32]>,
    token: Token,
    link: String,
    until: Instant,
}

impl std::fmt::Debug for Invite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Invite").field("until", &self.until).finish_non_exhaustive()
    }
}

impl Invite {
    /// A new invite for `purpose` to the floon with `key`, through `relay`,
    /// good until `until`.
    #[must_use]
    pub fn new(purpose: Purpose, relay: &str, key: Key, until: Instant) -> Self {
        let secret = Zeroizing::new(relay::wire::random());
        let link = Link { purpose, relay: relay.to_owned(), floon: key, secret: secret.clone() };
        let link = link.write(meta::WEBSITE);
        Self { purpose, token: pairing_token(&secret), secret, link, until }
    }

    /// What it lets its device do.
    #[must_use]
    pub fn purpose(&self) -> Purpose {
        self.purpose
    }

    /// The link for the QR code.
    #[must_use]
    pub fn link(&self) -> &str {
        &self.link
    }

    /// Until when it can be used.
    #[must_use]
    pub fn until(&self) -> Instant {
        self.until
    }

    /// Keeps it open until `until`, as the engine keeps an invite to join
    /// open longer.
    pub fn keep_until(&mut self, until: Instant) {
        self.until = until;
    }

    #[must_use]
    pub fn token(&self) -> Token {
        self.token
    }

    /// The secret, the pairing handshake's pre-shared key.
    #[must_use]
    pub fn secret(&self) -> &[u8; 32] {
        &self.secret
    }
}

#[test]
fn links_hold_what_the_app_needs() {
    let key = Key([3; 32]);
    let invite = Invite::new(Purpose::Pair, "wss://relay.example.com", key, Instant::now());
    assert!(invite.link().starts_with("https://floon.dev/pair#1."));
    let join = Invite::new(Purpose::Join, "wss://relay.example.com", key, Instant::now());
    assert!(join.link().starts_with("https://floon.dev/join#1."));
    let read = Link::read(invite.link()).unwrap();
    assert_eq!((read.relay.as_str(), read.floon), ("wss://relay.example.com", key));
    assert_eq!(&*read.secret, invite.secret());
    assert_eq!(invite.token(), pairing_token(&read.secret));
    assert_ne!(Invite::new(Purpose::Pair, "x", key, Instant::now()).token(), invite.token());
}
