//! The sandbox on macOS, Seatbelt: the system refuses the program what its
//! profile does not allow.
#![cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "tested everywhere"))]

use std::{
    collections::BTreeSet,
    fmt::Write as _,
    io,
    path::{Path, PathBuf},
};

use super::{Start, to_hide};

const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

pub(super) fn cannot_limit() -> Option<String> {
    let there = Path::new(SANDBOX_EXEC).is_file();
    (!there).then(|| "This macOS has no sandbox-exec".to_owned())
}

#[cfg(target_os = "macos")]
pub(super) fn start(start: &Start) -> io::Result<super::Started> {
    use super::{Started, proxy_env, spawn, tether};

    // The network is the computer's own: the proxy listens there, and the
    // profile lets the program at its port and no other.
    let proxy = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
    let port = proxy.local_addr()?.port();
    let mut command = tether::command(&start.helper, Path::new(SANDBOX_EXEC));
    command
        .arg("-p")
        .arg(profile(start, port)?)
        .arg(&start.program)
        .args(&start.args)
        .env_clear()
        .envs(start.env.iter().cloned())
        .envs(proxy_env(port))
        .current_dir(&start.folder);
    let (child, stderr) = spawn(command)?;
    Ok(Started { child, stderr, proxy: Some(proxy) })
}

/// What the program may do. Of rules that fit, the last one counts.
fn profile(start: &Start, proxy: u16) -> io::Result<String> {
    let mut profile = String::from(
        "(version 1)\n\
         (deny default)\n\
         (allow process-exec process-fork)\n\
         (allow signal (target same-sandbox))\n\
         (allow process-info* (target same-sandbox))\n\
         (allow sysctl-read)\n\
         (allow mach-lookup\n\
         \x20 (global-name \"com.apple.system.opendirectoryd.libinfo\")\n\
         \x20 (global-name \"com.apple.system.logger\")\n\
         \x20 (global-name \"com.apple.trustd.agent\"))\n\
         (allow file-read* file-test-existence)\n\
         (deny file-read* file-test-existence (subpath \"/Users\") (subpath \"/Volumes\") (subpath \"/private/tmp\")\n\
         \x20 (subpath \"/private/var/folders\") (subpath \"/private/etc/ssh\")\n\
         \x20 (literal \"/private/etc/passwd\") (literal \"/private/etc/master.passwd\")\n\
         \x20 (regex #\"^/dev/(tty|pty|console)\"))\n\
         (allow file-write-data file-ioctl (literal \"/dev/null\") (literal \"/dev/dtracehelper\"))\n",
    );
    let mut rule = |rule: &str, path: &Path| -> io::Result<()> {
        // The system looks at where links lead.
        let path = quoted(&real(path))?;
        writeln!(profile, "({rule} (subpath {path}))").map_err(io::Error::other)
    };
    for path in &start.access.read {
        rule("allow file-read* file-test-existence", path)?;
    }
    for path in &start.access.write {
        rule("allow file-read* file-test-existence file-write*", path)?;
    }
    for hidden in to_hide(start) {
        rule("deny file-read* file-test-existence file-write*", hidden)?;
        rule("deny network*", hidden)?;
    }
    rule("allow file-read* file-test-existence file-write*", &start.data)?;
    for path in start.needs.iter().chain([&start.folder]) {
        rule("allow file-read* file-test-existence", path)?;
        rule("deny file-write*", path)?;
    }
    if start.writes_folder {
        rule("allow file-write*", &start.folder)?;
    }
    // The folders on the way to those are there, with what else is in them
    // out of sight.
    let allowed = start.access.read.iter().chain(&start.access.write).chain(&start.needs);
    let allowed: Vec<_> = allowed.chain([&start.data, &start.folder]).collect();
    let real: Vec<_> = allowed.iter().map(|path| real(path)).collect();
    let all = allowed.into_iter().chain(&real);
    let on_the_way: BTreeSet<&Path> = all.flat_map(|path| path.ancestors()).collect();
    for folder in on_the_way {
        let folder = quoted(folder)?;
        let _ =
            writeln!(profile, "(allow file-read-metadata file-test-existence (literal {folder}))");
    }
    let _ = writeln!(profile, "(allow network-outbound (remote ip \"localhost:{proxy}\"))");
    Ok(profile)
}

/// Where `path` leads, if it is there.
fn real(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_owned())
}

/// `path` as a profile has it.
fn quoted(path: &Path) -> io::Result<String> {
    let path = path.to_str().ok_or_else(|| io::Error::other("a path is not UTF-8"))?;
    Ok(format!("\"{}\"", path.replace('\\', "\\\\").replace('"', "\\\"")))
}

#[test]
fn the_plugins_own_folders_count_after_what_hides_floons() {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path().canonicalize().unwrap();
    let floons = home.join("floon");
    let data = floons.join("data/one");
    std::fs::create_dir_all(&data).unwrap();
    let start = Start {
        program: "/bin/bun".into(),
        args: Vec::new(),
        env: Vec::new(),
        folder: home.join("with \"quotes\""),
        writes_folder: false,
        data: data.clone(),
        needs: Vec::new(),
        access: protocol::PluginAccess { read: vec![home.clone()], ..Default::default() },
        hidden: [floons.clone()].into(),
        helper: "/bin/floon".into(),
    };
    let profile = profile(&start, 4000).unwrap();
    let at = |text: &str| profile.find(text).unwrap_or_else(|| panic!("{text} in {profile}"));
    let hides = at(&format!(
        "(deny file-read* file-test-existence file-write* (subpath \"{}\"))",
        floons.display()
    ));
    let own = at(&format!(
        "(allow file-read* file-test-existence file-write* (subpath \"{}\"))",
        data.display()
    ));
    assert!(hides < own);
    at("with \\\"quotes\\\"");
    at(&format!("(allow file-read-metadata file-test-existence (literal \"{}\"))", home.display()));
    at("(allow network-outbound (remote ip \"localhost:4000\"))");
}
