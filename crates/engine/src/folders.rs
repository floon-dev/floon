//! The folders user interfaces show in their file browsers: listed on
//! blocking threads, so a slow disk never holds up the engine, and watched,
//! so that changes show right away; and what git says about the
//! repositories they are in.

use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use protocol::{EntryKind, Folder, FolderEntry, GitStatus, natural_order};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use crate::{
    background::unwinding,
    git::{self, Repository},
};

/// The folder of a project, as given, with `~` for the home folder; why
/// it cannot be one otherwise.
pub fn project_folder(folder: &Path) -> Result<PathBuf, String> {
    if folder.as_os_str().is_empty() {
        return Err("Enter the folder of the project".to_owned());
    }
    let root = expand_home(folder);
    if root.is_dir() { Ok(root) } else { Err(format!("{} is not a folder", folder.display())) }
}

/// The folder `path` names, with `~` for the home folder and without a
/// trailing `/`, which other programs leave out of the folders they name.
/// `~user` is not expanded.
#[must_use]
pub fn expand_home(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    let in_home = match text.strip_prefix('~') {
        Some("") => Some(""),
        Some(rest) => rest.strip_prefix('/'),
        None => None,
    };
    let path = match (in_home, std::env::home_dir()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => path.to_owned(),
    };
    path.components().collect()
}

/// Whether `path` is in one of `folders` and not in one of `but`, where
/// links lead. One that is not there counts by the folder it would be in.
pub(crate) fn is_in<'a>(
    path: &Path,
    folders: impl IntoIterator<Item = &'a Path>,
    but: &[PathBuf],
) -> bool {
    let Some(path) = real(path) else { return false };
    let holds = |folder: &Path| real(folder).is_some_and(|folder| path.starts_with(folder));
    folders.into_iter().any(holds) && !but.iter().any(|folder| holds(folder))
}

fn real(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() || path.components().any(|part| part == Component::ParentDir) {
        return None;
    }
    path.ancestors().find_map(|there| {
        let real = there.canonicalize().ok()?;
        Some(real.join(path.strip_prefix(there).ok()?))
    })
}

/// A finished listing: the folder, which listing of it, and the result.
pub(crate) type Listed = (PathBuf, u64, Folder);

/// A finished `git status`: the work tree, and what it says unless git
/// failed.
pub(crate) type Statused = (PathBuf, Option<GitStatus>);

/// Where listings, statuses and changes arrive.
pub(crate) struct FolderChannels {
    pub(crate) listed: UnboundedReceiver<Listed>,
    pub(crate) statused: UnboundedReceiver<Statused>,
    /// Paths that changed on disk.
    pub(crate) changed: UnboundedReceiver<PathBuf>,
}

/// The repositories the watched folders are in.
#[derive(Default)]
struct Repositories {
    /// The repository of each watched folder.
    of: HashMap<PathBuf, Option<Repository>>,
    /// The repositories followed, by work tree.
    followed: HashMap<PathBuf, Repository>,
    /// Changed since their status was last asked for.
    changed: HashSet<PathBuf>,
    /// Whose status is being asked for; one at a time each.
    running: HashSet<PathBuf>,
    /// The status last sent of each.
    sent: HashMap<PathBuf, Arc<GitStatus>>,
}

pub(crate) struct Folders {
    watched: HashSet<PathBuf>,
    /// `None` where the system cannot watch; folders are then listed once.
    watcher: Option<RecommendedWatcher>,
    /// Folders changed since they were last listed: listed together on
    /// the next tick, so that a burst of changes is listed once.
    changed: HashSet<PathBuf>,
    /// The listing last sent of each watched folder, to send only changes.
    sent: HashMap<PathBuf, Arc<Folder>>,
    /// How many listings of each folder were started; only the latest
    /// counts, so that a slow, older one never replaces a newer one.
    generations: HashMap<PathBuf, u64>,
    /// How many listings were started, of all folders: numbers them.
    started: u64,
    listed: UnboundedSender<Listed>,
    repositories: Repositories,
    statused: UnboundedSender<Statused>,
}

impl Folders {
    pub(crate) fn new() -> (Self, FolderChannels) {
        let (listed_tx, listed) = mpsc::unbounded_channel();
        let (statused_tx, statused) = mpsc::unbounded_channel();
        let (changed_tx, changed) = mpsc::unbounded_channel();
        let watcher = watcher("folders", changed_tx);
        let folders = Self {
            watched: HashSet::new(),
            watcher,
            changed: HashSet::new(),
            sent: HashMap::new(),
            generations: HashMap::new(),
            started: 0,
            listed: listed_tx,
            repositories: Repositories::default(),
            statused: statused_tx,
        };
        (folders, FolderChannels { listed, statused, changed })
    }

    /// Watches exactly `folders`: lists those new to it, and forgets the
    /// others.
    pub(crate) fn watch(&mut self, folders: Vec<PathBuf>) {
        let wanted: HashSet<PathBuf> = folders.into_iter().collect();
        for gone in self.watched.difference(&wanted) {
            if let Some(watcher) = &mut self.watcher {
                let _ = watcher.unwatch(gone);
            }
            self.sent.remove(gone);
            self.changed.remove(gone);
            self.generations.remove(gone);
        }
        let new: Vec<PathBuf> = wanted.difference(&self.watched).cloned().collect();
        self.watched = wanted;
        for folder in new {
            self.watch_path(&folder);
            self.list(folder);
        }
        self.follow_repositories();
    }

    fn watch_path(&mut self, path: &Path) {
        if let Some(watcher) = &mut self.watcher
            && let Err(err) = watcher.watch(path, RecursiveMode::NonRecursive)
        {
            tracing::debug!(%err, path = %path.display(), "not watched");
        }
    }

    /// Follows the repositories of the watched folders, and no others.
    /// A repository's git folder is watched too: commits, staging and
    /// checkouts change it.
    fn follow_repositories(&mut self) {
        let repositories = &mut self.repositories;
        repositories.of.retain(|folder, _| self.watched.contains(folder));
        for folder in &self.watched {
            if !repositories.of.contains_key(folder) {
                repositories.of.insert(folder.clone(), git::repository(folder));
            }
        }
        let wanted: HashMap<PathBuf, Repository> = repositories
            .of
            .values()
            .flatten()
            .map(|repository| (repository.work_tree.clone(), repository.clone()))
            .collect();
        let gone: Vec<Repository> = repositories
            .followed
            .iter()
            .filter(|(work_tree, _)| !wanted.contains_key(*work_tree))
            .map(|(_, repository)| repository.clone())
            .collect();
        for repository in gone {
            if let Some(watcher) = &mut self.watcher {
                let _ = watcher.unwatch(&repository.git_dir);
            }
            let repositories = &mut self.repositories;
            repositories.followed.remove(&repository.work_tree);
            repositories.sent.remove(&repository.work_tree);
            repositories.changed.remove(&repository.work_tree);
        }
        let new: Vec<Repository> = wanted
            .into_values()
            .filter(|repository| !self.repositories.followed.contains_key(&repository.work_tree))
            .collect();
        for repository in new {
            self.watch_path(&repository.git_dir);
            self.repositories.changed.insert(repository.work_tree.clone());
            self.repositories.followed.insert(repository.work_tree.clone(), repository);
        }
    }

    /// Asks again what git says about every followed repository, on the
    /// next [`Folders::flush`]: files in folders not shown change too.
    pub(crate) fn refresh_statuses(&mut self) {
        let repositories = &mut self.repositories;
        repositories.changed.extend(repositories.followed.keys().cloned());
    }

    /// Asks again what git says about the repository at `work_tree`, on
    /// the next [`Folders::flush`], e.g. after a fetch.
    pub(crate) fn refresh_status(&mut self, work_tree: &Path) {
        if self.repositories.followed.contains_key(work_tree) {
            self.repositories.changed.insert(work_tree.to_owned());
        }
    }

    /// The repositories followed whose branch tracks another, by work tree.
    pub(crate) fn tracking(&self) -> Vec<PathBuf> {
        let repositories = &self.repositories;
        repositories
            .followed
            .keys()
            .filter(|work_tree| {
                repositories.sent.get(*work_tree).is_some_and(|status| status.upstream.is_some())
            })
            .cloned()
            .collect()
    }

    /// Notes that `path` changed: the folder holding it, or the folder
    /// itself, is listed again on the next [`Folders::flush`].
    pub(crate) fn changed(&mut self, path: &Path) {
        for folder in [Some(path), path.parent()].into_iter().flatten() {
            if self.watched.contains(folder) {
                self.changed.insert(folder.to_owned());
            }
        }
        // Whatever changes in a repository may change its status.
        for repository in self.repositories.followed.values() {
            if path.starts_with(&repository.work_tree) || path.starts_with(&repository.git_dir) {
                self.repositories.changed.insert(repository.work_tree.clone());
            }
        }
    }

    /// Lists the folders that changed, and asks git about the
    /// repositories that changed.
    pub(crate) fn flush(&mut self) {
        let changed: Vec<PathBuf> = self.changed.drain().collect();
        for folder in changed {
            self.list(folder);
        }
        let repositories = &mut self.repositories;
        // One `git status` at a time per repository; changes meanwhile
        // wait for the next flush.
        let ready: Vec<PathBuf> = repositories
            .changed
            .iter()
            .filter(|work_tree| !repositories.running.contains(*work_tree))
            .cloned()
            .collect();
        for work_tree in ready {
            repositories.changed.remove(&work_tree);
            repositories.running.insert(work_tree.clone());
            let statused = self.statused.clone();
            tokio::task::spawn_blocking(move || {
                let status = unwinding("git status", || git::status(&work_tree))
                    .and_then(|status| {
                        status.inspect_err(|err| tracing::debug!(%err, "no git status")).ok()
                    })
                    .map(|parsed| parsed.status);
                let _ = statused.send((work_tree, status));
            });
        }
    }

    /// Takes a finished `git status`; returns it if it is to be sent: of
    /// a repository still followed, and different from the one sent last.
    pub(crate) fn statused(&mut self, (work_tree, status): Statused) -> Option<Arc<GitStatus>> {
        let repositories = &mut self.repositories;
        repositories.running.remove(&work_tree);
        if !repositories.followed.contains_key(&work_tree) {
            return None;
        }
        // Outside a repository git fails; a status of nothing shows that.
        let status = status.unwrap_or_default();
        if repositories.sent.get(&work_tree).is_some_and(|sent| **sent == status) {
            return None;
        }
        let status = Arc::new(status);
        repositories.sent.insert(work_tree, Arc::clone(&status));
        Some(status)
    }

    /// Takes a finished listing; returns it if it is to be sent: the latest
    /// of a folder still watched, and different from the one sent last.
    pub(crate) fn listed(&mut self, (path, generation, folder): Listed) -> Option<Arc<Folder>> {
        let latest = self.generations.get(&path) == Some(&generation);
        if !latest || !self.watched.contains(&path) {
            return None;
        }
        if self.sent.get(&path).is_some_and(|sent| **sent == folder) {
            return None;
        }
        let folder = Arc::new(folder);
        self.sent.insert(path, Arc::clone(&folder));
        Some(folder)
    }

    /// The listings sent so far of `folders`.
    pub(crate) fn listings(&self, folders: &[PathBuf]) -> Vec<(PathBuf, Arc<Folder>)> {
        folders
            .iter()
            .filter_map(|folder| Some((folder.clone(), Arc::clone(self.sent.get(folder)?))))
            .collect()
    }

    /// What git said so far about the repositories `folders` are in, each
    /// once.
    pub(crate) fn statuses(&self, folders: &[PathBuf]) -> Vec<(PathBuf, Arc<GitStatus>)> {
        let mut statuses: Vec<(PathBuf, Arc<GitStatus>)> = Vec::new();
        for work_tree in folders.iter().filter_map(|folder| self.repository_of(folder)) {
            if let Some(status) = self.repositories.sent.get(work_tree)
                && !statuses.iter().any(|(known, _)| known == work_tree)
            {
                statuses.push((work_tree.to_owned(), Arc::clone(status)));
            }
        }
        statuses
    }

    /// The work tree of the repository the watched `folder` is in.
    pub(crate) fn repository_of(&self, folder: &Path) -> Option<&Path> {
        let repository = self.repositories.of.get(folder)?.as_ref()?;
        Some(&repository.work_tree)
    }

    fn list(&mut self, folder: PathBuf) {
        self.started += 1;
        let (generation, listed) = (self.started, self.listed.clone());
        self.generations.insert(folder.clone(), generation);
        tokio::task::spawn_blocking(move || {
            let listing = list(&folder);
            let _ = listed.send((folder, generation, listing));
        });
    }
}

/// A watcher that sends each path that changed to `changed`; reading a
/// file is no change. `None` where the system cannot watch, told as `what`.
pub(crate) fn watcher(
    what: &str,
    changed: UnboundedSender<PathBuf>,
) -> Option<notify::RecommendedWatcher> {
    notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let Ok(event) = event else { return };
        if matches!(event.kind, EventKind::Access(_)) {
            return;
        }
        for path in event.paths {
            let _ = changed.send(path);
        }
    })
    .inspect_err(|err| tracing::warn!(%err, "{what} are not watched for changes"))
    .ok()
}

/// What `dir` contains, sorted for display, with what version control
/// ignores marked. The `.git` folder is left out.
pub(crate) fn list(dir: &Path) -> Folder {
    let read = match std::fs::read_dir(dir) {
        Ok(read) => read,
        Err(err) => return Folder { entries: Vec::new(), error: Some(err.to_string()) },
    };
    // The entries not ignored, by the rules git follows here.
    let kept: HashSet<OsString> = ignore::WalkBuilder::new(dir)
        .max_depth(Some(1))
        .hidden(false)
        .ignore(false)
        .parents(true)
        .git_ignore(true)
        .git_global(true)
        .git_exclude(true)
        .build()
        .filter_map(Result::ok)
        .filter(|entry| entry.depth() == 1)
        .map(|entry| entry.file_name().to_owned())
        .collect();
    let mut entries: Vec<FolderEntry> = read
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name();
            if name == ".git" {
                return None;
            }
            let file_type = entry.file_type().ok()?;
            let link = file_type.is_symlink();
            // A link shows as what it points to.
            let folder = if link {
                std::fs::metadata(entry.path()).is_ok_and(|meta| meta.is_dir())
            } else {
                file_type.is_dir()
            };
            Some(FolderEntry {
                name: name.to_string_lossy().into_owned(),
                kind: if folder { EntryKind::Folder } else { EntryKind::File },
                ignored: !kept.contains(&name),
                link,
            })
        })
        .collect();
    entries.sort_by(|a, b| {
        let files_last = |entry: &FolderEntry| entry.kind == EntryKind::File;
        files_last(a).cmp(&files_last(b)).then_with(|| natural_order(&a.name, &b.name))
    });
    Folder { entries, error: None }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    async fn next_listing(channels: &mut FolderChannels) -> Listed {
        tokio::time::timeout(Duration::from_secs(5), channels.listed.recv())
            .await
            .expect("a listing")
            .expect("folders running")
    }

    #[test]
    fn lists_folders_first_and_marks_what_git_ignores() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir(root.join(".git")).unwrap();
        std::fs::create_dir(root.join("target")).unwrap();
        std::fs::create_dir(root.join("src")).unwrap();
        std::fs::write(root.join(".gitignore"), "target/\n*.log\n").unwrap();
        for file in ["b.rs", "a10.txt", "a2.txt", "debug.log"] {
            std::fs::write(root.join(file), "").unwrap();
        }
        let folder = list(root);
        let names: Vec<_> = folder.entries.iter().map(|e| (e.name.as_str(), e.ignored)).collect();
        assert_eq!(
            names,
            [
                ("src", false),
                ("target", true),
                (".gitignore", false),
                ("a2.txt", false),
                ("a10.txt", false),
                ("b.rs", false),
                ("debug.log", true),
            ]
        );
        let missing = list(&root.join("missing"));
        assert!(missing.error.is_some());
    }

    #[tokio::test]
    async fn sends_listings_and_changes_of_watched_folders_only() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (mut folders, mut channels) = Folders::new();
        folders.watch(vec![root.clone()]);
        let first = folders.listed(next_listing(&mut channels).await).expect("first listing sent");
        assert_eq!(first.entries, Vec::new());

        std::fs::write(root.join("new.txt"), "").unwrap();
        let changed = tokio::time::timeout(Duration::from_secs(5), channels.changed.recv())
            .await
            .expect("a change")
            .unwrap();
        folders.changed(&changed);
        folders.flush();
        let second =
            folders.listed(next_listing(&mut channels).await).expect("changed listing sent");
        assert_eq!(second.entries[0].name, "new.txt");

        // Folders no longer shown are not sent.
        folders.watch(Vec::new());
        folders.changed(&root.join("new.txt"));
        folders.flush();
        assert!(channels.listed.try_recv().is_err());
    }
}
