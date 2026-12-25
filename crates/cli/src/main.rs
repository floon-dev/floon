//! Command-line entry point.

mod font;
mod launcher;
mod legacy;
mod logging;
mod ui;

use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use miette::{IntoDiagnostic, WrapErr};
use store::Config;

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

/// Starts floon's service and the terminal interface in one process.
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
    let claim = service::Claim::take(paths).map_err(|err| match err {
        service::ClaimError::TooMany => miette::miette!(help = "Quit one of them first.", "{err}"),
        service::ClaimError::State(err) => miette::miette!("{err}"),
    })?;
    let cwd = std::env::current_dir().into_diagnostic()?;
    let update_checker = update::Checker::new(paths.state_dir());

    let runtime = tokio::runtime::Runtime::new()
        .into_diagnostic()
        .wrap_err("failed to start the async runtime")?;
    runtime
        .block_on(async {
            let options = service::Options { relay: config.remote.relay.clone(), cwd };
            // The parts beside the engine run until the interface ends.
            let service::Service { engine, remote: _remote, guest: _guest, problems } =
                service::start(paths, &claim, options);
            let options = tui::Options { config, config_path, update_checker, problems };
            tui::run(engine, options).await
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
