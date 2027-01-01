//! Plugins: programs that add to floon, each in a process of its own and
//! limited to what the user allowed. One speaks the protocol of
//! [`protocol::wire`] over its standard input and output, as a client of the
//! engine with the rights it was given.
//!
//! A plugin belongs to the service, not to an interface: interfaces manage
//! plugins through the protocol ([`protocol::PluginRequest`]).
//!
//! See `docs/design/plugins.md` for the whole design, and
//! `docs/develop/plugins.md` for how a plugin is made.

mod access;
mod accounts;
mod copies;
mod fetch;
mod fit;
mod kept;
mod list;
mod listing;
mod log;
mod lookup;
mod manifest;
mod program;
mod proxy;
mod publish;
mod runner;
mod sandbox;
mod scaffold;
mod sdk;
mod service;
mod settings;
mod showing;
mod skill;
mod watch;
mod work;

use std::path::{Path, PathBuf};

pub use list::ENTRIES;
pub use listing::missing;
pub use lookup::{lookup, similar};
pub use manifest::{MANIFEST, Manifest};
pub use publish::{Publishing, check_entry, prepare};
pub use sandbox::run_helper;
pub use scaffold::{CheckError, Made, ScaffoldError, check, scaffold};
pub use service::{OnAdded, Options, Plugins, start};

/// Where plugins and what they need are kept.
#[derive(Debug, Clone)]
pub struct Folders {
    data: PathBuf,
    logs: PathBuf,
}

impl Folders {
    #[must_use]
    pub fn of(paths: &meta::Paths) -> Self {
        Self::within(&paths.data_dir().join("plugins"), &paths.log_dir().join("plugins"))
    }

    fn within(data: &Path, logs: &Path) -> Self {
        Self { data: data.to_owned(), logs: logs.to_owned() }
    }

    /// What `plugin` prints, and what goes wrong with it.
    #[must_use]
    pub fn log(&self, plugin: &protocol::PluginId) -> PathBuf {
        self.logs.join(format!("{plugin}.log"))
    }

    /// The user's plugins, and what each may do.
    fn list(&self) -> PathBuf {
        self.data.join("plugins.json")
    }

    /// What the user set for their plugins, secrets among it.
    fn settings(&self) -> PathBuf {
        self.data.join("settings.json")
    }

    /// What `plugin` keeps, the one folder it may write to.
    fn data_of(&self, plugin: &protocol::PluginId) -> PathBuf {
        self.data.join("data").join(&plugin.0)
    }

    /// floon's copy of `plugin`, if it comes from a repository.
    fn copy_of(&self, plugin: &protocol::PluginId) -> PathBuf {
        self.data.join("copies").join(&plugin.0)
    }

    /// The public list, in a folder named after its commit.
    fn public_list(&self) -> PathBuf {
        self.data.join("list")
    }

    /// Copies on their way in or out.
    fn fetching(&self) -> PathBuf {
        self.data.join("fetching")
    }

    /// Programs fetched to run and check plugins.
    fn tools(&self) -> PathBuf {
        self.data.join("tools")
    }

    /// The module `floon`, which plugins import.
    fn sdk(&self) -> PathBuf {
        self.data.join("sdk")
    }
}
