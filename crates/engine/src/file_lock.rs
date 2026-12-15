//! A lock on a file, which floons of this computer share: held until
//! dropped, and the others wait for it.

use std::{fs::File, io, path::Path};

#[derive(Debug)]
pub(crate) struct FileLock(#[expect(dead_code, reason = "held until dropped")] File);

impl FileLock {
    /// Takes the lock of `path`, made if there is none; waits for it.
    pub(crate) fn take(path: &Path) -> io::Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let file =
            std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(path)?;
        rustix::fs::flock(&file, rustix::fs::FlockOperation::LockExclusive)?;
        Ok(Self(file))
    }
}
