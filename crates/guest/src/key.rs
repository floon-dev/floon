//! The guest's own key: made the first time it joins, and kept in floon's
//! data folder, readable by the user only. Owners' floons know the guest
//! by it.

use std::path::Path;

use relay::wire::Key;
use x25519_dalek::StaticSecret;
use zeroize::Zeroizing;

/// The guest's key pair.
#[derive(Clone)]
pub struct GuestKey {
    secret: StaticSecret,
    key: Key,
}

impl std::fmt::Debug for GuestKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GuestKey").field("key", &self.key).finish_non_exhaustive()
    }
}

impl GuestKey {
    /// The key kept at `path`, or a new one, kept there.
    pub fn load_or_create(path: &Path) -> std::io::Result<Self> {
        match std::fs::read(path).map(Zeroizing::new) {
            Ok(bytes) => {
                let bytes: [u8; 32] = bytes.as_slice().try_into().map_err(|_| {
                    std::io::Error::new(std::io::ErrorKind::InvalidData, "not a key")
                })?;
                Ok(Self::new(StaticSecret::from(bytes)))
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let key = Self::new(relay::wire::new_secret());
                store::write_atomic(path, key.secret.as_bytes())?;
                Ok(key)
            }
            Err(err) => Err(err),
        }
    }

    #[must_use]
    pub fn new(secret: StaticSecret) -> Self {
        let key = Key::of(&secret);
        Self { secret, key }
    }

    /// The public half.
    #[must_use]
    pub fn key(&self) -> Key {
        self.key
    }

    #[must_use]
    pub fn secret(&self) -> &StaticSecret {
        &self.secret
    }
}
