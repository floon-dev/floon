//! What floon and a device say in their handshake, and how a pairing
//! ends: small JSON messages, encrypted like the rest.

use serde::{Deserialize, Serialize};

/// Characters of a name at most.
const NAME_CHARS: usize = 48;

/// A device's first words: who it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceHello {
    /// As its user knows it, e.g. "Pixel 9".
    pub name: String,
    /// `ios`, `android`, `web`.
    pub platform: String,
    /// What its user goes by, when they join a shared session: what the
    /// owner and the other guests see.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<String>,
    /// A floon on another of the owner's computers, which pairs: it syncs
    /// sessions too, and is given the sync key with the pairing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub syncs: bool,
}

impl DeviceHello {
    /// Reads it from a handshake's payload; what is not one, or says
    /// something floon should not show, is made safe.
    #[must_use]
    pub fn read(payload: &[u8]) -> Self {
        let hello: Self = serde_json::from_slice(payload).unwrap_or_else(|_| Self {
            name: String::new(),
            platform: String::new(),
            person: None,
            syncs: false,
        });
        let name = shown(&hello.name);
        Self {
            name: if name.is_empty() { "A device".into() } else { name },
            platform: shown(&hello.platform),
            person: hello.person.map(|person| shown(&person)).filter(|person| !person.is_empty()),
            syncs: hello.syncs,
        }
    }
}

/// floon's answer: what the device calls it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FloonHello {
    pub name: String,
}

/// How a pairing ended, floon's first message after the handshake of a
/// device that pairs. Allowed, the device goes on with the protocol's
/// hello; denied, the session ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pairing {
    Allowed,
    Denied,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingMessage {
    pub pairing: Pairing,
}

/// What floon gives a device that [`syncs`](DeviceHello::syncs), right
/// after [`PairingMessage`] with `allowed`: who syncs, and their sync key
/// (`sync::Identity`, encoded).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncMessage {
    pub sync: String,
}

impl Drop for SyncMessage {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.sync);
    }
}

impl std::fmt::Debug for SyncMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SyncMessage(…)")
    }
}

/// `text` as floon may show it in a terminal: no control characters,
/// which could move the cursor or change colors, and not too long.
fn shown(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(NAME_CHARS).collect::<String>().trim().to_owned()
}

#[cfg(test)]
#[test]
fn names_cannot_reach_the_terminal_raw() {
    let hello = DeviceHello::read(br#"{"name":"\u001b[31mevil\u0007","platform":"ios"}"#);
    assert_eq!(hello.name, "[31mevil");
    assert_eq!(DeviceHello::read(b"nonsense").name, "A device");
    let joining = DeviceHello::read(br#"{"name":"Pixel","platform":"android","person":" Ana\n"}"#);
    assert_eq!(joining.person.as_deref(), Some("Ana"));
    assert!(!joining.syncs);
    let floon = DeviceHello::read(br#"{"name":"laptop","platform":"linux","syncs":true}"#);
    assert!(floon.syncs);
    let long = format!(r#"{{"name":"{}","platform":"x"}}"#, "a".repeat(500));
    assert_eq!(DeviceHello::read(long.as_bytes()).name.len(), NAME_CHARS);
}
