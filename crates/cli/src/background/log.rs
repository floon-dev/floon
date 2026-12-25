//! floon's log, from the daily files it writes.

use std::{
    fs::File,
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use miette::{IntoDiagnostic, WrapErr, miette};

/// How often to look for more.
const LOOK: Duration = Duration::from_millis(300);

/// Prints the last `lines` lines, and with `follow` what is added.
pub fn show(folder: &Path, lines: usize, follow: bool) -> miette::Result<()> {
    let mut path = newest(folder).ok_or_else(|| miette!("There is no log yet"))?;
    let mut file = open(&path)?;
    let mut log = Vec::new();
    file.read_to_end(&mut log).into_diagnostic()?;
    if !print(last_lines(&log, lines))? || !follow {
        return Ok(());
    }
    loop {
        std::thread::sleep(LOOK);
        let mut more = Vec::new();
        file.read_to_end(&mut more).into_diagnostic()?;
        if !print(&more)? {
            return Ok(());
        }
        // A new day has a new file.
        if let Some(next) = newest(folder).filter(|next| more.is_empty() && *next != path) {
            path = next;
            file = open(&path)?;
        }
    }
}

/// The latest file: they are named by day.
fn newest(folder: &Path) -> Option<PathBuf> {
    let files = std::fs::read_dir(folder).ok()?.flatten().map(|entry| entry.path());
    files.filter(|path| path.is_file()).max()
}

fn open(path: &Path) -> miette::Result<File> {
    File::open(path)
        .into_diagnostic()
        .wrap_err_with(|| format!("could not read {}", path.display()))
}

fn last_lines(log: &[u8], lines: usize) -> &[u8] {
    let ends = log.iter().enumerate().rev().filter(|(_, byte)| **byte == b'\n');
    // The last line's own end does not begin another.
    ends.map(|(at, _)| at + 1)
        .filter(|start| *start < log.len())
        .nth(lines.saturating_sub(1))
        .map_or(log, |start| &log[start..])
}

/// Whether anyone still reads: `floon service logs | head` ends well.
fn print(text: &[u8]) -> miette::Result<bool> {
    let mut out = std::io::stdout().lock();
    match out.write_all(text).and_then(|()| out.flush()) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == ErrorKind::BrokenPipe => Ok(false),
        Err(err) => Err(err).into_diagnostic(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_lines_are_whole() {
        assert_eq!(last_lines(b"a\nb\nc\n", 2), b"b\nc\n");
        assert_eq!(last_lines(b"a\nb\nc\n", 1), b"c\n");
        assert_eq!(last_lines(b"a\nb\n", 9), b"a\nb\n");
        assert_eq!(last_lines(b"", 3), b"");
    }
}
