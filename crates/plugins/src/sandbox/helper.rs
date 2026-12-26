//! The first program in a sandbox with a network of its own, floon itself:
//! it listens where the plugin's proxy is to be, hands that out to the floon
//! outside, and becomes the plugin's program.

use std::{
    io::{self, IoSlice, IoSliceMut, Read},
    mem::MaybeUninit,
    net::{Ipv4Addr, TcpListener},
    os::{
        fd::{AsFd, OwnedFd},
        unix::{net::UnixStream, process::CommandExt},
    },
    process::Command,
};

use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
};

/// floon's argument that makes it the helper.
pub(super) const ARGUMENT: &str = "--in-plugin-sandbox";

/// Where the proxy is in the sandbox, whose network has nothing else.
pub(super) const PORT: u16 = 8118;

/// Does what the sandbox of a plugin needs, if this process was started for
/// that, and never returns then. To be called first by every program that
/// runs the service.
pub fn run_helper() {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_none_or(|argument| argument != ARGUMENT) {
        return;
    }
    let failed = match hand_out_listener() {
        Ok(()) => match args.next() {
            Some(program) => Command::new(program).args(args).exec(),
            None => io::ErrorKind::InvalidInput.into(),
        },
        Err(err) => err,
    };
    eprintln!("The plugin could not start: {failed}");
    std::process::exit(126);
}

/// Sends the listener through standard error, a socket to floon.
fn hand_out_listener() -> io::Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, PORT))?;
    let fds = [listener.as_fd()];
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut message = SendAncillaryBuffer::new(&mut space);
    message.push(SendAncillaryMessage::ScmRights(&fds));
    sendmsg(io::stderr(), &[IoSlice::new(b"+")], &mut message, SendFlags::empty())?;
    Ok(())
}

/// Takes the listener the helper hands out. Where none comes, the error is
/// what was printed instead. Blocks, for as long as `from` lets reads take.
pub(super) fn take_listener(from: &mut UnixStream) -> io::Result<TcpListener> {
    let mut byte = [0; 1];
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut message = RecvAncillaryBuffer::new(&mut space);
    let flags = RecvFlags::CMSG_CLOEXEC;
    let read = recvmsg(&*from, &mut [IoSliceMut::new(&mut byte)], &mut message, flags)?.bytes;
    let handed: Option<OwnedFd> = message.drain().find_map(|message| match message {
        RecvAncillaryMessage::ScmRights(mut fds) => fds.next(),
        _ => None,
    });
    if let Some(listener) = handed {
        return Ok(listener.into());
    }
    let mut said = byte[..read].to_vec();
    let _ = from.take(4096).read_to_end(&mut said);
    Err(io::Error::other(String::from_utf8_lossy(&said).trim().to_owned()))
}
