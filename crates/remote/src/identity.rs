//! floon's own key: made the first time a device pairs, and kept in
//! floon's data folder, readable by the user only. Its public half is
//! floon's address at the relay and what devices check they talk to.

use std::path::Path;

use relay::wire::Key;
use x25519_dalek::StaticSecret;
use zeroize::Zeroizing;

/// floon's key pair.
#[derive(Clone)]
pub struct Identity {
    secret: StaticSecret,
    key: Key,
}

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Identity").field("key", &self.key).finish_non_exhaustive()
    }
}

impl Identity {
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
                let identity = Self::new(relay::wire::new_secret());
                // Written to a new file, which only the user may read.
                store::write_atomic(path, identity.secret.as_bytes())?;
                Ok(identity)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_is_made_once_and_kept_private() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("remote/key");
        let made = Identity::load_or_create(&path).unwrap();
        assert_eq!(Identity::load_or_create(&path).unwrap().key(), made.key());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let permissions = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(permissions & 0o077, 0);
        }
    }
}
