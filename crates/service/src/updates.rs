//! Looks for new versions of floon and installs them: on start and every
//! hour where the settings say so, and when the user asks.

use std::time::Duration;

use config::UpdateConfig;
use engine::{EngineHandle, UpdateServer};
use protocol::{UpdateProgress, UpdateRequest, Updates};
use tokio::{
    sync::mpsc::{self, UnboundedReceiver},
    time::{Instant, MissedTickBehavior, interval_at},
};
use update::{CHECK_EVERY, Checker};

/// How long between two checks: a little longer than an answer holds, so
/// that each asks anew.
const AGAIN: Duration = CHECK_EVERY.saturating_add(Duration::from_secs(60));

/// Serves updates until the engine stops.
pub(crate) fn serve(engine: &EngineHandle, checker: Checker, config: &UpdateConfig) {
    let server = engine.serve_updates();
    let UpdateConfig { check: by_itself, auto_install } = *config;
    let look = move |asked| check(&checker, asked || auto_install, asked);
    tokio::spawn(run(server, look, by_itself, AGAIN));
}

/// Serves them, having `look` check: with whether the user asked.
async fn run(
    mut server: UpdateServer,
    look: impl Fn(bool) -> Option<UnboundedReceiver<UpdateProgress>>,
    by_itself: bool,
    again: Duration,
) {
    let mut running = by_itself.then(|| look(false)).flatten();
    // Whether the check that runs is one nobody waits for.
    let mut quiet = false;
    let mut hourly = interval_at(Instant::now() + again, again);
    // After the computer slept: once, not for every hour of it.
    hourly.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            request = server.next() => match request {
                Some(UpdateRequest::Check) if running.is_none() => {
                    running = look(true);
                    quiet = false;
                }
                // The one that runs answers.
                Some(UpdateRequest::Check) => {
                    if std::mem::replace(&mut quiet, false) {
                        server.publish(Updates { progress: Some(UpdateProgress::Checking) });
                    }
                }
                None => return,
            },
            progress = next(&mut running) => match progress {
                Some(progress) if quiet && !is_news(&progress) => {}
                Some(progress) => server.publish(Updates { progress: Some(progress) }),
                None => running = None,
            },
            _ = hourly.tick(), if by_itself && running.is_none() => {
                running = look(false);
                quiet = true;
            }
        }
    }
}

/// Whether a check made by the way has something to say: that it looks,
/// found nothing or could not look is not worth a word.
fn is_news(progress: &UpdateProgress) -> bool {
    !matches!(
        progress,
        UpdateProgress::Checking
            | UpdateProgress::UpToDate
            | UpdateProgress::Failed { installing: false, .. }
    )
}

/// Checks on a thread of its own; what it tells arrives until it ends.
/// Detached: an unfinished check is simply repeated on the next start.
fn check(
    checker: &Checker,
    install: bool,
    asked: bool,
) -> Option<UnboundedReceiver<UpdateProgress>> {
    let (sender, receiver) = mpsc::unbounded_channel();
    let checker = checker.clone();
    std::thread::Builder::new()
        .name("update-check".into())
        .spawn(move || {
            checker.run(install, asked, &mut |progress| drop(sender.send(progress)));
        })
        .inspect_err(|err| tracing::warn!(%err, "update check not started"))
        .ok()
        .map(|_| receiver)
}

async fn next(running: &mut Option<UnboundedReceiver<UpdateProgress>>) -> Option<UpdateProgress> {
    match running {
        Some(running) => running.recv().await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use protocol::{Command, Event};

    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn a_check_by_the_way_is_told_only_when_it_found_something() {
        let folder = tempfile::tempdir().unwrap();
        let engine::Started { handle, mut client, .. } =
            engine::start(store::Saved::default(), None, folder.path());
        let checks = Arc::new(AtomicUsize::new(0));
        let look = {
            let checks = Arc::clone(&checks);
            move |asked: bool| {
                let nth = checks.fetch_add(1, Ordering::Relaxed);
                let (sender, receiver) = mpsc::unbounded_channel();
                let _ = sender.send(UpdateProgress::Checking);
                let found = match nth {
                    0 | 1 => UpdateProgress::UpToDate,
                    2 => UpdateProgress::Failed { installing: false, error: "offline".into() },
                    _ => UpdateProgress::Available { version: "9.9.9".into(), why: None },
                };
                assert!(!asked);
                let _ = sender.send(found);
                Some(receiver)
            }
        };
        tokio::spawn(run(handle.serve_updates(), look, true, Duration::from_millis(50)));
        let mut told = Vec::new();
        tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                if let Event::Updates { updates } = client.events.recv().await.unwrap() {
                    let found = matches!(updates.progress, Some(UpdateProgress::Available { .. }));
                    told.extend(updates.progress.clone());
                    if found {
                        return;
                    }
                }
            }
        })
        .await
        .unwrap();
        // The first check shows; of the next, only what they found.
        assert!(
            matches!(
                told[..],
                [
                    UpdateProgress::Checking,
                    UpdateProgress::UpToDate,
                    UpdateProgress::Available { .. }
                ]
            ),
            "{told:?}"
        );
        assert!(checks.load(Ordering::Relaxed) >= 4);
        client.connection.send(Command::Shutdown);
    }
}
