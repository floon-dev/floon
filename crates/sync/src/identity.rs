//! Who syncs: a person, the same on all their computers, and their sync
//! key. Made by the first computer that syncs, and given to each other
//! computer when it is paired, never to anyone else.

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};

use crate::SyncKey;

/// A person who syncs, and their key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// The person's id: 32 lowercase hex digits, part of their refs'
    /// names (`refs/floon/me/<person>/…`).
    pub person: String,
    pub key: SyncKey,
}

/// A new id, of a person or a computer: 32 random lowercase hex digits.
#[must_use]
pub fn new_id() -> String {
    let mut id = [0; 16];
    getrandom::fill(&mut id).expect("the system's randomness");
    crate::sealing::hex(&id)
}

/// Whether `id` is one [`new_id`] makes: safe in a ref's name.
#[must_use]
pub fn is_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// How an identity is written: JSON, its key in URL-safe Base64.
#[derive(Serialize, Deserialize)]
struct Written {
    person: String,
    key: String,
}

impl Identity {
    /// A new person, with a new key.
    #[must_use]
    pub fn generate() -> Self {
        Self { person: new_id(), key: SyncKey::generate() }
    }

    /// Its bytes, to keep in a file only its owner can read, or to give to
    /// a paired computer.
    #[must_use]
    pub fn encode(&self) -> zeroize::Zeroizing<Vec<u8>> {
        let written = Written {
            person: self.person.clone(),
            key: URL_SAFE_NO_PAD.encode(self.key.as_bytes()),
        };
        zeroize::Zeroizing::new(serde_json::to_vec(&written).expect("an identity is JSON"))
    }

    /// The identity of `bytes`; `None` if they are not one.
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let written: Written = serde_json::from_slice(bytes).ok()?;
        let plain = is_id(&written.person);
        let key = zeroize::Zeroizing::new(URL_SAFE_NO_PAD.decode(written.key).ok()?);
        let key: [u8; SyncKey::LEN] = key.as_slice().try_into().ok()?;
        plain.then(|| Self { person: written.person, key: SyncKey::from_bytes(key) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_identity_is_kept_and_read_again() {
        let identity = Identity::generate();
        assert_eq!(identity.person.len(), 32);
        assert_eq!(Identity::decode(&identity.encode()), Some(identity.clone()));
        assert_ne!(Identity::generate().person, identity.person);
    }

    #[test]
    fn what_is_not_an_identity_is_refused() {
        for odd in [
            r#"{"person":"ABCDEF00112233445566778899aabbcc","key":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}"#,
            r#"{"person":"00112233445566778899aabbccddeeff","key":"short"}"#,
            r#"{"person":"../x","key":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}"#,
            "nonsense",
        ] {
            assert_eq!(Identity::decode(odd.as_bytes()), None, "{odd}");
        }
        let good = r#"{"person":"00112233445566778899aabbccddeeff","key":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}"#;
        assert!(Identity::decode(good.as_bytes()).is_some());
    }
}
