//! Command-line entry point.

mod background;
mod device;
mod font;
#[cfg(test)]
mod guide;
mod launcher;
mod legacy;
mod logging;
mod plugin;
mod project;
mod running;
mod serve;
mod stats;
mod ui;
mod window;

use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use config::Config;
use miette::{IntoDiagnostic, WrapErr};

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
    /// Run floon without a window, for phones and servers.
    ///
    /// `floon` then opens its window on it; closing that leaves everything
    /// running. Ctrl+C stops it.
    Serve,
    /// Run floon in the background, started at login or boot.
    Service {
        #[command(subcommand)]
        action: background::Action,
    },
    /// Your phones and computers paired with the running floon.
    Device {
        #[command(subcommand)]
        action: device::Action,
    },
    /// The projects of the running floon.
    Project {
        #[command(subcommand)]
        action: project::Action,
    },
    /// Your plugins: make, add and remove them.
    Plugin {
        #[command(subcommand)]
        action: plugin::Action,
    },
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
    /// Show floon's anonymous usage counts, or turn them on or off.
    Stats {
        #[command(subcommand)]
        action: Option<stats::Action>,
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
        /// Also pin it to the dock (on a Mac, or GNOME's, e.g. Ubuntu).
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
    let args = plugin::text::marked(std::env::args_os());
    match Cli::from_arg_matches(&command.get_matches_from(args)) {
        Ok(cli) => cli,
        Err(err) => err.exit(),
    }
}

fn main() -> miette::Result<()> {
    // Not floon at all, but the start of a plugin.
    service::run_helper();
    let cli = parse();
    let paths = meta::Paths::resolve().into_diagnostic()?;
    let config_path = paths.config_dir().join("config.toml");

    match cli.command {
        Some(CliCommand::Serve) => serve::run(&paths, config_path),
        Some(CliCommand::Service { action }) => background::run(&paths, action),
        Some(CliCommand::Device { action }) => device::run(&paths, action),
        Some(CliCommand::Project { action }) => project::run(&paths, action),
        Some(CliCommand::Plugin { action }) => plugin::run(&paths, &config_path, action),
        Some(CliCommand::Config { action: ConfigAction::Path }) => {
            println!("{}", config_path.display());
            Ok(())
        }
        Some(CliCommand::Config { action: ConfigAction::Schema }) => {
            println!("{}", Config::json_schema());
            Ok(())
        }
        Some(CliCommand::Update { check }) => self_update(&paths, check),
        Some(CliCommand::Stats { action }) => stats::run(&paths, action),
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
        None => window::run(&paths, config_path),
    }
}

/// Takes over what a former name left, then starts logging, until the guard
/// returned is dropped.
fn start_log(paths: &meta::Paths) -> miette::Result<tracing_appender::non_blocking::WorkerGuard> {
    // Before the log starts: the log folder may be among what moves.
    let taken_over = legacy::take_over();
    let guard = logging::init(&paths.log_dir())?;
    for done in taken_over {
        tracing::info!("former name: {done}");
    }
    Ok(guard)
}

/// Installs the latest release, or only reports it with `check_only`.
fn self_update(paths: &meta::Paths, check_only: bool) -> miette::Result<()> {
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
    // What runs in it is not stopped unasked.
    let serves = std::os::unix::net::UnixStream::connect(service::socket(paths)).is_ok();
    let restart = if serves {
        format!("The service still runs the old one. {}", background::how_to_restart())
    } else {
        format!("Restart {name} to use it.")
    };
    ui::done(&format!(
        "{}{name} {} is ready.{} {restart}",
        ui::bold(),
        release.version,
        ui::reset()
    ));
    Ok(())
}
