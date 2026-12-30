//! Keeps the prices of the models current: the list kept is read on start,
//! and fetched again in the background once it is a week old.

use std::time::Duration;

use prices::Prices;
use tokio::time::{MissedTickBehavior, interval};

/// How often it is looked at whether the list is old: it says itself when
/// it is, and holds back an hour after a failed fetch.
const LOOK_EVERY: Duration = Duration::from_secs(60 * 60);

/// The prices kept in `folder`, renewed from now on while the runtime runs.
pub(crate) fn serve(folder: &std::path::Path) -> Prices {
    let prices = Prices::load(folder);
    let renewed = prices.clone();
    tokio::spawn(async move {
        let mut hourly = interval(LOOK_EVERY);
        // After the computer slept: once, not for every hour of it.
        hourly.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            hourly.tick().await;
            let prices = renewed.clone();
            match tokio::task::spawn_blocking(move || prices.renew()).await {
                Ok(Ok(true)) => tracing::debug!("fetched the prices of the models"),
                Ok(Ok(false)) => {}
                Ok(Err(err)) => tracing::debug!(%err, "cannot fetch the prices of the models"),
                Err(_) => return,
            }
        }
    });
    prices
}
