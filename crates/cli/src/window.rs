//! `floon` without a command: the terminal interface, on the service that
//! runs or on one of its own in this process.

use std::path::{Path, PathBuf};

use client::Connected;
use config::Config;
use miette::{IntoDiagnostic, WrapErr};
use tui::Ended;

use crate::{background, font, launcher, running, running::Found, stats, ui};

pub fn run(paths: &meta::Paths, config_path: PathBuf) -> miette::Result<()> {
    let _log_guard = crate::start_log(paths)?;
    font::refresh();
    launcher::refresh();
    keep_icon(paths);
    let config = Config::load(&config_path).into_diagnostic()?;
    let options =
        tui::Options { config, config_path, notices: stats::starts(paths).into_iter().collect() };
    let runtime = runtime()?;
    match runtime.block_on(running::window(paths))? {
        Found::Service(connected) => runtime.block_on(on_service(connected, options)),
        // Another window shows the service's workspace: this one has its
        // own, as beside any other window.
        Found::Nothing | Found::InUse => on_its_own(paths, &runtime, options),
    }
}

/// The runtime floon works in.
pub fn runtime() -> miette::Result<tokio::runtime::Runtime> {
    tokio::runtime::Runtime::new().into_diagnostic().wrap_err("failed to start the async runtime")
}

/// Starts a service in this process, which ends with the window.
fn on_its_own(
    paths: &meta::Paths,
    runtime: &tokio::runtime::Runtime,
    options: tui::Options,
) -> miette::Result<()> {
    // Held until the end, so that no other window writes over this one's.
    let claim = service::Claim::take(paths).map_err(|err| match err {
        service::ClaimError::TooMany => miette::miette!(help = "Quit one of them first.", "{err}"),
        service::ClaimError::State(err) => miette::miette!("{err}"),
    })?;
    let service = service::Options {
        config: options.config.clone(),
        config_path: options.config_path.clone(),
        cwd: std::env::current_dir().into_diagnostic()?,
    };
    runtime.block_on(async {
        let service = service::start(paths, &claim, service);
        // For what is asked from the command line, of the first window alone.
        let _listener = claim.is_first().then(|| {
            service::listen_beside_window(&service, claim.socket_beside_window())
                .inspect_err(|err| tracing::warn!(%err, "out of reach of the command line"))
        });
        // The parts beside the engine run until the interface ends.
        let service::Service {
            interface, remote: _remote, guest: _guest, plugins: _plugins, ..
        } = service;
        tui::run(interface, options).await.map(drop).into_diagnostic()
    })
}

/// Opens the window on the service `connected` to, which stays when it
/// closes.
async fn on_service(connected: Connected, mut options: tui::Options) -> miette::Result<()> {
    if connected.floon.server.version != meta::VERSION {
        options.notices.push(format!(
            "The service still runs {} {}. {}",
            meta::APP_DISPLAY_NAME,
            connected.floon.server.version,
            background::how_to_restart()
        ));
    }
    let ended = tokio::select! {
        ended = tui::run(connected.interface, options) => ended.into_diagnostic()?,
        // The terminal closed, or the system ends this process: the window
        // goes, and leaves the terminal as it was.
        () = asked_to_end() => return Ok(()),
    };
    let name = meta::APP_DISPLAY_NAME;
    ui::note(&match ended {
        Ended::Quit => {
            format!("{name} keeps running. Run `{}` to open it again.", meta::APP_NAME)
        }
        Ended::Stopped => format!("The {name} service stopped."),
    });
    Ok(())
}

async fn asked_to_end() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let (Ok(mut hangup), Ok(mut terminate)) =
            (signal(SignalKind::hangup()), signal(SignalKind::terminate()))
        {
            tokio::select! {
                _ = hangup.recv() => {}
                _ = terminate.recv() => {}
            }
            return;
        }
    }
    std::future::pending::<()>().await;
}

/// Keeps the app icon where notifications find it.
fn keep_icon(paths: &meta::Paths) {
    let path: &Path = &paths.icon_path();
    if std::fs::read(path).is_ok_and(|icon| icon == meta::ICON_SVG) {
        return;
    }
    if let Err(err) = store::write_atomic(path, meta::ICON_SVG) {
        tracing::warn!(%err, "could not write the app icon");
    }
}
