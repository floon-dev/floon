//! floon as two processes, for the end-to-end tests: the service without a
//! window, and the terminal interface connected to its socket. Used like
//! `floon` without a command, e.g. as `FLOON_BIN`.

#[path = "../src/logging.rs"]
mod logging;

use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, Command, Stdio},
};

use client::Who;
use config::Config;
use miette::{IntoDiagnostic, WrapErr, miette};
use tokio::signal::unix::{SignalKind, signal};

/// The argument that makes this process the service.
const SERVE: &str = "serve";

fn main() -> miette::Result<()> {
    service::run_helper();
    let paths = meta::Paths::resolve().into_diagnostic()?;
    let _log_guard = logging::init(&paths.log_dir())?;
    let config_path = paths.config_dir().join("config.toml");
    let config = Config::load(&config_path).into_diagnostic()?;
    let runtime = tokio::runtime::Runtime::new().into_diagnostic()?;
    if std::env::args().nth(1).as_deref() == Some(SERVE) {
        let claim = service::Claim::take(&paths).into_diagnostic()?;
        let cwd = std::env::current_dir().into_diagnostic()?;
        return runtime.block_on(async {
            let options = service::Options { config, config_path, cwd };
            let service = service::start(&paths, &claim, options);
            let mut listener = service::listen(&service, claim.socket()).into_diagnostic()?;
            // No window in this process: the interface that is not shown goes.
            let service::Service {
                interface,
                remote: _remote,
                guest: _guest,
                plugins: _plugins,
                ..
            } = service;
            drop(interface);
            println!("{}", claim.socket().display());
            std::io::stdout().flush().into_diagnostic()?;
            listener.ended().await;
            Ok(())
        });
    }

    let options = tui::Options { config, config_path, notices: Vec::new() };
    let mut service = Command::new(std::env::current_exe().into_diagnostic()?)
        .arg(SERVE)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .into_diagnostic()?;
    let mut socket = String::new();
    let said = service.stdout.take().ok_or_else(|| miette!("no output"))?;
    BufReader::new(said).read_line(&mut socket).into_diagnostic()?;
    let ended = runtime.block_on(async {
        end_with_the_window(&service)?;
        show(socket.trim_end(), options).await
    });
    if ended.is_err() {
        let _ = service.kill();
    }
    service.wait().into_diagnostic()?;
    ended
}

/// Connects the terminal interface to the service at `socket`.
async fn show(socket: &str, options: tui::Options) -> miette::Result<()> {
    let who = Who { name: "over-socket", version: meta::VERSION, window: true };
    let connected = client::connect(socket.as_ref(), who)
        .await
        .into_diagnostic()
        .wrap_err("could not connect to the service")?;
    // Quitting ends both, as in one process.
    let interface = client::Interface { floon_stays: false, ..connected.interface };
    tui::run(interface, options).await.map(drop).into_diagnostic()
}

/// The window closed, or the system ends this process: the service saves
/// and stops, which ends the interface.
fn end_with_the_window(service: &Child) -> miette::Result<()> {
    let service = service.id().to_string();
    let mut hangup = signal(SignalKind::hangup()).into_diagnostic()?;
    let mut terminate = signal(SignalKind::terminate()).into_diagnostic()?;
    tokio::spawn(async move {
        tokio::select! {
            _ = hangup.recv() => {}
            _ = terminate.recv() => {}
        }
        let _ = Command::new("kill").args(["-TERM", &service]).status();
    });
    Ok(())
}
