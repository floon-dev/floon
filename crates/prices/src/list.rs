//! The list of prices: kept in a file beside floon's other data, and
//! fetched from models.dev again when it is a week old. Nothing is sent
//! there but the request for it.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, PoisonError, RwLock},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use protocol::{AgentKind, WorkTokens};
use serde::{Deserialize, Serialize};

use crate::Table;

/// Where the prices are listed.
pub const LIST: &str = "https://models.dev/api.json";

/// How old the list may get before it is fetched again: prices change
/// rarely, and new models come every few weeks.
pub const RENEW_EVERY: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// How long after a failed fetch it is tried again.
const RETRY_AFTER: Duration = Duration::from_secs(60 * 60);

/// How long the list may take to come.
const FETCH_WITHIN: Duration = Duration::from_secs(30);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the prices could not be fetched: {0}")]
    Fetch(#[from] ureq::Error),
    #[error("the list of prices was not understood: {0}")]
    List(#[from] serde_json::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// What is kept in the file.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Kept {
    /// When the list was fetched, in seconds since 1970.
    fetched: u64,
    table: Table,
}

/// The prices floon knows, shared by all that asks for them.
#[derive(Debug, Clone)]
pub struct Prices {
    path: PathBuf,
    known: Arc<RwLock<Known>>,
}

#[derive(Debug, Default)]
struct Known {
    kept: Kept,
    /// When a fetch last failed, in seconds since 1970.
    failed: u64,
}

impl Prices {
    /// The prices kept in `folder`, none where there are none yet.
    #[must_use]
    pub fn load(folder: &Path) -> Self {
        let path = folder.join("prices.json");
        let kept = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self { path, known: Arc::new(RwLock::new(Known { kept, failed: 0 })) }
    }

    /// What `tokens` of `agent` cost at list prices, in millionths of a
    /// dollar; none where the price of the model is not known.
    #[must_use]
    pub fn cost(&self, agent: AgentKind, tokens: &WorkTokens) -> Option<u64> {
        self.known.read().unwrap_or_else(PoisonError::into_inner).kept.table.cost(agent, tokens)
    }

    /// Fetches the list again where it is a week old, or none was fetched,
    /// unless a fetch failed within the hour. Gives whether it did. Blocks:
    /// run it on a thread of its own.
    pub fn renew(&self) -> Result<bool, Error> {
        let now = now();
        // Another floon may have fetched it meanwhile.
        if let Some(kept) = self.read_file()
            && kept.fetched > self.fetched()
        {
            self.known.write().unwrap_or_else(PoisonError::into_inner).kept = kept;
        }
        let (fetched, failed) = {
            let known = self.known.read().unwrap_or_else(PoisonError::into_inner);
            (known.kept.fetched, known.failed)
        };
        let fresh = now.saturating_sub(fetched) < RENEW_EVERY.as_secs();
        let tried = now.saturating_sub(failed) < RETRY_AFTER.as_secs();
        if fresh || tried {
            return Ok(false);
        }
        let table = fetch().inspect_err(|_| {
            self.known.write().unwrap_or_else(PoisonError::into_inner).failed = now;
        })?;
        let kept = Kept { fetched: now, table };
        let saved = serde_json::to_vec(&kept)?;
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(&self.path, saved)?;
        self.known.write().unwrap_or_else(PoisonError::into_inner).kept = kept;
        Ok(true)
    }

    fn fetched(&self) -> u64 {
        self.known.read().unwrap_or_else(PoisonError::into_inner).kept.fetched
    }

    fn read_file(&self) -> Option<Kept> {
        serde_json::from_slice(&std::fs::read(&self.path).ok()?).ok()
    }
}

fn fetch() -> Result<Table, Error> {
    let agent =
        ureq::Agent::config_builder().timeout_global(Some(FETCH_WITHIN)).build().new_agent();
    let list: serde_json::Value = agent.get(LIST).call()?.body_mut().read_json()?;
    Ok(Table::from_list(&list))
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_prices_are_read_and_a_fresh_list_is_not_fetched() {
        let folder = tempfile::tempdir().unwrap();
        let list = serde_json::json!({"openai": {"models": {"gpt-6": {"cost": {"input": 1.0, "output": 8.0}}}}});
        let kept = Kept { fetched: now(), table: Table::from_list(&list) };
        std::fs::write(folder.path().join("prices.json"), serde_json::to_vec(&kept).unwrap())
            .unwrap();
        let prices = Prices::load(folder.path());
        let used = WorkTokens {
            model: "gpt-6".into(),
            requests: 1,
            output: 1_000,
            ..WorkTokens::default()
        };
        assert_eq!(prices.cost(AgentKind::Codex, &used), Some(8_000));
        assert!(!prices.renew().unwrap());
    }

    #[test]
    fn without_a_file_nothing_is_priced() {
        let folder = tempfile::tempdir().unwrap();
        let prices = Prices::load(folder.path());
        let used = WorkTokens { model: "gpt-6".into(), ..WorkTokens::default() };
        assert_eq!(prices.cost(AgentKind::Codex, &used), None);
    }
}
