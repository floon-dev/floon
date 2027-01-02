//! Starting a plugin's program so that it reaches only what the user
//! allowed: bubblewrap on Linux, Seatbelt on macOS. The way to the web is a
//! listener the [proxy](crate::proxy) serves.

#[cfg(target_os = "linux")]
mod helper;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(target_os = "macos", test))]
mod macos;
mod tether;

use std::{
    ffi::OsString,
    io,
    os::{fd::OwnedFd, unix::net::UnixStream},
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
};

use protocol::PluginAccess;
use tokio::process::{Child, Command};

/// Does what the sandbox of a plugin needs, if this process was started for
/// that, and never returns then. To be called first by every program that
/// runs the service.
pub fn run_helper() {
    tether::run();
    #[cfg(target_os = "linux")]
    helper::run();
}

/// What to start, and what it may reach.
#[derive(Debug, Clone)]
pub(crate) struct Start {
    pub(crate) program: PathBuf,
    pub(crate) args: Vec<OsString>,
    pub(crate) env: Vec<(String, OsString)>,
    /// Where it starts. It may read this folder.
    pub(crate) folder: PathBuf,
    /// Whether it may change it too: a plugin never does.
    pub(crate) writes_folder: bool,
    /// It may read and change this one.
    pub(crate) data: PathBuf,
    /// What else it may read, to run at all.
    pub(crate) needs: Vec<PathBuf>,
    pub(crate) access: PluginAccess,
    /// floon's own folders: hidden also where the user allowed a folder
    /// they are in.
    pub(crate) hidden: Arc<[PathBuf]>,
    /// floon's program, which lets the proxy into the sandbox, and ends what
    /// runs without one.
    pub(crate) helper: PathBuf,
}

/// A program started.
pub(crate) struct Started {
    pub(crate) child: Child,
    /// What it prints for people.
    pub(crate) stderr: UnixStream,
    /// Where its proxy listens; none for a program that is not limited. One
    /// that may reach no host has it too, to be told so.
    pub(crate) proxy: Option<std::net::TcpListener>,
}

/// Why this computer cannot limit what programs do, if it cannot. Blocks.
pub(crate) fn cannot_limit() -> Option<String> {
    #[cfg(target_os = "linux")]
    return linux::cannot_limit();
    #[cfg(target_os = "macos")]
    return macos::cannot_limit();
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    Some("This system has no sandbox floon knows".to_owned())
}

/// Starts it, held to its access. Called within a runtime, on a thread that
/// lasts as long as it: on Linux it ends with the thread.
#[cfg_attr(not(target_os = "linux"), expect(clippy::unused_async, reason = "for Linux"))]
pub(crate) async fn start(start: &Start) -> io::Result<Started> {
    if start.access.unlimited {
        let mut command = tether::command(&start.helper, &start.program);
        command.args(&start.args).envs(start.env.iter().cloned()).current_dir(&start.folder);
        let (child, stderr) = spawn(command)?;
        return Ok(Started { child, stderr, proxy: None });
    }
    #[cfg(target_os = "linux")]
    return linux::start(start).await;
    #[cfg(target_os = "macos")]
    return macos::start(start);
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    Err(io::ErrorKind::Unsupported.into())
}

/// Starts `command` with pipes to speak through, and a socket for what it
/// prints. In a process group of its own: Ctrl+C is for floon alone, and
/// what it starts ends with it.
fn spawn(mut command: Command) -> io::Result<(Child, UnixStream)> {
    let (ours, theirs) = UnixStream::pair()?;
    let child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::from(OwnedFd::from(theirs)))
        .process_group(0)
        .kill_on_drop(true)
        .spawn()?;
    Ok((child, ours))
}

/// What has programs use the proxy at `port` of this computer.
fn proxy_env(port: u16) -> Vec<(String, OsString)> {
    let proxy = format!("http://127.0.0.1:{port}");
    ["HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy"]
        .map(|name| (name.to_owned(), OsString::from(&proxy)))
        .into()
}

/// The hidden folders that `access` would let a plugin at.
fn to_hide(start: &Start) -> impl Iterator<Item = &PathBuf> {
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let open: Vec<PathBuf> =
        start.access.read.iter().chain(&start.access.write).map(|path| real(path)).collect();
    start.hidden.iter().filter(move |hidden| {
        hidden.is_dir() && open.iter().any(|open| real(hidden).starts_with(open))
    })
}
