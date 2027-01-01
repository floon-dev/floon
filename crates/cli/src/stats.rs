//! What floon counts of itself (`docs/design/stats.md`): `floon stats`, and
//! the floon that starts.

use std::time::Duration;

use clap::Subcommand;
use miette::{IntoDiagnostic, WrapErr};
use stats::{Counter, Counting, Report, Source};

use crate::ui;

/// How long a user who is told as floon starts has to turn it off before
/// anything is sent. Who is told by the installer has until they open floon.
const AFTER_TELLING: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, Copy, Subcommand)]
pub enum Action {
    /// Count installs and opens, anonymously.
    On,
    /// Stop counting.
    Off,
    /// For the installer: notes a new install and prints what to tell. The
    /// first window reports it.
    #[command(hide = true)]
    Installed,
}

pub fn run(paths: &meta::Paths, action: Option<Action>) -> miette::Result<()> {
    let counter = Counter::new(paths.data_dir());
    match action {
        None => show(&counter),
        Some(Action::On | Action::Off) => {
            counter
                .turn(matches!(action, Some(Action::On)))
                .into_diagnostic()
                .wrap_err("this could not be kept")?;
            show(&counter);
        }
        Some(Action::Installed) => {
            counter.installed(Source::InstallCommand, service::used_before(paths));
            if let Some(notice) = counter.notice() {
                println!("{notice}");
                counter.told(Duration::ZERO);
            }
        }
    }
    Ok(())
}

fn show(counter: &Counter) {
    ui::title("stats");
    match counter.counting() {
        Counting::On => ui::step("On", "installs and opens are counted, anonymously"),
        Counting::Off => ui::skip("Off", "nothing is counted"),
        Counting::Never => ui::skip("Off", "nothing is counted here"),
    }
    if let Some(sent) = counter.sent() {
        report(&format!("Last sent, on {}", sent.day), &sent.report);
    }
    if let Some(next) = counter.next() {
        report("Sent next", &next);
    }
    ui::done(&format!("{}{}/privacy{}", ui::dim(), meta::WEBSITE, ui::reset()));
}

/// Shows a report word for word.
fn report(title: &str, report: &Report) {
    println!();
    println!("  {title}");
    for line in report.to_string().lines() {
        println!("  {}{line}{}", ui::dim(), ui::reset());
    }
}

/// Counts that floon starts, in a window or as a service, and returns what
/// to tell the user there, if they were not told yet. Called before the
/// workspace is saved, which tells who used floon before.
pub fn starts(paths: &meta::Paths) -> Option<String> {
    let counter = Counter::new(paths.data_dir());
    counter.installed(Source::Download, service::used_before(paths));
    let notice = counter.notice();
    if notice.is_some() {
        counter.told(AFTER_TELLING);
    }
    counter.count_opens();
    notice
}
