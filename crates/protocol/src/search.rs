//! Finding files by name in the folders a file browser shows, the way
//! editors' "go to file" does: typed letters in order, not necessarily
//! next to each other, best matches first.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::EntryKind;

/// The best matches of a query.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Found {
    /// Best first; at most a few hundred.
    pub matches: Vec<FileMatch>,
    /// How many entries matched in all.
    pub total: usize,
    /// Some folder is still being read; more may match soon.
    #[serde(default)]
    pub indexing: bool,
    /// Some folder holds too much to be searched completely.
    #[serde(default)]
    pub truncated: bool,
}

/// A file or folder that matches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct FileMatch {
    pub path: PathBuf,
    /// The searched folder it is in.
    pub root: PathBuf,
    pub kind: EntryKind,
    /// Where the query matched: char indices into the path relative to
    /// `root`, ascending.
    pub positions: Vec<u32>,
}

impl FileMatch {
    /// The path relative to the searched folder, as matched.
    #[must_use]
    pub fn relative(&self) -> String {
        self.path.strip_prefix(&self.root).unwrap_or(&self.path).to_string_lossy().into_owned()
    }
}
