//! Looks for new versions of floon and installs them: on start where the
//! settings say so, and when the user asks.

use config::UpdateConfig;
use engine::{EngineHandle, UpdateServer};
use protocol::{UpdateProgress, UpdateRequest, Updates};
use tokio::sync::mpsc::{self, UnboundedReceiver};
use update::Checker;

/// Serves updates until the engine stops.
pub(crate) fn serve(engine: &EngineHandle, checker: Checker, config: &UpdateConfig) {
    let server = engine.serve_updates();
    let running = config.check.then(|| check(&checker, config.auto_install, false)).flatten();
    tokio::spawn(run(server, checker, running));
}

async fn run(
    mut server: UpdateServer,
    checker: Checker,
    mut running: Option<UnboundedReceiver<UpdateProgress>>,
) {
    loop {
        tokio::select! {
            request = server.next() => match request {
                Some(UpdateRequest::Check) if running.is_none() => {
                    running = check(&checker, true, true);
                }
                Some(UpdateRequest::Check) => {}
                None => return,
            },
            progress = next(&mut running) => match progress {
                Some(progress) => server.publish(Updates { progress: Some(progress) }),
                None => running = None,
            },
        }
    }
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
