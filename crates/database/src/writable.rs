//! The databases the user allowed changing, kept on this computer in a
//! file readable only by the user: by project and connection, with where
//! the database was then. Once its settings, or the `.env`, point
//! elsewhere, it is read only again: allowing one server never allows
//! another.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

#[derive(Debug)]
pub(crate) struct Writable {
    file: Option<PathBuf>,
    /// Where each database allowed was, by project and connection, as
    /// read when first asked.
    allowed: Mutex<Option<BTreeMap<String, String>>>,
}

impl Writable {
    pub fn new(file: Option<PathBuf>) -> Self {
        Self { file, allowed: Mutex::new(None) }
    }

    /// Whether the connection `id` may change the database at `target`.
    pub fn allows(&self, root: &Path, id: &str, target: &str) -> bool {
        self.with(|allowed| allowed.get(&key(root, id)).is_some_and(|kept| kept == target))
    }

    /// Allows changing the database at `target`, or no longer.
    pub fn set(&self, root: &Path, id: &str, target: &str, writable: bool) -> Result<(), String> {
        let bytes = self.with(|allowed| {
            if writable {
                allowed.insert(key(root, id), target.to_owned());
            } else {
                allowed.remove(&key(root, id));
            }
            serde_json::to_vec_pretty(allowed)
        });
        let Some(file) = &self.file else { return Ok(()) };
        let bytes = bytes.map_err(|err| err.to_string())?;
        store::write_atomic(file, &bytes).map_err(|err| format!("Could not save: {err}"))
    }

    fn with<T>(&self, f: impl FnOnce(&mut BTreeMap<String, String>) -> T) -> T {
        let mut allowed = self.allowed.lock().unwrap_or_else(PoisonError::into_inner);
        f(allowed.get_or_insert_with(|| self.read()))
    }

    fn read(&self) -> BTreeMap<String, String> {
        let Some(file) = &self.file else { return BTreeMap::new() };
        std::fs::read(file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }
}

fn key(root: &Path, connection: &str) -> String {
    format!("{}\n{connection}", root.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_one_database_where_it_is_and_kept_privately() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("writable.json");
        let writable = Writable::new(Some(file.clone()));
        let root = Path::new("/p");
        assert!(!writable.allows(root, "env", "root@127.0.0.1:3306/shop"), "read only at first");
        writable.set(root, "env", "root@127.0.0.1:3306/shop", true).unwrap();
        let again = Writable::new(Some(file.clone()));
        assert!(again.allows(root, "env", "root@127.0.0.1:3306/shop"));
        assert!(!again.allows(root, "env", "root@db.example.com:3306/shop"), "pointed elsewhere");
        assert!(!again.allows(Path::new("/q"), "env", "root@127.0.0.1:3306/shop"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "readable only by the user");
        }
        writable.set(root, "env", "root@127.0.0.1:3306/shop", false).unwrap();
        assert!(!Writable::new(Some(file)).allows(root, "env", "root@127.0.0.1:3306/shop"));
    }
}
