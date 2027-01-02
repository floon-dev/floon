//! Ends a plugin's programs with floon, however that ends: killed, it ends
//! nothing itself. On Linux the sandbox does it. Where there is none that
//! could, floon's own program starts the plugin's and stays beside it: once
//! the other end of its standard error, which is floon, is gone, it ends
//! all there is.

use std::{
    io,
    os::{
        fd::{AsFd, OwnedFd},
        unix::{net::UnixStream, process::ExitStatusExt},
    },
    path::Path,
    process::{Command, ExitStatus},
};

use rustix::{
    event::{PollFd, PollFlags, poll},
    process::{Signal, getpgrp, getpid, kill_process, kill_process_group},
};

/// floon's argument that makes it the tether.
const ARGUMENT: &str = "--beside-plugin";

/// What starts `program`, whose arguments are still to come, on a tether. It
/// has to lead a process group, and its standard error to be a socket.
pub(super) fn command(floon: &Path, program: &Path) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(floon);
    command.arg(ARGUMENT).arg(program);
    command
}

/// Is the tether, if this process was started for that.
pub(super) fn run() {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_none_or(|argument| argument != ARGUMENT) {
        return;
    }
    let ended = args
        .next()
        .ok_or_else(|| io::ErrorKind::InvalidInput.into())
        .and_then(|program| beside(Command::new(program).args(args)));
    match ended {
        Ok(status) => end_as(status),
        Err(err) => {
            eprintln!("The plugin could not start: {err}");
            std::process::exit(126);
        }
    }
}

/// Runs `program` until it or floon ends.
fn beside(program: &mut Command) -> io::Result<ExitStatus> {
    let floon = UnixStream::from(io::stderr().as_fd().try_clone_to_owned()?);
    std::thread::spawn(move || {
        wait_for_end(&floon);
        let _ = kill_process_group(getpgrp(), Signal::KILL);
    });
    let mut program = program.spawn()?;
    // The pipes are the program's alone: floon sees when it closes them.
    let nothing: OwnedFd =
        std::fs::File::options().read(true).write(true).open("/dev/null")?.into();
    rustix::stdio::dup2_stdin(&nothing)?;
    rustix::stdio::dup2_stdout(&nothing)?;
    program.wait()
}

/// Returns once the other end is gone. Waits for it without reading, as the
/// program may have said that reads are not to wait.
fn wait_for_end(floon: &UnixStream) {
    loop {
        let mut ends = [PollFd::new(floon, PollFlags::IN)];
        match poll(&mut ends, None) {
            Ok(_) => {}
            Err(rustix::io::Errno::INTR) => continue,
            Err(_) => return,
        }
        match io::Read::read(&mut &*floon, &mut [0; 64]) {
            // floon says nothing there.
            Ok(1..) => {}
            Err(err)
                if matches!(err.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {
            }
            Ok(0) | Err(_) => return,
        }
    }
}

/// Ends as the program did, for floon to see.
fn end_as(status: ExitStatus) -> ! {
    if let Some(signal) = status.signal().and_then(Signal::from_named_raw) {
        let _ = kill_process(getpid(), signal);
    }
    std::process::exit(status.code().unwrap_or(1));
}
