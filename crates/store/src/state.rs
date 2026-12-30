//! The saved workspace and view (`state.json`), versioned for migrations,
//! and the lock that keeps a second instance from writing over it.

use std::{
    fs::{File, TryLockError},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use model::{View, Workspace};
use serde::{Deserialize, Serialize};

/// Format version written by this build.
const VERSION: u32 = 2;

/// How long to wait for those that look whether the state is in use. Each
/// takes microseconds.
const LOOKS: Duration = Duration::from_secs(1);

/// What is saved between runs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Saved {
    pub workspace: Workspace,
    /// The view of the one user interface that runs today.
    pub view: View,
}

#[derive(Serialize)]
struct Envelope<'a> {
    version: u32,
    workspace: &'a Workspace,
    view: &'a View,
}

#[derive(Deserialize)]
struct Header {
    version: u32,
}

#[derive(Deserialize)]
struct EnvelopeV2 {
    workspace: Workspace,
    /// Read on its own: a view this build does not understand, e.g. with a
    /// panel added by a newer one, is replaced by a fresh view instead of
    /// costing the workspace.
    #[serde(default)]
    view: serde_json::Value,
}

/// Errors while reading or writing the saved state.
#[derive(Debug, thiserror::Error)]
pub enum StateError {
    #[error("could not access {path}: {source}")]
    Io { path: PathBuf, source: std::io::Error },
    #[error("could not read {path}: {source}")]
    Format { path: PathBuf, source: serde_json::Error },
    #[error("{path} was written by a newer version (format {version})")]
    Newer { path: PathBuf, version: u32 },
    #[error("{path} has an unknown format ({version})")]
    Unknown { path: PathBuf, version: u32 },
    #[error("another instance uses {path}")]
    Locked { path: PathBuf },
}

/// Loads and saves the workspace and view.
#[derive(Debug, Clone)]
pub struct StateStore {
    path: PathBuf,
}

/// Held while an instance uses the saved state; released when dropped.
#[derive(Debug)]
pub struct StateLock {
    _file: File,
}

impl StateStore {
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Claims the saved state for this instance, so that two instances do
    /// not write over each other's changes. Fails while another holds it,
    /// but not because one just looks whether it [is in use](Self::in_use).
    pub fn lock(&self) -> Result<StateLock, StateError> {
        let path = self.lock_path();
        let io = |source| StateError::Io { path: path.clone(), source };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        let mut options = File::options();
        let file = options.create(true).truncate(false).read(true).write(true);
        let file = file.open(&path).map_err(io)?;
        let end = Instant::now() + LOOKS;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(StateLock { _file: file }),
                Err(TryLockError::WouldBlock) => {}
                Err(TryLockError::Error(source)) => return Err(io(source)),
            }
            // An instance shares it with nobody, those that look do.
            if is_held(&file).map_err(io)? || Instant::now() > end {
                return Err(StateError::Locked { path });
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Whether an instance holds the saved state. Asking keeps none from
    /// claiming it meanwhile.
    pub fn in_use(&self) -> Result<bool, StateError> {
        let path = self.lock_path();
        match File::open(&path) {
            Ok(file) => is_held(&file).map_err(|source| StateError::Io { path, source }),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(source) => Err(StateError::Io { path, source }),
        }
    }

    fn lock_path(&self) -> PathBuf {
        self.path.with_extension("lock")
    }

    /// The saved state, or `None` if nothing was saved yet. It is repaired
    /// where a hand edit or a faulty version broke the model's rules.
    pub fn load(&self) -> Result<Option<Saved>, StateError> {
        // Bytes: a file that is not UTF-8 is a broken file, not an I/O error.
        let text = match std::fs::read(&self.path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(source) => return Err(StateError::Io { path: self.path.clone(), source }),
        };
        let format = |source| StateError::Format { path: self.path.clone(), source };
        let header: Header = serde_json::from_slice(&text).map_err(format)?;
        let mut saved = match header.version {
            1 => {
                // Saved in the new format from now on: the old file stays
                // beside it, in case the migration missed something.
                let copy = self.path.with_extension("v1.json.bak");
                if !copy.exists()
                    && let Err(err) = std::fs::copy(&self.path, &copy)
                {
                    tracing::warn!(%err, "no copy of the old state kept");
                }
                v1::migrate(&text).map_err(format)?
            }
            VERSION => {
                let envelope: EnvelopeV2 = serde_json::from_slice(&text).map_err(format)?;
                // By the trait's name: `View::deserialize` is what serde made of
                // its fields alone, which puts nothing right.
                let view = <View as Deserialize>::deserialize(envelope.view).unwrap_or_else(|err| {
                    tracing::warn!(%err, "saved view not understood; starting with a fresh one");
                    View::default()
                });
                Saved { workspace: envelope.workspace, view }
            }
            version if version > VERSION => {
                return Err(StateError::Newer { path: self.path.clone(), version });
            }
            version => return Err(StateError::Unknown { path: self.path.clone(), version }),
        };
        saved.workspace.repair();
        saved.view.prune(&saved.workspace);
        Ok(Some(saved))
    }

    pub fn save(&self, workspace: &Workspace, view: &View) -> Result<(), StateError> {
        let envelope = Envelope { version: VERSION, workspace, view };
        let json = serde_json::to_vec_pretty(&envelope)
            .map_err(|source| StateError::Format { path: self.path.clone(), source })?;
        crate::write_atomic(&self.path, &json)
            .map_err(|source| StateError::Io { path: self.path.clone(), source })
    }

    /// Moves an unusable file aside so that a fresh state can be saved
    /// without losing the old one; earlier ones set aside are kept.
    pub fn quarantine(&self) -> std::io::Result<PathBuf> {
        let mut backup = self.path.with_extension("json.bak");
        let mut number = 1;
        while backup.exists() {
            number += 1;
            backup = self.path.with_extension(format!("json.{number}.bak"));
        }
        std::fs::rename(&self.path, &backup)?;
        Ok(backup)
    }
}

/// Whether an instance holds the lock `file`.
fn is_held(file: &File) -> std::io::Result<bool> {
    match file.try_lock_shared() {
        Ok(()) => file.unlock().map(|()| false),
        Err(TryLockError::WouldBlock) => Ok(true),
        Err(TryLockError::Error(source)) => Err(source),
    }
}

/// Format 1 kept the view inside the workspace: the active project, each
/// project's active tab and folding, and each tab's focus. Its sidebars had
/// other things in them: they start afresh.
mod v1 {
    use model::{PaneId, ProjectId, TabId, View, Workspace};
    use serde::Deserialize;

    use super::Saved;

    #[derive(Deserialize)]
    struct Envelope {
        workspace: OldView,
    }

    #[derive(Deserialize)]
    struct OldView {
        active_project: Option<ProjectId>,
        #[serde(default)]
        projects: Vec<OldProject>,
    }

    #[derive(Deserialize)]
    struct OldProject {
        id: ProjectId,
        #[serde(default = "yes")]
        expanded: bool,
        active_tab: Option<TabId>,
        #[serde(default)]
        tabs: Vec<OldTab>,
    }

    #[derive(Deserialize)]
    struct OldTab {
        focused: Option<PaneId>,
    }

    fn yes() -> bool {
        true
    }

    #[derive(Deserialize)]
    struct WorkspaceOnly {
        workspace: Workspace,
    }

    pub(super) fn migrate(text: &[u8]) -> serde_json::Result<Saved> {
        // The workspace reads as before; the view's fields are left out.
        let WorkspaceOnly { mut workspace } = serde_json::from_slice(text)?;
        workspace.repair();
        let Envelope { workspace: old } = serde_json::from_slice(text)?;
        let mut view = View::default();
        // Ids that do not exist any more are skipped by the view. Where no
        // tab or project was chosen, the first one shows, as before.
        for project in &old.projects {
            for pane in project.tabs.iter().filter_map(|tab| tab.focused) {
                let _ = view.focus_within_tab(&workspace, pane);
            }
            if let Some(tab) = project.active_tab {
                let _ = view.select_tab(&workspace, tab);
            }
            let _ = view.set_expanded(&workspace, project.id, project.expanded);
        }
        if let Some(project) = old.active_project {
            let _ = view.select_project(&workspace, project);
        }
        Ok(Saved { workspace, view })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_loads_the_workspace_and_view() {
        let dir = tempfile::tempdir().unwrap();
        let store = StateStore::new(dir.path().join("state.json"));
        assert!(store.load().unwrap().is_none());

        let mut workspace = Workspace::default();
        let project = workspace.add_project(Some("demo".into()), dir.path().to_owned());
        let mut view = View::default();
        view.set_expanded(&workspace, project, false).unwrap();
        store.save(&workspace, &view).unwrap();
        assert_eq!(store.load().unwrap(), Some(Saved { workspace, view }));
    }

    #[test]
    fn migrates_format_1() {
        let dir = tempfile::tempdir().unwrap();
        let store = StateStore::new(dir.path().join("state.json"));
        let (p1, p2, t1, t2, a, b) = (
            "01AAAAAAAAAAAAAAAAAAAAAAA1",
            "01AAAAAAAAAAAAAAAAAAAAAAA2",
            "01BBBBBBBBBBBBBBBBBBBBBBB1",
            "01BBBBBBBBBBBBBBBBBBBBBBB2",
            "01CCCCCCCCCCCCCCCCCCCCCCC1",
            "01CCCCCCCCCCCCCCCCCCCCCCC2",
        );
        let text = format!(
            r#"{{"version": 1, "workspace": {{
                "active_project": "{p2}",
                "projects": [
                  {{"id": "{p1}", "name": "one", "root": "/one", "color": "red",
                    "expanded": false, "active_tab": "{t1}",
                    "tabs": [{{"id": "{t1}", "layout": {{"pane": "{a}"}}, "focused": "{a}",
                              "panes": [{{"id": "{a}", "cwd": "/one"}}]}}]}},
                  {{"id": "{p2}", "name": "two", "root": "/two", "color": "blue",
                    "expanded": true, "active_tab": "{t2}",
                    "tabs": [{{"id": "{t2}", "layout": {{"pane": "{b}"}}, "focused": "{b}",
                              "panes": [{{"id": "{b}", "cwd": "/two"}}]}}]}}
                ]}}}}"#
        );
        std::fs::write(store.path(), text).unwrap();
        let Saved { workspace, view } = store.load().unwrap().unwrap();
        assert_eq!(workspace.projects.len(), 2);
        let active = view.active_project(&workspace).unwrap();
        assert_eq!(active.name, "two");
        assert!(!view.is_expanded(workspace.projects[0].id));
        assert_eq!(view.focused_pane(&workspace), Some(active.tabs[0].panes()[0].id));
    }

    #[test]
    fn migrating_without_a_chosen_tab_or_project_shows_the_first() {
        let dir = tempfile::tempdir().unwrap();
        let store = StateStore::new(dir.path().join("state.json"));
        let (p1, p2, t1, t2, t3, a, b, c) = (
            "01AAAAAAAAAAAAAAAAAAAAAAA1",
            "01AAAAAAAAAAAAAAAAAAAAAAA2",
            "01BBBBBBBBBBBBBBBBBBBBBBB1",
            "01BBBBBBBBBBBBBBBBBBBBBBB2",
            "01BBBBBBBBBBBBBBBBBBBBBBB3",
            "01CCCCCCCCCCCCCCCCCCCCCCC1",
            "01CCCCCCCCCCCCCCCCCCCCCCC2",
            "01CCCCCCCCCCCCCCCCCCCCCCC3",
        );
        let tab = |tab: &str, pane: &str| {
            format!(
                r#"{{"id": "{tab}", "layout": {{"pane": "{pane}"}}, "focused": "{pane}",
                    "panes": [{{"id": "{pane}", "cwd": "/x"}}]}}"#
            )
        };
        let text = format!(
            r#"{{"version": 1, "workspace": {{"active_project": null, "projects": [
                {{"id": "{p1}", "name": "one", "root": "/one", "color": "red",
                  "active_tab": null, "tabs": [{}, {}]}},
                {{"id": "{p2}", "name": "two", "root": "/two", "color": "blue",
                  "active_tab": null, "tabs": [{}]}}
            ]}}}}"#,
            tab(t1, a),
            tab(t2, b),
            tab(t3, c),
        );
        std::fs::write(store.path(), text).unwrap();
        let Saved { workspace, view } = store.load().unwrap().unwrap();
        assert_eq!(view.active_project(&workspace).unwrap().name, "one");
        assert_eq!(view.active_tab(&workspace).unwrap().id.to_string(), t1);
    }

    #[test]
    fn a_view_this_build_does_not_know_costs_only_the_view() {
        let dir = tempfile::tempdir().unwrap();
        let store = StateStore::new(dir.path().join("state.json"));
        let mut workspace = Workspace::default();
        workspace.add_project(Some("demo".into()), dir.path().to_owned());
        store.save(&workspace, &View::default()).unwrap();
        let text = std::fs::read_to_string(store.path()).unwrap();
        let of_newer = text.replace(r#""files""#, r#""weather""#);
        assert_ne!(text, of_newer);
        let text = of_newer;
        std::fs::write(store.path(), text).unwrap();
        let saved = store.load().unwrap().unwrap();
        assert_eq!(saved.workspace, workspace);
        assert_eq!(saved.view, View::default());
    }

    #[test]
    fn a_corrupted_file_is_a_format_error() {
        let dir = tempfile::tempdir().unwrap();
        let store = StateStore::new(dir.path().join("state.json"));
        std::fs::write(store.path(), b"{\"version\": 2, \"x\": \"\xff\"}").unwrap();
        assert!(matches!(store.load(), Err(StateError::Format { .. })));
    }

    #[test]
    fn refuses_files_from_newer_versions_and_keeps_backups() {
        let dir = tempfile::tempdir().unwrap();
        let store = StateStore::new(dir.path().join("state.json"));
        std::fs::write(store.path(), r#"{"version": 99}"#).unwrap();
        assert!(matches!(store.load(), Err(StateError::Newer { version: 99, .. })));
        let first = store.quarantine().unwrap();
        std::fs::write(store.path(), r#"{"version": 0}"#).unwrap();
        assert!(matches!(store.load(), Err(StateError::Unknown { version: 0, .. })));
        let second = store.quarantine().unwrap();
        assert!(first.exists() && second.exists() && first != second);
        assert!(store.load().unwrap().is_none());
    }

    #[test]
    fn one_instance_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let store = StateStore::new(dir.path().join("state.json"));
        let lock = store.lock().unwrap();
        assert!(matches!(store.lock(), Err(StateError::Locked { .. })));
        drop(lock);
        assert!(store.lock().is_ok());
    }

    #[test]
    fn looking_whether_it_is_in_use_keeps_nobody_out() {
        let dir = tempfile::tempdir().unwrap();
        let store = StateStore::new(dir.path().join("state.json"));
        assert!(!store.in_use().unwrap());
        assert!(!store.lock_path().exists());
        let lock = store.lock().unwrap();
        assert!(store.in_use().unwrap());
        drop(lock);
        assert!(!store.in_use().unwrap());

        // One that looks, and takes its time.
        let looks = File::open(store.lock_path()).unwrap();
        looks.lock_shared().unwrap();
        assert!(!store.in_use().unwrap());
        std::thread::scope(|scope| {
            let starts = scope.spawn(|| store.lock());
            std::thread::sleep(Duration::from_millis(50));
            looks.unlock().unwrap();
            assert!(starts.join().unwrap().is_ok());
        });
    }
}
