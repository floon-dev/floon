//! floon without an interface: the engine, and beside it what connects the
//! user's devices, joins others' sessions and updates floon. Every way to
//! run floon starts it here, whatever shows it.

mod claim;
mod prices;
mod settings;
mod signals;
mod socket;
mod updates;

use std::path::{Path, PathBuf};

pub use claim::{Claim, ClaimError, first_in_use, socket, socket_beside_window, used_before};
use client::Interface;
use config::Config;
use engine::EngineHandle;
use guest::Guest;
use plugins::Plugins;
pub use plugins::run_helper;
use remote::Remote;
pub use socket::{Listener, listen, listen_beside_window};

/// How the service starts.
#[derive(Debug)]
pub struct Options {
    /// The settings read; the service's own part is followed in
    /// `config_path`.
    pub config: Config,
    pub config_path: PathBuf,
    /// Where the first project opens, in a workspace without any.
    pub cwd: PathBuf,
}

/// The service, running.
#[derive(Debug)]
pub struct Service {
    /// Connects further clients.
    pub engine: EngineHandle,
    /// For the terminal interface, in this process.
    pub interface: Interface,
    /// Serves the user's devices until dropped; none in another window
    /// than the first, or where it could not start.
    pub remote: Option<Remote>,
    /// Joins others' sessions until dropped; none where `remote` is none.
    pub guest: Option<Guest>,
    /// Runs the user's plugins until dropped; none where `remote` is none.
    pub plugins: Option<Plugins>,
}

/// Starts the service on the workspace claimed. Called within a runtime,
/// which must end before `claim` is let go of: it saves until then.
#[must_use]
pub fn start(paths: &meta::Paths, claim: &Claim, options: Options) -> Service {
    let folder = Folders::of(paths);
    let claim::Restored { saved, store, problem } = claim.restore();
    // Every window syncs its agents' sessions; they share what this
    // computer syncs, under a lock.
    let engine::Started { handle: engine, client, screens, visited } = engine::start_with(
        saved,
        store,
        &options.cwd,
        engine::Options {
            sync: Some(engine::SyncOptions {
                folder: folder.sync.clone(),
                identity: folder.identity.clone(),
                computer_name: remote::host_name(),
            }),
            databases: Some(folder.databases),
            prices: Some(prices::serve(paths.data_dir())),
        },
    );
    signals::shut_down_on_signals(engine.clone());
    settings::follow(&engine, options.config_path, &options.config);
    let checker = update::Checker::new(paths.state_dir());
    updates::serve(&engine, checker, &options.config.updates);
    let mut service = Service {
        engine,
        interface: Interface { client, screens, visited, floon_stays: false },
        remote: None,
        guest: None,
        plugins: None,
    };
    if let Some(problem) = problem {
        service.engine.tell_problem(problem);
    }
    // One window serves phones, so that they see one workspace, joins
    // others' sessions, with one key for this computer, and runs plugins,
    // each once.
    if claim.is_first() {
        service.remote = start_remote(
            options.config.remote.relay.clone(),
            folder.remote,
            &folder.identity,
            &service,
        )
        .map_err(|err| service.engine.tell_problem(err))
        .ok();
        service.guest = start_guest(folder.guest, folder.identity, &service)
            .map_err(|err| service.engine.tell_problem(err))
            .ok();
        service.plugins = start_plugins(paths, &options.config, &service)
            .map_err(|err| service.engine.tell_problem(err))
            .ok();
    }
    service
}

/// Where each part keeps what is its own.
struct Folders {
    sync: PathBuf,
    /// The key sessions are synced with.
    identity: PathBuf,
    databases: PathBuf,
    remote: PathBuf,
    guest: PathBuf,
}

impl Folders {
    fn of(paths: &meta::Paths) -> Self {
        let data = paths.data_dir();
        let sync = data.join("sync");
        Self {
            identity: sync.join("identity"),
            sync,
            databases: data.join("databases.json"),
            remote: data.join("remote"),
            guest: data.join("guest"),
        }
    }
}

fn start_remote(
    relay: String,
    folder: PathBuf,
    identity: &Path,
    service: &Service,
) -> Result<Remote, String> {
    let options = remote::Options {
        relay,
        folder,
        name: remote::host_name(),
        sync_identity: identity.to_owned(),
    };
    let (handle, screens) = (service.engine.clone(), service.interface.screens.clone());
    remote::start(options, handle, screens).map_err(|err| format!("Phones cannot connect: {err}"))
}

fn start_guest(folder: PathBuf, identity: PathBuf, service: &Service) -> Result<Guest, String> {
    let options = guest::Options {
        folder,
        device: remote::host_name(),
        // A pairing's sync key is kept where sync reads it.
        keep_sync_key: guest::KeepSyncKey::new(move |given| {
            store::save_sync_identity(&identity, given)
        }),
    };
    guest::start(options, &service.engine).map_err(|err| format!("Cannot join sessions: {err}"))
}

fn start_plugins(
    paths: &meta::Paths,
    config: &config::Config,
    service: &Service,
) -> Result<Plugins, String> {
    let counter = stats::Counter::new(paths.data_dir());
    let list_is_public = config.plugins == config::PluginsConfig::default();
    let options = plugins::Options {
        folders: plugins::Folders::of(paths),
        hidden: [paths.config_dir(), paths.data_dir(), paths.state_dir()]
            .map(Path::to_owned)
            .into(),
        helper: update::executable().map_err(|err| format!("Plugins cannot run: {err}"))?,
        look_for_updates: config.updates.check,
        list: config.plugins.list.clone(),
        on_listed_added: plugins::OnAdded::new(move |id| {
            // What is in a list of one's own is nobody else's business.
            if list_is_public {
                counter.plugin_installed(&id.0);
            }
        }),
    };
    plugins::start(options, &service.engine, service.interface.screens.clone())
        .map_err(|err| format!("Plugins cannot run: {err}"))
}
