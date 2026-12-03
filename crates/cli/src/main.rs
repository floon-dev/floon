//! Command-line entry point.

mod font;
mod launcher;
mod legacy;
mod logging;

use clap::{Parser, Subcommand};
use miette::{IntoDiagnostic, WrapErr};
use store::{Config, StateError, StateStore};

#[derive(Debug, Parser)]
#[command(name = meta::APP_NAME, version = meta::VERSION, about = meta::TAGLINE)]
struct Cli {
    #[command(subcommand)]
    command: Option<CliCommand>,
}

#[derive(Debug, Subcommand)]
enum CliCommand {
    /// Inspect the configuration.
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
    /// Install the latest version.
    Update {
        /// Only report whether a newer version exists.
        #[arg(long)]
        check: bool,
    },
    /// Add or remove an entry in the desktop's application launcher.
    Launcher {
        #[command(subcommand)]
        action: LauncherAction,
    },
    /// Install or remove the icon font, which gives buttons sharp icons.
    Font {
        #[command(subcommand)]
        action: FontAction,
    },
}

#[derive(Debug, Subcommand)]
enum FontAction {
    /// Install the icon font into the user's font folder.
    Install,
    /// Remove the icon font.
    Remove,
}

#[derive(Debug, Subcommand)]
enum LauncherAction {
    /// Create the launcher entry.
    Install {
        /// Also pin it to the dock (GNOME, e.g. Ubuntu).
        #[arg(long)]
        pin: bool,
    },
    /// Remove the launcher entry.
    Remove,
}

#[derive(Debug, Subcommand)]
enum ConfigAction {
    /// Print the path of the configuration file.
    Path,
    /// Print the JSON schema of the configuration file.
    Schema,
}

fn main() -> miette::Result<()> {
    let cli = Cli::parse();
    let paths = meta::Paths::resolve().into_diagnostic()?;
    let config_path = paths.config_dir().join("config.toml");

    match cli.command {
        Some(CliCommand::Config { action: ConfigAction::Path }) => {
            println!("{}", config_path.display());
            Ok(())
        }
        Some(CliCommand::Config { action: ConfigAction::Schema }) => {
            println!("{}", Config::json_schema());
            Ok(())
        }
        Some(CliCommand::Update { check }) => self_update(check),
        Some(CliCommand::Launcher { action: LauncherAction::Install { pin } }) => {
            let path = launcher::install(pin)?;
            println!("Created {}", path.display());
            if pin {
                println!("Pinned {} to the dock", meta::APP_DISPLAY_NAME);
            }
            Ok(())
        }
        Some(CliCommand::Launcher { action: LauncherAction::Remove }) => {
            match launcher::remove()? {
                Some(path) => println!("Removed {}", path.display()),
                None => println!("No launcher entry found"),
            }
            Ok(())
        }
        Some(CliCommand::Font { action: FontAction::Install }) => {
            let path = font::install()?;
            println!("Installed the icon font to {}", path.display());
            println!(
                "Terminals load fonts when they start: close every window of your terminal \
                 and open it again to see the icons."
            );
            Ok(())
        }
        Some(CliCommand::Font { action: FontAction::Remove }) => {
            match font::remove()? {
                Some(path) => println!("Removed {}", path.display()),
                None => println!("The icon font is not installed"),
            }
            Ok(())
        }
        None => run(&paths, config_path),
    }
}

/// Starts the engine and the user interface.
fn run(paths: &meta::Paths, config_path: std::path::PathBuf) -> miette::Result<()> {
    // Before the log starts: the log folder may be among what moves.
    let taken_over = legacy::take_over();
    let _log_guard = logging::init(&paths.log_dir())?;
    for done in taken_over {
        tracing::info!("former name: {done}");
    }
    font::refresh();
    keep_icon(paths);
    let config = Config::load(&config_path).into_diagnostic()?;
    let store = StateStore::new(paths.state_dir().join("state.json"));
    // Held until the end, so a second instance cannot write over this one.
    let _lock = store.lock().map_err(|err| match err {
        StateError::Locked { .. } => miette::miette!(
            help = "Use the window it runs in, or quit it first.",
            "{} is already running",
            meta::APP_DISPLAY_NAME
        ),
        err => miette::miette!("{err}"),
    })?;
    let Restored { saved, store, problem } = restore(store);
    let cwd = std::env::current_dir().into_diagnostic()?;
    let notice = update_notice(paths, &config.updates);

    let runtime = tokio::runtime::Runtime::new()
        .into_diagnostic()
        .wrap_err("failed to start the async runtime")?;
    runtime
        .block_on(async {
            let started = engine::start(saved, store, &cwd);
            shut_down_on_signals(started.handle.clone());
            let problems = problem.into_iter().collect();
            tui::run(started, tui::Options { config, config_path, notice, problems }).await
        })
        .into_diagnostic()
}

/// Keeps the app icon where notifications find it.
fn keep_icon(paths: &meta::Paths) {
    let path = paths.icon_path();
    if std::fs::read(&path).is_ok_and(|icon| icon == meta::ICON_SVG) {
        return;
    }
    if let Err(err) = store::write_atomic(&path, meta::ICON_SVG) {
        tracing::warn!(%err, "could not write the app icon");
    }
}

/// When the terminal window closes (`SIGHUP`) or the system asks the
/// process to end (`SIGTERM`), the engine shuts down as on quit: it saves
/// and stops the terminals, and the user interface ends with it.
fn shut_down_on_signals(engine: engine::EngineHandle) {
    #[cfg(unix)]
    tokio::spawn(async move {
        use tokio::signal::unix::{SignalKind, signal};
        let (Ok(mut hangup), Ok(mut terminate)) =
            (signal(SignalKind::hangup()), signal(SignalKind::terminate()))
        else {
            tracing::warn!("signals not handled; closing the window may lose recent changes");
            return;
        };
        tokio::select! {
            _ = hangup.recv() => tracing::info!("terminal closed"),
            _ = terminate.recv() => tracing::info!("asked to terminate"),
        }
        engine.send(protocol::Command::Shutdown);
    });
    #[cfg(not(unix))]
    drop(engine);
}

/// Installs the latest release, or only reports it with `check_only`.
fn self_update(check_only: bool) -> miette::Result<()> {
    let release = update::latest().into_diagnostic().wrap_err("could not look for updates")?;
    let current = update::current_version();
    if !release.is_newer() {
        println!("{} {current} is up to date", meta::APP_NAME);
        return Ok(());
    }
    println!("{} {} is available (installed: {current})", meta::APP_NAME, release.version);
    if check_only {
        return Ok(());
    }
    update::install(&release).into_diagnostic().wrap_err("update failed")?;
    println!("Updated to {}. Restart {} to use it.", release.version, meta::APP_NAME);
    Ok(())
}

/// Starts the daily background check; returns what the last one found.
fn update_notice(paths: &meta::Paths, config: &store::UpdateConfig) -> Option<String> {
    if !config.check {
        return None;
    }
    let checker = update::Checker::new(paths.state_dir());
    let notice = checker.last().map(|update::Check::Available(version)| match update::managed() {
        Ok(()) => format!("Update {version} available · run `{} update`", meta::APP_NAME),
        Err(_) => format!("Update {version} available"),
    });
    // Detached: an unfinished check is simply repeated on the next start.
    drop(checker.spawn_if_due(config.auto_install));
    notice
}

/// What a start continues from.
struct Restored {
    saved: store::Saved,
    /// Where changes are saved; `None` where that would overwrite a file
    /// that could be neither read nor set aside.
    store: Option<StateStore>,
    /// What the user should know about it.
    problem: Option<String>,
}

/// The saved state. An unusable file is set aside, so that the start goes
/// on with a fresh workspace; one that cannot be read or set aside is left
/// alone, and nothing is saved over it.
fn restore(store: StateStore) -> Restored {
    let fresh = |store, problem| Restored { saved: store::Saved::default(), store, problem };
    match store.load() {
        Ok(saved) => {
            Restored { saved: saved.unwrap_or_default(), store: Some(store), problem: None }
        }
        Err(
            err @ (StateError::Format { .. }
            | StateError::Newer { .. }
            | StateError::Unknown { .. }),
        ) => match store.quarantine() {
            Ok(backup) => {
                tracing::warn!(%err, backup = %backup.display(), "saved workspace set aside");
                let problem = format!(
                    "Started fresh: the saved workspace was unusable and is kept as {}",
                    backup.display()
                );
                fresh(Some(store), Some(problem))
            }
            Err(io) => {
                tracing::error!(%err, %io, "saved workspace unusable and not movable");
                fresh(None, Some(not_saving(&err)))
            }
        },
        Err(err) => {
            tracing::error!(%err, "saved workspace unreadable");
            fresh(None, Some(not_saving(&err)))
        }
    }
}

fn not_saving(err: &StateError) -> String {
    // The consequence first: a long path may be cut off.
    format!("Changes are not saved this time: {err}")
}
