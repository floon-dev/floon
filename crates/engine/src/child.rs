//! Running a program to its end beside a full-screen interface: never on
//! the terminal, read while it runs, and stopped when it hangs.

use std::{
    io::{Read, Write},
    process::{Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};

/// How long a program gets to clean up, e.g. its lock files, once asked
/// to stop.
const GRACE: Duration = Duration::from_secs(5);

/// What a finished program printed.
#[derive(Debug)]
pub(crate) struct Finished {
    pub(crate) status: ExitStatus,
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: Vec<u8>,
}

/// Runs `command` to its end, without input; an error if it could not
/// start, or ran longer than `timeout` and was stopped.
pub(crate) fn run(command: Command, timeout: Duration) -> std::io::Result<Finished> {
    run_with(command, None, timeout)
}

/// Runs `command` to its end with `input`, if any, as what it reads.
pub(crate) fn run_with(
    mut command: Command,
    input: Option<&[u8]>,
    timeout: Duration,
) -> std::io::Result<Finished> {
    let stdin = if input.is_some() { Stdio::piped() } else { Stdio::null() };
    command.stdin(stdin).stdout(Stdio::piped()).stderr(Stdio::piped());
    // Its own process group, out of the terminal's foreground: a program
    // that still opens the terminal is stopped rather than reading the
    // user's keys, and the timeout ends it and what it started.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command.spawn()?;
    let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    std::thread::scope(|scope| {
        // Written while it runs, so that it can answer as it reads; the
        // pipe closes when all is written, or when it stopped reading.
        if let (Some(mut stdin), Some(input)) = (stdin, input) {
            scope.spawn(move || {
                let _ = stdin.write_all(input);
            });
        }
        // Read while it runs, so that a full pipe never blocks it.
        let read = |pipe: Option<Box<dyn Read + Send>>| {
            scope.spawn(move || {
                let mut bytes = Vec::new();
                if let Some(mut pipe) = pipe {
                    let _ = pipe.read_to_end(&mut bytes);
                }
                bytes
            })
        };
        let stdout = read(stdout.map(|p| Box::new(p) as Box<dyn Read + Send>));
        let stderr = read(stderr.map(|p| Box::new(p) as Box<dyn Read + Send>));
        let started = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if started.elapsed() > timeout {
                // Its pipes close with it, which ends the threads.
                stop(&mut child);
                let program = command.get_program().to_string_lossy().into_owned();
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    format!("{program} took longer than {} s and was stopped", timeout.as_secs()),
                ));
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let stdout = stdout.join().unwrap_or_default();
        let stderr = stderr.join().unwrap_or_default();
        Ok(Finished { status, stdout, stderr })
    })
}

/// Stops a program and what it started: asked first, so that it removes
/// its lock files, then made to after [`GRACE`].
fn stop(child: &mut std::process::Child) {
    use rustix::process::{Pid, Signal, kill_process_group};
    // It leads a process group of its own: its id is the group's.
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
    fn a_program_is_read_to_its_end() {
        let mut command = Command::new("sh");
        command.args(["-c", "echo out; echo err >&2; exit 3"]);
        let finished = run(command, Duration::from_secs(10)).unwrap();
        assert_eq!(finished.stdout, b"out\n");
        assert_eq!(finished.stderr, b"err\n");
        assert_eq!(finished.status.code(), Some(3));
    }

    #[test]
    fn a_program_reads_what_it_is_given() {
        let input = vec![b'x'; 1 << 20];
        let finished = run_with(Command::new("cat"), Some(&input), Duration::from_secs(10));
        assert_eq!(finished.unwrap().stdout, input);
    }

    #[test]
    fn a_program_that_hangs_is_stopped() {
        let mut command = Command::new("sleep");
        command.arg("30");
        let started = Instant::now();
        let err = run(command, Duration::from_millis(200)).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}
