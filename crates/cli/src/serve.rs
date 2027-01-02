//! `floon serve`: floon without a window, until it is stopped.

use std::path::PathBuf;

use config::Config;
use miette::{IntoDiagnostic, WrapErr, miette};
use service::{Claim, ClaimError};
use tokio::signal::unix::{SignalKind, signal};

use crate::{running, stats, ui, window};

pub fn run(paths: &meta::Paths, config_path: PathBuf) -> miette::Result<()> {
    let _log_guard = crate::start_log(paths)?;
    // Started by the system, no one sees what it prints.
    serve(paths, config_path).inspect_err(|err| tracing::error!("floon serve: {err}"))
}

fn serve(paths: &meta::Paths, config_path: PathBuf) -> miette::Result<()> {
    let config = Config::load(&config_path).into_diagnostic()?;
    // The first window's, whose floon serves the user's devices. Held until
    // the end.
    let claim = Claim::first(paths).map_err(|err| match err {
        ClaimError::State(store::StateError::Locked { .. }) => running::open_already(paths),
        err => miette!("{err}"),
    })?;
    let counts_now = stats::starts(paths);
    let cwd = std::env::current_dir().into_diagnostic()?;
    let options = service::Options { config, config_path, cwd };
    window::runtime()?.block_on(async {
        let service = service::start(paths, &claim, options);
        let mut listener = service::listen(&service, claim.socket())
            .into_diagnostic()
            .wrap_err_with(|| format!("could not listen at {}", claim.socket().display()))?;
        // No window in this process: its interface goes.
        let service::Service {
            engine,
            interface,
            remote: _remote,
            guest: _guest,
            plugins: _plugins,
        } = service;
        drop(interface);
        // Listens from here on, before the user is told that it does.
        let mut interrupt = signal(SignalKind::interrupt()).into_diagnostic()?;
        let name = meta::APP_NAME;
        ui::title("serve");
        ui::step("Running", &format!("version {}", meta::VERSION));
        ui::done(&format!(
            "Run `{name}` to open its window, `{name} device add` to pair a phone. Ctrl+C stops it."
        ));
        if counts_now {
            ui::note(&format!("  {}\n", stats::NOTICE));
        }
        tokio::select! {
            () = listener.ended() => {}
            _ = interrupt.recv() => {
                engine.shut_down();
                listener.ended().await;
            }
        }
        ui::note("Stopped.");
        Ok(())
    })
}
