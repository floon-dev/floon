//! What the syncer tells interfaces: how each session syncs, and the
//! versions of each project to continue here.

use std::path::PathBuf;

use model::{AgentKind, ProjectId, SyncMode};
use protocol::{Newer, SessionSync, SyncProgress, SyncState, SyncedVersion};

use super::{Syncer, record::Synced, work::Listed};

/// What syncs, and the versions of `projects` to continue: those not
/// open here, and of this computer's only those synced elsewhere since.
pub(super) fn build(
    syncer: &Syncer,
    projects: &[(ProjectId, PathBuf)],
    open: impl Fn(AgentKind, &str) -> bool,
) -> SyncState {
    // A session whose sync could not start has no record yet: it shows
    // as asked, with why.
    let starting = syncer
        .failed
        .iter()
        .filter(|((agent, id), failure)| failure.starting && syncer.syncs(*agent, id).is_none())
        .map(|((agent, id), failure)| SessionSync {
            agent: *agent,
            id: id.clone(),
            mode: SyncMode::Private,
            progress: SyncProgress::Synced,
            problem: Some(failure.why.to_string()),
            code_not_pushed: false,
            newer: None,
        });
    let sessions =
        syncer.synced.iter().map(|synced| session(syncer, synced)).chain(starting).collect();
    let projects = projects
        .iter()
        .filter_map(|(project, folder)| {
            let remote = syncer.remotes.get(folder)?;
            let mut versions: Vec<SyncedVersion> = syncer
                .listed
                .get(remote)?
                .iter()
                .filter_map(|listed| {
                    let agent = AgentKind::from_id(&listed.version.agent)?;
                    let version = &listed.version;
                    if open(agent, &version.agent_session) {
                        return None;
                    }
                    let mine = syncer
                        .synced
                        .iter()
                        .find(|synced| synced.remote == *remote && synced.version == version.id);
                    let newer = mine.is_some_and(|mine| newer(syncer, mine, listed));
                    if mine.is_some() && !newer {
                        return None;
                    }
                    Some(SyncedVersion {
                        version: version.id.clone(),
                        agent,
                        session: version.agent_session.clone(),
                        title: version.title.clone(),
                        computer: version.computer_name.clone(),
                        at: version.at,
                        turns: version.turns,
                        branch: version.branch.clone(),
                        commit: version.commit.clone(),
                        pushed: version.pushed,
                        newer,
                    })
                })
                .collect();
            versions.sort_by_key(|version| std::cmp::Reverse(version.at));
            (!versions.is_empty()).then_some((*project, versions))
        })
        .collect();
    SyncState {
        available: syncer.options.is_some(),
        has_key: syncer.has_identity(),
        sessions,
        projects,
    }
}

/// How the session of `record` syncs.
fn session(syncer: &Syncer, record: &Synced) -> SessionSync {
    let plan = syncer.plans.get(&record.remote);
    let running_push = syncer.running.as_ref().and_then(|running| running.pushes.as_deref());
    let progress = if syncer.saving(record.agent, &record.agent_session)
        || running_push == Some(record.remote.as_str())
    {
        SyncProgress::Syncing
    } else if plan.is_some_and(|plan| plan.waiting) {
        SyncProgress::Waiting
    } else {
        SyncProgress::Synced
    };
    let problem = syncer
        .failed
        .get(&(record.agent, record.agent_session.clone()))
        .map(|failure| failure.why.to_string())
        .or_else(|| record.problem.clone())
        .or_else(|| plan.and_then(|plan| plan.failing.clone()));
    let newer = syncer
        .listed
        .get(&record.remote)
        .and_then(|listed| listed.iter().find(|listed| listed.version.id == record.version))
        .filter(|listed| newer(syncer, record, listed))
        .map(|listed| Newer {
            computer: listed.version.computer_name.clone(),
            at: listed.version.at,
        });
    SessionSync {
        agent: record.agent,
        id: record.agent_session.clone(),
        mode: record.mode,
        progress,
        problem,
        code_not_pushed: record.code_not_pushed,
        newer,
    }
}

/// Whether `listed`, this computer's version `record` on the remote,
/// went on from another computer since this one last had it. Synced
/// last from here, it is this computer's own, listed before its push.
fn newer(syncer: &Syncer, record: &Synced, listed: &Listed) -> bool {
    let waiting = syncer.plans.get(&record.remote).is_some_and(|plan| plan.waiting);
    let from_here = syncer.computer.as_deref() == Some(listed.version.computer.as_str());
    record.base.as_deref() != Some(listed.commit.as_str()) && !waiting && !from_here
}
