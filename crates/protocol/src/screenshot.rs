//! Screenshots taken while the user interface runs, to paste into a
//! terminal with a click instead of looking for them in a folder.

use std::{path::PathBuf, time::SystemTime};

use serde::{Deserialize, Serialize};

/// The most screenshots listed; older ones drop out.
pub const MAX_SCREENSHOTS: usize = 12;

/// A screenshot: an image file that appeared in a screenshot folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Screenshot {
    pub path: PathBuf,
    /// When the file was last written.
    pub taken: SystemTime,
}
