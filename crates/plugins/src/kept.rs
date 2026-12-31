//! The user's plugins as floon keeps them: where each is, whether it is on,
//! and what the user allowed it.

use std::{io, path::Path};

use protocol::{PluginAccess, PluginId, PluginSource};
use serde::{Deserialize, Serialize};

/// A plugin the user added.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Kept {
    pub(crate) id: PluginId,
    pub(crate) source: PluginSource,
    /// The commit floon's copy is of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) commit: Option<String>,
    pub(crate) enabled: bool,
    /// Nothing runs before the user allowed it.
    pub(crate) allowed: Option<PluginAccess>,
}

/// All that is kept of them.
#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct List {
    pub(crate) plugins: Vec<Kept>,
    /// Whether the user's agents are told of them, where the user chose it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) agents: Option<bool>,
}

/// What is kept at `path`; nothing where there is no such file.
pub(crate) fn load(path: &Path) -> io::Result<List> {
    match std::fs::read(path) {
        Ok(json) => Ok(serde_json::from_slice(&json)?),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(List::default()),
        Err(err) => Err(err),
    }
}

pub(crate) fn save(path: &Path, list: &List) -> io::Result<()> {
    store::write_atomic(path, &serde_json::to_vec_pretty(list)?)
}

#[test]
fn what_is_kept_is_read_again() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("plugins.json");
    assert_eq!(load(&path).unwrap(), List::default());
    let kept = Kept {
        id: PluginId("one".into()),
        source: PluginSource::Folder("/tmp/one".into()),
        commit: None,
        enabled: true,
        allowed: Some(PluginAccess { net: vec!["x.com".into()], ..PluginAccess::default() }),
    };
    let list = List { plugins: vec![kept], agents: Some(true) };
    save(&path, &list).unwrap();
    assert_eq!(load(&path).unwrap(), list);
    // As it was before agents could be told.
    std::fs::write(&path, r#"{"plugins": []}"#).unwrap();
    assert_eq!(load(&path).unwrap(), List::default());
    std::fs::write(&path, "nonsense").unwrap();
    assert!(load(&path).is_err());
}
