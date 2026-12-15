//! Running git safely beside a full-screen interface: it can never ask on
//! the terminal (that would garble the screen and steal keys), never opens
//! an editor or pager, takes paths literally, and is stopped when it hangs.

use std::{
    ffi::{OsStr, OsString},
    path::Path,
    process::{Command, ExitStatus},
    time::Duration,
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

/// A git command in a work tree.
#[derive(Debug)]
pub(crate) struct Git {
    args: Vec<OsString>,
    network: Network,
    patient: bool,
    env: Vec<(&'static str, OsString)>,
    input: Option<Vec<u8>>,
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
        Self { args, network: Network::None, patient: false, env: Vec::new(), input: None }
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

    /// With the environment variable `name` set to `value`.
    pub(crate) fn env(mut self, name: &'static str, value: impl Into<OsString>) -> Self {
        self.env.push((name, value.into()));
        self
    }

    /// With `input` as what git reads.
    pub(crate) fn input(self, input: Vec<u8>) -> Self {
        Self { input: Some(input), ..self }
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
        if self.network == Network::Background {
            // Nobody is there to answer: every prompt fails right away.
            command
                .env_remove("GIT_ASKPASS")
                .env("SSH_ASKPASS", "false")
                .env("GCM_INTERACTIVE", "never");
        }
        for (name, value) in &self.env {
            command.env(name, value);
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
        let finished = crate::child::run_with(self.command(), self.input.as_deref(), timeout)?;
        Ok(Output { status: finished.status, stdout: finished.stdout, stderr: finished.stderr })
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
