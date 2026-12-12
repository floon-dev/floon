//! What travels between the relay and those who connect to it: floons and
//! their devices, each known by the public half of its X25519 key.
//!
//! A connection is a WebSocket at `/v1`. The relay speaks first, with a
//! [`FromRelay::Challenge`]: a key made for this connection alone. The
//! other side answers with [`ToRelay::Hello`], its own key and a
//! [`Proof`] that it holds the secret half. Then:
//!
//! - text messages carry [`ToRelay`] and [`FromRelay`], as JSON;
//! - binary messages carry what the two ends say to each other, encrypted
//!   by them: a [`frame`] of the other end's key and the bytes. The relay
//!   replaces the receiver's key with the sender's, and passes on only
//!   between keys a floon linked: devices it allows, and a device that
//!   pairs with one of its invites.

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use blake2::{
    Blake2sMac256,
    digest::{KeyInit, Mac},
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use x25519_dalek::{PublicKey, StaticSecret};

/// The path of the relay's WebSocket, which names the version of what
/// travels through it.
pub const PATH: &str = "/v1";

/// The longest a frame's bytes may be: one Noise message (65535 bytes)
/// and a byte that says what it is.
pub const MAX_BODY: usize = 1 + 65_535;

/// The longest a frame may be.
pub const MAX_FRAME: usize = KEY_LEN + MAX_BODY;

const KEY_LEN: usize = 32;

/// The longest a push notification's sealed text may be: what a push
/// service carries, with room for the rest of its message.
pub const MAX_SEALED: usize = 3_000;

/// The longest a push token may be.
pub const MAX_PUSH_TOKEN: usize = 4_096;

/// Push notifications a floon may send at once, and how often one more
/// becomes possible: enough for agents that finish one after another, not
/// for a flood.
pub const PUSHES_AT_ONCE: f64 = 30.0;
pub const PUSH_EVERY: std::time::Duration = std::time::Duration::from_secs(20);

/// Bytes a connection may send each second, on average, and at once: the
/// relay ends one that sends more.
pub const BYTES_PER_SECOND: f64 = 2.0 * 1024.0 * 1024.0;
pub const BYTES_AT_ONCE: f64 = 16.0 * 1024.0 * 1024.0;

/// What a connection may still send: refills over time, up to a limit.
/// The relay ends a connection that overspends; a sender keeps to a
/// share of it, and waits.
#[derive(Debug)]
pub struct Budget {
    bytes: f64,
    at: std::time::Instant,
    /// Of the relay's budget.
    share: f64,
}

impl Budget {
    /// The relay's budget.
    #[must_use]
    pub fn new() -> Self {
        Self::share(1.0)
    }

    /// `share` of the relay's budget, which a sender keeps to.
    #[must_use]
    pub fn share(share: f64) -> Self {
        Self { bytes: BYTES_AT_ONCE * share, at: std::time::Instant::now(), share }
    }

    /// Takes `bytes` from the budget; false when it does not hold them.
    pub fn spend(&mut self, bytes: usize) -> bool {
        let cost = self.refill(bytes);
        if cost > self.bytes {
            return false;
        }
        self.bytes -= cost;
        true
    }

    /// Takes `bytes` from the budget, and says how long to wait before
    /// sending them, so that it is not overspent.
    pub fn wait(&mut self, bytes: usize) -> std::time::Duration {
        let cost = self.refill(bytes);
        self.bytes -= cost;
        let owed = -self.bytes.min(0.0);
        std::time::Duration::from_secs_f64(owed / (BYTES_PER_SECOND * self.share))
    }

    /// Refills the budget for the time passed; what `bytes` cost.
    #[expect(clippy::cast_precision_loss, reason = "sizes are far below 2^52")]
    fn refill(&mut self, bytes: usize) -> f64 {
        let now = std::time::Instant::now();
        let refill = now.duration_since(self.at).as_secs_f64() * BYTES_PER_SECOND * self.share;
        self.bytes = (self.bytes + refill).min(BYTES_AT_ONCE * self.share);
        self.at = now;
        // Every message costs something, so that tiny ones cannot flood.
        bytes.max(64) as f64
    }
}

impl Default for Budget {
    fn default() -> Self {
        Self::new()
    }
}

/// What a [`Proof`] is about, so that it means nothing elsewhere. Since
/// v2 it names the relay's host too, so that a relay cannot pass on to
/// another a proof made for it.
const PROOF_CONTEXT: &[u8] = b"floon relay v2 hello";

/// What a [`Token`] is made from, so that it says nothing of the secret.
const TOKEN_CONTEXT: &[u8] = b"floon relay v1 pairing token";

macro_rules! bytes32 {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub [u8; KEY_LEN]);

        impl $name {
            /// As text: URL-safe Base64, without padding.
            #[must_use]
            pub fn to_text(&self) -> String {
                URL_SAFE_NO_PAD.encode(self.0)
            }

            /// From its text, if it is one.
            #[must_use]
            pub fn from_text(text: &str) -> Option<Self> {
                let bytes = URL_SAFE_NO_PAD.decode(text).ok()?;
                Some(Self(bytes.try_into().ok()?))
            }
        }

        impl std::fmt::Debug for $name {
            /// The first characters, enough to tell them apart in a log.
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "{}…", &self.to_text()[..8])
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(&self.to_text())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let text = <&str>::deserialize(deserializer)?;
                Self::from_text(text).ok_or_else(|| serde::de::Error::custom("not 32 bytes in Base64"))
            }
        }
    };
}

bytes32!(
    /// The public half of an X25519 key: who a floon or a device is.
    Key
);
bytes32!(
    /// Shows that a [`Key`]'s secret half is at hand; see [`prove`].
    Proof
);
bytes32!(
    /// Names an invite to pair: made from the pairing's secret, which the
    /// relay never learns; see [`pairing_token`].
    Token
);

impl Key {
    /// The public half of `secret`.
    #[must_use]
    pub fn of(secret: &StaticSecret) -> Self {
        Self(PublicKey::from(secret).to_bytes())
    }
}

/// A message to the relay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToRelay {
    /// The answer to the challenge: who connects, and the proof.
    Hello { key: Key, proof: Proof },
    /// From a floon: the devices that may reach it, all of them, in place
    /// of those before.
    Allow { keys: Vec<Key> },
    /// From a floon: a device that shows `token` may reach it, once, for
    /// the next few minutes, to pair.
    Invite { token: Token },
    /// From a device: reach `floon`, which invited with `token`, to pair.
    Pair { floon: Key, token: Token },
    /// From a device: the floons it works with, all of them. The relay
    /// tells it at once whether each newly watched one is online or not,
    /// and later when that changes.
    Watch { keys: Vec<Key> },
    /// From a floon: a push notification to `device`, one it allows,
    /// through `service` at the device's `token`. `sealed` is what floon
    /// encrypted to the device's key, as text: the relay passes it on as
    /// it is, and sees nothing of it.
    Push { device: Key, service: PushService, token: String, sealed: String },
    /// Asks the relay to answer [`FromRelay::Pong`]: whether the
    /// connection still carries, which a phone cannot tell otherwise
    /// after its network changed.
    Ping,
}

/// A message from the relay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FromRelay {
    /// The first message: the key to prove the connection's own with.
    Challenge { relay: Key },
    /// The proof holds: from now on, the connection is the key's.
    Ready,
    /// A key one is linked with came online.
    Online { key: Key },
    /// A key one is linked with went offline, or is no longer linked.
    Offline { key: Key },
    /// The answer to [`ToRelay::Ping`].
    Pong,
    /// Something could not be done.
    Error { code: RelayError, message: String },
}

/// A push service the relay sends through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PushService {
    /// Firebase Cloud Messaging, Android's.
    Fcm,
}

/// What went wrong at the relay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RelayError {
    /// The hello was missing, malformed or its proof wrong.
    BadHello,
    /// No such invite: never made, used or expired, or of a floon that is
    /// offline.
    InviteUnknown,
    /// The key sent to is not linked with the sender, or is offline.
    Unreachable,
    /// A message was malformed or too large.
    BadMessage,
    /// More was sent than the relay takes.
    TooMuch,
    /// The same key connected again; this connection ends.
    Replaced,
    /// A push notification was not sent: more than a floon may send, or
    /// the relay sends none.
    NotPushed,
}

/// The [`Proof`] that whoever holds `secret` answers `challenge` with,
/// for the relay at `host` (see [`host`]).
#[must_use]
pub fn prove(secret: &StaticSecret, challenge: &Key, host: &str) -> Proof {
    let shared = secret.diffie_hellman(&PublicKey::from(challenge.0));
    let mac = proof_mac(shared.as_bytes(), challenge, &Key::of(secret), host);
    Proof(mac.finalize().into_bytes().into())
}

/// Whether `proof` shows that `key`'s secret half answered the challenge
/// made with `challenge`, for the relay at `host`.
#[must_use]
pub fn verify(challenge: &StaticSecret, key: &Key, proof: &Proof, host: &str) -> bool {
    let shared = challenge.diffie_hellman(&PublicKey::from(key.0));
    // A key of low order makes a secret anyone knows.
    shared.was_contributory()
        && proof_mac(shared.as_bytes(), &Key::of(challenge), key, host)
            .verify_slice(&proof.0)
            .is_ok()
}

fn proof_mac(shared: &[u8; KEY_LEN], challenge: &Key, key: &Key, host: &str) -> Blake2sMac256 {
    let mut mac = Blake2sMac256::new_from_slice(shared).expect("32 bytes is a valid key");
    mac.update(PROOF_CONTEXT);
    mac.update(&challenge.0);
    mac.update(&key.0);
    // Last, after parts of fixed length: nothing else can be read as it.
    mac.update(host::normalized(host).as_bytes());
    mac
}

/// A relay's host as a proof names it.
pub mod host {
    /// `host`, with its port if it has one, as a client dials it: in
    /// lower case, without the default ports 80 and 443, which a `Host`
    /// header may or may not carry.
    #[must_use]
    pub fn normalized(host: &str) -> String {
        let host = host.trim().to_ascii_lowercase();
        match host.strip_suffix(":443").or_else(|| host.strip_suffix(":80")) {
            Some(bare) => bare.to_owned(),
            None => host,
        }
    }

    /// The host of a relay's address, `wss://relay.example:8443/…`.
    #[must_use]
    pub fn of_url(url: &str) -> String {
        let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        // Credentials are not part of the host.
        normalized(authority.rsplit_once('@').map_or(authority, |(_, host)| host))
    }
}

/// The token of an invite whose pairing secret is `secret`.
#[must_use]
pub fn pairing_token(secret: &[u8; KEY_LEN]) -> Token {
    let mut mac = Blake2sMac256::new_from_slice(secret).expect("32 bytes is a valid key");
    mac.update(TOKEN_CONTEXT);
    Token(mac.finalize().into_bytes().into())
}

/// A binary message: `key`, then `body`.
#[must_use]
pub fn frame(key: &Key, body: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(KEY_LEN + body.len());
    frame.extend_from_slice(&key.0);
    frame.extend_from_slice(body);
    frame
}

/// The key and the body of a binary message.
#[must_use]
pub fn split(frame: &[u8]) -> Option<(Key, &[u8])> {
    let (key, body) = frame.split_at_checked(KEY_LEN)?;
    Some((Key(key.try_into().ok()?), body))
}

/// A new secret key, from the system's randomness.
#[must_use]
pub fn new_secret() -> StaticSecret {
    StaticSecret::from(random())
}

/// 32 random bytes, from the system.
#[must_use]
pub fn random() -> [u8; KEY_LEN] {
    let mut bytes = [0; KEY_LEN];
    getrandom::fill(&mut bytes).expect("the system's randomness");
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sender_waits_rather_than_overspend() {
        let mut relay = Budget::new();
        assert!(relay.spend(MAX_FRAME));
        // What it held at once, less the frame spent.
        assert!(!relay.spend(16 * 1024 * 1024));
        // Half of it: half as much at once, then half as fast.
        let mut sender = Budget::share(0.5);
        assert_eq!(sender.wait(8 * 1024 * 1024), std::time::Duration::ZERO);
        let wait = sender.wait(1024 * 1024);
        assert!(wait > std::time::Duration::from_millis(900), "{wait:?}");
    }

    #[test]
    fn proofs_hold_only_for_the_key_that_made_them() {
        let challenge = new_secret();
        let device = new_secret();
        let proof = prove(&device, &Key::of(&challenge), "relay.example");
        assert!(verify(&challenge, &Key::of(&device), &proof, "relay.example"));
        assert!(verify(&challenge, &Key::of(&device), &proof, "Relay.Example:443"));
        assert!(!verify(&challenge, &Key::of(&new_secret()), &proof, "relay.example"));
        assert!(!verify(&new_secret(), &Key::of(&device), &proof, "relay.example"));
        // Made for one relay, it proves nothing at another.
        assert!(!verify(&challenge, &Key::of(&device), &proof, "other.example"));
        // A key of low order proves nothing.
        assert!(!verify(&challenge, &Key([0; 32]), &Proof([0; 32]), "relay.example"));
    }

    #[test]
    fn hosts_are_read_as_clients_dial_them() {
        assert_eq!(host::of_url("wss://Relay.Example/v1"), "relay.example");
        assert_eq!(host::of_url("wss://relay.example:443"), "relay.example");
        assert_eq!(host::of_url("ws://127.0.0.1:8797/"), "127.0.0.1:8797");
        assert_eq!(host::of_url("ws://[::1]:8797"), "[::1]:8797");
        assert_eq!(host::of_url("wss://user@relay.example/v1"), "relay.example");
    }

    #[test]
    fn keys_travel_as_text() {
        let key = Key::of(&new_secret());
        assert_eq!(Key::from_text(&key.to_text()), Some(key));
        assert_eq!(Key::from_text("short"), None);
        let message = ToRelay::Watch { keys: vec![key] };
        let json = serde_json::to_string(&message).unwrap();
        assert_eq!(json, format!(r#"{{"type":"watch","keys":["{}"]}}"#, key.to_text()));
        assert_eq!(serde_json::from_str::<ToRelay>(&json).unwrap(), message);
    }

    #[test]
    fn frames_split_into_key_and_body() {
        let key = Key([7; 32]);
        let framed = frame(&key, b"hi");
        assert_eq!(split(&framed), Some((key, b"hi".as_slice())));
        assert_eq!(split(&[1, 2]), None);
    }

    #[test]
    fn tokens_are_fixed_by_the_secret() {
        // The same in the app: a fixed secret, a fixed token.
        let token = pairing_token(&[1; 32]);
        assert_eq!(token, pairing_token(&[1; 32]));
        assert_ne!(token, pairing_token(&[2; 32]));
        assert_eq!(token.to_text(), "yUgd6hAziLY8HQkqesgz5WJgoAIZgh9vLqIlAVWjsII");
    }

    #[test]
    fn proofs_are_the_apps() {
        // The app's test (src/link/relay.test.ts) proves the same.
        let challenge = Key::of(&StaticSecret::from([5; 32]));
        let proof = prove(&StaticSecret::from([3; 32]), &challenge, "relay.example");
        assert_eq!(proof.to_text(), "Yam5H3L-bMO285oWalI2UFomj5d5glOhi_CsflFdKNc");
    }
}
