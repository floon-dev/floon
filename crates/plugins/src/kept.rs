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

#[derive(Default, Serialize, Deserialize)]
struct List {
    plugins: Vec<Kept>,
}

/// The plugins kept at `path`; none where there is no such file.
pub(crate) fn load(path: &Path) -> io::Result<Vec<Kept>> {
    match std::fs::read(path) {
        Ok(json) => Ok(serde_json::from_slice::<List>(&json)?.plugins),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(err) => Err(err),
    }
}

pub(crate) fn save(path: &Path, plugins: Vec<Kept>) -> io::Result<()> {
    store::write_atomic(path, &serde_json::to_vec_pretty(&List { plugins })?)
}

#[test]
fn what_is_kept_is_read_again() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("plugins.json");
    assert_eq!(load(&path).unwrap(), []);
    let kept = Kept {
        id: PluginId("one".into()),
        source: PluginSource::Folder("/tmp/one".into()),
        commit: None,
        enabled: true,
        allowed: Some(PluginAccess { net: vec!["x.com".into()], ..PluginAccess::default() }),
    };
    save(&path, vec![kept.clone()]).unwrap();
    assert_eq!(load(&path).unwrap(), [kept]);
    std::fs::write(&path, "nonsense").unwrap();
    assert!(load(&path).is_err());
}
