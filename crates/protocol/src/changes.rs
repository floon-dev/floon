//! The changes of the repositories shown, as a list to commit from, like
//! editors' commit panel: by repository, then in groups (merge conflicts,
//! changes, unversioned files), each file by name, or in its folders.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{Changes, FileStatus, natural_order};

/// A group of changed files.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ChangeGroup {
    /// Changed on both sides of a merge; first, as it blocks the rest.
    Conflicts,
    /// Tracked files that changed: modified, added, renamed or deleted.
    Changes,
    /// New files not added to git.
    Unversioned,
}

impl ChangeGroup {
    pub const ALL: [Self; 3] = [Self::Conflicts, Self::Changes, Self::Unversioned];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Conflicts => "Merge conflicts",
            Self::Changes => "Changes",
            Self::Unversioned => "Unversioned files",
        }
    }

    #[must_use]
    pub fn of(status: FileStatus) -> Self {
        match status {
            FileStatus::Conflicted => Self::Conflicts,
            FileStatus::Untracked => Self::Unversioned,
            FileStatus::Modified
            | FileStatus::Added
            | FileStatus::Renamed
            | FileStatus::Deleted => Self::Changes,
        }
    }
}

/// A row of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeRow {
    /// The repository's work tree.
    pub repository: PathBuf,
    pub kind: ChangeRowKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangeRowKind {
    /// A repository, shown where there are several.
    Repository { branch: Option<String> },
    Group {
        group: ChangeGroup,
        files: usize,
        expanded: bool,
        /// Whether its files go into the next commit.
        check: Check,
    },
    /// A folder of a group's files, while they are listed by folder.
    Folder {
        group: ChangeGroup,
        /// Its absolute path.
        path: PathBuf,
        /// What it shows: its name, or the names of the folders it stands
        /// for, joined, where each holds only the next (`resources/views`).
        name: String,
        files: usize,
        expanded: bool,
        check: Check,
        /// Folders it is in, below its group.
        depth: usize,
    },
    File {
        path: PathBuf,
        status: FileStatus,
        /// Goes into the next commit.
        included: bool,
        /// Folders it is in, below its group: none in a plain list.
        depth: usize,
    },
}

/// Whether the files of a group go into the next commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Check {
    All,
    Some,
    None,
    /// Its files cannot be committed: merge conflicts.
    Disabled,
}

/// Which changed files go into the next commit. Like in editors, changes
/// are in and unversioned files out, until the user ticks otherwise;
/// files with merge conflicts never are.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Inclusion {
    /// Files the user ticked or unticked: whether each is in. Kept as
    /// chosen, so that a file whose status changes, e.g. added with git,
    /// stays as ticked rather than taking the other default.
    chosen: HashMap<PathBuf, bool>,
}

impl Inclusion {
    fn default_for(status: FileStatus) -> bool {
        ChangeGroup::of(status) == ChangeGroup::Changes
    }

    /// Whether a file with `status` can be committed at all.
    #[must_use]
    pub fn allowed(status: FileStatus) -> bool {
        ChangeGroup::of(status) != ChangeGroup::Conflicts
    }

    #[must_use]
    pub fn includes(&self, path: &Path, status: FileStatus) -> bool {
        Self::allowed(status)
            && self.chosen.get(path).copied().unwrap_or_else(|| Self::default_for(status))
    }

    /// Ticks or unticks a file.
    pub fn set(&mut self, path: &Path, included: bool) {
        self.chosen.insert(path.to_owned(), included);
    }

    /// Forgets the files no longer changed, so that a file changed again
    /// later starts as by default.
    pub fn prune(&mut self, changes: &Changes) {
        self.chosen
            .retain(|path, _| changes.values().any(|status| status.files.contains_key(path)));
    }

    /// The files to commit, by repository.
    #[must_use]
    pub fn files(&self, changes: &Changes) -> BTreeMap<PathBuf, Vec<PathBuf>> {
        let mut files: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
        for (repository, status) in changes {
            let mut included: Vec<PathBuf> = status
                .files
                .iter()
                .filter(|(path, status)| self.includes(path, **status))
                .map(|(path, _)| path.clone())
                .collect();
            if !included.is_empty() {
                included.sort();
                files.insert(repository.clone(), included);
            }
        }
        files
    }
}

impl ChangeRow {
    /// The file of a file row.
    #[must_use]
    pub fn file(&self) -> Option<&Path> {
        match &self.kind {
            ChangeRowKind::File { path, .. } => Some(path),
            _ => None,
        }
    }

    /// What identifies the row across rebuilds, to keep it selected.
    #[must_use]
    pub fn key(&self) -> RowKey {
        match &self.kind {
            ChangeRowKind::Repository { .. } => RowKey::Repository(self.repository.clone()),
            ChangeRowKind::Group { group, .. } => RowKey::Group(self.repository.clone(), *group),
            ChangeRowKind::Folder { group, path, .. } => {
                RowKey::Folder(self.repository.clone(), *group, path.clone())
            }
            ChangeRowKind::File { path, .. } => RowKey::File(path.clone()),
        }
    }

    /// Whether a group or folder is unfolded; `None` for other rows.
    #[must_use]
    pub fn expanded(&self) -> Option<bool> {
        match self.kind {
            ChangeRowKind::Group { expanded, .. } | ChangeRowKind::Folder { expanded, .. } => {
                Some(expanded)
            }
            _ => None,
        }
    }

    /// How deep in the list it is: a row's parent is the row above it
    /// that is less deep.
    #[must_use]
    pub fn level(&self) -> usize {
        match &self.kind {
            ChangeRowKind::Repository { .. } => 0,
            ChangeRowKind::Group { .. } => 1,
            ChangeRowKind::Folder { depth, .. } | ChangeRowKind::File { depth, .. } => 2 + depth,
        }
    }
}

/// See [`ChangeRow::key`]: a group or folder also names what folds.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RowKey {
    Repository(PathBuf),
    Group(PathBuf, ChangeGroup),
    /// A folder of a group; the same folder can be in several.
    Folder(PathBuf, ChangeGroup, PathBuf),
    File(PathBuf),
}

/// The groups and folders folded by the user; others are unfolded.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Folds(HashSet<RowKey>);

impl Folds {
    #[must_use]
    pub fn contains(&self, key: &RowKey) -> bool {
        self.0.contains(key)
    }

    /// Unfolds or folds the group or folder of `key`.
    pub fn set(&mut self, key: RowKey, expanded: bool) {
        if expanded {
            self.0.remove(&key);
        } else {
            self.0.insert(key);
        }
    }

    /// Unfolds everything, or folds every group and folder of `all`, the
    /// list with none folded.
    pub fn set_all(&mut self, all: &ChangeList, expanded: bool) {
        self.0.clear();
        if !expanded {
            let folds = all.rows.iter().filter(|row| row.expanded().is_some());
            self.0.extend(folds.map(ChangeRow::key));
        }
    }

    /// Unfolds the group and folders the file at `path`, of `group` in
    /// `repository`, is in, so that it shows.
    pub fn reveal(&mut self, repository: &Path, group: ChangeGroup, path: &Path) {
        self.0.retain(|key| match key {
            RowKey::Group(r, g) => !(r == repository && *g == group),
            RowKey::Folder(r, g, folder) => {
                !(r == repository && *g == group && path.starts_with(folder))
            }
            _ => true,
        });
    }
}

/// The changes as rows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChangeList {
    pub rows: Vec<ChangeRow>,
    /// The repositories shown, by work tree, and their branch.
    pub repositories: Vec<(PathBuf, Option<String>)>,
    /// Changed files in all of them.
    pub files: usize,
}

impl ChangeList {
    /// The list of `changes`; `collapsed` tells which groups and folders
    /// are folded, `inclusion` which files go into the next commit, and
    /// `by_folder` whether files are listed in their folders. Repositories
    /// head their groups only where there are several.
    pub fn build(
        changes: &Changes,
        collapsed: impl Fn(&RowKey) -> bool,
        inclusion: &Inclusion,
        by_folder: bool,
    ) -> Self {
        let mut repositories: Vec<_> = changes.iter().collect();
        repositories.sort_by(|a, b| a.0.cmp(b.0));
        let several = repositories.len() > 1;
        let mut list = Self::default();
        for (work_tree, status) in repositories {
            list.repositories.push((work_tree.clone(), status.branch.clone()));
            if several {
                let kind = ChangeRowKind::Repository { branch: status.branch.clone() };
                list.rows.push(ChangeRow { repository: work_tree.clone(), kind });
            }
            for group in ChangeGroup::ALL {
                let files: Vec<(&PathBuf, FileStatus)> = status
                    .files
                    .iter()
                    .filter(|(_, status)| ChangeGroup::of(**status) == group)
                    .map(|(path, status)| (path, *status))
                    .collect();
                if files.is_empty() {
                    continue;
                }
                list.files += files.len();
                let expanded = !collapsed(&RowKey::Group(work_tree.clone(), group));
                let check = check(group, &files, inclusion);
                let kind = ChangeRowKind::Group { group, files: files.len(), expanded, check };
                list.rows.push(ChangeRow { repository: work_tree.clone(), kind });
                if !expanded {
                    continue;
                }
                let mut rows =
                    Rows { list: &mut list, work_tree, group, inclusion, collapsed: &collapsed };
                if by_folder {
                    let mut tree = Folder::default();
                    for (path, status) in files {
                        tree.add(path.strip_prefix(work_tree).unwrap_or(path), path, status);
                    }
                    rows.folder(&tree, work_tree, 0);
                } else {
                    rows.files(files, 0);
                }
            }
        }
        list
    }

    /// The files of the group `group` of `repository`, folded or not.
    #[must_use]
    pub fn group_files(
        changes: &Changes,
        repository: &Path,
        group: ChangeGroup,
    ) -> Vec<(PathBuf, FileStatus)> {
        let Some(status) = changes.get(repository) else { return Vec::new() };
        status
            .files
            .iter()
            .filter(|(_, status)| ChangeGroup::of(**status) == group)
            .map(|(path, status)| (path.clone(), *status))
            .collect()
    }

    /// Whether any group or folder is unfolded.
    #[must_use]
    pub fn any_expanded(&self) -> bool {
        self.rows.iter().any(|row| row.expanded() == Some(true))
    }

    #[must_use]
    pub fn position(&self, key: &RowKey) -> Option<usize> {
        self.rows.iter().position(|row| row.key() == *key)
    }
}

/// Adds the rows of one group's files to a list.
struct Rows<'a, C> {
    list: &'a mut ChangeList,
    work_tree: &'a Path,
    group: ChangeGroup,
    inclusion: &'a Inclusion,
    collapsed: &'a C,
}

impl<C: Fn(&RowKey) -> bool> Rows<'_, C> {
    fn push(&mut self, kind: ChangeRowKind) {
        self.list.rows.push(ChangeRow { repository: self.work_tree.to_owned(), kind });
    }

    /// Files, by name, then by folder, as people look for them.
    fn files(&mut self, mut files: Vec<(&PathBuf, FileStatus)>, depth: usize) {
        files.sort_by(|(a, _), (b, _)| {
            natural_order(&file_name(a), &file_name(b)).then_with(|| a.cmp(b))
        });
        for (path, status) in files {
            let included = self.inclusion.includes(path, status);
            self.push(ChangeRowKind::File { path: path.clone(), status, included, depth });
        }
    }

    /// The folders in `folder`, at `path`, then its own files. A folder
    /// that holds only one other shows as one row with it.
    fn folder(&mut self, folder: &Folder<'_>, path: &Path, depth: usize) {
        let mut folders: Vec<_> = folder.folders.iter().collect();
        folders.sort_by(|(a, _), (b, _)| natural_order(a, b));
        for (name, mut inner) in folders {
            let mut name = name.clone();
            let mut path = path.join(&name);
            while inner.files.is_empty()
                && let Some((next, only)) = inner.folders.iter().next()
                && inner.folders.len() == 1
            {
                name = format!("{name}/{next}");
                path = path.join(next);
                inner = only;
            }
            let files = inner.all_files();
            let key = RowKey::Folder(self.work_tree.to_owned(), self.group, path.clone());
            let expanded = !(self.collapsed)(&key);
            let check = check(self.group, &files, self.inclusion);
            self.push(ChangeRowKind::Folder {
                group: self.group,
                path: path.clone(),
                name,
                files: files.len(),
                expanded,
                check,
                depth,
            });
            if expanded {
                self.folder(inner, &path, depth + 1);
            }
        }
        self.files(folder.files.clone(), depth);
    }
}

/// Changed files by folder, below a work tree.
#[derive(Default)]
struct Folder<'a> {
    folders: BTreeMap<String, Folder<'a>>,
    files: Vec<(&'a PathBuf, FileStatus)>,
}

impl<'a> Folder<'a> {
    /// Adds the file at `path`, `relative` to the work tree.
    fn add(&mut self, relative: &Path, path: &'a PathBuf, status: FileStatus) {
        let mut folder = self;
        if let Some(parent) = relative.parent() {
            for name in parent {
                let name = name.to_string_lossy().into_owned();
                folder = folder.folders.entry(name).or_default();
            }
        }
        folder.files.push((path, status));
    }

    /// Its files and those of the folders in it.
    fn all_files(&self) -> Vec<(&'a PathBuf, FileStatus)> {
        let mut files = self.files.clone();
        for folder in self.folders.values() {
            files.extend(folder.all_files());
        }
        files
    }
}

/// Whether `files` of `group` go into the next commit.
fn check(group: ChangeGroup, files: &[(&PathBuf, FileStatus)], inclusion: &Inclusion) -> Check {
    let included = files.iter().filter(|(path, status)| inclusion.includes(path, *status)).count();
    match included {
        _ if group == ChangeGroup::Conflicts => Check::Disabled,
        0 => Check::None,
        n if n == files.len() => Check::All,
        _ => Check::Some,
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

/// Where a changed file is, as the list shows it: its folder relative to
/// the repository, or the repository's name for files at its top.
#[must_use]
pub fn change_place(repository: &Path, file: &Path) -> String {
    let folder = file.parent().and_then(|folder| folder.strip_prefix(repository).ok());
    match folder {
        Some(folder) if !folder.as_os_str().is_empty() => folder.display().to_string(),
        _ => file_name(repository),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::GitStatus;

    fn changes(repositories: &[(&str, &[(&str, FileStatus)])]) -> Changes {
        repositories
            .iter()
            .map(|(work_tree, files)| {
                let files: HashMap<PathBuf, FileStatus> =
                    files.iter().map(|(path, status)| (PathBuf::from(path), *status)).collect();
                let status =
                    GitStatus { files, branch: Some("main".into()), ..GitStatus::default() };
                (PathBuf::from(work_tree), Arc::new(status))
            })
            .collect()
    }

    fn shown(list: &ChangeList) -> Vec<String> {
        list.rows
            .iter()
            .map(|row| match &row.kind {
                ChangeRowKind::Repository { .. } => format!("repo {}", row.repository.display()),
                ChangeRowKind::Group { group, files, .. } => format!("{} {files}", group.name()),
                ChangeRowKind::Folder { name, files, depth, .. } => {
                    format!("{}{name}/ {files}", "  ".repeat(*depth))
                }
                ChangeRowKind::File { path, depth, .. } => {
                    format!("{}{}", "  ".repeat(*depth), file_name(path))
                }
            })
            .collect()
    }

    #[test]
    fn groups_changes_and_sorts_by_name() {
        use FileStatus::{Conflicted, Modified, Untracked};
        let changes = changes(&[(
            "/r",
            &[
                ("/r/src/view.rs", Modified),
                ("/r/README.md", Modified),
                ("/r/new.rs", Untracked),
                ("/r/a.rs", Conflicted),
                ("/r/b/mouse.rs", Modified),
            ],
        )]);
        let list = ChangeList::build(&changes, |_| false, &Inclusion::default(), false);
        assert_eq!(
            shown(&list),
            [
                "Merge conflicts 1",
                "a.rs",
                "Changes 3",
                "mouse.rs",
                "README.md",
                "view.rs",
                "Unversioned files 1",
                "new.rs"
            ]
        );
        assert_eq!(list.files, 5);
        // A folded group keeps its count, not its files.
        let none = Inclusion::default();
        let folded = |key: &RowKey| matches!(key, RowKey::Group(_, ChangeGroup::Changes));
        let list = ChangeList::build(&changes, folded, &none, false);
        assert_eq!(shown(&list)[2..], ["Changes 3", "Unversioned files 1", "new.rs"]);
        assert_eq!(change_place(Path::new("/r"), Path::new("/r/b/mouse.rs")), "b");
        assert_eq!(change_place(Path::new("/r"), Path::new("/r/a.rs")), "r");
    }

    #[test]
    fn changes_are_committed_and_unversioned_files_not_until_ticked() {
        use FileStatus::{Conflicted, Modified, Untracked};
        let changes = changes(&[(
            "/r",
            &[
                ("/r/a.rs", Modified),
                ("/r/b.rs", Modified),
                ("/r/new.rs", Untracked),
                ("/r/c.rs", Conflicted),
            ],
        )]);
        let mut inclusion = Inclusion::default();
        assert_eq!(
            inclusion.files(&changes)[Path::new("/r")],
            [Path::new("/r/a.rs"), Path::new("/r/b.rs")]
        );
        inclusion.set(Path::new("/r/a.rs"), false);
        inclusion.set(Path::new("/r/new.rs"), true);
        // Conflicts cannot be ticked.
        inclusion.set(Path::new("/r/c.rs"), true);
        assert_eq!(
            inclusion.files(&changes)[Path::new("/r")],
            [Path::new("/r/b.rs"), Path::new("/r/new.rs")]
        );
        // Added with git meanwhile, a ticked file stays ticked, and an
        // unticked one unticked.
        let mut added = changes.clone();
        let files = &mut Arc::make_mut(added.get_mut(Path::new("/r")).unwrap()).files;
        files.insert("/r/new.rs".into(), FileStatus::Added);
        files.insert("/r/a.rs".into(), FileStatus::Added);
        assert_eq!(
            inclusion.files(&added)[Path::new("/r")],
            [Path::new("/r/b.rs"), Path::new("/r/new.rs")]
        );
        let list = ChangeList::build(&changes, |_| false, &inclusion, false);
        let checks: Vec<Check> = list
            .rows
            .iter()
            .filter_map(|row| match row.kind {
                ChangeRowKind::Group { check, .. } => Some(check),
                _ => None,
            })
            .collect();
        assert_eq!(checks, [Check::Disabled, Check::Some, Check::All]);
        // A file committed and changed again starts as by default.
        inclusion.prune(&Changes::new());
        assert_eq!(inclusion, Inclusion::default());
    }

    #[test]
    fn by_folder_files_are_in_their_folders_and_a_lone_folder_joins_the_next() {
        use FileStatus::{Modified, Untracked};
        let changes = changes(&[(
            "/r",
            &[
                ("/r/README.md", Modified),
                ("/r/database/migrations/b.php", Modified),
                ("/r/database/migrations/a.php", Modified),
                ("/r/database/seeders/s.php", Modified),
                ("/r/database/top.php", Modified),
                ("/r/resources/views/home.blade.php", Modified),
                ("/r/app/new.php", Untracked),
            ],
        )]);
        let none = Inclusion::default();
        let list = ChangeList::build(&changes, |_| false, &none, true);
        assert_eq!(
            shown(&list),
            [
                "Changes 6",
                "database/ 4",
                "  migrations/ 2",
                "    a.php",
                "    b.php",
                "  seeders/ 1",
                "    s.php",
                "  top.php",
                "resources/views/ 1",
                "  home.blade.php",
                "README.md",
                "Unversioned files 1",
                "app/ 1",
                "  new.php",
            ]
        );
        // A folder folds like a group, and ticks its files as one.
        let database = RowKey::Folder("/r".into(), ChangeGroup::Changes, "/r/database".into());
        let list = ChangeList::build(&changes, |key| *key == database, &none, true);
        assert_eq!(shown(&list)[1..3], ["database/ 4", "resources/views/ 1"]);
        let mut some = Inclusion::default();
        some.set(Path::new("/r/database/top.php"), false);
        let list = ChangeList::build(&changes, |_| false, &some, true);
        let checks: Vec<Check> = list
            .rows
            .iter()
            .filter_map(|row| match row.kind {
                ChangeRowKind::Folder { check, .. } => Some(check),
                _ => None,
            })
            .collect();
        assert_eq!(checks, [Check::Some, Check::All, Check::All, Check::All, Check::None]);
        assert_eq!(list.rows[3].level(), 4);
    }

    #[test]
    fn several_repositories_head_their_groups() {
        let changes = changes(&[("/r", &[("/r/a.rs", FileStatus::Modified)]), ("/q", &[])]);
        let list = ChangeList::build(&changes, |_| false, &Inclusion::default(), false);
        assert_eq!(shown(&list), ["repo /q", "repo /r", "Changes 1", "a.rs"]);
    }
}
