//! Where agents' programs are found: the `PATH` of the user's shell.
//!
//! floon started from the desktop's app grid or dock has the `PATH` of the
//! desktop session, without what the shell's startup files add, like
//! nvm's folder or an agent's own `~/.<agent>/bin`. Its terminals run that
//! shell, so the agents typed into them are found there: the shell is asked
//! once for its `PATH`.

use std::{ffi::OsString, sync::OnceLock, time::Duration};

use term::SpawnSpec;

/// How long the shell may take to start: startup files can be slow, or
/// wait for something.
const TIMEOUT: Duration = Duration::from_secs(5);

/// Printed before the `PATH`, so that what startup files print is skipped.
const MARKER: &str = "__floon_path__";

/// The folders to look for programs in: the shell's, then floon's own.
pub(super) fn get() -> OsString {
    static PATH: OnceLock<OsString> = OnceLock::new();
    PATH.get_or_init(|| {
        let own = std::env::var_os("PATH").unwrap_or_default();
        match from_shell() {
            Some(shell) => merge(&shell, &own),
            None => own,
        }
    })
    .clone()
}

/// The `PATH` of the user's shell, started as the terminals start it:
/// interactive and as a login shell, in a terminal of its own. `printenv`
/// prints it the same way in every shell, also fish.
fn from_shell() -> Option<OsString> {
    let shell = std::env::var("SHELL").ok().filter(|shell| !shell.is_empty())?;
    let spec = SpawnSpec {
        program: Some(shell),
        args: ["-i", "-l", "-c", &format!("echo {MARKER}; printenv PATH")].map(String::from).into(),
        ..SpawnSpec::default()
    };
    let Some(out) = term::capture(&spec, TIMEOUT) else {
        tracing::warn!("the shell did not tell its PATH");
        return None;
    };
    parse(&out)
}

/// The line after the marker.
fn parse(out: &str) -> Option<OsString> {
    let mut lines = out.lines().skip_while(|line| line.trim() != MARKER).skip(1);
    lines.next().map(str::trim).filter(|path| !path.is_empty()).map(OsString::from)
}

/// The folders of `first`, then those of `then` not among them.
fn merge(first: &OsString, then: &OsString) -> OsString {
    let mut dirs: Vec<_> = std::env::split_paths(first).collect();
    for dir in std::env::split_paths(then) {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    std::env::join_paths(dirs).unwrap_or_else(|_| then.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_startup_files_print_is_skipped() {
        let out = "Welcome!\r\n__floon_path__\r\n/home/u/.nvm/bin:/usr/bin\r\n";
        assert_eq!(parse(out), Some("/home/u/.nvm/bin:/usr/bin".into()));
        assert_eq!(parse("no marker\n"), None);
        assert_eq!(parse("__floon_path__\n\n"), None);
    }

    #[test]
    fn the_shells_folders_come_first_and_none_twice() {
        let merged = merge(&"/a:/usr/bin".into(), &"/usr/bin:/b".into());
        assert_eq!(merged, OsString::from("/a:/usr/bin:/b"));
    }
}
