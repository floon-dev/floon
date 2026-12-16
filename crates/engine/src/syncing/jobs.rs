//! What the sync worker does, a job at a time, and what it reports back.
//! When each job runs is the [`Syncer`](super::Syncer)'s to decide.

use std::{
    path::{Path, PathBuf},
    time::SystemTime,
};

use model::{AgentKind, SyncMode};

use super::{
    SyncOptions,
    content::About,
    error::SyncError,
    me::Me,
    project,
    record::{Records, Synced},
    work::{self, Listed, Outcome, Sessions},
};
use crate::git::local_copy::{LocalCopy, copy_name};

/// A continue under way, as the engine knows it: given when it is asked
/// for, and back with what became of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Ticket(pub(super) u64);

/// What became of a continue.
#[derive(Debug)]
pub(crate) enum Continued {
    /// The session is here now: it opens.
    Ready {
        ticket: Ticket,
        agent: AgentKind,
        agent_session: String,
        folder: PathBuf,
    },
    Failed {
        ticket: Ticket,
        why: SyncError,
    },
}

/// A job of the worker.
#[derive(Debug)]
pub(super) enum Job {
    /// Starts syncing a session, to the remote of the checkout in
    /// `folder`.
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
        ticket: Ticket,
    },
}

impl Job {
    /// The session it is about, if one.
    pub(super) fn session(&self) -> Option<(AgentKind, &str)> {
        match self {
            Self::On { agent, agent_session, .. }
            | Self::Off { agent, agent_session }
            | Self::Save { agent, agent_session, .. } => Some((*agent, agent_session)),
            _ => None,
        }
    }

    /// The session it saves, if it saves one.
    pub(super) fn saves(&self) -> Option<(AgentKind, &str)> {
        matches!(self, Self::Save { .. }).then(|| self.session()).flatten()
    }

    /// Whether it starts or stops syncing a session.
    pub(super) fn sets(&self) -> Option<(AgentKind, &str)> {
        matches!(self, Self::On { .. } | Self::Off { .. }).then(|| self.session()).flatten()
    }

    /// The remote it pushes to, if it pushes.
    pub(super) fn pushes(&self) -> Option<&str> {
        match self {
            Self::Push { remote } => Some(remote),
            _ => None,
        }
    }

    /// The continue it carries out, if one.
    pub(super) fn ticket(&self) -> Option<Ticket> {
        match self {
            Self::Take { ticket, .. } => Some(*ticket),
            _ => None,
        }
    }
}

/// What the worker keeps between jobs: who syncs, as read last.
#[derive(Default)]
pub(crate) struct Kept {
    me: Option<Me>,
    /// When the identity read was written: read again once it changed,
    /// as when this computer was paired.
    written: Option<SystemTime>,
}

/// A finished job: what it did, the records as they are now, and this
/// computer's id, once read.
pub(crate) struct Finished {
    pub(super) report: Result<Report, SyncError>,
    pub(super) records: Vec<Synced>,
    pub(super) computer: Option<String>,
}

#[derive(Debug)]
pub(super) enum Report {
    /// A session's sync was started or stopped.
    Set,
    /// Starting a session's sync failed: why, until it is set again.
    NotOn(SyncError),
    Saved {
        remote: String,
        urgent: bool,
    },
    /// A save failed: why, until one works.
    NotSaved(SyncError),
    Pushed {
        remote: String,
        outcomes: Vec<Outcome>,
    },
    /// A push failed; tried again later.
    NotPushed {
        remote: String,
        why: SyncError,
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
    /// A continue ended; this computer's turns pushed first to `pushed`.
    Continued(Continued, Option<String>),
}

/// Runs `job`, on the worker.
pub(super) fn run(
    options: &SyncOptions,
    kept: &mut Kept,
    sessions: &dyn Sessions,
    job: Job,
) -> Finished {
    let records = records(options);
    let report = run_job(options, kept, sessions, &records, job);
    let records = records.load().inspect_err(warn).unwrap_or_default();
    let computer = kept.me.as_ref().map(|me| me.computer.clone());
    Finished { report, records, computer }
}

fn run_job(
    options: &SyncOptions,
    kept: &mut Kept,
    sessions: &dyn Sessions,
    records: &Records,
    job: Job,
) -> Result<Report, SyncError> {
    match job {
        Job::On { agent, agent_session, folder } => {
            Ok(match turn_on(records, agent, agent_session, &folder) {
                Ok(()) => Report::Set,
                Err(why) => Report::NotOn(why),
            })
        }
        Job::Off { agent, agent_session } => {
            records
                .update(|sessions| {
                    for synced in sessions.iter_mut().filter(|s| s.is(agent, &agent_session)) {
                        synced.mode = SyncMode::Off;
                    }
                })
                .map_err(SyncError::Records)?;
            Ok(Report::Set)
        }
        Job::Save { agent, agent_session, folder, title, urgent } => {
            let saved =
                save(options, kept, sessions, records, (agent, &agent_session), &folder, title);
            Ok(match saved {
                Ok(remote) => Report::Saved { remote, urgent },
                Err(why) => Report::NotSaved(why),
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
        Job::Take { listed, folder, remote, ticket } => {
            let taken = take(options, kept, sessions, records, &listed, &folder, &remote);
            Ok(match taken {
                Ok(synced) => {
                    let (agent, agent_session) = (synced.agent, synced.agent_session);
                    let ready = Continued::Ready { ticket, agent, agent_session, folder };
                    Report::Continued(ready, Some(remote))
                }
                Err(why) => Report::Continued(Continued::Failed { ticket, why }, None),
            })
        }
    }
}

/// Starts syncing the session, to the remote of the checkout in
/// `folder`: as before if it synced before, else as a new session.
fn turn_on(
    records: &Records,
    agent: AgentKind,
    agent_session: String,
    folder: &Path,
) -> Result<(), SyncError> {
    let remote = project::remote_url(folder).ok_or(SyncError::NoRemote)?;
    records
        .update(|sessions| {
            if let Some(synced) = sessions.iter_mut().find(|s| s.is(agent, &agent_session)) {
                synced.mode = SyncMode::Private;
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
                    mode: SyncMode::Private,
                    problem: None,
                    code_not_pushed: false,
                });
            }
        })
        .map_err(SyncError::Records)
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
) -> Result<String, SyncError> {
    let synced = records
        .load()
        .map_err(SyncError::Records)?
        .into_iter()
        .find(|synced| synced.is(agent, agent_session) && synced.is_on())
        .ok_or(SyncError::NotSynced)?;
    let me = me(options, kept)?;
    let copy = copy(options, &synced.remote)?;
    // Without a title of its own, the last one stays.
    let title = title.or_else(|| work::last_title(&copy, me, &synced));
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
) -> Result<Synced, SyncError> {
    let me = me(options, kept)?;
    let copy = copy(options, remote)?;
    work::push(&copy, me, records)?;
    work::take(&copy, me, sessions, records, listed, folder, remote)
}

/// Who syncs here: read once, and again after it changed.
fn me<'a>(options: &SyncOptions, kept: &'a mut Kept) -> Result<&'a Me, SyncError> {
    let written = std::fs::metadata(&options.identity).and_then(|meta| meta.modified()).ok();
    if kept.me.is_none() || written != kept.written {
        let identity =
            store::load_or_create_sync_identity(&options.identity).map_err(SyncError::Key)?;
        let computer = store::load_or_create_computer_id(&options.folder.join("computer"))
            .map_err(SyncError::ComputerId)?;
        // Made just now, it was written now.
        kept.written = written
            .or_else(|| std::fs::metadata(&options.identity).and_then(|meta| meta.modified()).ok());
        kept.me = Some(Me::new(&identity, computer, options.computer_name.clone()));
    }
    Ok(kept.me.as_ref().expect("just read"))
}

/// The records of what this computer syncs.
pub(super) fn records(options: &SyncOptions) -> Records {
    Records::new(options.folder.join("sessions.json"))
}

fn copy(options: &SyncOptions, remote: &str) -> Result<LocalCopy, SyncError> {
    Ok(LocalCopy::open(&options.folder.join("copies").join(copy_name(remote)), remote)?)
}

fn now() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

pub(super) fn warn(err: &std::io::Error) {
    tracing::warn!(%err, "could not read what this computer syncs");
}
