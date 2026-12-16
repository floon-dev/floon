//! Session sync, the engine's part: after each turn an agent finished,
//! its session is saved in floon's local copy of the project's remote,
//! and pushed in batches; versions are listed, and continued here. See
//! `docs/sync.md`.
//!
//! All of it runs on one background worker, a job at a time, so syncing
//! never holds up typing or the agent; the engine only decides when.

mod project;
mod record;
mod state;
mod work;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod work_tests;

use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use model::{AgentKind, ProjectId};
use protocol::SyncState;
use tokio::sync::mpsc::UnboundedReceiver;

use self::{
    record::{Records, Synced},
    work::{About, Agents, Listed, Me, Outcome, Sessions},
};
use crate::{
    background::{Done, Worker},
    clients::Route,
    git::local_copy::{LocalCopy, copy_name},
};

/// Pushes to one remote at most this often, unless its sessions are
/// idle, a pane closes, or floon quits.
const PUSH_EVERY: Duration = Duration::from_secs(120);

/// A turn's sync is pushed once no other followed for this long.
const IDLE_FOR: Duration = Duration::from_secs(60);

/// The remotes' versions are listed again this often.
const LIST_EVERY: Duration = Duration::from_secs(300);

/// How long floon waits for its last pushes when it quits.
const PUSH_ON_QUIT: Duration = Duration::from_secs(15);

/// Where and as whom this computer syncs.
#[derive(Debug, Clone)]
pub struct SyncOptions {
    /// floon's sync folder in its data folder: what this computer syncs,
    /// its id, and the local copies of the remotes.
    pub folder: PathBuf,
    /// The person's identity: who syncs, and the sync key.
    pub identity: PathBuf,
    /// What this computer is called, e.g. its host name.
    pub computer_name: String,
}

/// What the worker keeps between jobs: who syncs, as read last.
#[derive(Default)]
pub(crate) struct Kept {
    me: Option<Me>,
    /// When the identity read was written: read again once it changed,
    /// as when this computer was paired.
    written: Option<SystemTime>,
}

/// Who asked to continue a version, and where its tab opens.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Continuing {
    pub route: Route,
    pub project: ProjectId,
}

/// What became of a continue the engine asked for.
#[derive(Debug)]
pub(crate) enum Continued {
    /// The session is here now: it opens.
    Ready {
        continuing: Continuing,
        agent: AgentKind,
        agent_session: String,
        folder: PathBuf,
    },
    Failed {
        continuing: Continuing,
        why: String,
    },
}

/// A job of the worker.
#[derive(Debug)]
enum Job {
    /// Starts syncing a session, to the remote of the checkout in `folder`.
    On {
        agent: AgentKind,
        agent_session: String,
        folder: PathBuf,
    },
    /// Stops syncing it after each turn; what was synced stays.
    Off {
        agent: AgentKind,
        agent_session: String,
    },
    /// Saves a session as it is now; pushed at once if `urgent`.
    Save {
        agent: AgentKind,
        agent_session: String,
        folder: PathBuf,
        title: Option<String>,
        urgent: bool,
    },
    Push {
        remote: String,
    },
    /// Lists the versions of the remote of the checkout in `folder`.
    List {
        folder: PathBuf,
    },
    Take {
        listed: Box<Listed>,
        folder: PathBuf,
        remote: String,
        continuing: Continuing,
    },
}

impl Job {
    /// The session it saves, if it saves one.
    fn saves(&self) -> Option<(AgentKind, &str)> {
        match self {
            Self::Save { agent, agent_session, .. } => Some((*agent, agent_session)),
            _ => None,
        }
    }

    /// The remote it pushes to, if it pushes.
    fn pushes(&self) -> Option<&str> {
        match self {
            Self::Push { remote } => Some(remote),
            _ => None,
        }
    }

    /// What the engine is told if it never finishes, as when it panicked.
    fn unfinished(&self) -> Option<Continued> {
        match self {
            Self::Take { continuing, .. } => Some(Continued::Failed {
                continuing: *continuing,
                why: "Could not continue the session.".into(),
            }),
            _ => None,
        }
    }
}

/// What the worker is at: enough of its job to tell what syncs now.
#[derive(Debug)]
struct Running {
    saves: Option<(AgentKind, String)>,
    pushes: Option<String>,
    unfinished: Option<Continued>,
}

/// A finished job: what it did, the records as they are now, and this
/// computer's id, once read.
pub(crate) struct Finished {
    report: Result<Report, String>,
    records: Vec<Synced>,
    computer: Option<String>,
}

#[derive(Debug)]
enum Report {
    Changed,
    Saved {
        remote: String,
        urgent: bool,
    },
    /// A save that failed: why, until one works.
    NotSaved {
        agent: AgentKind,
        agent_session: String,
        why: String,
    },
    Pushed {
        remote: String,
        outcomes: Vec<Outcome>,
    },
    /// A push that failed; tried again later.
    NotPushed {
        remote: String,
        why: String,
    },
    Listed {
        folder: PathBuf,
        remote: String,
        listed: Vec<Listed>,
    },
    /// The checkout in `folder` has no remote: nothing to list.
    NoRemote {
        folder: PathBuf,
    },
    Continued(Continued, Option<String>),
}

/// When a remote's syncs go out.
#[derive(Debug, Default, Clone)]
struct Plan {
    /// Syncs saved and not pushed yet.
    waiting: bool,
    /// They go at once: a pane closed, or the user asked.
    urgent: bool,
    last_save: Option<Instant>,
    last_push: Option<Instant>,
    /// Why the last push failed, until one works.
    failing: Option<String>,
}

impl Plan {
    fn due(&self, now: Instant) -> bool {
        let since = |at: Option<Instant>, wait| at.is_none_or(|at| now >= at + wait);
        self.waiting
            && (self.urgent || since(self.last_save, IDLE_FOR) || since(self.last_push, PUSH_EVERY))
    }

    fn pushed(&mut self, now: Instant) {
        (self.waiting, self.urgent, self.last_push, self.failing) = (false, false, Some(now), None);
    }
}

/// The engine's syncing: what to do when, and the worker that does it.
pub(crate) struct Syncer {
    options: Option<Arc<SyncOptions>>,
    sessions: Arc<dyn Sessions>,
    worker: Worker<Kept, Finished>,
    jobs: VecDeque<Job>,
    running: Option<Running>,
    /// What this computer syncs, as last read.
    synced: Vec<Synced>,
    plans: HashMap<String, Plan>,
    /// Each remote's versions, as last listed.
    listed: HashMap<String, Vec<Listed>>,
    /// The remote of each checkout listed.
    remotes: HashMap<PathBuf, String>,
    /// Why a session's last save failed, until one works.
    not_saved: HashMap<(AgentKind, String), String>,
    /// This computer's id, once the worker read it.
    computer: Option<String>,
    last_list: Option<Instant>,
}

impl Syncer {
    /// The syncer, and where its worker's jobs finish. Without `options`
    /// nothing syncs.
    pub(crate) fn new(
        options: Option<SyncOptions>,
    ) -> (Self, UnboundedReceiver<Done<Kept, Finished>>) {
        Self::with_sessions(options, Arc::new(Agents))
    }

    fn with_sessions(
        options: Option<SyncOptions>,
        sessions: Arc<dyn Sessions>,
    ) -> (Self, UnboundedReceiver<Done<Kept, Finished>>) {
        let (worker, finished) = Worker::new("sync", Kept::default());
        let loaded = options
            .as_ref()
            .and_then(|options| records(options).load().inspect_err(warn).ok())
            .unwrap_or_default();
        let syncer = Self {
            options: options.map(Arc::new),
            sessions,
            worker,
            jobs: VecDeque::new(),
            running: None,
            synced: loaded,
            plans: HashMap::new(),
            listed: HashMap::new(),
            remotes: HashMap::new(),
            not_saved: HashMap::new(),
            computer: None,
            last_list: None,
        };
        (syncer, finished)
    }

    /// Starts or stops syncing the session `agent_session` of `agent`,
    /// which runs in `folder`, titled `title`. Started, it syncs at once.
    pub(crate) fn set(
        &mut self,
        agent: AgentKind,
        agent_session: &str,
        folder: PathBuf,
        title: Option<String>,
        on: bool,
    ) {
        let agent_session = agent_session.to_owned();
        if on {
            let save = Job::Save {
                agent,
                agent_session: agent_session.clone(),
                folder: folder.clone(),
                title,
                urgent: true,
            };
            self.push_job(Job::On { agent, agent_session, folder });
            self.push_job(save);
        } else {
            self.push_job(Job::Off { agent, agent_session });
        }
    }

    /// The session `agent_session` runs in a project whose sessions sync:
    /// it syncs, unless it was set on its own before.
    pub(crate) fn sync_by_default(
        &mut self,
        agent: AgentKind,
        agent_session: &str,
        folder: &Path,
        title: Option<String>,
    ) {
        let set = self.syncs(agent, agent_session).is_some()
            || self.jobs.iter().any(|job| {
                matches!(job, Job::On { agent: a, agent_session: s, .. } | Job::Off { agent: a, agent_session: s }
                    if *a == agent && s == agent_session)
            });
        if !set && self.options.is_some() {
            self.set(agent, agent_session, folder.to_owned(), title, true);
        }
    }

    /// Syncs the session now and pushes it at once, if it syncs.
    pub(crate) fn sync_now(
        &mut self,
        agent: AgentKind,
        agent_session: &str,
        folder: PathBuf,
        title: Option<String>,
    ) {
        if self.syncs(agent, agent_session).is_some_and(|synced| synced.on) {
            let agent_session = agent_session.to_owned();
            self.push_job(Job::Save { agent, agent_session, folder, title, urgent: true });
        }
    }

    /// An agent finished a turn of `agent_session`, in `folder`: synced,
    /// if it syncs.
    pub(crate) fn turn_finished(
        &mut self,
        agent: AgentKind,
        agent_session: &str,
        folder: PathBuf,
        title: Option<String>,
    ) {
        if self.syncs(agent, agent_session).is_some_and(|synced| synced.on) {
            let agent_session = agent_session.to_owned();
            self.push_job(Job::Save { agent, agent_session, folder, title, urgent: false });
        }
    }

    /// A pane with `agent_session` closed: its syncs go at once.
    pub(crate) fn closed(&mut self, agent: AgentKind, agent_session: &str) {
        if let Some(remote) = self.syncs(agent, agent_session).map(|synced| synced.remote.clone()) {
            self.plans.entry(remote).or_default().urgent = true;
        }
    }

    /// Lists the versions of the projects in `folders` now, as when the
    /// user asks.
    pub(crate) fn list(&mut self, folders: impl IntoIterator<Item = PathBuf>) {
        if !self.has_identity() {
            return;
        }
        for folder in folders {
            let queued =
                self.jobs.iter().any(|job| matches!(job, Job::List { folder: f } if *f == folder));
            if !queued {
                self.push_job(Job::List { folder });
            }
        }
    }

    /// Continues the version `version` of the project in `folder`, for
    /// `continuing`; told in [`Syncer::finished`].
    pub(crate) fn take(
        &mut self,
        version: &str,
        folder: PathBuf,
        continuing: Continuing,
    ) -> Result<(), String> {
        let remote =
            self.remotes.get(&folder).ok_or("This project's sessions aren't listed yet.")?;
        let listed = self
            .listed
            .get(remote)
            .and_then(|listed| listed.iter().find(|listed| listed.version.id == version))
            .ok_or("This version isn't on the remote any more.")?;
        let job = Job::Take {
            listed: Box::new(listed.clone()),
            folder,
            remote: remote.clone(),
            continuing,
        };
        self.push_job(job);
        Ok(())
    }

    /// What syncs, and the versions to continue in `projects`, each with
    /// its folder; `open` says whether a session is open here.
    pub(crate) fn state(
        &self,
        projects: &[(ProjectId, PathBuf)],
        open: impl Fn(AgentKind, &str) -> bool,
    ) -> SyncState {
        state::build(self, projects, open)
    }

    /// What is due now: pushes, and listing the versions of `folders`
    /// again.
    pub(crate) fn tick(&mut self, now: Instant, folders: impl IntoIterator<Item = PathBuf>) {
        let due: Vec<String> = self
            .plans
            .iter()
            .filter(|(remote, plan)| plan.due(now) && !self.pushing(remote))
            .map(|(remote, _)| remote.clone())
            .collect();
        for remote in due {
            self.push_job(Job::Push { remote });
        }
        // Without a sync key there is nothing to list yet: listed as soon
        // as one is made or given.
        if self.last_list.is_none_or(|at| now >= at + LIST_EVERY) && self.has_identity() {
            self.last_list = Some(now);
            self.list(folders);
        }
        self.run_next();
    }

    /// Takes a finished job's result; what became of a continue, if one
    /// ended.
    pub(crate) fn finished(
        &mut self,
        done: Done<Kept, Finished>,
        now: Instant,
    ) -> Option<Continued> {
        let running = self.running.take();
        let Some(finished) = self.worker.finish(done) else {
            self.run_next();
            return running.and_then(|running| running.unfinished);
        };
        self.synced = finished.records;
        if finished.computer.is_some() {
            self.computer = finished.computer;
        }
        let mut continued = None;
        match finished.report {
            Ok(Report::Changed) => {}
            Ok(Report::Saved { remote, urgent }) => {
                if let Some((agent, agent_session)) = running.and_then(|running| running.saves) {
                    self.not_saved.remove(&(agent, agent_session));
                }
                let plan = self.plans.entry(remote).or_default();
                plan.waiting = true;
                plan.urgent |= urgent;
                plan.last_save = Some(now);
            }
            Ok(Report::NotSaved { agent, agent_session, why }) => {
                tracing::warn!(%why, "could not save a session for sync");
                self.not_saved.insert((agent, agent_session), why);
            }
            Ok(Report::Pushed { remote, outcomes }) => {
                for outcome in &outcomes {
                    tracing::info!(?outcome, "synced");
                }
                self.plans.entry(remote).or_default().pushed(now);
            }
            Ok(Report::NotPushed { remote, why }) => {
                tracing::warn!(%why, "could not push the sessions; trying again later");
                let plan = self.plans.entry(remote).or_default();
                (plan.urgent, plan.last_push, plan.failing) = (false, Some(now), Some(why));
            }
            Ok(Report::Listed { folder, remote, listed }) => {
                self.remotes.insert(folder, remote.clone());
                self.listed.insert(remote, listed);
            }
            Ok(Report::NoRemote { folder }) => {
                self.remotes.remove(&folder);
            }
            Ok(Report::Continued(outcome, pushed)) => {
                // Continuing pushed this computer's turns first.
                if let Some(remote) = pushed {
                    self.plans.entry(remote).or_default().pushed(now);
                }
                continued = Some(outcome);
            }
            Err(err) => tracing::warn!(%err, "a sync failed"),
        }
        self.run_next();
        continued
    }

    /// floon quits: what is saved and not pushed goes now, waited for a
    /// while.
    pub(crate) async fn quit(&mut self, finished: &mut UnboundedReceiver<Done<Kept, Finished>>) {
        // Only pushes: nothing else is worth the wait.
        self.jobs.retain(|job| job.pushes().is_some());
        let waiting: Vec<String> = self
            .plans
            .iter()
            .filter(|(remote, plan)| plan.waiting && !self.pushing(remote))
            .map(|(remote, _)| remote.clone())
            .collect();
        for remote in waiting {
            self.push_job(Job::Push { remote });
        }
        self.run_next();
        let settled = tokio::time::timeout(PUSH_ON_QUIT, async {
            while self.worker.busy() {
                let Some(done) = finished.recv().await else { break };
                self.finished(done, Instant::now());
            }
        });
        if settled.await.is_err() {
            tracing::warn!("floon quit before its sessions were pushed; they go next time");
        }
    }

    fn syncs(&self, agent: AgentKind, agent_session: &str) -> Option<&Synced> {
        self.synced.iter().find(|synced| synced.is(agent, agent_session))
    }

    /// Whether this computer has a sync key: made by its first sync, or
    /// given when it was paired. Without one, there is nothing to list.
    fn has_identity(&self) -> bool {
        self.options.as_ref().is_some_and(|options| options.identity.exists())
    }

    /// Whether a push to `remote` runs or waits.
    fn pushing(&self, remote: &str) -> bool {
        let running = self.running.as_ref().and_then(|running| running.pushes.as_deref());
        running == Some(remote) || self.jobs.iter().any(|job| job.pushes() == Some(remote))
    }

    /// Whether the session is being saved, or waits to be.
    fn saving(&self, agent: AgentKind, agent_session: &str) -> bool {
        let running = self.running.as_ref().and_then(|running| running.saves.as_ref());
        running.is_some_and(|(a, s)| *a == agent && s == agent_session)
            || self.jobs.iter().any(|job| job.saves() == Some((agent, agent_session)))
    }

    fn push_job(&mut self, job: Job) {
        if self.options.is_some() {
            self.jobs.push_back(job);
            self.run_next();
        }
    }

    /// Starts the next job, unless one runs.
    fn run_next(&mut self) {
        let Some(options) = self.options.clone() else { return };
        if self.worker.busy() {
            return;
        }
        let Some(job) = self.jobs.pop_front() else { return };
        self.running = Some(Running {
            saves: job.saves().map(|(agent, session)| (agent, session.to_owned())),
            pushes: job.pushes().map(str::to_owned),
            unfinished: job.unfinished(),
        });
        let sessions = Arc::clone(&self.sessions);
        self.worker.start(move |kept| {
            let records = records(&options);
            let report = run(&options, kept, sessions.as_ref(), &records, job);
            let records = records.load().inspect_err(warn).unwrap_or_default();
            let computer = kept.me.as_ref().map(|me| me.computer.clone());
            Finished { report, records, computer }
        });
    }
}

/// Runs `job`.
fn run(
    options: &SyncOptions,
    kept: &mut Kept,
    sessions: &dyn Sessions,
    records: &Records,
    job: Job,
) -> Result<Report, String> {
    match job {
        Job::On { agent, agent_session, folder } => {
            let remote = project::remote_url(&folder)
                .ok_or("This project has no remote to sync its sessions to.")?;
            records
                .update(|sessions| {
                    if let Some(synced) = sessions.iter_mut().find(|s| s.is(agent, &agent_session))
                    {
                        synced.on = true;
                    } else {
                        sessions.push(Synced {
                            agent,
                            agent_session,
                            session: sync::new_id(),
                            version: sync::new_id(),
                            from: None,
                            remote,
                            base: None,
                            turns: 0,
                            on: true,
                            problem: None,
                            code_not_pushed: false,
                        });
                    }
                })
                .map_err(|err| err.to_string())?;
            Ok(Report::Changed)
        }
        Job::Off { agent, agent_session } => {
            records
                .update(|sessions| {
                    for synced in sessions.iter_mut().filter(|s| s.is(agent, &agent_session)) {
                        synced.on = false;
                    }
                })
                .map_err(|err| err.to_string())?;
            Ok(Report::Changed)
        }
        Job::Save { agent, agent_session, folder, title, urgent } => {
            let saved =
                save(options, kept, sessions, records, (agent, &agent_session), &folder, title);
            Ok(match saved {
                Ok(remote) => Report::Saved { remote, urgent },
                Err(why) => Report::NotSaved { agent, agent_session, why },
            })
        }
        Job::Push { remote } => {
            let me = me(options, kept)?;
            let copy = copy(options, &remote)?;
            Ok(match work::push(&copy, me, records) {
                Ok(outcomes) => Report::Pushed { remote, outcomes },
                Err(why) => Report::NotPushed { remote, why },
            })
        }
        Job::List { folder } => {
            let Some(remote) = project::remote_url(&folder) else {
                return Ok(Report::NoRemote { folder });
            };
            let me = me(options, kept)?;
            let listed = work::list(&copy(options, &remote)?, me)?;
            Ok(Report::Listed { folder, remote, listed })
        }
        Job::Take { listed, folder, remote, continuing } => {
            let taken = take(options, kept, sessions, records, &listed, &folder, &remote);
            Ok(match taken {
                Ok(synced) => Report::Continued(
                    Continued::Ready {
                        continuing,
                        agent: synced.agent,
                        agent_session: synced.agent_session,
                        folder,
                    },
                    Some(remote),
                ),
                Err(why) => Report::Continued(Continued::Failed { continuing, why }, None),
            })
        }
    }
}

/// Saves a session for sync; the remote it goes to.
fn save(
    options: &SyncOptions,
    kept: &mut Kept,
    sessions: &dyn Sessions,
    records: &Records,
    (agent, agent_session): (AgentKind, &str),
    folder: &Path,
    title: Option<String>,
) -> Result<String, String> {
    let synced = records
        .load()
        .map_err(|err| err.to_string())?
        .into_iter()
        .find(|synced| synced.is(agent, agent_session) && synced.on)
        .ok_or("not synced")?;
    let me = me(options, kept)?;
    let copy = copy(options, &synced.remote)?;
    // Without a title of its own, the last one stays.
    let title = title.or_else(|| {
        let tip = copy.tip(&synced.reference(&me.person))?;
        let message = copy.message(&tip).ok()?;
        sync::Version::open(&message, &me.sealing, &synced.reference(&me.person)).ok()?.title
    });
    let about = About { title, code: project::code(folder), at: now() };
    let saved = work::save(&copy, me, sessions, records, &synced, &about)?;
    tracing::debug!(turns = saved.turns, bytes = saved.new_bytes, "turn saved for sync");
    Ok(synced.remote)
}

/// Continues `listed` in `folder`, after pushing this computer's turns:
/// kept, in a version of their own if the remote's went on too.
fn take(
    options: &SyncOptions,
    kept: &mut Kept,
    sessions: &dyn Sessions,
    records: &Records,
    listed: &Listed,
    folder: &Path,
    remote: &str,
) -> Result<Synced, String> {
    let me = me(options, kept)?;
    let copy = copy(options, remote)?;
    work::push(&copy, me, records)?;
    work::take(&copy, me, sessions, records, listed, folder, remote)
}

/// Who syncs here: read once, and again after it changed.
fn me<'a>(options: &SyncOptions, kept: &'a mut Kept) -> Result<&'a Me, String> {
    let written = std::fs::metadata(&options.identity).and_then(|meta| meta.modified()).ok();
    if kept.me.is_none() || written != kept.written {
        let identity = store::load_or_create_sync_identity(&options.identity)
            .map_err(|err| format!("Could not read the sync key: {err}"))?;
        let computer = store::load_or_create_computer_id(&options.folder.join("computer"))
            .map_err(|err| format!("Could not read this computer's id: {err}"))?;
        kept.me = Some(Me::new(&identity, computer, options.computer_name.clone()));
        kept.written = std::fs::metadata(&options.identity).and_then(|meta| meta.modified()).ok();
    }
    Ok(kept.me.as_ref().expect("just read"))
}

fn records(options: &SyncOptions) -> Records {
    Records::new(options.folder.join("sessions.json"))
}

fn copy(options: &SyncOptions, remote: &str) -> Result<LocalCopy, String> {
    LocalCopy::open(&options.folder.join("copies").join(copy_name(remote)), remote)
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

fn warn(err: &std::io::Error) {
    tracing::warn!(%err, "could not read what this computer syncs");
}
