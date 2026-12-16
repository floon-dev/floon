//! The work of syncing, each step blocking, for a background worker:
//! saving a turn in floon's local copy, pushing, listing versions, and
//! continuing one. The agents are reached through [`Sessions`], so that
//! all of it is tested without them.

use std::{
    collections::{HashMap, HashSet},
    io,
    path::Path,
};

use model::AgentKind;
use sync::{Point, Sealing, Version};

use super::{
    project::Code,
    record::{Records, Synced, reference},
};
use crate::{
    agents::{self, RelPath, SavedFile, Snapshot},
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

/// Who syncs here: the person, their key, and this computer.
#[derive(Debug, Clone)]
pub(crate) struct Me {
    pub person: String,
    pub sealing: Sealing,
    pub computer: String,
    pub computer_name: String,
}

impl Me {
    pub(crate) fn new(identity: &sync::Identity, computer: String, computer_name: String) -> Self {
        Self {
            person: identity.person.clone(),
            sealing: Sealing::private(&identity.key),
            computer,
            computer_name,
        }
    }
}

/// What a sync tells of a session besides its files.
#[derive(Debug, Clone, Default)]
pub(crate) struct About {
    pub title: Option<String>,
    pub code: Code,
    /// When, in seconds since 1970.
    pub at: u64,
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
) -> Result<Saved, String> {
    let snapshot = sessions
        .export(synced.agent, &synced.agent_session)
        .map_err(|err| format!("Could not read the session: {err}"))?;
    let files: Vec<sync::File> = snapshot
        .files
        .into_iter()
        .map(|file| sync::File { path: file.path.as_str().to_owned(), bytes: file.bytes })
        .collect();
    let reference = synced.reference(&me.person);
    let parent = copy.tip(&reference);
    let turns = synced.turns + 1;
    let version = Version {
        format: sync::FORMAT,
        id: synced.version.clone(),
        session: synced.session.clone(),
        person: me.person.clone(),
        computer: me.computer.clone(),
        computer_name: me.computer_name.clone(),
        from: synced.from.clone(),
        agent: agent_name(synced.agent),
        agent_session: synced.agent_session.clone(),
        title: about.title.clone(),
        branch: about.code.branch.clone(),
        commit: about.code.commit.clone(),
        pushed: about.code.pushed,
        turns,
        at: about.at,
    };
    let (commit, new_bytes) =
        commit_version(copy, me, &reference, parent.as_deref(), &files, &version)?;
    copy.queue(&reference)?;
    records
        .update(|sessions| {
            if let Some(kept) = find(sessions, synced) {
                kept.turns = turns;
                kept.problem = None;
                kept.code_not_pushed = about.code.commit.is_some() && !about.code.pushed;
            }
        })
        .map_err(|err| format!("Could not keep what was synced: {err}"))?;
    Ok(Saved { commit, turns, new_bytes })
}

/// Commits `files` as `version` on `reference`, after `parent`; the
/// commit, and the bytes of objects the copy didn't have.
fn commit_version(
    copy: &LocalCopy,
    me: &Me,
    reference: &str,
    parent: Option<&str>,
    files: &[sync::File],
    version: &Version,
) -> Result<(String, usize), String> {
    let before = match parent {
        Some(parent) => copy.files(parent)?,
        None => HashMap::new(),
    };
    let packed = sync::pack(files, &me.sealing, reference, |path| before.contains_key(path));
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
    let message = version.seal(&me.sealing, reference);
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
pub(crate) fn push(copy: &LocalCopy, me: &Me, records: &Records) -> Result<Vec<Outcome>, String> {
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
) -> Result<Option<String>, String> {
    copy.fetch(&[reference])?;
    let remote = copy.fetched(reference).ok_or("the remote has no such version")?;
    let Some(here) = copy.tip(reference) else { return Ok(None) };
    if copy.is_ancestor(&here, &remote) {
        // Pushed meanwhile, by another floon of this computer.
        copy.take_fetched(reference)?;
        copy.unqueue(reference)?;
        update(records, me, reference, |synced| synced.base = Some(remote.clone()))?;
        return Ok(None);
    }
    let base = copy.common(&here, &remote);
    let mine = Version::open(&copy.message(&here)?, &me.sealing, reference)
        .map_err(|err| err.to_string())?;
    let from = match &base {
        Some(base) => {
            let at = Version::open(&copy.message(base)?, &me.sealing, reference)
                .map_err(|err| err.to_string())?;
            Some(Point { version: mine.id.clone(), turn: at.turns })
        }
        None => None,
    };
    let files = restore(copy, me, reference, &here)?;
    let id = sync::new_id();
    let split = reference_of(&mine, me, &id);
    let version = Version { id: id.clone(), from: from.clone(), ..mine };
    commit_version(copy, me, &split, base.as_deref(), &files, &version)?;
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

/// The ref of version `id` of the session of `version`.
fn reference_of(version: &Version, me: &Me, id: &str) -> String {
    reference(&me.person, &version.session, id)
}

/// A version of this computer's person on the remote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listed {
    pub reference: String,
    pub commit: String,
    pub version: Version,
}

/// This person's versions on the remote: their latest commits fetched,
/// no content. Those not sealed with this person's key are left out.
pub(crate) fn list(copy: &LocalCopy, me: &Me) -> Result<Vec<Listed>, String> {
    let refs = copy.list(&format!("refs/floon/me/{}", me.person))?;
    let stale: Vec<&str> = refs
        .iter()
        .filter(|found| copy.fetched(&found.name).as_deref() != Some(found.commit.as_str()))
        .map(|found| found.name.as_str())
        .collect();
    copy.fetch(&stale)?;
    let mut listed = Vec::with_capacity(refs.len());
    for found in refs {
        let message = copy.message(&found.commit)?;
        match Version::open(&message, &me.sealing, &found.name) {
            Ok(version) if reference_of(&version, me, &version.id) == found.name => {
                listed.push(Listed { reference: found.name, commit: found.commit, version });
            }
            Ok(_) => tracing::debug!(reference = %found.name, "a version under another name"),
            Err(err) => tracing::debug!(reference = %found.name, %err, "a version not opened"),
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
) -> Result<Synced, String> {
    let reference = listed.reference.as_str();
    if copy.fetched(reference).as_deref() != Some(listed.commit.as_str()) {
        copy.fetch(&[reference])?;
    }
    if copy.fetched(reference).as_deref() != Some(listed.commit.as_str()) {
        return Err("The session went on meanwhile: list it again.".into());
    }
    if let Some(here) = copy.tip(reference)
        && !copy.is_ancestor(&here, &listed.commit)
    {
        return Err("This computer's turns of this session aren't synced yet.".into());
    }
    let agent = agent_kind(&listed.version.agent)
        .ok_or_else(|| format!("An agent floon doesn't know: {}", listed.version.agent))?;
    let files = restore(copy, me, reference, &listed.commit)?;
    let mut saved = Vec::with_capacity(files.len());
    for file in files {
        let path = RelPath::new(&file.path).ok_or("A file of the session under an odd name.")?;
        saved.push(SavedFile { path, bytes: file.bytes });
    }
    let snapshot = Snapshot { agent, id: listed.version.agent_session.clone(), files: saved };
    sessions
        .import(&snapshot, folder)
        .map_err(|err| format!("Could not restore the session: {err}"))?;
    copy.take_fetched(reference)?;
    let version = &listed.version;
    let synced = Synced {
        agent,
        agent_session: version.agent_session.clone(),
        session: version.session.clone(),
        version: version.id.clone(),
        from: version.from.clone(),
        remote: remote.to_owned(),
        base: Some(listed.commit.clone()),
        turns: version.turns,
        on: true,
        problem: None,
        code_not_pushed: !version.pushed,
    };
    records
        .update(|sessions| {
            sessions.retain(|kept| !kept.is(agent, &synced.agent_session));
            sessions.push(synced.clone());
        })
        .map_err(|err| format!("Could not keep what was synced: {err}"))?;
    Ok(synced)
}

/// The files of the sync `commit` of `reference`; what this copy
/// doesn't have is downloaded first, in one request.
fn restore(
    copy: &LocalCopy,
    me: &Me,
    reference: &str,
    commit: &str,
) -> Result<Vec<sync::File>, String> {
    let tree = copy.files(commit)?;
    let oids: Vec<&str> = tree.values().map(String::as_str).collect();
    let mut blobs = copy.read(&oids)?;
    let manifest =
        tree.get(MANIFEST).and_then(|oid| blobs.remove(oid)).ok_or("The sync has no manifest.")?;
    sync::unpack(&manifest, &me.sealing, reference, |path| {
        tree.get(path).and_then(|oid| blobs.get(oid)).cloned()
    })
    .map_err(|err| err.to_string())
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
) -> Result<(), String> {
    records
        .update(|sessions| {
            if let Some(synced) =
                sessions.iter_mut().find(|synced| synced.reference(&me.person) == reference)
            {
                change(synced);
            }
        })
        .map_err(|err| format!("Could not keep what was synced: {err}"))
}

/// How a version names an agent: as floon's protocol does.
pub(crate) fn agent_name(agent: AgentKind) -> String {
    serde_json::to_value(agent)
        .ok()
        .and_then(|name| name.as_str().map(str::to_owned))
        .unwrap_or_default()
}

pub(crate) fn agent_kind(name: &str) -> Option<AgentKind> {
    serde_json::from_value(serde_json::Value::String(name.to_owned())).ok()
}
