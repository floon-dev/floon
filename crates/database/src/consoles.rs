//! The text of each database's console, kept on this computer in a file
//! readable only by the user, as statements may name what is private.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

/// Longest text kept, in bytes.
const MOST: usize = 1 << 20;

#[derive(Debug)]
pub(crate) struct Consoles {
    file: Option<PathBuf>,
    /// By project and database, as read when first asked.
    texts: Mutex<Option<BTreeMap<String, String>>>,
}

impl Consoles {
    pub fn new(file: Option<PathBuf>) -> Self {
        Self { file, texts: Mutex::new(None) }
    }

    pub fn text(&self, root: &Path, connection: &str) -> String {
        self.with(|texts| texts.get(&key(root, connection)).cloned().unwrap_or_default())
    }

    pub fn save(&self, root: &Path, connection: &str, text: String) -> Result<(), String> {
        if text.len() > MOST {
            return Err("Too long to keep.".into());
        }
        let bytes = self.with(|texts| {
            if text.trim().is_empty() {
                texts.remove(&key(root, connection));
            } else {
                texts.insert(key(root, connection), text);
            }
            serde_json::to_vec_pretty(texts)
        });
        let Some(file) = &self.file else { return Ok(()) };
        let bytes = bytes.map_err(|err| err.to_string())?;
        store::write_atomic(file, &bytes).map_err(|err| format!("Could not save: {err}"))
    }

    fn with<T>(&self, f: impl FnOnce(&mut BTreeMap<String, String>) -> T) -> T {
        let mut texts = self.texts.lock().unwrap_or_else(PoisonError::into_inner);
        f(texts.get_or_insert_with(|| self.read()))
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
    fn keeps_each_text_in_a_private_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("consoles.json");
        let consoles = Consoles::new(Some(file.clone()));
        let root = Path::new("/p");
        consoles.save(root, "env", "select 1;".into()).unwrap();
        assert_eq!(Consoles::new(Some(file.clone())).text(root, "env"), "select 1;");
        assert_eq!(consoles.text(root, "saved-1"), "");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "readable only by the user");
        }
        consoles.save(root, "env", "  ".into()).unwrap();
        assert_eq!(Consoles::new(Some(file)).text(root, "env"), "");
    }
}
