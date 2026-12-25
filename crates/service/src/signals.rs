//! What the system asks of floon.

use engine::EngineHandle;

/// When the terminal window closes (`SIGHUP`) or the system asks the
/// process to end (`SIGTERM`), the engine shuts down as on quit: it saves
/// and stops the terminals, and the user interface ends with it.
pub(crate) fn shut_down_on_signals(engine: EngineHandle) {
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
