//! `floon service`: floon in the background, started by the system at login
//! or boot. What it runs is `floon serve`; systemd does so on Linux
//! ([`systemd`]), launchd on macOS ([`launchd`]).

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod launchd;
mod log;
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod systemd;

use std::{fmt::Write, path::PathBuf, time::Duration};

use clap::Subcommand;
use miette::{IntoDiagnostic, WrapErr, miette};
use tokio::time::Instant;

#[cfg(target_os = "macos")]
use self::launchd as system;
#[cfg(not(target_os = "macos"))]
use self::systemd as system;
use crate::{
    running::{self, Running, State},
    ui, window,
};

/// How long it may take to start, or to save and stop.
const PATIENCE: Duration = Duration::from_secs(20);

/// How to stop it all the same.
const HELP: &str = "Add --force to stop what runs there.";

#[derive(Debug, Clone, Copy, Subcommand)]
pub enum Action {
    /// Run floon in the background, now and from every login on.
    ///
    /// On a computer without a desktop, such as a server, from every boot
    /// on, also while no one is logged in.
    Install {
        /// Start with the computer, also while no one is logged in.
        #[arg(long)]
        boot: bool,
    },
    /// Stop it, and no longer start it.
    Remove {
        /// Also if programs still run in it.
        #[arg(long)]
        force: bool,
    },
    /// Start it.
    Start,
    /// Stop it, until the next login or boot.
    Stop {
        /// Also if programs still run in it.
        #[arg(long)]
        force: bool,
    },
    /// Stop and start it, for example after an update.
    Restart {
        /// Also if programs still run in it.
        #[arg(long)]
        force: bool,
    },
    /// Show whether it runs, and when it starts.
    Status {
        /// As JSON, for scripts.
        #[arg(long)]
        json: bool,
    },
    /// Show floon's log.
    Logs {
        /// Go on showing what is added, until Ctrl+C.
        #[arg(long, short)]
        follow: bool,
        /// How many lines to begin with.
        #[arg(long, short = 'n', default_value_t = 50)]
        lines: usize,
    },
}

/// When the system starts the service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum Starts {
    Login,
    Boot,
}

impl Starts {
    fn describe(self) -> &'static str {
        match self {
            Self::Login => "when you log in",
            Self::Boot => "when the computer starts",
        }
    }
}

/// What the system is to run.
#[derive(Debug)]
struct Job {
    exe: PathBuf,
    /// What the user's shell gives programs and the system does not.
    env: Vec<(String, String)>,
    starts: Starts,
}

/// The service as `status --json` gives it.
#[derive(serde::Serialize)]
struct Status {
    installed: bool,
    starts: Option<Starts>,
    running: bool,
    version: Option<String>,
    projects: usize,
    /// Terminals in which a program runs.
    busy: usize,
}

/// The name the system knows the service by. Another one, with folders of
/// its own (`XDG_*`), runs beside it: for tests.
fn name() -> String {
    std::env::var(meta::env_var("SERVICE_NAME")).unwrap_or_else(|_| meta::APP_NAME.to_owned())
}

/// Whether the system starts floon.
pub fn installed() -> bool {
    system::starts().is_some()
}

/// The command that brings a service of another version up to date.
pub fn how_to_restart() -> String {
    let name = meta::APP_NAME;
    if installed() {
        format!("Restart it: `{name} service restart`.")
    } else {
        format!("Restart it: stop `{name} serve` with Ctrl+C, then start it again.")
    }
}

/// The command that starts a service where none runs.
pub fn how_to_start() -> String {
    let name = meta::APP_NAME;
    if installed() {
        format!("Start it with `{name} service start`.")
    } else {
        format!("Start it with `{name} serve`, or in the background with `{name} service install`.")
    }
}

pub fn run(paths: &meta::Paths, action: Action) -> miette::Result<()> {
    if let Action::Logs { follow, lines } = action {
        return log::show(&paths.log_dir(), lines, follow);
    }
    window::runtime()?.block_on(async {
        match action {
            Action::Install { boot } => install(paths, boot).await,
            Action::Remove { force } => remove(paths, force).await,
            Action::Start => start(paths).await,
            Action::Stop { force } => stop(paths, force).await,
            Action::Restart { force } => restart(paths, force).await,
            Action::Status { json } => status(paths, json).await,
            Action::Logs { .. } => unreachable!("shown above"),
        }
    })
}

async fn install(paths: &meta::Paths, boot: bool) -> miette::Result<()> {
    let before = installed();
    let runs = match running::look(paths).await? {
        State::Window => return Err(running::open_already(paths)),
        State::Service(_) if !before => {
            return Err(miette!(
                help = "Stop it with Ctrl+C first.",
                "`{} serve` runs already",
                meta::APP_NAME
            ));
        }
        State::Service(_) => true,
        State::Nothing => false,
    };
    let starts = if boot { Starts::Boot } else { system::usual_start() };
    let exe = update::executable().into_diagnostic()?;
    ui::title("service");
    system::install(&Job { exe, env: environment(), starts })?;
    ui::step("Installed", &format!("starts {}", starts.describe()));
    if runs {
        // What runs in it goes on; asked again, it only got new settings.
        ui::done(&format!("It runs already. {}", how_to_restart()));
        return Ok(());
    }
    system::start()?;
    started(paths).await?;
    ui::done(&format!(
        "Run `{0}` to open its window, `{0} device add` to pair a phone.",
        meta::APP_NAME
    ));
    Ok(())
}

async fn remove(paths: &meta::Paths, force: bool) -> miette::Result<()> {
    if !installed() {
        ui::skip("Nothing", "the service is not installed");
        return Ok(());
    }
    may_stop(paths, force).await?;
    system::remove()?;
    ui::step("Removed", "your projects stay");
    Ok(())
}

async fn start(paths: &meta::Paths) -> miette::Result<()> {
    needs_installed()?;
    match running::look(paths).await? {
        State::Service(floon) => {
            ui::skip("Running", &format!("version {}, already", floon.version));
            Ok(())
        }
        State::Window => Err(running::open_already(paths)),
        State::Nothing => {
            system::start()?;
            started(paths).await
        }
    }
}

async fn stop(paths: &meta::Paths, force: bool) -> miette::Result<()> {
    needs_installed()?;
    may_stop(paths, force).await?;
    outlive_the_terminal();
    system::stop()?;
    stopped(paths).await?;
    ui::step("Stopped", &format!("starts again {}", when_next()));
    Ok(())
}

async fn restart(paths: &meta::Paths, force: bool) -> miette::Result<()> {
    needs_installed()?;
    may_stop(paths, force).await?;
    outlive_the_terminal();
    system::restart(stopped(paths)).await?;
    started(paths).await
}

fn when_next() -> &'static str {
    system::starts().unwrap_or(Starts::Login).describe()
}

fn needs_installed() -> miette::Result<()> {
    if installed() {
        return Ok(());
    }
    Err(miette!(
        help = format!("Install it with `{} service install`.", meta::APP_NAME),
        "The {} service is not installed",
        meta::APP_DISPLAY_NAME
    ))
}

/// Fails while programs run in the service, unless forced: an agent at work
/// is not stopped by the way.
async fn may_stop(paths: &meta::Paths, force: bool) -> miette::Result<()> {
    if force {
        return Ok(());
    }
    let State::Service(floon) = running::look(paths)
        .await
        .map_err(|err| miette!(help = HELP, "Cannot tell whether programs run: {err}"))?
    else {
        return Ok(());
    };
    match floon.all_busy() {
        0 => Ok(()),
        1 => Err(miette!(help = HELP, "A program runs in the service")),
        busy => Err(miette!(help = HELP, "{busy} programs run in the service")),
    }
}

/// Goes on when the terminal this runs in closes: it may be one of the
/// service's own.
fn outlive_the_terminal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        // Listened to, it no longer ends this process, also once dropped.
        let _ = signal(SignalKind::hangup());
    }
}

/// Waits until the service answers.
async fn started(paths: &meta::Paths) -> miette::Result<()> {
    let floon = wait(paths, |state| match state {
        State::Service(floon) => Some(floon),
        _ => None,
    });
    let floon = floon.await.ok_or_else(|| {
        miette!(
            help = format!("`{} service logs` tells more.", meta::APP_NAME),
            "The {} service did not start",
            meta::APP_DISPLAY_NAME
        )
    })?;
    ui::step("Running", &format!("version {}", floon.version));
    Ok(())
}

/// Waits until the service ended. It stops answering before it has saved:
/// until then its projects are not free for the next floon.
async fn stopped(paths: &meta::Paths) -> miette::Result<()> {
    wait(paths, |state| matches!(state, State::Nothing).then_some(())).await.ok_or_else(|| {
        miette!(
            help =
                format!("Stop it with Ctrl+C if you started it with `{} serve`.", meta::APP_NAME),
            "The {} service still runs",
            meta::APP_DISPLAY_NAME
        )
    })
}

async fn wait<T>(paths: &meta::Paths, wanted: impl Fn(State) -> Option<T>) -> Option<T> {
    let end = Instant::now() + PATIENCE;
    loop {
        if let Some(found) = running::look(paths).await.ok().and_then(&wanted) {
            return Some(found);
        }
        if Instant::now() > end {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn status(paths: &meta::Paths, json: bool) -> miette::Result<()> {
    let starts = system::starts();
    let state = running::look(paths).await?;
    let floon: Option<&Running> = match &state {
        State::Service(floon) => Some(floon),
        _ => None,
    };
    let status = Status {
        installed: starts.is_some(),
        starts,
        running: floon.is_some(),
        version: floon.map(|floon| floon.version.clone()),
        projects: floon.map_or(0, |floon| floon.workspace.projects.len()),
        busy: floon.map_or(0, Running::all_busy),
    };
    if json {
        return ui::json(&status);
    }
    match (&status.version, &state) {
        (Some(version), _) => {
            let projects = if status.projects == 1 { "project" } else { "projects" };
            let mut detail = format!("version {version}  ·  {} {projects}", status.projects);
            if status.busy > 0 {
                let _ = write!(detail, "  ·  {} running", status.busy);
            }
            ui::entry(true, "Running", &detail);
        }
        (None, State::Window) => ui::entry(false, "Not running", "floon is open in a window"),
        (None, _) => ui::entry(false, "Not running", &how_to_start()),
    }
    match starts {
        Some(starts) => ui::entry(true, "Installed", &format!("starts {}", starts.describe())),
        None => ui::entry(false, "Not installed", "it does not start by itself"),
    }
    Ok(())
}

/// What of this shell's environment the service needs as well: where
/// programs are, the language, and floon's own folders and settings.
fn environment() -> Vec<(String, String)> {
    let own = ["LOG", "NO_SELF_UPDATE", "NO_STATS", "SERVICE_NAME"].map(meta::env_var);
    let shared = [
        "PATH",
        "SHELL",
        "LANG",
        "LC_ALL",
        "LC_CTYPE",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_STATE_HOME",
        "DO_NOT_TRACK",
    ];
    shared
        .into_iter()
        .map(str::to_owned)
        .chain(own)
        .filter_map(|name| std::env::var(&name).ok().map(|value| (name, value)))
        .filter(|(_, value)| !value.is_empty() && !value.contains(char::is_control))
        .collect()
}

/// Runs a program of the system; fails with what it says.
fn tell(program: &str, args: &[&str]) -> miette::Result<String> {
    let output = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .into_diagnostic()
        .wrap_err_with(|| format!("could not run `{program}`"))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned());
    }
    let said = String::from_utf8_lossy(&output.stderr);
    Err(miette!("`{program} {}` failed: {}", args.join(" "), said.trim()))
}

fn home() -> miette::Result<PathBuf> {
    directories::BaseDirs::new()
        .map(|dirs| dirs.home_dir().to_owned())
        .ok_or_else(|| miette!("could not determine the home directory"))
}
