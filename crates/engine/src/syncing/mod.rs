//! Session sync, the engine's part: after each turn an agent finished,
//! its session is saved in floon's local copy of the project's remote,
//! and pushed in batches; versions are listed, and continued here. See
//! `docs/sync.md`.
//!
//! All of it runs on one background worker, a job at a time, so syncing
//! never holds up typing or the agent; the engine only decides when.

mod project;
mod record;
mod work;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod work_tests;

use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use model::AgentKind;
use tokio::sync::mpsc::UnboundedReceiver;

pub(crate) use self::work::Listed;
use self::{
    record::{Records, Synced},
    work::{About, Agents, Me, Outcome, Sessions},
};
use crate::{
    background::{Done, Worker},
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

/// What the worker keeps between jobs: who syncs, once read.
pub(crate) type Kept = Option<Me>;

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
    Save {
        agent: AgentKind,
        agent_session: String,
        folder: PathBuf,
        title: Option<String>,
    },
    Push {
        remote: String,
    },
    List {
        remote: String,
    },
    /// Lists the versions of the remote of the checkout in `folder`.
    ListFolder {
        folder: PathBuf,
    },
    Take {
        listed: Box<Listed>,
        folder: PathBuf,
        remote: String,
    },
}

/// A finished job: what it did, and the records as they are now.
pub(crate) struct Finished {
    report: Result<Report, String>,
    records: Vec<Synced>,
}

#[derive(Debug)]
enum Report {
    Changed,
    Saved {
        remote: String,
    },
    Pushed {
        remote: String,
        outcomes: Vec<Outcome>,
    },
    Listed {
        remote: String,
        listed: Vec<Listed>,
    },
    Taken {
        remote: String,
    },
    /// A push that failed; tried again later.
    NotPushed {
        remote: String,
        why: String,
    },
}

/// When a remote's syncs go out.
#[derive(Debug, Default, Clone, Copy)]
struct Plan {
    /// Syncs saved and not pushed yet.
    waiting: bool,
    /// They go at once: a pane closed, or the user asked.
    urgent: bool,
    last_save: Option<Instant>,
    last_push: Option<Instant>,
}

impl Plan {
    fn due(&self, now: Instant) -> bool {
        let since = |at: Option<Instant>, wait| at.is_none_or(|at| now >= at + wait);
        self.waiting
            && (self.urgent || since(self.last_save, IDLE_FOR) || since(self.last_push, PUSH_EVERY))
    }
}

/// The engine's syncing: what to do when, and the worker that does it.
pub(crate) struct Syncer {
    options: Option<Arc<SyncOptions>>,
    sessions: Arc<dyn Sessions>,
    worker: Worker<Kept, Finished>,
    jobs: VecDeque<Job>,
    /// What this computer syncs, as last read.
    synced: Vec<Synced>,
    plans: HashMap<String, Plan>,
    /// Each remote's versions, as last listed.
    listed: HashMap<String, Vec<Listed>>,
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
        let (worker, finished) = Worker::new("sync", None);
        let loaded = options
            .as_ref()
            .and_then(|options| records(options).load().inspect_err(warn).ok())
            .unwrap_or_default();
        let syncer = Self {
            options: options.map(Arc::new),
            sessions,
            worker,
            jobs: VecDeque::new(),
            synced: loaded,
            plans: HashMap::new(),
            listed: HashMap::new(),
            last_list: None,
        };
        (syncer, finished)
    }

    /// Starts or stops syncing the session `agent_session` of `agent`,
    /// which runs in `folder`.
    #[cfg_attr(not(test), expect(dead_code, reason = "the pane menu turns it on, in step 6"))]
    pub(crate) fn set(&mut self, agent: AgentKind, agent_session: &str, folder: PathBuf, on: bool) {
        let agent_session = agent_session.to_owned();
        self.push_job(if on {
            Job::On { agent, agent_session, folder }
        } else {
            Job::Off { agent, agent_session }
        });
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
            self.push_job(Job::Save { agent, agent_session, folder, title });
        }
    }

    /// A pane with `agent_session` closed: its syncs go at once.
    pub(crate) fn closed(&mut self, agent: AgentKind, agent_session: &str) {
        if let Some(remote) = self.syncs(agent, agent_session).map(|synced| synced.remote.clone()) {
            self.plans.entry(remote).or_default().urgent = true;
        }
    }

    /// Lists the versions of the project in `folder`, e.g. as it opens.
    #[cfg_attr(not(test), expect(dead_code, reason = "opening Synced lists them, in step 6"))]
    pub(crate) fn list(&mut self, folder: PathBuf) {
        self.push_job(Job::ListFolder { folder });
    }

    /// Continues `listed` in `folder`.
    #[cfg_attr(not(test), expect(dead_code, reason = "the Continue dialog uses it, in step 6"))]
    pub(crate) fn take(&mut self, listed: Listed, folder: PathBuf) {
        let Some(remote) =
            self.listed.iter().find(|(_, all)| all.contains(&listed)).map(|(remote, _)| remote)
        else {
            return;
        };
        let remote = remote.clone();
        self.push_job(Job::Take { listed: Box::new(listed), folder, remote });
    }

    /// The versions of `remote` as last listed, and which of them is
    /// newer than this computer's: synced from another computer since.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Synced in the sidebar shows them, in step 6")
    )]
    pub(crate) fn versions(&self, remote: &str) -> Vec<(&Listed, bool)> {
        let waiting = self.plans.get(remote).is_some_and(|plan| plan.waiting);
        self.listed
            .get(remote)
            .map(|listed| {
                listed
                    .iter()
                    .map(|listed| {
                        let mine = self.synced.iter().find(|synced| {
                            synced.remote == remote && synced.version == listed.version.id
                        });
                        let newer = mine.is_some_and(|mine| {
                            mine.base.as_deref() != Some(listed.commit.as_str()) && !waiting
                        });
                        (listed, newer)
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// What is due now: pushes, and listing the remotes again.
    pub(crate) fn tick(&mut self, now: Instant) {
        let due: Vec<String> = self
            .plans
            .iter()
            .filter(|(remote, plan)| plan.due(now) && !self.pushing(remote))
            .map(|(remote, _)| remote.clone())
            .collect();
        for remote in due {
            self.push_job(Job::Push { remote });
        }
        if self.last_list.is_none_or(|at| now >= at + LIST_EVERY) {
            self.last_list = Some(now);
            let mut remotes: Vec<String> =
                self.synced.iter().filter(|synced| synced.on).map(|s| s.remote.clone()).collect();
            remotes.sort();
            remotes.dedup();
            for remote in remotes {
                self.push_job(Job::List { remote });
            }
        }
        self.run_next();
    }

    /// Takes a finished job's result.
    pub(crate) fn finished(&mut self, done: Done<Kept, Finished>, now: Instant) {
        let Some(finished) = self.worker.finish(done) else {
            self.run_next();
            return;
        };
        self.synced = finished.records;
        match finished.report {
            Ok(Report::Changed) => {}
            // Continuing pushed this computer's turns first.
            Ok(Report::Taken { remote }) => {
                let plan = self.plans.entry(remote).or_default();
                (plan.waiting, plan.urgent, plan.last_push) = (false, false, Some(now));
            }
            Ok(Report::Saved { remote }) => {
                let plan = self.plans.entry(remote).or_default();
                plan.waiting = true;
                plan.last_save = Some(now);
            }
            Ok(Report::Pushed { remote, outcomes }) => {
                for outcome in &outcomes {
                    tracing::info!(?outcome, "synced");
                }
                let plan = self.plans.entry(remote).or_default();
                (plan.waiting, plan.urgent, plan.last_push) = (false, false, Some(now));
            }
            Ok(Report::NotPushed { remote, why }) => {
                tracing::warn!(%why, "could not push the sessions; trying again later");
                let plan = self.plans.entry(remote).or_default();
                (plan.urgent, plan.last_push) = (false, Some(now));
            }
            Ok(Report::Listed { remote, listed }) => {
                self.listed.insert(remote, listed);
            }
            Err(err) => tracing::warn!(%err, "a sync failed"),
        }
        self.run_next();
    }

    /// floon quits: what is saved and not pushed goes now, waited for a
    /// while.
    pub(crate) async fn quit(&mut self, finished: &mut UnboundedReceiver<Done<Kept, Finished>>) {
        let waiting: Vec<String> = self
            .plans
            .iter()
            .filter(|(_, plan)| plan.waiting)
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

    fn pushing(&self, remote: &str) -> bool {
        self.jobs.iter().any(|job| matches!(job, Job::Push { remote: r } if r == remote))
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
        let sessions = Arc::clone(&self.sessions);
        self.worker.start(move |kept| {
            let records = records(&options);
            let report = run(&options, kept, sessions.as_ref(), &records, job);
            let records = records.load().inspect_err(warn).unwrap_or_default();
            Finished { report, records }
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
        Job::Save { agent, agent_session, folder, title } => {
            let synced = records
                .load()
                .map_err(|err| err.to_string())?
                .into_iter()
                .find(|synced| synced.is(agent, &agent_session) && synced.on)
                .ok_or("not synced")?;
            let me = me(options, kept)?;
            let copy = copy(options, &synced.remote)?;
            let about = About { title, code: project::code(&folder), at: now() };
            let saved = work::save(&copy, me, sessions, records, &synced, &about)?;
            tracing::debug!(turns = saved.turns, bytes = saved.new_bytes, "turn saved for sync");
            Ok(Report::Saved { remote: synced.remote })
        }
        Job::Push { remote } => {
            let me = me(options, kept)?;
            let copy = copy(options, &remote)?;
            Ok(match work::push(&copy, me, records) {
                Ok(outcomes) => Report::Pushed { remote, outcomes },
                Err(why) => Report::NotPushed { remote, why },
            })
        }
        Job::List { remote } => {
            let me = me(options, kept)?;
            let listed = work::list(&copy(options, &remote)?, me)?;
            Ok(Report::Listed { remote, listed })
        }
        Job::ListFolder { folder } => {
            let remote = project::remote_url(&folder)
                .ok_or("This project has no remote to sync its sessions to.")?;
            let me = me(options, kept)?;
            let listed = work::list(&copy(options, &remote)?, me)?;
            Ok(Report::Listed { remote, listed })
        }
        Job::Take { listed, folder, remote } => {
            let me = me(options, kept)?;
            let copy = copy(options, &remote)?;
            // This computer's turns go first: kept, in a version of their
            // own if the remote's went on too.
            work::push(&copy, me, records)?;
            work::take(&copy, me, sessions, records, &listed, &folder, &remote)?;
            Ok(Report::Taken { remote })
        }
    }
}

/// Who syncs here, read once.
fn me<'a>(options: &SyncOptions, kept: &'a mut Kept) -> Result<&'a Me, String> {
    if kept.is_none() {
        let identity = store::load_or_create_sync_identity(&options.identity)
            .map_err(|err| format!("Could not read the sync key: {err}"))?;
        let computer = store::load_or_create_computer_id(&options.folder.join("computer"))
            .map_err(|err| format!("Could not read this computer's id: {err}"))?;
        *kept = Some(Me::new(&identity, computer, options.computer_name.clone()));
    }
    Ok(kept.as_ref().expect("just read"))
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
