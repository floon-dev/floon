//! The link of an invite, to pair or to join a shared session, shown in a
//! QR code that the phone's camera opens the app with:
//!
//! `https://floon.dev/pair#1.<relay>.<floon key>.<secret>`
//! `https://floon.dev/join#1.<relay>.<floon key>.<secret>`
//! `https://floon.dev/computer#1.<relay>.<floon key>.<secret>`
//!
//! `1` is the link's version; the relay's address is in URL-safe Base64,
//! the key and the secret too. What follows `#` never leaves the device.

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use relay::wire::Key;
use zeroize::Zeroizing;

/// The link's version.
const VERSION: &str = "1";

/// What an invite lets its device do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// Pair as one of the owner's devices.
    Pair,
    /// Ask to join a shared session.
    Join,
    /// Pair another of the owner's computers, to sync sessions with: it
    /// is given the sync key.
    Computer,
}

impl Purpose {
    fn path(self) -> &'static str {
        match self {
            Self::Pair => "pair",
            Self::Join => "join",
            Self::Computer => "computer",
        }
    }
}

/// What a link holds.
pub struct Link {
    pub purpose: Purpose,
    /// The relay's address: `wss://relay.floon.dev`.
    pub relay: String,
    /// The key of the floon that invites.
    pub floon: Key,
    /// The invite's secret, the handshake's pre-shared key.
    pub secret: Zeroizing<[u8; 32]>,
}

impl std::fmt::Debug for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Link")
            .field("purpose", &self.purpose)
            .field("relay", &self.relay)
            .field("floon", &self.floon)
            .finish_non_exhaustive()
    }
}

impl Link {
    /// The link on floon's website, `website` without a trailing slash.
    #[must_use]
    pub fn write(&self, website: &str) -> String {
        format!(
            "{website}/{}#{VERSION}.{}.{}.{}",
            self.purpose.path(),
            URL_SAFE_NO_PAD.encode(&self.relay),
            self.floon.to_text(),
            URL_SAFE_NO_PAD.encode(*self.secret)
        )
    }

    /// Reads a link, on any website; `None` for what is not one.
    #[must_use]
    pub fn read(link: &str) -> Option<Self> {
        let (start, fragment) = link.trim().split_once('#')?;
        let purpose = match start.rsplit('/').next()? {
            "pair" => Purpose::Pair,
            "join" => Purpose::Join,
            "computer" => Purpose::Computer,
            _ => return None,
        };
        let mut parts = fragment.split('.');
        if parts.next()? != VERSION {
            return None;
        }
        let relay = String::from_utf8(URL_SAFE_NO_PAD.decode(parts.next()?).ok()?).ok()?;
        let floon = Key::from_text(parts.next()?)?;
        let secret = Zeroizing::new(URL_SAFE_NO_PAD.decode(parts.next()?).ok()?.try_into().ok()?);
        if parts.next().is_some() {
            return None;
        }
        Some(Self { purpose, relay, floon, secret })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_reads_back_as_written() {
        let link = Link {
            purpose: Purpose::Join,
            relay: "wss://relay.example.com".into(),
            floon: Key([3; 32]),
            secret: Zeroizing::new([5; 32]),
        };
        let written = link.write("https://floon.dev");
        assert!(written.starts_with("https://floon.dev/join#1."), "{written}");
        let read = Link::read(&format!("  {written}\n")).unwrap();
        assert_eq!(read.purpose, Purpose::Join);
        assert_eq!((read.relay.as_str(), read.floon), ("wss://relay.example.com", Key([3; 32])));
        assert_eq!(*read.secret, [5; 32]);
        let computer = Link { purpose: Purpose::Computer, ..read }.write("https://floon.dev");
        assert!(computer.starts_with("https://floon.dev/computer#1."), "{computer}");
        assert_eq!(Link::read(&computer).unwrap().purpose, Purpose::Computer);
        assert!(Link::read("https://floon.dev/join#2.a.b.c").is_none());
        assert!(Link::read("https://floon.dev/other#1.a.b.c").is_none());
        assert!(Link::read("hello").is_none());
    }
}
