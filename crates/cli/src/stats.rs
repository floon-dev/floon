//! What floon counts of itself (`docs/design/stats.md`): `floon stats`, and
//! the floon that starts.

use std::time::Duration;

use clap::Subcommand;
use miette::{IntoDiagnostic, WrapErr};
use stats::{Counter, Counting, Report, Source};

use crate::ui;

/// What the installer and `floon serve` say the first time; the page has the
/// rest.
pub const NOTICE: &str = "Anonymous usage counts: floon.dev/privacy";

/// How long floon sends nothing after its first start, so that one can turn
/// it off. Who was told by the installer had until they open floon.
const AFTER_STARTING: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, Subcommand)]
pub enum Action {
    /// Turn them on.
    On,
    /// Turn them off.
    Off,
    /// For the installer: notes a new install and prints what to tell. The
    /// first window reports it.
    #[command(hide = true)]
    Installed,
}

pub fn run(paths: &meta::Paths, action: Option<Action>) -> miette::Result<()> {
    if action.is_some() {
        // Before the new folder is there: nothing moves over one.
        crate::legacy::take_over();
    }
    let counter = Counter::new(paths.data_dir());
    match action {
        None => show(&counter),
        Some(Action::On | Action::Off) => {
            counter
                .turn(matches!(action, Some(Action::On)))
                .into_diagnostic()
                .wrap_err("this could not be kept")?;
            state(&counter);
            println!();
        }
        Some(Action::Installed) => {
            counter.installed(Source::InstallCommand, service::used_before(paths));
            if counter.begin(Duration::ZERO) {
                println!("{NOTICE}");
            }
        }
    }
    Ok(())
}

fn show(counter: &Counter) {
    state(counter);
    if let Some(sent) = counter.sent() {
        report(&format!("Last sent, on {}", sent.day), &sent.report);
    }
    if let Some(next) = counter.next() {
        report("Sent next", &next);
    }
    ui::done(&format!("{}{}/privacy{}", ui::dim(), meta::WEBSITE, ui::reset()));
}

fn state(counter: &Counter) {
    ui::title("stats");
    match counter.counting() {
        Counting::On => ui::step("On", "anonymous usage counts"),
        Counting::Off => ui::skip("Off", "nothing is counted"),
        Counting::Never => ui::skip("Off", "nothing is counted here"),
    }
}

/// Shows a report word for word.
fn report(title: &str, report: &Report) {
    println!();
    println!("  {title}");
    for line in report.to_string().lines() {
        println!("  {}{line}{}", ui::dim(), ui::reset());
    }
}

/// Counts that floon starts, in a window or as a service. Whether it begins
/// to count with that. Called before the workspace is saved, which tells who
/// used floon before.
pub fn starts(paths: &meta::Paths) -> bool {
    let counter = Counter::new(paths.data_dir());
    counter.installed(Source::Download, service::used_before(paths));
    let begins = counter.begin(AFTER_STARTING);
    counter.count_opens();
    begins
}
