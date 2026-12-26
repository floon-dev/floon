//! The sandbox on Linux, made by bubblewrap: the program sees a computer
//! with only the folders it was given, no other processes, and a network
//! with nothing on it but its proxy.

use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    process::Command as Blocking,
    time::Duration,
};

use tokio::process::Command;

use super::{Start, Started, helper, proxy_env, spawn, to_hide};

/// What programs need of `/etc`: certificates, which program a name means,
/// and the settings of languages. Not who uses this computer, nor its
/// network.
const ETC: [&str; 12] = [
    "alternatives",
    "ca-certificates",
    "crypto-policies",
    "java",
    "ld.so.cache",
    "ld.so.conf",
    "ld.so.conf.d",
    "localtime",
    "perl",
    "php",
    "pki",
    "ssl",
];

/// Where programs are installed for all users.
const SYSTEM: [&str; 8] = ["/usr", "/bin", "/sbin", "/lib", "/lib32", "/lib64", "/libx32", "/nix"];

/// Where the helper is in the sandbox.
const HELPER: &str = "/run/floon";

/// How long the sandbox may take to start.
const START: Duration = Duration::from_secs(10);

pub(super) fn cannot_limit() -> Option<String> {
    let mut tried = Blocking::new("bwrap");
    tried.args(system()).args([
        "--unshare-all",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
        "/usr/bin/env",
        "true",
    ]);
    match tried.output() {
        Ok(tried) if tried.status.success() => None,
        Ok(tried) => {
            let said = String::from_utf8_lossy(&tried.stderr);
            tracing::warn!(%said, "bubblewrap does not work");
            Some("This system does not let bubblewrap limit programs".to_owned())
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            Some("bubblewrap (bwrap) is not installed".to_owned())
        }
        Err(err) => Some(format!("bubblewrap does not start: {err}")),
    }
}

pub(super) async fn start(start: &Start) -> io::Result<Started> {
    let program = reachable(start)?;
    let mut command = Command::new("bwrap");
    command.args(arguments(start, &program));
    let (child, stderr) = spawn(command)?;
    stderr.set_read_timeout(Some(START))?;
    let taken = tokio::task::spawn_blocking(move || {
        let mut stderr = stderr;
        let proxy = helper::take_listener(&mut stderr)?;
        stderr.set_read_timeout(None)?;
        Ok::<_, io::Error>((stderr, proxy))
    });
    let (stderr, proxy) = taken.await.map_err(io::Error::other)??;
    Ok(Started { child, stderr, proxy: Some(proxy) })
}

/// `program` if a sandbox has it: one in the user's folders, as version
/// managers install them, is not there.
fn reachable(start: &Start) -> io::Result<PathBuf> {
    let program = &start.program;
    let there = |path: &Path| {
        path.starts_with("/opt") || SYSTEM.iter().any(|folder| path.starts_with(folder))
    };
    let given = |path: &Path| {
        path.starts_with(&start.folder) || start.needs.iter().any(|needed| path.starts_with(needed))
    };
    if program.is_absolute() && (there(program) || given(program)) {
        return Ok(program.to_owned());
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let found = std::env::split_paths(&path)
        .map(|folder| folder.join(program))
        .chain([Path::new("/usr/bin").join(program)])
        .filter(|file| file.is_file());
    let mut elsewhere = None;
    for file in found {
        if there(&file) && file.canonicalize().is_ok_and(|real| there(&real)) {
            return Ok(file);
        }
        elsewhere.get_or_insert(file);
    }
    let name = program.display();
    Err(io::Error::other(match elsewhere {
        Some(file) => format!(
            "{name} is installed at {}, where plugins cannot reach it: install it for the whole system",
            file.display()
        ),
        None => format!("{name} is not installed"),
    }))
}

/// The programs and libraries of this computer.
fn system() -> Vec<OsString> {
    let mut args = Vec::new();
    for folder in SYSTEM.map(Path::new) {
        // `/bin` and others lead into `/usr` on most systems.
        if let Ok(to) = std::fs::read_link(folder) {
            args.extend(["--symlink".into(), to.into(), folder.into()]);
        } else if folder.is_dir() {
            args.extend(["--ro-bind".into(), folder.into(), folder.into()]);
        }
    }
    args
}

fn arguments(start: &Start, program: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> =
        ["--unshare-all", "--die-with-parent", "--new-session", "--clearenv", "--cap-drop", "ALL"]
            .map(OsString::from)
            .into();
    let mut bind = |how: &str, path: &Path| {
        args.extend([how.into(), path.into(), path.into()]);
    };
    for name in ETC {
        bind("--ro-bind-try", &Path::new("/etc").join(name));
    }
    if program.starts_with("/opt") {
        bind("--ro-bind", Path::new("/opt"));
    }
    args.extend(system());
    args.extend(["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"].map(OsString::from));
    // Later ones lie over earlier ones: floon's folders are hidden in what
    // the user allowed, and the plugin's own seen again in these.
    let mut bind = |how: &str, path: &Path| {
        args.extend([how.into(), path.into(), path.into()]);
    };
    for path in &start.access.read {
        bind("--ro-bind-try", path);
    }
    for path in &start.access.write {
        bind("--bind-try", path);
    }
    for hidden in to_hide(start) {
        args.extend(["--tmpfs".into(), hidden.into()]);
    }
    let mut bind = |how: &str, path: &Path| {
        args.extend([how.into(), path.into(), path.into()]);
    };
    bind(if start.writes_folder { "--bind" } else { "--ro-bind" }, &start.folder);
    bind("--bind", &start.data);
    for path in &start.needs {
        bind("--ro-bind", path);
    }
    for (name, value) in start.env.iter().chain(&proxy_env(helper::PORT)) {
        args.extend(["--setenv".into(), name.into(), value.clone()]);
    }
    args.extend(["--chdir".into(), start.folder.clone().into()]);
    args.extend(["--ro-bind".into(), start.helper.clone().into(), HELPER.into()]);
    args.extend(["--".into(), HELPER.into(), helper::ARGUMENT.into()]);
    args.push(program.into());
    args.extend(start.args.iter().cloned());
    args
}
