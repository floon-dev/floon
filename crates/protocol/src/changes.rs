//! The changes of the repositories shown, as a list to commit from, like
//! editors' commit panel: by repository, then in groups (merge conflicts,
//! changes, unversioned files), each file by name.

use std::{
    collections::{BTreeMap, HashMap},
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
    File {
        path: PathBuf,
        status: FileStatus,
        /// Goes into the next commit.
        included: bool,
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
            ChangeRowKind::File { path, .. } => RowKey::File(path.clone()),
        }
    }
}

/// See [`ChangeRow::key`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RowKey {
    Repository(PathBuf),
    Group(PathBuf, ChangeGroup),
    File(PathBuf),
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
    /// The list of `changes`; `collapsed` tells which groups are folded,
    /// `inclusion` which files go into the next commit. Repositories head
    /// their groups only where there are several.
    pub fn build(
        changes: &Changes,
        collapsed: impl Fn(&Path, ChangeGroup) -> bool,
        inclusion: &Inclusion,
    ) -> Self {
        let mut repositories: Vec<_> = changes.iter().collect();
        repositories.sort_by(|a, b| a.0.cmp(b.0));
        let several = repositories.len() > 1;
        let mut list = Self::default();
        for (work_tree, status) in repositories {
            list.repositories.push((work_tree.clone(), status.branch.clone()));
            let row = |kind| ChangeRow { repository: work_tree.clone(), kind };
            if several {
                list.rows.push(row(ChangeRowKind::Repository { branch: status.branch.clone() }));
            }
            for group in ChangeGroup::ALL {
                let mut files: Vec<(&PathBuf, FileStatus)> = status
                    .files
                    .iter()
                    .filter(|(_, status)| ChangeGroup::of(**status) == group)
                    .map(|(path, status)| (path, *status))
                    .collect();
                if files.is_empty() {
                    continue;
                }
                list.files += files.len();
                // By name, then by folder, as people look for them.
                files.sort_by(|(a, _), (b, _)| {
                    natural_order(&file_name(a), &file_name(b)).then_with(|| a.cmp(b))
                });
                let expanded = !collapsed(work_tree, group);
                let included =
                    files.iter().filter(|(path, status)| inclusion.includes(path, *status)).count();
                let check = match included {
                    _ if group == ChangeGroup::Conflicts => Check::Disabled,
                    0 => Check::None,
                    n if n == files.len() => Check::All,
                    _ => Check::Some,
                };
                let kind = ChangeRowKind::Group { group, files: files.len(), expanded, check };
                list.rows.push(row(kind));
                if expanded {
                    list.rows.extend(files.into_iter().map(|(path, status)| {
                        let included = inclusion.includes(path, status);
                        row(ChangeRowKind::File { path: path.clone(), status, included })
                    }));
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

    #[must_use]
    pub fn position(&self, key: &RowKey) -> Option<usize> {
        self.rows.iter().position(|row| row.key() == *key)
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
                ChangeRowKind::File { path, .. } => file_name(path),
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
        let list = ChangeList::build(&changes, |_, _| false, &Inclusion::default());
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
        let list = ChangeList::build(&changes, |_, group| group == ChangeGroup::Changes, &none);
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
        let list = ChangeList::build(&changes, |_, _| false, &inclusion);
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
    fn several_repositories_head_their_groups() {
        let changes = changes(&[("/r", &[("/r/a.rs", FileStatus::Modified)]), ("/q", &[])]);
        let list = ChangeList::build(&changes, |_, _| false, &Inclusion::default());
        assert_eq!(shown(&list), ["repo /q", "repo /r", "Changes 1", "a.rs"]);
    }
}
