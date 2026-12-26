//! The sign-in git has for a host on the web, for what floon does there as
//! the user.

use std::{path::Path, process::Command, time::Duration};

use super::{Git, Network};

/// How long GitHub's program may take to say its own.
const GH_TIMEOUT: Duration = Duration::from_secs(10);

/// The password or token git uses at `host` (`github.com`, or with a port)
/// over `scheme`, from whichever helper keeps it, else the one GitHub's
/// program `gh` signs in with there. Never asks the user, and blocks.
#[must_use]
pub fn sign_in(scheme: &str, host: &str) -> Option<String> {
    let asked = format!("protocol={scheme}\nhost={host}\n\n");
    let told = Git::new(&std::env::home_dir().unwrap_or_else(|| Path::new("/").to_owned()))
        // Neither a window nor a helper that opens one.
        .args(["-c", "core.askPass=false", "-c", "credential.interactive=false"])
        .args(["credential", "fill"])
        .input(asked.into_bytes())
        .network(Network::Background)
        .read();
    let password = told.ok().and_then(|told| {
        let password = told.lines().find_map(|line| line.strip_prefix("password="))?;
        Some(password.to_owned())
    });
    password.or_else(|| gh(host)).filter(|password| !password.is_empty())
}

fn gh(host: &str) -> Option<String> {
    let mut gh = Command::new("gh");
    gh.args(["auth", "token", "--hostname", host]);
    let told = crate::child::run_with(gh, None, GH_TIMEOUT).ok()?;
    let token = String::from_utf8(told.stdout).ok()?;
    told.status.success().then(|| token.trim().to_owned())
}
