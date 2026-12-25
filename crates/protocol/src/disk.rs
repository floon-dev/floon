//! What an interface asks of the disk floon works on, which may not be the
//! one the interface runs on: it never looks itself.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// A question about the disk; answered with exactly one [`DiskReply`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", tag = "request")]
pub enum DiskRequest {
    /// Whether `folder`, as typed, can be a project's: `~` is the home
    /// folder. Answered with [`DiskReply::Folder`].
    CheckFolder { folder: PathBuf },
    /// Whether the file at `path` is text. Answered with
    /// [`DiskReply::File`].
    InspectFile { path: PathBuf },
    /// The screenshot at `path`, one of those listed, scaled to fit in
    /// `width` × `height` pixels. Answered with [`DiskReply::Picture`].
    ReadScreenshot { path: PathBuf, width: u32, height: u32 },
}

/// The answer to a [`DiskRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", tag = "reply")]
pub enum DiskReply {
    /// The folder, with the home folder written out.
    Folder { root: PathBuf },
    /// `text`: for an editor, rather than an image or another binary file,
    /// for the app the system chose for it. A file that cannot be read
    /// counts as text: the editor then says why.
    File { text: bool },
    /// An image, in base64, and its type, e.g. `image/png`.
    Picture { media_type: String, data: String },
    /// It cannot be; `why`, for people.
    Refused { why: String },
}
