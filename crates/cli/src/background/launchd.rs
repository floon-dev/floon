//! The service as a launch agent of the user, on macOS.

use std::{
    fmt::Write,
    path::PathBuf,
    time::{Duration, Instant},
};

use miette::{IntoDiagnostic, miette};

use super::{Job, Starts, home, name, tell};

/// How long launchd may take to let go of the service, and to take it anew.
const LAUNCHD: Duration = Duration::from_secs(10);

fn label() -> String {
    format!("dev.{}.service", name())
}

fn path() -> miette::Result<PathBuf> {
    Ok(home()?.join("Library/LaunchAgents").join(format!("{}.plist", label())))
}

/// The user's own services, as launchd names them.
fn domain() -> miette::Result<String> {
    Ok(format!("gui/{}", tell("id", &["-u"])?))
}

fn target() -> miette::Result<String> {
    Ok(format!("{}/{}", domain()?, label()))
}

/// When the installed service starts.
pub fn starts() -> Option<Starts> {
    path().ok()?.exists().then_some(Starts::Login)
}

pub fn usual_start() -> Starts {
    Starts::Login
}

pub fn install(job: &Job) -> miette::Result<()> {
    if job.starts == Starts::Boot {
        return Err(miette!(
            help = "Leave out --boot. For a Mac used as a server, turn on automatic login.",
            "On macOS it can only start when you log in"
        ));
    }
    store::write_atomic(&path()?, text(job).as_bytes()).into_diagnostic()
}

/// Whether launchd knows it: from login or `start` on.
fn is_loaded() -> miette::Result<bool> {
    Ok(tell("launchctl", &["print", &target()?]).is_ok())
}

pub fn remove() -> miette::Result<()> {
    // Stopped last: this may run in one of its terminals.
    std::fs::remove_file(path()?).into_diagnostic()?;
    unload()
}

fn unload() -> miette::Result<()> {
    if !is_loaded()? {
        return Ok(());
    }
    // It may answer before it is done, or that it is still at it.
    let asked = tell("launchctl", &["bootout", &target()?]);
    patiently(|| if is_loaded()? { Err(miette!("launchd keeps {}", label())) } else { Ok(()) })
        .map_err(|kept| asked.err().unwrap_or(kept))
}

/// Tries `step` until it works, for as long as launchd may take.
fn patiently(step: impl Fn() -> miette::Result<()>) -> miette::Result<()> {
    let end = Instant::now() + LAUNCHD;
    loop {
        match step() {
            Err(_) if Instant::now() < end => std::thread::sleep(Duration::from_millis(100)),
            done => return done,
        }
    }
}

pub fn start() -> miette::Result<()> {
    // Loaded anew, as its file may have changed; that starts it.
    unload()?;
    let (domain, path) = (domain()?, path()?);
    // Refused for a moment after it was unloaded.
    patiently(|| tell("launchctl", &["bootstrap", &domain, &path.to_string_lossy()]).map(drop))
}

/// Asked to stop, it ends well, and launchd leaves it so.
pub fn stop() -> miette::Result<()> {
    if is_loaded()? {
        // Fails where it does not run.
        let _ = tell("launchctl", &["kill", "SIGTERM", &target()?]);
    }
    Ok(())
}

/// Stops it as `stop`, so that it saves, and starts it once `stopped`.
pub async fn restart(stopped: impl Future<Output = miette::Result<()>>) -> miette::Result<()> {
    stop()?;
    stopped.await?;
    start()
}

/// The property list. Started again only where it ended badly.
fn text(job: &Job) -> String {
    let mut env = String::new();
    for (name, value) in &job.env {
        let _ = writeln!(env, "    <key>{name}</key><string>{}</string>", escape(value));
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{label}</string>
  <key>ProgramArguments</key>
  <array><string>{exe}</string><string>serve</string></array>
  <key>EnvironmentVariables</key>
  <dict>
{env}  </dict>
  <key>WorkingDirectory</key><string>{home}</string>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key>
  <dict><key>SuccessfulExit</key><false/></dict>
  <key>ProcessType</key><string>Interactive</string>
</dict>
</plist>
"#,
        label = label(),
        exe = escape(&job.exe.to_string_lossy()),
        home = escape(&home().unwrap_or_else(|_| "/".into()).to_string_lossy()),
    )
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_property_list_says_what_the_job_does() {
        let job = Job {
            exe: "/Users/a&b/floon".into(),
            env: vec![("PATH".into(), "/a:/b<c".into())],
            starts: Starts::Login,
        };
        let text = text(&job);
        assert!(text.contains("<string>/Users/a&amp;b/floon</string><string>serve</string>"));
        assert!(text.contains("<key>PATH</key><string>/a:/b&lt;c</string>"));
    }
}
