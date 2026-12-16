//! The work of syncing, each step blocking, for a background worker:
//! saving a turn in floon's local copy, pushing, listing versions, and
//! continuing one. What a version holds is [`content`]'s; where it is
//! kept and how it is sealed, its [`Audience`]'s. The agents are reached
//! through [`Sessions`], so that all of it is tested without them.

use std::{
    collections::{HashMap, HashSet},
    io,
    path::Path,
};

use model::{AgentKind, SyncMode};
use sync::{Point, Version};

use super::{
    audience::Audience,
    content::{self, About},
    error::SyncError,
    me::Me,
    record::{Records, Synced},
};
use crate::{
    agents::{self, Snapshot},
    git::local_copy::{LocalCopy, NewCommit, Pushed},
};

/// The manifest's path in a sync's tree.
const MANIFEST: &str = "manifest";

/// The agents' sessions, as files.
pub(crate) trait Sessions: Send + Sync {
    fn export(&self, agent: AgentKind, id: &str) -> io::Result<Snapshot>;
    fn import(&self, snapshot: &Snapshot, folder: &Path) -> io::Result<()>;
}

/// The agents installed here.
pub(crate) struct Agents;

impl Sessions for Agents {
    fn export(&self, agent: AgentKind, id: &str) -> io::Result<Snapshot> {
        // A private version comes back byte for byte: no portable copy.
        agents::export(agent, id)
    }

    fn import(&self, snapshot: &Snapshot, folder: &Path) -> io::Result<()> {
        agents::import(snapshot, folder)
    }
}

/// A turn saved in floon's local copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Saved {
    pub commit: String,
    pub turns: u32,
    /// Bytes of objects the copy didn't have.
    pub new_bytes: usize,
}

/// Saves the session `synced` as it is now, as the next commit of its
/// version, and puts the version in the push queue.
pub(crate) fn save(
    copy: &LocalCopy,
    me: &Me,
    sessions: &dyn Sessions,
    records: &Records,
    synced: &Synced,
    about: &About,
) -> Result<Saved, SyncError> {
    let snapshot =
        sessions.export(synced.agent, &synced.agent_session).map_err(SyncError::Export)?;
    let audience = me.audience(synced);
    let reference = synced.reference(audience);
    let parent = copy.tip(&reference);
    let turns = synced.turns + 1;
    let version = content::version(synced, me, about, turns);
    let files = content::files(snapshot);
    let (commit, new_bytes) =
        commit_version(copy, audience, &reference, parent.as_deref(), &files, &version)?;
    copy.queue(&reference)?;
    records
        .update(|sessions| {
            if let Some(kept) = find(sessions, synced) {
                kept.turns = turns;
                kept.problem = None;
                kept.code_not_pushed = about.code.commit.is_some() && !about.code.pushed;
            }
        })
        .map_err(SyncError::Records)?;
    Ok(Saved { commit, turns, new_bytes })
}

/// The title of the last sync of `synced`, if it had one.
pub(crate) fn last_title(copy: &LocalCopy, me: &Me, synced: &Synced) -> Option<String> {
    let audience = me.audience(synced);
    let reference = synced.reference(audience);
    let tip = copy.tip(&reference)?;
    let message = copy.message(&tip).ok()?;
    Version::open(&message, audience.sealing(), &reference).ok()?.title
}

/// Commits `files` as `version` on `reference`, after `parent`, sealed
/// for `audience`; the commit, and the bytes of objects the copy didn't
/// have.
fn commit_version(
    copy: &LocalCopy,
    audience: &Audience,
    reference: &str,
    parent: Option<&str>,
    files: &[sync::File],
    version: &Version,
) -> Result<(String, usize), SyncError> {
    let before = match parent {
        Some(parent) => copy.files(parent)?,
        None => HashMap::new(),
    };
    let sealing = audience.sealing();
    let packed = sync::pack(files, sealing, reference, |path| before.contains_key(path));
    let kept: HashSet<&str> = packed.objects.iter().map(|object| object.path.as_str()).collect();
    // The tree holds what the manifest names, nothing more.
    let remove: Vec<&str> = before
        .keys()
        .map(String::as_str)
        .filter(|path| *path != MANIFEST && !kept.contains(path))
        .collect();
    let mut put: Vec<(&str, &[u8])> = vec![(MANIFEST, &packed.manifest)];
    put.extend(
        packed
            .objects
            .iter()
            .filter_map(|object| Some((object.path.as_str(), object.bytes.as_deref()?))),
    );
    let message = version.seal(sealing, reference);
    let commit = copy.commit(&NewCommit { reference, parent, message: &message, put, remove })?;
    Ok((commit, packed.new_bytes()))
}

/// How the push of a version went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// The remote has it.
    Pushed { reference: String },
    /// It went on on another computer too: this computer's turns are
    /// kept in a new version, from where they split, pushed next.
    Split { reference: String, version: String },
    /// The remote refused it, saying why; not tried again.
    Refused { reference: String, why: String },
}

/// Pushes the versions waiting in the queue; how each went.
pub(crate) fn push(
    copy: &LocalCopy,
    me: &Me,
    records: &Records,
) -> Result<Vec<Outcome>, SyncError> {
    let mut outcomes = Vec::new();
    // A version split off is pushed in the next round.
    for _ in 0..2 {
        let mut split = false;
        for (reference, how) in copy.push_queued()? {
            match how {
                Pushed::Done => {
                    let base = copy.tip(&reference);
                    update(records, me, &reference, |synced| {
                        synced.base.clone_from(&base);
                        synced.problem = None;
                    })?;
                    outcomes.push(Outcome::Pushed { reference });
                }
                Pushed::Behind => {
                    if let Some(version) = split_off(copy, me, records, &reference)? {
                        outcomes.push(Outcome::Split { reference, version });
                        split = true;
                    }
                }
                Pushed::Refused(why) => {
                    copy.unqueue(&reference)?;
                    update(records, me, &reference, |synced| synced.problem = Some(why.clone()))?;
                    outcomes.push(Outcome::Refused { reference, why });
                }
            }
        }
        if !split {
            break;
        }
    }
    Ok(outcomes)
}

/// The remote's `reference` went on from what this computer pushed of
/// it, and so did this computer's: the remote's stays as it is, and this
/// computer's turns go on in a new version, from the last point both
/// had. The new version's id; `None` where nothing needed to split.
fn split_off(
    copy: &LocalCopy,
    me: &Me,
    records: &Records,
    reference: &str,
) -> Result<Option<String>, SyncError> {
    let audience = me.audience_of(reference).ok_or(SyncError::Gone)?;
    copy.fetch(&[reference])?;
    let remote = copy.fetched(reference).ok_or(SyncError::Gone)?;
    let Some(here) = copy.tip(reference) else { return Ok(None) };
    if copy.is_ancestor(&here, &remote) {
        // Pushed meanwhile, by another floon of this computer.
        copy.take_fetched(reference)?;
        copy.unqueue(reference)?;
        update(records, me, reference, |synced| synced.base = Some(remote.clone()))?;
        return Ok(None);
    }
    let base = copy.common(&here, &remote);
    let opened = |commit: &str| -> Result<Version, SyncError> {
        Ok(Version::open(&copy.message(commit)?, audience.sealing(), reference)?)
    };
    let mine = opened(&here)?;
    let from = match &base {
        Some(base) => Some(Point { version: mine.id.clone(), turn: opened(base)?.turns }),
        None => None,
    };
    let files = restore(copy, audience, reference, &here)?;
    let id = sync::new_id();
    let split = audience.reference(&mine.session, &id);
    let version = Version { id: id.clone(), from: from.clone(), ..mine };
    commit_version(copy, audience, &split, base.as_deref(), &files, &version)?;
    copy.queue(&split)?;
    copy.unqueue(reference)?;
    copy.drop_to_fetched(reference)?;
    update(records, me, reference, |synced| {
        synced.version.clone_from(&id);
        synced.from.clone_from(&from);
        synced.base = None;
    })?;
    tracing::info!(%reference, version = %id, "went on elsewhere too; split into a new version");
    Ok(Some(id))
}

/// A version of this computer's person on the remote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listed {
    pub reference: String,
    pub commit: String,
    pub version: Version,
}

/// This person's versions on the remote, of each of their audiences:
/// their latest commits fetched, no content. Those not sealed for the
/// audience they are kept under are left out.
pub(crate) fn list(copy: &LocalCopy, me: &Me) -> Result<Vec<Listed>, SyncError> {
    let mut listed = Vec::new();
    for audience in me.audiences() {
        let refs = copy.list(audience.prefix())?;
        let stale: Vec<&str> = refs
            .iter()
            .filter(|found| copy.fetched(&found.name).as_deref() != Some(found.commit.as_str()))
            .map(|found| found.name.as_str())
            .collect();
        copy.fetch(&stale)?;
        for found in refs {
            let message = copy.message(&found.commit)?;
            match Version::open(&message, audience.sealing(), &found.name) {
                Ok(version) if audience.reference(&version.session, &version.id) == found.name => {
                    listed.push(Listed { reference: found.name, commit: found.commit, version });
                }
                Ok(_) => tracing::debug!(reference = %found.name, "a version under another name"),
                Err(err) => tracing::debug!(reference = %found.name, %err, "a version not opened"),
            }
        }
    }
    Ok(listed)
}

/// Continues `listed` on this computer, in `folder`: downloads what is
/// missing, restores the session through its agent, and syncs it from
/// here on, with the remote's address `remote`. Refused while this
/// computer has turns of it the remote doesn't: they go first.
pub(crate) fn take(
    copy: &LocalCopy,
    me: &Me,
    sessions: &dyn Sessions,
    records: &Records,
    listed: &Listed,
    folder: &Path,
    remote: &str,
) -> Result<Synced, SyncError> {
    let reference = listed.reference.as_str();
    let audience = me.audience_of(reference).ok_or(SyncError::Gone)?;
    if copy.fetched(reference).as_deref() != Some(listed.commit.as_str()) {
        copy.fetch(&[reference])?;
    }
    if copy.fetched(reference).as_deref() != Some(listed.commit.as_str()) {
        return Err(SyncError::WentOn);
    }
    if let Some(here) = copy.tip(reference)
        && !copy.is_ancestor(&here, &listed.commit)
    {
        return Err(SyncError::NotPushedYet);
    }
    let version = &listed.version;
    let agent = content::agent(version)?;
    let files = restore(copy, audience, reference, &listed.commit)?;
    let snapshot = content::snapshot(agent, &version.agent_session, files)?;
    sessions.import(&snapshot, folder).map_err(SyncError::Import)?;
    copy.take_fetched(reference)?;
    let synced = Synced {
        agent,
        agent_session: version.agent_session.clone(),
        session: version.session.clone(),
        version: version.id.clone(),
        from: version.from.clone(),
        remote: remote.to_owned(),
        base: Some(listed.commit.clone()),
        turns: version.turns,
        mode: SyncMode::Private,
        problem: None,
        code_not_pushed: !version.pushed,
    };
    records
        .update(|sessions| {
            sessions.retain(|kept| !kept.is(agent, &synced.agent_session));
            sessions.push(synced.clone());
        })
        .map_err(SyncError::Records)?;
    Ok(synced)
}

/// The files of the sync `commit` of `reference`, sealed for `audience`;
/// what this copy doesn't have is downloaded first, in one request.
fn restore(
    copy: &LocalCopy,
    audience: &Audience,
    reference: &str,
    commit: &str,
) -> Result<Vec<sync::File>, SyncError> {
    let tree = copy.files(commit)?;
    let oids: Vec<&str> = tree.values().map(String::as_str).collect();
    let mut blobs = copy.read(&oids)?;
    let manifest =
        tree.get(MANIFEST).and_then(|oid| blobs.remove(oid)).ok_or(SyncError::NoManifest)?;
    let files = sync::unpack(&manifest, audience.sealing(), reference, |path| {
        tree.get(path).and_then(|oid| blobs.get(oid)).cloned()
    })?;
    Ok(files)
}

/// The record of `synced`, among `sessions`.
fn find<'a>(sessions: &'a mut [Synced], synced: &Synced) -> Option<&'a mut Synced> {
    sessions.iter_mut().find(|kept| kept.is(synced.agent, &synced.agent_session))
}

/// Changes the record of the version at `reference`, if this computer
/// has one.
fn update(
    records: &Records,
    me: &Me,
    reference: &str,
    change: impl FnOnce(&mut Synced),
) -> Result<(), SyncError> {
    records
        .update(|sessions| {
            let found = sessions
                .iter_mut()
                .find(|synced| synced.reference(me.audience(synced)) == reference);
            if let Some(synced) = found {
                change(synced);
            }
        })
        .map_err(SyncError::Records)
}
