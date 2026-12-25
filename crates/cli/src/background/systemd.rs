//! The service as a unit of the user's systemd.

use std::{fmt::Write, path::PathBuf};

use miette::{IntoDiagnostic, miette};

use super::{Job, Starts, home, name, tell};

/// The unit's own section, which systemd skips: what floon needs to know of
/// it again.
const OWN: &str = "[X-floon]";

/// Said in it where this unit is why the user's systemd runs without a
/// login, so that removing the unit ends that too.
const LINGERS: &str = "Lingers=yes";

fn unit() -> String {
    format!("{}.service", name())
}

/// Where systemd looks for the user's own units.
fn path() -> miette::Result<PathBuf> {
    Ok(home()?.join(".config/systemd/user").join(unit()))
}

fn installed() -> Option<String> {
    std::fs::read_to_string(path().ok()?).ok()
}

/// When the installed service starts.
pub fn starts() -> Option<Starts> {
    let boot = installed()?.contains("Starts=boot");
    Some(if boot { Starts::Boot } else { Starts::Login })
}

/// At login with a desktop; without one there is a login only now and then,
/// and all of the user's stops with it.
pub fn usual_start() -> Starts {
    let desktop = has_desktop()
        || ["DISPLAY", "WAYLAND_DISPLAY"].iter().any(|name| std::env::var_os(name).is_some());
    if desktop { Starts::Login } else { Starts::Boot }
}

fn has_desktop() -> bool {
    systemctl(&["is-active", "graphical-session.target"]).is_ok()
}

fn systemctl(args: &[&str]) -> miette::Result<String> {
    tell("systemctl", &[&["--user"], args].concat())
}

pub fn install(job: &Job) -> miette::Result<()> {
    systemctl(&["show", "--property=Version"]).map_err(|err| {
        miette!(
            help = format!("`{} serve` runs without it.", meta::APP_NAME),
            "systemd does not run for you here. {err}"
        )
    })?;
    let lingered = installed().is_some_and(|unit| unit.contains(LINGERS));
    let mut lingers = lingered;
    match job.starts {
        Starts::Boot if !linger_is_on() => {
            tell("loginctl", &["enable-linger"]).map_err(|err| {
                miette!(
                    help = "Run `sudo loginctl enable-linger $USER`, then this again.",
                    "It may not run while you are logged out. {err}"
                )
            })?;
            lingers = true;
        }
        Starts::Login if lingered => {
            tell("loginctl", &["disable-linger"])?;
            lingers = false;
        }
        _ => {}
    }
    // With the desktop, once it is there: programs started in floon find
    // its display and its keys.
    let target = if job.starts == Starts::Login && has_desktop() {
        "graphical-session.target"
    } else {
        "default.target"
    };
    // Its target may have been another before.
    if installed().is_some() {
        systemctl(&["disable", &unit()])?;
    }
    store::write_atomic(&path()?, text(job, target, lingers).as_bytes()).into_diagnostic()?;
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", &unit()]).map(drop)
}

/// Whether the user's systemd runs without a login already.
fn linger_is_on() -> bool {
    std::env::var("USER")
        .is_ok_and(|user| PathBuf::from("/var/lib/systemd/linger").join(user).exists())
}

pub fn remove() -> miette::Result<()> {
    let lingers = installed().is_some_and(|unit| unit.contains(LINGERS));
    // Stopped last: this may run in one of its terminals. Until then systemd
    // is not to forget how to stop it.
    systemctl(&["disable", "--no-reload", &unit()])?;
    std::fs::remove_file(path()?).into_diagnostic()?;
    if lingers {
        tell("loginctl", &["disable-linger"])?;
    }
    systemctl(&["stop", &unit()])?;
    systemctl(&["daemon-reload"]).map(drop)
}

pub fn start() -> miette::Result<()> {
    // One that failed too often is not started again otherwise.
    let _ = systemctl(&["reset-failed", &unit()]);
    systemctl(&["start", &unit()]).map(drop)
}

pub fn stop() -> miette::Result<()> {
    systemctl(&["stop", &unit()]).map(drop)
}

/// In one go: systemd starts it again, also if this process ended with it.
#[expect(clippy::unused_async, reason = "launchd has to wait")]
pub async fn restart(_stopped: impl Future<Output = miette::Result<()>>) -> miette::Result<()> {
    let _ = systemctl(&["reset-failed", &unit()]);
    systemctl(&["restart", &unit()]).map(drop)
}

/// The unit's text.
///
/// - `KillMode=mixed`: floon alone is asked to stop, and saves its workspace
///   with its terminals still open.
/// - `OOMPolicy=continue`: a build that runs out of memory ends alone, not
///   floon and every agent with it.
fn text(job: &Job, target: &str, lingers: bool) -> String {
    let mut env = String::new();
    for (name, value) in &job.env {
        let _ = writeln!(env, "Environment=\"{name}={}\"", escape(value));
    }
    let exe = escape(&job.exe.to_string_lossy()).replace('$', "$$");
    let starts = match job.starts {
        Starts::Login => "login",
        Starts::Boot => "boot",
    };
    let lingers = if lingers { format!("{LINGERS}\n") } else { String::new() };
    format!(
        "# Written by `{app} service install`.\n\
         [Unit]\n\
         Description={display}: {tagline}\n\
         After={target}\n\
         StartLimitIntervalSec=60\n\
         StartLimitBurst=5\n\
         \n\
         [Service]\n\
         Type=exec\n\
         ExecStart=\"{exe}\" serve\n\
         {env}\
         WorkingDirectory=~\n\
         Restart=on-failure\n\
         RestartSec=2\n\
         KillMode=mixed\n\
         TimeoutStopSec=15\n\
         OOMPolicy=continue\n\
         \n\
         [Install]\n\
         WantedBy={target}\n\
         \n\
         {OWN}\n\
         Starts={starts}\n\
         {lingers}",
        app = meta::APP_NAME,
        display = meta::APP_DISPLAY_NAME,
        tagline = meta::TAGLINE,
    )
}

/// Text within double quotes in a unit.
fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"").replace('%', "%%")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_unit_says_what_the_job_does() {
        let job = Job {
            exe: "/home/a b/50%/$x/floon".into(),
            env: vec![("PATH".into(), "/a \"b\":/100%".into())],
            starts: Starts::Boot,
        };
        let text = text(&job, "default.target", true);
        assert!(text.contains("ExecStart=\"/home/a b/50%%/$$x/floon\" serve\n"), "{text}");
        assert!(text.contains("Environment=\"PATH=/a \\\"b\\\":/100%%\"\n"), "{text}");
        assert!(text.contains("WantedBy=default.target\n"));
        assert!(text.contains(LINGERS) && text.contains("Starts=boot"));
    }
}
