//! Who syncs sessions on this computer, and their sync key: one file in
//! floon's data folder, which only the user can read. And this
//! computer's id, in a file of its own: never given to another computer.

use std::{io, path::Path};

use sync::Identity;

/// The identity kept at `path`; `None` where there is none yet.
pub fn load_sync_identity(path: &Path) -> io::Result<Option<Identity>> {
    // The bytes hold a key: they are not left in memory.
    match std::fs::read(path).map(zeroize::Zeroizing::new) {
        Ok(bytes) => Identity::decode(&bytes)
            .map(Some)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not a sync identity")),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

/// The identity kept at `path`, or a new one, kept there: this computer
/// is the first of its person's to sync.
pub fn load_or_create_sync_identity(path: &Path) -> io::Result<Identity> {
    if let Some(identity) = load_sync_identity(path)? {
        return Ok(identity);
    }
    let identity = Identity::generate();
    save_sync_identity(path, &identity)?;
    Ok(identity)
}

/// Keeps `identity` at `path`, in place of any other: a new file, which
/// only the user can read.
pub fn save_sync_identity(path: &Path, identity: &Identity) -> io::Result<()> {
    crate::write_atomic(path, &identity.encode())
}

/// This computer's id, kept at `path`, or a new one, kept there: 32
/// lowercase hex digits, which say which of the person's computers a
/// version came from.
pub fn load_or_create_computer_id(path: &Path) -> io::Result<String> {
    match std::fs::read_to_string(path) {
        Ok(id) => {
            let id = id.trim();
            let plain =
                id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
            if plain {
                Ok(id.to_owned())
            } else {
                Err(io::Error::new(io::ErrorKind::InvalidData, "not a computer id"))
            }
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            let id = sync::new_id();
            crate::write_atomic(path, id.as_bytes())?;
            Ok(id)
        }
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_computer_makes_the_identity_and_keeps_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sync/identity");
        assert_eq!(load_sync_identity(&path).unwrap(), None);
        let first = load_or_create_sync_identity(&path).unwrap();
        assert_eq!(load_or_create_sync_identity(&path).unwrap(), first);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "only the user may read it");
        }
    }

    #[test]
    fn a_paired_computer_takes_the_identity_given() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("identity");
        load_or_create_sync_identity(&path).unwrap();
        let given = Identity::generate();
        save_sync_identity(&path, &given).unwrap();
        assert_eq!(load_sync_identity(&path).unwrap(), Some(given));
        std::fs::write(&path, "broken").unwrap();
        assert!(load_sync_identity(&path).is_err());
    }

    #[test]
    fn each_computer_keeps_an_id_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("computer");
        let id = load_or_create_computer_id(&path).unwrap();
        assert_eq!(id.len(), 32);
        assert_eq!(load_or_create_computer_id(&path).unwrap(), id);
        let other = load_or_create_computer_id(&dir.path().join("other")).unwrap();
        assert_ne!(other, id);
        std::fs::write(&path, "../x").unwrap();
        assert!(load_or_create_computer_id(&path).is_err());
    }
}
