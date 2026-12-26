//! What an interface asks of the disk floon works on, which may not be the
//! one the interface runs on: it never looks itself.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// A question about the disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "method", content = "params")]
pub enum DiskRequest {
    /// Whether `folder`, as typed, can be a project's: `~` is the home
    /// folder.
    #[serde(rename = "disk.check_folder")]
    CheckFolder { folder: PathBuf },
    /// Whether the file at `path` is text.
    #[serde(rename = "disk.inspect_file")]
    InspectFile { path: PathBuf },
    /// The screenshot at `path`, one of those listed, scaled to fit in
    /// `width` × `height` pixels.
    #[serde(rename = "disk.read_screenshot")]
    ReadScreenshot { path: PathBuf, width: u32, height: u32 },
}

crate::results::replies! {
    /// floon's answer to a [`DiskRequest`].
    pub enum DiskReply {
        /// A folder there is.
        Folder as CheckedFolder {
            /// Its path, the home folder written out.
            root: PathBuf,
        },
        /// What a file holds.
        File as InspectedFile {
            /// Whether it is text, to open in an editor.
            text: bool,
        },
        /// A picture.
        Picture as Picture {
            /// Its type, e.g. `image/png`.
            media_type: String,
            /// Its content, in standard base64.
            data: String,
        },
    } or {}
}
