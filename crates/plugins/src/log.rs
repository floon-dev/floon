//! What a plugin prints, and what floon has to say about it, in a file of
//! its own.

use std::{
    fs::File,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

/// A file larger than this starts anew; the one before is kept.
const MOST_BYTES: u64 = 1024 * 1024;

#[derive(Clone)]
pub(crate) struct Log(Arc<Mutex<Inner>>);

struct Inner {
    path: PathBuf,
    /// None where it cannot be written: the plugin runs all the same.
    file: Option<File>,
    bytes: u64,
}

impl Log {
    pub(crate) fn at(path: &Path) -> Self {
        let mut inner = Inner { path: path.to_owned(), file: None, bytes: 0 };
        if let Err(err) = inner.open() {
            tracing::warn!(%err, path = %path.display(), "no log of a plugin");
        }
        Self(Arc::new(Mutex::new(inner)))
    }

    /// Adds a line the plugin printed, as text: what would control the
    /// terminal it is read in is left out.
    pub(crate) fn line(&self, line: &[u8]) {
        let mut line = String::from_utf8_lossy(line).into_owned();
        line.retain(|c| !c.is_control() || c == '\t');
        line.push('\n');
        self.0.lock().unwrap_or_else(PoisonError::into_inner).add(line.as_bytes());
    }

    /// Adds what floon says of it.
    pub(crate) fn note(&self, note: &str) {
        for line in note.lines() {
            self.line(format!("[{}] {line}", meta::APP_NAME).as_bytes());
        }
    }
}

impl Inner {
    fn open(&mut self) -> io::Result<()> {
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let file = File::options().create(true).append(true).open(&self.path)?;
        self.bytes = file.metadata()?.len();
        self.file = Some(file);
        Ok(())
    }

    fn add(&mut self, bytes: &[u8]) {
        if self.bytes > MOST_BYTES {
            let _ = std::fs::rename(&self.path, self.path.with_extension("old.log"));
            let _ = self.open();
        }
        if let Some(file) = &mut self.file
            && file.write_all(bytes).is_ok()
        {
            self.bytes += bytes.len() as u64;
        }
    }
}

#[test]
fn a_log_does_not_grow_without_end() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("logs/one.log");
    let log = Log::at(&path);
    log.note("started");
    log.line(b"\x1b]52;c;eA==\x07a\tb\r");
    let kept = std::fs::read_to_string(&path).unwrap();
    assert_eq!(kept, "[floon] started\n]52;c;eA==a\tb\n");
    for _ in 0..40 {
        log.line(&vec![b'x'; 100 * 1024]);
    }
    let size = |path: &Path| std::fs::metadata(path).unwrap().len();
    assert!(size(&path) < 2 * MOST_BYTES);
    assert!(size(&folder.path().join("logs/one.old.log")) < 2 * MOST_BYTES);
}
