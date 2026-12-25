//! Changes to files and folders a file browser asks for, and the checks
//! of the names people type for them.

use std::{
    fmt,
    path::{Component, Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::Listings;

/// A change on disk. The engine reports failures as
/// [`Event::Error`](crate::Event); file browsers see the result in the
/// listings of the folders they watch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "method", content = "params")]
pub enum FileOp {
    /// Creates an empty file, and the folders leading to it. Fails if it
    /// exists.
    #[serde(rename = "files.create_file")]
    CreateFile { path: PathBuf },
    /// Creates a folder, and the folders leading to it. Fails if it exists.
    #[serde(rename = "files.create_folder")]
    CreateFolder { path: PathBuf },
    /// Renames or moves a file or folder. Fails if `to` exists, instead of
    /// replacing it.
    #[serde(rename = "files.rename")]
    Rename { from: PathBuf, to: PathBuf },
    /// Moves a file or folder to the trash, where it can be restored from.
    #[serde(rename = "files.trash")]
    Trash { path: PathBuf },
}

/// Why a typed name cannot be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameError {
    Empty,
    /// Names a folder up or the same one: `..`, `.`, or a path from `/`.
    OutsideFolder,
    /// A rename was given a path, not a name.
    Separator,
    Exists(String),
}

impl fmt::Display for NameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("Enter a name"),
            Self::OutsideFolder => f.write_str("Only names inside this folder are allowed"),
            Self::Separator => f.write_str("A name cannot contain “/”"),
            Self::Exists(name) => write!(f, "“{name}” already exists here"),
        }
    }
}

/// The path that `name`, as typed, gives inside `folder`: a name, or with
/// `nested`, a relative path like `src/main.rs` whose folders are created
/// too. Spaces around it are dropped. An entry already in `listings` by
/// that name is refused; one not listed yet makes the engine fail.
///
/// # Errors
/// When the name is empty, leaves `folder`, has a separator without
/// `nested`, or exists. `unchanged` (the entry being renamed) may keep its
/// name.
pub fn entry_path(
    folder: &Path,
    name: &str,
    nested: bool,
    unchanged: Option<&Path>,
    listings: &Listings,
) -> Result<PathBuf, NameError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(NameError::Empty);
    }
    let relative = Path::new(name);
    if !relative.components().all(|component| matches!(component, Component::Normal(_))) {
        return Err(NameError::OutsideFolder);
    }
    if !nested && name.contains(std::path::is_separator) {
        return Err(NameError::Separator);
    }
    let path = relative.components().fold(folder.to_path_buf(), |path, part| path.join(part));
    if unchanged == Some(path.as_path()) {
        return Ok(path);
    }
    // The first part decides: `src/new.rs` may go into an existing `src`
    // folder, but not past a file named `src`.
    let mut parts = relative.components();
    let first = parts.next().map(|part| part.as_os_str().to_string_lossy());
    let last_part = parts.next().is_none();
    let taken = listings.get(folder).and_then(|listing| {
        listing.entries.iter().find(|entry| Some(entry.name.as_str()) == first.as_deref())
    });
    match taken {
        Some(entry) if last_part || entry.kind == crate::EntryKind::File => {
            Err(NameError::Exists(entry.name.clone()))
        }
        _ => Ok(path),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::{EntryKind, Folder, FolderEntry};

    fn listings() -> Listings {
        let entry =
            |name: &str, kind| FolderEntry { name: name.into(), kind, ignored: false, link: false };
        let folder = Folder {
            entries: vec![entry("src", EntryKind::Folder), entry("notes.md", EntryKind::File)],
            error: None,
        };
        Listings::from([(PathBuf::from("/p"), Arc::new(folder))])
    }

    #[test]
    fn names_stay_inside_their_folder() {
        let check = |name, nested| entry_path(Path::new("/p"), name, nested, None, &listings());
        assert_eq!(check("  a.rs ", false), Ok(PathBuf::from("/p/a.rs")));
        assert_eq!(check("src/a.rs", true), Ok(PathBuf::from("/p/src/a.rs")));
        assert_eq!(check("src/a.rs", false), Err(NameError::Separator));
        assert_eq!(check(" ", true), Err(NameError::Empty));
        assert_eq!(check("../a", true), Err(NameError::OutsideFolder));
        assert_eq!(check("/etc/a", true), Err(NameError::OutsideFolder));
        assert_eq!(check("a/./b", true), Ok(PathBuf::from("/p/a/b")));
        assert_eq!(check(".", true), Err(NameError::OutsideFolder));
    }

    #[test]
    fn names_taken_are_refused() {
        let check = |name, unchanged: Option<&str>| {
            entry_path(Path::new("/p"), name, true, unchanged.map(Path::new), &listings())
        };
        assert_eq!(check("src", None), Err(NameError::Exists("src".into())));
        assert_eq!(check("notes.md/a", None), Err(NameError::Exists("notes.md".into())));
        assert_eq!(check("src/new.rs", None), Ok(PathBuf::from("/p/src/new.rs")));
        assert_eq!(check("notes.md", Some("/p/notes.md")), Ok(PathBuf::from("/p/notes.md")));
    }
}
