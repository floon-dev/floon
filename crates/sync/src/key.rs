//! The sync key: made by my first computer, given to my others when they
//! are paired, and never to anyone else.

use std::fmt;

use zeroize::Zeroize;

/// The secret all of a person's private versions are sealed with.
#[derive(Clone, PartialEq, Eq)]
pub struct SyncKey([u8; SyncKey::LEN]);

impl Drop for SyncKey {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl SyncKey {
    /// Its length in bytes.
    pub const LEN: usize = 32;

    /// A new key, from the system's randomness.
    #[must_use]
    pub fn generate() -> Self {
        let mut bytes = [0; Self::LEN];
        getrandom::fill(&mut bytes).expect("the system's randomness");
        Self(bytes)
    }

    #[must_use]
    pub fn from_bytes(bytes: [u8; Self::LEN]) -> Self {
        Self(bytes)
    }

    /// Its bytes, to keep it in a file only its owner can read.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; Self::LEN] {
        &self.0
    }
}

impl fmt::Debug for SyncKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SyncKey(…)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_new_each_time_and_never_shown() {
        assert_ne!(SyncKey::generate(), SyncKey::generate());
        let key = SyncKey::from_bytes([7; 32]);
        assert_eq!(format!("{key:?}"), "SyncKey(…)");
        assert_eq!(SyncKey::from_bytes(*key.as_bytes()), key);
    }
}
