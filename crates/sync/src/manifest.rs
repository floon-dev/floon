//! The manifest: a sync's files, each as the names of its pieces and of
//! the images taken out of it. JSON, compressed, sealed as a document.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Manifest {
    /// The format it was written in.
    pub format: u32,
    pub files: Vec<FileEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FileEntry {
    pub path: String,
    /// Its size restored, to check it.
    pub size: u64,
    /// Its pieces, without its images, in order.
    pub pieces: Vec<String>,
    /// Its images: where each goes back, and its name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<(u64, String)>,
}

/// Only the format, to tell a newer manifest from a broken one.
#[derive(Deserialize)]
pub(crate) struct Format {
    pub format: u32,
}
