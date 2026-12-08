//! An invite to pair: a one-time secret, shown in a QR code as a link the
//! phone's camera opens the app with:
//!
//! `https://floon.dev/pair#1.<relay>.<floon key>.<secret>`
//!
//! `1` is the link's version; the relay's address is in URL-safe Base64,
//! the key and the secret too. What follows `#` never leaves the phone.
//! The relay learns only a [token](relay::wire::pairing_token) made from
//! the secret, so that it can let one device through once, without
//! learning the secret that proves the device saw the code.

use std::time::Instant;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use relay::{
    INVITE_FOR,
    wire::{Key, Token, pairing_token},
};
use zeroize::Zeroizing;

/// The link's version.
const VERSION: &str = "1";

/// An open invite.
pub struct Invite {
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
    /// A new invite to the floon with `key`, through `relay`.
    #[must_use]
    pub fn new(relay: &str, key: Key, now: Instant) -> Self {
        let secret = Zeroizing::new(relay::wire::random());
        let link = format!(
            "{}/pair#{VERSION}.{}.{}.{}",
            meta::WEBSITE,
            URL_SAFE_NO_PAD.encode(relay),
            key.to_text(),
            URL_SAFE_NO_PAD.encode(*secret)
        );
        Self { token: pairing_token(&secret), secret, link, until: now + INVITE_FOR }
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

/// What a link holds: the relay, the floon's key and the secret.
#[cfg(test)]
pub(crate) fn read_link(link: &str) -> Option<(String, Key, [u8; 32])> {
    let (_, fragment) = link.split_once('#')?;
    let mut parts = fragment.split('.');
    if parts.next()? != VERSION {
        return None;
    }
    let relay = String::from_utf8(URL_SAFE_NO_PAD.decode(parts.next()?).ok()?).ok()?;
    let key = Key::from_text(parts.next()?)?;
    let secret = URL_SAFE_NO_PAD.decode(parts.next()?).ok()?.try_into().ok()?;
    Some((relay, key, secret))
}

#[test]
fn links_hold_what_the_app_needs() {
    let key = Key([3; 32]);
    let invite = Invite::new("wss://relay.example.com", key, Instant::now());
    assert!(invite.link().starts_with("https://floon.dev/pair#1."));
    let (relay, read_key, secret) = read_link(invite.link()).unwrap();
    assert_eq!((relay.as_str(), read_key), ("wss://relay.example.com", key));
    assert_eq!(&secret, invite.secret());
    assert_eq!(invite.token(), pairing_token(&secret));
    assert_ne!(Invite::new("x", key, Instant::now()).token(), invite.token());
}
