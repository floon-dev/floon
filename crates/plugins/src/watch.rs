//! Hears when the files of a plugin change, to start it again.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher, event::ModifyKind};

/// Changes so close to each other are one: an editor saves several files,
/// and some write one file twice.
const TOGETHER: Duration = Duration::from_millis(200);

/// Folders that change by themselves, or are none of the plugin's own code.
const IGNORED: [&str; 5] = [".git", ".floon", "node_modules", "bun.lock", "bun.lockb"];

/// More folders than this are no plugin's: their changes go unseen.
const MOST_FOLDERS: usize = 500;

/// Has `changed` called after the files in `folder` changed, until the
/// watcher is dropped. Called within a runtime.
pub(crate) fn watch(
    folder: &Path,
    changed: impl Fn() + Send + Sync + 'static,
) -> notify::Result<RecommendedWatcher> {
    let root = folder.to_owned();
    let (waiting, changed) = (Arc::new(AtomicBool::new(false)), Arc::new(changed));
    let runtime = tokio::runtime::Handle::current();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
        if !event.is_ok_and(|event| counts(&event, &root)) || waiting.swap(true, Ordering::AcqRel) {
            return;
        }
        let (waiting, changed) = (Arc::clone(&waiting), Arc::clone(&changed));
        runtime.spawn(async move {
            tokio::time::sleep(TOGETHER).await;
            waiting.store(false, Ordering::Release);
            changed();
        });
    })?;
    let mut folders = vec![folder.to_owned()];
    let mut count = 0;
    while let Some(folder) = folders.pop().filter(|_| count < MOST_FOLDERS) {
        watcher.watch(&folder, RecursiveMode::NonRecursive)?;
        count += 1;
        folders.extend(folders_in(&folder));
    }
    Ok(watcher)
}

fn folders_in(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let entries = entries.flatten().filter(|entry| {
        entry.file_type().is_ok_and(|kind| kind.is_dir())
            && !IGNORED.iter().any(|ignored| entry.file_name() == *ignored)
    });
    entries.map(|entry| entry.path()).collect()
}

/// Whether something of the plugin in `root` is another now.
fn counts(event: &Event, root: &Path) -> bool {
    let changes = match event.kind {
        EventKind::Create(_) | EventKind::Remove(_) => true,
        EventKind::Modify(kind) => !matches!(kind, ModifyKind::Metadata(_)),
        _ => false,
    };
    changes
        && event.paths.iter().any(|path| {
            let inside = path.strip_prefix(root).unwrap_or(path);
            !inside.iter().any(|part| IGNORED.iter().any(|ignored| part == *ignored))
        })
}

#[tokio::test(flavor = "multi_thread")]
async fn changes_of_its_code_are_heard_once_and_others_not() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().canonicalize().unwrap();
    for name in ["lib", "node_modules"] {
        std::fs::create_dir(path.join(name)).unwrap();
    }
    let (say, mut heard) = tokio::sync::mpsc::unbounded_channel();
    let _watcher = watch(&path, move || say.send(()).unwrap_or_default()).unwrap();
    // What was done just before may be told late.
    tokio::time::sleep(Duration::from_millis(400)).await;
    while heard.try_recv().is_ok() {}
    std::fs::write(path.join("node_modules/x"), "x").unwrap();
    std::fs::write(path.join("bun.lock"), "x").unwrap();
    std::fs::read_dir(&path).unwrap().count();
    let quiet = tokio::time::timeout(Duration::from_millis(600), heard.recv()).await;
    assert!(quiet.is_err());
    std::fs::write(path.join("lib/a.ts"), "x").unwrap();
    std::fs::write(path.join("b.ts"), "x").unwrap();
    tokio::time::timeout(Duration::from_secs(10), heard.recv()).await.unwrap().unwrap();
}
