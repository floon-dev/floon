//! Which plugins are in the public list: no other name is ever stored.

use std::{
    collections::BTreeSet,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use serde::Deserialize;

/// How long the list is trusted to have no new plugin.
const LOOK_AGAIN: Duration = Duration::from_secs(10 * 60);

#[derive(Debug)]
pub struct Listed {
    from: String,
    known: Mutex<Known>,
}

#[derive(Debug, Default)]
struct Known {
    ids: BTreeSet<String>,
    looked: Option<Instant>,
}

#[derive(Deserialize)]
struct File {
    name: String,
}

impl Listed {
    pub fn new(from: String) -> Self {
        Self { from, known: Mutex::default() }
    }

    /// Whether plugin `id` is in the list; fails if that cannot be found
    /// out now. Blocks.
    pub fn has(&self, id: &str) -> Result<bool, String> {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if known.ids.contains(id) {
            return Ok(true);
        }
        if known.looked.is_some_and(|looked| looked.elapsed() < LOOK_AGAIN) {
            return Ok(false);
        }
        known.ids = self.fetch()?;
        known.looked = Some(Instant::now());
        Ok(known.ids.contains(id))
    }

    fn fetch(&self) -> Result<BTreeSet<String>, String> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(5)))
            .user_agent("floon-stats")
            .build()
            .into();
        let mut answer = agent.get(&self.from).call().map_err(|err| err.to_string())?;
        let files: Vec<File> = answer.body_mut().read_json().map_err(|err| err.to_string())?;
        let id = |file: File| file.name.strip_suffix(".json").map(str::to_owned);
        Ok(files.into_iter().filter_map(id).collect())
    }
}
