//! Child processes in pseudo-terminals.

use std::{
    io::{Read, Write},
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

use crate::{Error, GridSize, Result};

/// What to run in a terminal.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpawnSpec {
    /// Program to run; `None` starts the user's login shell.
    pub program: Option<String>,
    pub args: Vec<String>,
    /// Working directory; `None` inherits the current one.
    pub cwd: Option<PathBuf>,
    /// Additional environment variables.
    pub env: Vec<(String, String)>,
}

impl SpawnSpec {
    /// The user's login shell.
    #[must_use]
    pub fn shell() -> Self {
        Self::default()
    }

    fn command(&self) -> CommandBuilder {
        let mut cmd = match &self.program {
            Some(program) => {
                let mut cmd = CommandBuilder::new(program);
                cmd.args(&self.args);
                cmd
            }
            None => CommandBuilder::new_default_prog(),
        };
        if let Some(cwd) = self.cwd.clone().or_else(|| std::env::current_dir().ok()) {
            cmd.cwd(cwd);
        }
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("TERM_PROGRAM", meta::APP_NAME);
        cmd.env("TERM_PROGRAM_VERSION", meta::VERSION);
        for (key, value) in &self.env {
            cmd.env(key, value);
        }
        cmd
    }
}

/// The master side of a pseudo-terminal, shared between the session thread
/// (resizing) and handles (process queries).
pub(crate) type SharedMaster = Arc<Mutex<Box<dyn MasterPty + Send>>>;

/// A running child process attached to the master side of a pseudo-terminal.
pub(crate) struct Pty {
    master: SharedMaster,
    child: Box<dyn Child + Send + Sync>,
}

/// The two directions of a started program's terminal.
pub(crate) struct Streams {
    /// Its output.
    pub(crate) output: Box<dyn Read + Send>,
    /// Its input.
    pub(crate) input: Box<dyn Write + Send>,
}

impl Pty {
    /// Starts the process; returns the PTY and its output and input.
    pub(crate) fn spawn(spec: &SpawnSpec, size: GridSize) -> Result<(Self, Streams)> {
        let pair = native_pty_system().openpty(pty_size(size)).map_err(pty_error)?;
        let child = pair.slave.spawn_command(spec.command()).map_err(pty_error)?;
        // The child holds its own handle to the slave side; ours must be
        // closed so that the reader sees EOF once the child exits.
        drop(pair.slave);
        let output = pair.master.try_clone_reader().map_err(pty_error)?;
        let input = pair.master.take_writer().map_err(pty_error)?;
        let pty = Self { master: Arc::new(Mutex::new(pair.master)), child };
        Ok((pty, Streams { output, input }))
    }

    pub(crate) fn resize(&self, size: GridSize) -> Result<()> {
        lock(&self.master).resize(pty_size(size)).map_err(pty_error)
    }

    pub(crate) fn master(&self) -> SharedMaster {
        Arc::clone(&self.master)
    }

    pub(crate) fn child_pid(&self) -> Option<u32> {
        self.child.process_id()
    }

    pub(crate) fn kill(&mut self) -> Result<()> {
        self.child.kill()?;
        Ok(())
    }

    /// The child's exit code, if it ended; does not wait.
    pub(crate) fn try_wait(&mut self) -> Option<u32> {
        match self.child.try_wait() {
            Ok(status) => status.map(|status| status.exit_code()),
            Err(err) => {
                tracing::debug!(%err, "could not check the child");
                None
            }
        }
    }

    /// Waits for the child and returns its exit code.
    pub(crate) fn wait(&mut self) -> Result<u32> {
        Ok(self.child.wait()?.exit_code())
    }
}

/// Runs `spec` in a terminal of its own, where a shell started as
/// interactive has the terminal to itself, and returns what it printed;
/// `None` if it could not start or did not end within `timeout`, when it
/// is stopped. Blocks: call it off the user interface's thread.
#[must_use]
pub fn capture(spec: &SpawnSpec, timeout: Duration) -> Option<String> {
    let (mut pty, streams) = Pty::spawn(spec, GridSize::new(200, 50)).ok()?;
    drop(streams.input);
    let (sender, receiver) = mpsc::channel();
    let mut output = streams.output;
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let mut chunk = [0; 4096];
        // Ends at EOF, or with an error once the program and its terminal
        // are gone.
        while let Ok(read @ 1..) = output.read(&mut chunk) {
            out.extend_from_slice(&chunk[..read]);
        }
        let _ = sender.send(out);
    });
    let started = Instant::now();
    while pty.try_wait().is_none() {
        if started.elapsed() >= timeout {
            let _ = pty.kill();
            let _ = pty.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    // Closing the terminal ends the reader.
    drop(pty);
    let out = receiver.recv_timeout(Duration::from_secs(1)).ok()?;
    Some(String::from_utf8_lossy(&out).into_owned())
}

/// Process id of the foreground process group of the terminal (the program
/// the user currently interacts with).
pub(crate) fn foreground_pid(master: &SharedMaster) -> Option<u32> {
    #[cfg(unix)]
    {
        lock(master).process_group_leader().and_then(|pid| u32::try_from(pid).ok())
    }
    #[cfg(not(unix))]
    {
        let _ = master;
        None
    }
}

fn lock(master: &SharedMaster) -> std::sync::MutexGuard<'_, Box<dyn MasterPty + Send>> {
    // A poisoned lock only means another thread panicked while resizing;
    // the PTY itself is still usable.
    master.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn pty_size(size: GridSize) -> PtySize {
    let size = size.clamped();
    PtySize {
        rows: size.rows,
        cols: size.cols,
        pixel_width: size.cols.saturating_mul(size.cell_width_px),
        pixel_height: size.rows.saturating_mul(size.cell_height_px),
    }
}

#[expect(clippy::needless_pass_by_value, reason = "used as map_err adapter")]
fn pty_error(err: impl ToString) -> Error {
    Error::Pty(err.to_string())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn sh(script: &str) -> SpawnSpec {
        SpawnSpec {
            program: Some("sh".into()),
            args: vec!["-c".into(), script.into()],
            ..SpawnSpec::default()
        }
    }

    #[test]
    fn captures_what_a_program_prints_in_its_own_terminal() {
        let out = capture(&sh("echo one; test -t 0 && echo terminal"), Duration::from_secs(5));
        let out = out.expect("sh ran");
        assert!(out.contains("one") && out.contains("terminal"), "{out:?}");
    }

    #[test]
    fn a_program_that_does_not_end_is_stopped() {
        let started = Instant::now();
        assert_eq!(capture(&sh("sleep 30"), Duration::from_millis(300)), None);
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
