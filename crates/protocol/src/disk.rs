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
    /// Folders `typed` may mean, for a project to be in: a part of a name,
    /// or a path, whose folders are told as it is typed. For nothing typed,
    /// those worked in lately that are no projects yet.
    #[serde(rename = "disk.find_folders")]
    FindFolders { typed: String },
    /// Makes `folder`, as typed, and those it is in, unless it is there:
    /// `~` is the home folder.
    #[serde(rename = "disk.create_folder")]
    CreateFolder { folder: PathBuf },
    /// Whether the file at `path` is text.
    #[serde(rename = "disk.inspect_file")]
    InspectFile { path: PathBuf },
    /// The screenshot at `path`, one of those listed, scaled to fit in
    /// `width` × `height` pixels.
    #[serde(rename = "disk.read_screenshot")]
    ReadScreenshot { path: PathBuf, width: u32, height: u32 },
}

/// A folder a project may be in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct FoundFolder {
    pub path: PathBuf,
    /// Its path to show, with `~` for the home folder.
    pub shown: String,
    /// Which chars of `shown` matched what was typed.
    pub positions: Vec<u32>,
    /// Whether it is a git repository.
    pub repository: bool,
    /// When something was last done in it, in seconds since 1970; 0 where
    /// that cannot be told.
    pub changed: u64,
}

crate::results::replies! {
    /// floon's answer to a [`DiskRequest`].
    pub enum DiskReply {
        /// A folder there is.
        Folder as CheckedFolder {
            /// Its path, the home folder written out.
            root: PathBuf,
        },
        /// Folders found.
        Folders as FoundFolders {
            /// Best first.
            folders: Vec<FoundFolder>,
            /// The one typed, where there is none yet and it could be made:
            /// its path, with `~` for the home folder.
            create: Option<String>,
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
