//! Command-line entry point.

mod font;
mod launcher;
mod legacy;
mod logging;
mod ui;

use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use miette::{IntoDiagnostic, WrapErr};
use store::{Config, StateError, StateStore};

#[derive(Debug, Parser)]
#[command(
    name = meta::APP_NAME,
    version = meta::VERSION,
    about = meta::TAGLINE,
    after_help = "Run without a command to open the workspace.",
)]
struct Cli {
    #[command(subcommand)]
    command: Option<CliCommand>,
}

#[derive(Debug, Subcommand)]
enum CliCommand {
    /// Show where the configuration is, or its schema.
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
    /// Update floon to the latest version.
    Update {
        /// Only report whether a newer version exists.
        #[arg(long)]
        check: bool,
    },
    /// Add floon to your apps and dock, or remove it.
    Launcher {
        #[command(subcommand)]
        action: LauncherAction,
    },
    /// Install or remove the icon font, for sharp icons.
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

/// The help's layout: the logo in place of the one-line description, which
/// the logo carries.
const HELP: &str = "{before-help}{usage-heading} {usage}\n\n{all-args}{after-help}\n";

/// The command line, with floon's colors and the logo on top of `--help`.
fn parse() -> Cli {
    let command = Cli::command()
        .styles(ui::help_styles())
        .before_help(ui::logo())
        .help_template(HELP)
        .mut_subcommands(|sub| sub.styles(ui::help_styles()));
    match Cli::from_arg_matches(&command.get_matches()) {
        Ok(cli) => cli,
        Err(err) => err.exit(),
    }
}

fn main() -> miette::Result<()> {
    let cli = parse();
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
            ui::title("launcher");
            let path = launcher::install(pin)?;
            ui::step("Added", &ui::short_path(&path));
            if pin {
                ui::step("Pinned", "to the dock");
            }
            ui::done(&format!("Start {} from your apps.", meta::APP_DISPLAY_NAME));
            Ok(())
        }
        Some(CliCommand::Launcher { action: LauncherAction::Remove }) => {
            ui::title("launcher");
            match launcher::remove()? {
                Some(path) => ui::step("Removed", &ui::short_path(&path)),
                None => ui::skip("Nothing", "no launcher entry was found"),
            }
            println!();
            Ok(())
        }
        Some(CliCommand::Font { action: FontAction::Install }) => {
            ui::title("icon font");
            let path = font::install()?;
            ui::step("Installed", &ui::short_path(&path));
            ui::done(&format!(
                "{}Terminals load fonts when they start: reopen your terminal to see the icons.{}",
                ui::dim(),
                ui::reset()
            ));
            Ok(())
        }
        Some(CliCommand::Font { action: FontAction::Remove }) => {
            ui::title("icon font");
            match font::remove()? {
                Some(path) => ui::step("Removed", &ui::short_path(&path)),
                None => ui::skip("Nothing", "the icon font is not installed"),
            }
            println!();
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
    launcher::refresh();
    keep_icon(paths);
    let config = Config::load(&config_path).into_diagnostic()?;
    // Held until the end, so that no other window writes over this one's.
    let (store, _lock, window) = claim_window(paths)?;
    let Restored { saved, store, problem } = restore(store);
    let cwd = std::env::current_dir().into_diagnostic()?;
    let update_checker = update::Checker::new(paths.state_dir());

    let runtime = tokio::runtime::Runtime::new()
        .into_diagnostic()
        .wrap_err("failed to start the async runtime")?;
    runtime
        .block_on(async {
            // Every window syncs its agents' sessions; they share what
            // this computer syncs, under a lock.
            let sync = engine::SyncOptions {
                folder: paths.data_dir().join("sync"),
                identity: paths.data_dir().join("sync").join("identity"),
                computer_name: remote::host_name(),
            };
            let databases = Some(paths.data_dir().join("databases.json"));
            let options = engine::Options { sync: Some(sync), databases };
            let started = engine::start_with(saved, store, &cwd, options);
            shut_down_on_signals(started.handle.clone());
            let mut problems: Vec<String> = problem.into_iter().collect();
            // One window serves phones, so that they see one workspace.
            let remote = (window == 1)
                .then(|| {
                    let options = remote::Options {
                        relay: config.remote.relay.clone(),
                        folder: paths.data_dir().join("remote"),
                        name: remote::host_name(),
                        sync_identity: paths.data_dir().join("sync").join("identity"),
                    };
                    remote::start(options, started.handle.clone(), started.screens.clone())
                        .inspect_err(|err| problems.push(format!("Phones cannot connect: {err}")))
                        .ok()
                })
                .flatten();
            // And joins others' sessions, with one key for this computer.
            let guest = (window == 1)
                .then(|| {
                    // A pairing's sync key is kept where sync reads it.
                    let identity = paths.data_dir().join("sync/identity");
                    let options = guest::Options {
                        folder: paths.data_dir().join("guest"),
                        device: remote::host_name(),
                        keep_sync_key: guest::KeepSyncKey::new(move |given| {
                            store::save_sync_identity(&identity, given)
                        }),
                    };
                    guest::start(options)
                        .inspect_err(|err| problems.push(format!("Cannot join sessions: {err}")))
                        .ok()
                })
                .flatten();
            let options =
                tui::Options { config, config_path, update_checker, problems, remote, guest };
            tui::run(started, options).await
        })
        .into_diagnostic()
}

/// Most windows open at once; each has a workspace of its own.
const MAX_WINDOWS: usize = 64;

/// The saved workspace of the first window no other one uses: the first
/// window's is `state.json`, the second's `state-2.json`, … So each window
/// comes back with its own projects and tabs, like browser windows.
/// Returns the window's number too, the first being 1.
fn claim_window(paths: &meta::Paths) -> miette::Result<(StateStore, store::StateLock, usize)> {
    for window in 1..=MAX_WINDOWS {
        let name =
            if window == 1 { "state.json".to_owned() } else { format!("state-{window}.json") };
        let store = StateStore::new(paths.state_dir().join(name));
        match store.lock() {
            Ok(lock) => {
                tracing::info!(window, "window started");
                return Ok((store, lock, window));
            }
            Err(StateError::Locked { .. }) => {}
            Err(err) => return Err(miette::miette!("{err}")),
        }
    }
    Err(miette::miette!(
        help = "Quit one of them first.",
        "{MAX_WINDOWS} windows of {} are open already",
        meta::APP_DISPLAY_NAME
    ))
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
        engine.shut_down();
    });
    #[cfg(not(unix))]
    drop(engine);
}

/// Installs the latest release, or only reports it with `check_only`.
fn self_update(check_only: bool) -> miette::Result<()> {
    ui::title("update");
    let release = update::latest().into_diagnostic().wrap_err("could not look for updates")?;
    let current = update::current_version();
    let name = meta::APP_DISPLAY_NAME;
    if !release.is_newer() {
        ui::step("Up to date", &format!("{name} {current} is the latest version"));
        println!();
        return Ok(());
    }
    ui::step("Found", &format!("{name} {} · you have {current}", release.version));
    if check_only {
        ui::done(&format!(
            "Run {}{}{} update{} to install it.",
            ui::bold(),
            ui::accent(),
            meta::APP_NAME,
            ui::reset()
        ));
        return Ok(());
    }
    let mut bar = ui::Progress::default();
    update::install_with(&release, &mut |step| match step {
        update::Step::Downloading { done, total } => bar.update(done, total),
        update::Step::Downloaded { bytes } => {
            bar.finish();
            ui::step("Downloaded", &ui::size(bytes));
        }
        update::Step::Verified => ui::step("Verified", "SHA-256 checksum"),
    })
    .into_diagnostic()
    .wrap_err("update failed")?;
    bar.finish();
    if let Ok(exe) = update::executable() {
        ui::step("Installed", &ui::short_path(&exe));
    }
    ui::done(&format!(
        "{}{name} {} is ready{} · restart {name} to use it",
        ui::bold(),
        release.version,
        ui::reset()
    ));
    Ok(())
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
