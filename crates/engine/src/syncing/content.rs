//! What a version holds, apart from where it is kept: a session's files
//! as the format takes them, and what a version tells of itself. Kept
//! apart from floon's local copy, so that a version can travel another
//! way too, as Hand off will send one over a share's link.

use model::AgentKind;
use sync::Version;

use super::{error::SyncError, me::Me, project::Code, record::Synced};
use crate::agents::{RelPath, SavedFile, Snapshot};

/// What a sync tells of a session besides its files.
#[derive(Debug, Clone, Default)]
pub(crate) struct About {
    pub title: Option<String>,
    pub code: Code,
    /// When, in seconds since 1970.
    pub at: u64,
}

/// The files of `snapshot`, as the format takes them.
pub(crate) fn files(snapshot: Snapshot) -> Vec<sync::File> {
    snapshot.files.into_iter().map(sync::File::from).collect()
}

/// The session `id` of `agent`, from the files of a version.
pub(crate) fn snapshot(
    agent: AgentKind,
    id: &str,
    files: Vec<sync::File>,
) -> Result<Snapshot, SyncError> {
    let files = files.into_iter().map(SavedFile::try_from).collect::<Result<_, _>>()?;
    Ok(Snapshot { agent, id: id.to_owned(), files })
}

/// What the next sync of `synced`, its `turns`th, tells of itself.
pub(crate) fn version(synced: &Synced, me: &Me, about: &About, turns: u32) -> Version {
    Version {
        format: sync::FORMAT,
        id: synced.version.clone(),
        session: synced.session.clone(),
        person: me.person.clone(),
        computer: me.computer.clone(),
        computer_name: me.computer_name.clone(),
        from: synced.from.clone(),
        agent: synced.agent.id().to_owned(),
        agent_session: synced.agent_session.clone(),
        title: about.title.clone(),
        branch: about.code.branch.clone(),
        commit: about.code.commit.clone(),
        pushed: about.code.pushed,
        turns,
        at: about.at,
    }
}

/// The agent of `version`, if floon knows it.
pub(crate) fn agent(version: &Version) -> Result<AgentKind, SyncError> {
    AgentKind::from_id(&version.agent).ok_or_else(|| SyncError::UnknownAgent(version.agent.clone()))
}

impl From<SavedFile> for sync::File {
    fn from(file: SavedFile) -> Self {
        Self { path: file.path.as_str().to_owned(), bytes: file.bytes }
    }
}

/// A file named in a version, which came from another computer: only a
/// plain relative path is let through.
impl TryFrom<sync::File> for SavedFile {
    type Error = SyncError;

    fn try_from(file: sync::File) -> Result<Self, SyncError> {
        let path = RelPath::new(&file.path).ok_or(SyncError::OddName)?;
        Ok(Self { path, bytes: file.bytes })
    }
}
