//! Running git safely beside a full-screen interface: it can never ask on
//! the terminal (that would garble the screen and steal keys), never opens
//! an editor or pager, takes paths literally, and is stopped when it hangs.

use std::{
    ffi::{OsStr, OsString},
    io::Read,
    path::Path,
    process::{Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};

/// How a git command may reach remotes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Network {
    /// It does not.
    None,
    /// For the user, who may answer a graphical password prompt.
    Interactive,
    /// In the background: never prompts, fails instead.
    Background,
}

/// How long a git command may run before it is stopped.
const LOCAL_TIMEOUT: Duration = Duration::from_secs(60);
const NETWORK_TIMEOUT: Duration = Duration::from_secs(180);
const BACKGROUND_TIMEOUT: Duration = Duration::from_secs(60);
/// For commands that write and may run hooks, e.g. tests before a commit:
/// stopped only when surely stuck.
const PATIENT_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// How long git gets to clean up, e.g. its lock files, once asked to stop.
const GRACE: Duration = Duration::from_secs(5);

/// A git command in a work tree.
#[derive(Debug)]
pub(crate) struct Git {
    args: Vec<OsString>,
    network: Network,
    patient: bool,
}

/// What a finished git command printed.
#[derive(Debug)]
pub(crate) struct Output {
    pub(crate) status: ExitStatus,
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: Vec<u8>,
}

impl Output {
    pub(crate) fn stdout(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    /// What git said went wrong: its last lines of errors, without hints.
    pub(crate) fn error(&self) -> String {
        let stderr = String::from_utf8_lossy(&self.stderr);
        let lines: Vec<&str> = stderr
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with("hint:"))
            .collect();
        let start = lines.len().saturating_sub(4);
        match lines[start..].join("\n") {
            message if message.is_empty() => format!("git failed ({})", self.status),
            message => message,
        }
    }
}

impl Git {
    /// Git in the repository checked out at `work_tree`.
    pub(crate) fn new(work_tree: &Path) -> Self {
        let mut args: Vec<OsString> = vec!["-C".into(), work_tree.into()];
        // Paths are file names, not patterns; no colors or paging.
        for arg in [
            "--literal-pathspecs",
            "--no-pager",
            "-c",
            "color.ui=false",
            "-c",
            "core.quotePath=false",
        ] {
            args.push(arg.into());
        }
        Self { args, network: Network::None, patient: false }
    }

    pub(crate) fn arg(mut self, arg: impl AsRef<OsStr>) -> Self {
        self.args.push(arg.as_ref().to_owned());
        self
    }

    pub(crate) fn args<I: IntoIterator<Item = S>, S: AsRef<OsStr>>(mut self, args: I) -> Self {
        self.args.extend(args.into_iter().map(|arg| arg.as_ref().to_owned()));
        self
    }

    pub(crate) fn network(self, network: Network) -> Self {
        Self { network, ..self }
    }

    /// For a command that writes to the repository and may run hooks:
    /// given time, as stopping it midway could leave locks behind.
    pub(crate) fn patient(self) -> Self {
        Self { patient: true, ..self }
    }

    fn command(&self) -> Command {
        let mut command = Command::new("git");
        command
            .args(&self.args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Messages in English, as floon reads some.
            .env("LC_ALL", "C")
            .env("LANGUAGE", "C")
            // Never on the terminal: no prompts, editors or pagers.
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_EDITOR", "true")
            .env("GIT_SEQUENCE_EDITOR", "true")
            .env("GIT_MERGE_AUTOEDIT", "no")
            .env("GIT_PAGER", "cat")
            .env("PAGER", "cat")
            // ssh asks for passphrases through a graphical helper, if
            // there is one, instead of the terminal.
            .env("SSH_ASKPASS_REQUIRE", "force")
            // gpg would ask for a signing passphrase on the terminal.
            .env_remove("GPG_TTY");
        // Its own process group, out of the terminal's foreground: a
        // program that still opens the terminal is stopped rather than
        // reading the user's keys, and the timeout ends it.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        if self.network == Network::Background {
            // Nobody is there to answer: every prompt fails right away.
            command
                .env_remove("GIT_ASKPASS")
                .env("SSH_ASKPASS", "false")
                .env("GCM_INTERACTIVE", "never");
        }
        command
    }

    /// Runs git to its end; an error if it could not start, or ran too
    /// long and was stopped.
    pub(crate) fn output(&self) -> std::io::Result<Output> {
        let timeout = match self.network {
            _ if self.patient => PATIENT_TIMEOUT,
            Network::None => LOCAL_TIMEOUT,
            Network::Interactive => NETWORK_TIMEOUT,
            Network::Background => BACKGROUND_TIMEOUT,
        };
        let mut child = self.command().spawn()?;
        // Read while it runs, so that a full pipe never blocks it.
        let read = |pipe: Option<Box<dyn Read + Send>>| {
            std::thread::spawn(move || {
                let mut bytes = Vec::new();
                if let Some(mut pipe) = pipe {
                    let _ = pipe.read_to_end(&mut bytes);
                }
                bytes
            })
        };
        let stdout = read(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
        let stderr = read(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
        let started = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if started.elapsed() > timeout {
                stop(&mut child);
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    format!("git took longer than {} s and was stopped", timeout.as_secs()),
                ));
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let stdout = stdout.join().unwrap_or_default();
        let stderr = stderr.join().unwrap_or_default();
        Ok(Output { status, stdout, stderr })
    }

    /// Runs git; its output if it succeeded, else what it said went wrong.
    pub(crate) fn run(&self) -> Result<Output, String> {
        let output = self.output().map_err(|err| format!("Could not run git: {err}"))?;
        if output.status.success() { Ok(output) } else { Err(output.error()) }
    }

    /// Runs git; what it printed, trimmed, if it succeeded.
    pub(crate) fn read(&self) -> Result<String, String> {
        self.run().map(|output| output.stdout().trim().to_owned())
    }

    /// Whether git ran and succeeded.
    #[cfg(test)]
    pub(crate) fn succeeds(&self) -> bool {
        self.output().is_ok_and(|output| output.status.success())
    }
}

/// Stops git and what it started, ssh and helpers too: asked first, so
/// that it removes its lock files, then made to after [`GRACE`].
fn stop(child: &mut std::process::Child) {
    use rustix::process::{Pid, Signal, kill_process_group};
    // git leads a process group of its own: its id is the group's.
    let group = i32::try_from(child.id()).ok().and_then(Pid::from_raw);
    let signal = |signal| {
        if let Some(group) = group {
            let _ = kill_process_group(group, signal);
        }
    };
    signal(Signal::TERM);
    let asked = Instant::now();
    while asked.elapsed() < GRACE {
        if child.try_wait().ok().flatten().is_some() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    signal(Signal::KILL);
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_are_git_own_last_words() {
        let dir = tempfile::tempdir().unwrap();
        let Err(error) = Git::new(dir.path()).args(["rev-parse", "HEAD"]).run() else {
            return; // Inside some repository after all.
        };
        assert!(error.contains("not a git repository") || error.contains("git"), "{error}");
        assert!(!error.contains("hint:"));
    }
}
