//! Keeps one plugin running: fetches what it needs, starts its program, and
//! starts it again after a crash, more and more rarely.

use std::{
    collections::BTreeSet,
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use engine::{EngineHandle, OfPlugin, ScreenSource, WireClient};
use protocol::{PluginAccess, PluginState, Rights, ShownView};
use tokio::{
    sync::{Mutex, oneshot, watch},
    task::JoinHandle,
    time::Instant,
};

use crate::{
    Folders, Manifest, fetch,
    log::Log,
    manifest::{Program, Starts},
    program::{self, End},
    proxy,
    sandbox::{self, Start},
    sdk,
    settings::Values,
    work::{Giver, Work, work},
};

/// How long after a crash it starts again, doubled with each.
const PAUSE: Duration = Duration::from_secs(1);
/// So many crashes, one soon after the other, and it stays off.
const MOST_CRASHES: u32 = 5;
/// One that ran so long before a crash had started well.
const STEADY: Duration = Duration::from_secs(60);

/// What all plugins run with.
#[derive(Clone)]
pub(crate) struct Host {
    pub(crate) engine: EngineHandle,
    pub(crate) screens: Arc<dyn ScreenSource>,
    pub(crate) folders: Folders,
    /// floon's own folders, which no plugin is to see.
    pub(crate) hidden: Arc<[PathBuf]>,
    pub(crate) helper: PathBuf,
    /// Held while something is fetched for all.
    pub(crate) fetching: Arc<Mutex<()>>,
}

/// A plugin to run.
pub(crate) struct Plugin {
    pub(crate) manifest: Manifest,
    pub(crate) folder: PathBuf,
    /// Whether that is floon's own copy, and not where someone works on it.
    pub(crate) is_copy: bool,
    /// What it may do.
    pub(crate) access: PluginAccess,
    /// The projects it may read, if it may read projects.
    pub(crate) projects: BTreeSet<PathBuf>,
    pub(crate) settings: watch::Receiver<Values>,
    pub(crate) shown: watch::Receiver<Vec<ShownView>>,
}

/// What a run tells of itself.
pub(crate) enum Says {
    /// How the plugin is now.
    Is(PluginState),
    /// It ended when it was not to, and starts again when it is used
    /// again; why, for people.
    Ended(String),
}

/// A plugin kept running until this is dropped.
pub(crate) struct Run {
    _stop: oneshot::Sender<()>,
    task: JoinHandle<()>,
    /// Gives it something to do.
    pub(crate) giver: Giver,
}

impl Run {
    /// Runs `plugin` once `after`, an earlier run of it, ended; `tell` hears
    /// how it is.
    pub(crate) fn start(
        host: Host,
        plugin: Plugin,
        after: Option<JoinHandle<()>>,
        tell: impl Fn(Says) + Send + Sync + 'static,
    ) -> Self {
        let (keep, mut stop) = oneshot::channel();
        let (giver, mut work) = work(plugin.settings.clone(), plugin.shown.clone());
        let task = tokio::spawn(async move {
            if let Some(after) = after {
                let _ = after.await;
            }
            let log = Log::at(&host.folders.log(&plugin.manifest.id));
            let last = run(&host, &plugin, &mut work, &log, &mut stop, &tell).await;
            work.close(match &last {
                Some(PluginState::Failed { message }) => message,
                _ => "It does not run",
            });
            if let Some(last) = last {
                tell(Says::Is(last));
            }
        });
        Self { _stop: keep, task, giver }
    }

    /// Stops it, and gives what ends once it did.
    pub(crate) fn stop(self) -> JoinHandle<()> {
        self.task
    }
}

/// Runs it until it ends for good, and says how it is then; nothing if it
/// was stopped.
async fn run(
    host: &Host,
    plugin: &Plugin,
    work: &mut Work,
    log: &Log,
    stop: &mut oneshot::Receiver<()>,
    says: &(impl Fn(Says) + Send + Sync),
) -> Option<PluginState> {
    let tell = |state| says(Says::Is(state));
    let failed = |message: String| {
        log.note(&message);
        Some(PluginState::Failed { message })
    };
    let Plugin { manifest, .. } = plugin;
    let start = {
        let prepared = prepare(host, plugin, log, &tell);
        tokio::select! {
            prepared = prepared => match prepared {
                Ok(start) => start,
                Err(err) => return failed(err.to_string()),
            },
            _ = &mut *stop => return None,
        }
    };
    let mut crashes = 0;
    loop {
        if manifest.starts == Starts::WhenUsed {
            tell(PluginState::Waiting);
            tokio::select! {
                () = work.wait() => {}
                _ = &mut *stop => return None,
            }
        }
        tell(PluginState::Starting);
        let began = Instant::now();
        let ready = || {
            log.note(&format!("{} {} runs", manifest.about.name, manifest.about.version));
            tell(PluginState::Running);
        };
        let end = run_once(host, plugin, (&start, work), log, stop, ready).await;
        let why = match end {
            Ok(End::Stopped) => return None,
            Ok(End::Rested) => {
                log.note("It rests until it is used");
                continue;
            }
            Ok(End::Done) => {
                log.note("It ended");
                if manifest.starts == Starts::Always {
                    return Some(PluginState::Ended);
                }
                let why = "It ended before it was done";
                work.refuse(why);
                work.ended();
                says(Says::Ended(why.to_owned()));
                continue;
            }
            // It starts again when it is used again: whoever used it now
            // hears why nothing came of it.
            Ok(End::Crashed(why)) if manifest.starts == Starts::WhenUsed => {
                log.note(&why);
                work.refuse(&why);
                work.ended();
                says(Says::Ended(why));
                continue;
            }
            Ok(End::Crashed(why)) => why,
            // It could not even start, and would not the next time.
            Err(err) => return failed(err.to_string()),
        };
        crashes = if began.elapsed() < STEADY { crashes + 1 } else { 1 };
        if crashes == MOST_CRASHES {
            return failed(format!("{why}, {MOST_CRASHES} times in a row"));
        }
        let pause = PAUSE * 2u32.pow(crashes - 1);
        log.note(&format!("{why}. It starts again in {} s", pause.as_secs()));
        if program::stopped_within(pause, stop).await {
            return None;
        }
    }
}

async fn run_once(
    host: &Host,
    plugin: &Plugin,
    (start, work): (&Start, &mut Work),
    log: &Log,
    stop: &mut oneshot::Receiver<()>,
    ready: impl FnOnce(),
) -> io::Result<End> {
    let mut started = sandbox::start(start).await?;
    let proxy = started.proxy.take().map(|listener| serve_proxy(listener, &plugin.access, log));
    let _proxy = proxy.transpose()?;
    let (engine, screens) = (host.engine.clone(), Arc::clone(&host.screens));
    let rights = Rights::of(&plugin.access.rights);
    let id = plugin.manifest.id.clone();
    let who = OfPlugin { id, projects_but: Arc::clone(&host.hidden) };
    let client = WireClient::plugin(engine, screens, who, rights, meta::VERSION);
    program::run(started, client, (work, plugin.manifest.starts), log, stop, ready).await
}

/// A task that ends with what holds this.
struct Ends(JoinHandle<()>);

impl Drop for Ends {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn serve_proxy(
    listener: std::net::TcpListener,
    access: &PluginAccess,
    log: &Log,
) -> io::Result<Ends> {
    listener.set_nonblocking(true)?;
    let listener = tokio::net::TcpListener::from_std(listener)?;
    // Read from the manifest, which was found right.
    let hosts = access.net.iter().filter_map(|host| host.parse().ok()).collect();
    Ok(Ends(tokio::spawn(proxy::serve(listener, hosts, log.clone()))))
}

/// Has all there that `plugin` needs to run.
async fn prepare(
    host: &Host,
    plugin: &Plugin,
    log: &Log,
    tell: &(impl Fn(PluginState) + Send + Sync),
) -> io::Result<Start> {
    let Plugin { manifest, folder, access, projects, .. } = plugin;
    let data = host.folders.data_of(&manifest.id);
    std::fs::create_dir_all(&data)?;
    let mut start = Start {
        program: PathBuf::new(),
        args: Vec::new(),
        env: env(manifest, &data),
        folder: folder.clone(),
        writes_folder: false,
        data,
        needs: Vec::new(),
        access: access.clone(),
        hidden: Arc::clone(&host.hidden),
        helper: host.helper.clone(),
    };
    start.access.read.extend(projects.iter().cloned());
    match &manifest.program {
        Program::Command(command) => {
            let (program, args) = command.split_first().ok_or(io::ErrorKind::InvalidInput)?;
            let program = Path::new(program);
            // One in its folder, such as `./tool`, and not one of the
            // computer.
            let own = program.is_relative() && program.components().count() > 1;
            start.program = if own { folder.join(program) } else { program.to_owned() };
            start.args = args.iter().map(OsString::from).collect();
        }
        Program::Script(script) => {
            let tools = host.folders.tools();
            let one_at_a_time = host.fetching.lock().await;
            if !fetch::has_bun(&tools) {
                tell(PluginState::Preparing);
                log.note("Fetching Bun, which runs plugins");
            }
            let bun = blocking(move || fetch::bun(&tools)).await?;
            let sdk = sdk::write(&host.folders)?;
            drop(one_at_a_time);
            if !plugin.is_copy {
                sdk::set_up_editor(&host.folders, folder)?;
            }
            start.needs = vec![bun.clone(), sdk.clone()];
            start.program = bun;
            // Libraries are there already or not used: none is fetched by
            // the way.
            start.args = ["run".into(), "--no-install".into(), script.into()].into();
            start.env.push(("NODE_PATH".into(), sdk.into()));
            start.env.push(("BUN_RUNTIME_TRANSPILER_CACHE_PATH".into(), "0".into()));
            start.env.push(("DO_NOT_TRACK".into(), "1".into()));
            if libraries_missing(folder) {
                tell(PluginState::Preparing);
                log.note("Fetching its libraries");
                install_libraries(&start, plugin.is_copy, log).await?;
            }
        }
    }
    Ok(start)
}

/// What every plugin finds in its environment; in the sandbox nothing else.
fn env(manifest: &Manifest, data: &Path) -> Vec<(String, OsString)> {
    let mut env = vec![
        (meta::env_var("PLUGIN"), (&manifest.id.0).into()),
        (meta::env_var("PLUGIN_VERSION"), (&manifest.about.version).into()),
        (meta::env_var("PLUGIN_DATA"), data.into()),
        ("HOME".to_owned(), data.into()),
        ("LANG".to_owned(), "C.UTF-8".into()),
    ];
    // Times are told as the user has them.
    env.extend(std::env::var_os("TZ").map(|zone| ("TZ".to_owned(), zone)));
    let path = if cfg!(target_os = "macos") {
        "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
    } else {
        "/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
    };
    env.push(("PATH".to_owned(), path.into()));
    env
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    tokio::task::spawn_blocking(work).await.map_err(io::Error::other)?
}

/// Whether the plugin names libraries that are not there, or others since.
fn libraries_missing(folder: &Path) -> bool {
    let Ok(package) = std::fs::read(folder.join("package.json")) else { return false };
    let named = serde_json::from_slice::<serde_json::Value>(&package).is_ok_and(|package| {
        let some = |kind| package[kind].as_object().is_some_and(|libraries| !libraries.is_empty());
        some("dependencies") || some("devDependencies")
    });
    let changed = |file: &str| folder.join(file).metadata().and_then(|file| file.modified()).ok();
    named && changed("node_modules").is_none_or(|there| changed("package.json") > Some(there))
}

/// Fetches the libraries `start`'s plugin names, without running scripts of
/// theirs, and with nothing in reach but npm's registry and its folder. In
/// a copy, those its author had, if they are written down.
async fn install_libraries(start: &Start, is_copy: bool, log: &Log) -> io::Result<()> {
    let mut install = start.clone();
    let registry = "registry.npmjs.org".to_owned();
    install.access.net = vec![registry];
    install.access.rights.clear();
    install.args = ["install", "--ignore-scripts"].map(OsString::from).into();
    if is_copy && start.folder.join("bun.lock").exists() {
        install.args.push("--frozen-lockfile".into());
    }
    install.writes_folder = true;
    let mut started = sandbox::start(&install).await?;
    let proxy = started.proxy.take().map(|listener| serve_proxy(listener, &install.access, log));
    let _proxy = proxy.transpose()?;
    let output = started.child.wait_with_output();
    let mut stderr = started.stderr;
    let said = blocking(move || {
        let mut said = String::new();
        io::Read::read_to_string(&mut stderr, &mut said)?;
        Ok(said)
    });
    let (output, said) = tokio::try_join!(output, said)?;
    log.note(said.trim());
    if !output.status.success() {
        return Err(io::Error::other("Its libraries could not be fetched: see its log"));
    }
    // The folder's time says when: untouched where nothing was to be done.
    std::fs::File::open(start.folder.join("node_modules"))
        .and_then(|folder| folder.set_modified(std::time::SystemTime::now()))
}
