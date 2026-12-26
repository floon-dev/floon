//! Session sync, the engine's part: after each turn an agent finished,
//! its session is saved in floon's local copy of the project's remote,
//! and pushed in batches; versions are listed, and continued here. See
//! `docs/design/sync.md`.
//!
//! All of it runs on one background worker, a job at a time, so syncing
//! never holds up typing or the agent. The [`Syncer`] here decides what
//! runs when; [`jobs`] is what runs, and [`work`] the steps it takes.
//! [`engine`] is the engine's side: commands, panes and interfaces.
//!
//! - [`audience`]: who can read a version; where it is kept, how sealed.
//! - [`content`]: what a version holds, apart from where it is kept.
//! - [`record`]: what this computer syncs, shared by its floons.
//! - [`state`]: what interfaces are told.

mod audience;
mod content;
mod engine;
mod error;
mod jobs;
mod me;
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
    time::{Duration, Instant},
};

use model::{AgentKind, ProjectId, SyncMode};
use protocol::SyncState;
use tokio::sync::mpsc::UnboundedReceiver;

pub(crate) use self::{
    engine::Continuing,
    error::SyncError,
    jobs::{Continued, Finished, Kept, Ticket},
};
use self::{
    jobs::{Job, Report},
    record::Synced,
    work::{Agents, Listed, Sessions},
};
use crate::background::{Done, Worker};

/// Pushes to one remote at most this often, unless its sessions are
/// idle, a pane closes, or floon quits.
const PUSH_EVERY: Duration = Duration::from_secs(120);

/// A turn's sync is pushed once no other followed for this long.
const IDLE_FOR: Duration = Duration::from_secs(60);

/// The remotes' versions are listed again this often.
const LIST_EVERY: Duration = Duration::from_secs(300);

/// A session of a project that syncs by default, which could not start
/// to sync, is tried again after this long.
const DEFAULT_AGAIN_AFTER: Duration = Duration::from_secs(300);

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

/// What the worker is at: enough of its job to tell what syncs now.
#[derive(Debug)]
struct Running {
    session: Option<(AgentKind, String)>,
    saves: bool,
    sets: bool,
    pushes: Option<String>,
    /// The continue it carries out: failed, should it never finish.
    ticket: Option<Ticket>,
}

impl Running {
    fn of(job: &Job) -> Self {
        Self {
            session: job.session().map(|(agent, session)| (agent, session.to_owned())),
            saves: job.saves().is_some(),
            sets: job.sets().is_some(),
            pushes: job.pushes().map(str::to_owned),
            ticket: job.ticket(),
        }
    }

    fn is(&self, agent: AgentKind, agent_session: &str) -> bool {
        self.session.as_ref().is_some_and(|(a, s)| *a == agent && s == agent_session)
    }
}

/// Why a session's sync failed, until it works.
#[derive(Debug)]
struct Failure {
    why: SyncError,
    at: Instant,
    /// Its sync could not even start: it has no record to tell it.
    starting: bool,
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

    fn saved(&mut self, now: Instant, urgent: bool) {
        (self.waiting, self.last_save) = (true, Some(now));
        self.urgent |= urgent;
    }

    fn pushed(&mut self, now: Instant) {
        (self.waiting, self.urgent, self.last_push, self.failing) = (false, false, Some(now), None);
    }

    fn not_pushed(&mut self, now: Instant, why: String) {
        (self.urgent, self.last_push, self.failing) = (false, Some(now), Some(why));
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
    /// Why a session's sync failed, until it works.
    failed: HashMap<(AgentKind, String), Failure>,
    /// This computer's id, once the worker read it.
    computer: Option<String>,
    last_list: Option<Instant>,
    last_ticket: u64,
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
            .and_then(|options| jobs::records(options).load().inspect_err(jobs::warn).ok())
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
            failed: HashMap::new(),
            computer: None,
            last_list: None,
            last_ticket: 0,
        };
        (syncer, finished)
    }

    /// Sets how the session `agent_session` of `agent` syncs, which runs
    /// in `folder`, titled `title`. Turned on, it syncs at once.
    pub(crate) fn set(
        &mut self,
        agent: AgentKind,
        agent_session: &str,
        folder: PathBuf,
        title: Option<String>,
        mode: SyncMode,
    ) {
        let agent_session = agent_session.to_owned();
        if mode.is_on() {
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
    /// it syncs, unless it was set on its own before, or could not start
    /// to sync a short while ago.
    pub(crate) fn sync_by_default(
        &mut self,
        agent: AgentKind,
        agent_session: &str,
        folder: &Path,
        title: Option<String>,
        now: Instant,
    ) {
        let key = (agent, agent_session.to_owned());
        let set = self.syncs(agent, agent_session).is_some()
            || self.jobs.iter().any(|job| job.sets() == Some((agent, agent_session)))
            || self
                .running
                .as_ref()
                .is_some_and(|running| running.sets && running.is(agent, agent_session));
        let failed_lately =
            self.failed.get(&key).is_some_and(|failure| now < failure.at + DEFAULT_AGAIN_AFTER);
        if !set && !failed_lately && self.options.is_some() {
            self.set(agent, agent_session, folder.to_owned(), title, SyncMode::Private);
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
        if self.syncs(agent, agent_session).is_some_and(Synced::is_on) {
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
        if self.syncs(agent, agent_session).is_some_and(Synced::is_on) {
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

    /// Continues the version `version` of the project in `folder`; told
    /// in [`Syncer::finished`] with the ticket given.
    pub(crate) fn take(&mut self, version: &str, folder: PathBuf) -> Result<Ticket, SyncError> {
        let remote = self.remotes.get(&folder).ok_or(SyncError::NotListed)?;
        let listed = self
            .listed
            .get(remote)
            .and_then(|listed| listed.iter().find(|listed| listed.version.id == version))
            .ok_or(SyncError::Gone)?;
        self.last_ticket += 1;
        let ticket = Ticket(self.last_ticket);
        let job =
            Job::Take { listed: Box::new(listed.clone()), folder, remote: remote.clone(), ticket };
        self.push_job(job);
        Ok(ticket)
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
            let ticket = running.and_then(|running| running.ticket)?;
            return Some(Continued::Failed { ticket, why: SyncError::Unfinished });
        };
        self.synced = finished.records;
        if finished.computer.is_some() {
            self.computer = finished.computer;
        }
        let session = running.and_then(|running| running.session);
        let mut continued = None;
        match finished.report {
            Ok(Report::Set) => self.succeeded(session),
            Ok(Report::NotOn(why)) => {
                tracing::warn!(%why, "could not start to sync a session");
                if let Some(key) = session {
                    // What was to be saved can't be.
                    self.jobs.retain(|job| job.saves() != Some((key.0, &key.1)));
                    self.failed.insert(key, Failure { why, at: now, starting: true });
                }
            }
            Ok(Report::Saved { remote, urgent }) => {
                self.succeeded(session);
                self.plans.entry(remote).or_default().saved(now, urgent);
            }
            Ok(Report::NotSaved(why)) => {
                tracing::warn!(%why, "could not save a session for sync");
                if let Some(key) = session {
                    self.failed.insert(key, Failure { why, at: now, starting: false });
                }
            }
            Ok(Report::Pushed { remote, outcomes }) => {
                for outcome in &outcomes {
                    tracing::info!(?outcome, "synced");
                }
                self.plans.entry(remote).or_default().pushed(now);
            }
            Ok(Report::NotPushed { remote, why }) => {
                tracing::warn!(%why, "could not push the sessions; trying again later");
                self.plans.entry(remote).or_default().not_pushed(now, why.to_string());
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

    /// Whether this computer has a sync key: made by its first sync, or
    /// given when it was paired. Without one, there is nothing to list.
    pub(crate) fn has_identity(&self) -> bool {
        self.options.as_ref().is_some_and(|options| options.identity.exists())
    }

    /// A job about `session` went well: what failed of it before is over.
    fn succeeded(&mut self, session: Option<(AgentKind, String)>) {
        if let Some(key) = session {
            self.failed.remove(&key);
        }
    }

    fn syncs(&self, agent: AgentKind, agent_session: &str) -> Option<&Synced> {
        self.synced.iter().find(|synced| synced.is(agent, agent_session))
    }

    /// Whether a push to `remote` runs or waits.
    fn pushing(&self, remote: &str) -> bool {
        let running = self.running.as_ref().and_then(|running| running.pushes.as_deref());
        running == Some(remote) || self.jobs.iter().any(|job| job.pushes() == Some(remote))
    }

    /// Whether the session is being saved, or waits to be.
    fn saving(&self, agent: AgentKind, agent_session: &str) -> bool {
        self.running
            .as_ref()
            .is_some_and(|running| running.saves && running.is(agent, agent_session))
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
        self.running = Some(Running::of(&job));
        let sessions = Arc::clone(&self.sessions);
        self.worker.start(move |kept| jobs::run(&options, kept, sessions.as_ref(), job));
    }
}
