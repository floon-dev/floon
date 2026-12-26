//! Folders as the engine lists them, what version control says about
//! their files, and the tree a file browser shows of them: roots, the
//! folders unfolded below them, and what to watch.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use serde::{Deserialize, Serialize};

use crate::{Operation, Unpublished, Upstream};

/// What a folder contains, sorted for display: folders first, then files,
/// each by name as people read them ("file2" before "file10").
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Folder {
    pub entries: Vec<FolderEntry>,
    /// Why the folder could not be read, e.g. that access is denied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct FolderEntry {
    pub name: String,
    pub kind: EntryKind,
    /// Left out of version control, e.g. by `.gitignore`.
    #[serde(default)]
    pub ignored: bool,
    /// A symbolic link to what `kind` says.
    #[serde(default)]
    pub link: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    Folder,
    File,
}

/// The listings a user interface received, by folder.
pub type Listings = HashMap<PathBuf, Arc<Folder>>;

/// How a file differs from what git last committed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FileStatus {
    Modified,
    /// New, and added to the index.
    Added,
    /// New, and not added.
    Untracked,
    /// Moved or renamed, maybe changed too.
    Renamed,
    /// Gone from the folder, so not shown.
    Deleted,
    /// Changed on both sides of a merge.
    Conflicted,
}

/// What git says about the files of one repository that differ from its
/// last commit.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct GitStatus {
    /// By absolute path; a folder ends up here when nothing in it is
    /// tracked.
    pub files: HashMap<PathBuf, FileStatus>,
    /// The branch checked out, or the short commit hash when detached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// The commit checked out, by its full hash; none before the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    /// No branch is checked out: `branch` is a commit.
    #[serde(default)]
    pub detached: bool,
    /// How the branch stands against the one it tracks, if it tracks one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream: Option<Upstream>,
    /// Without an upstream, the commits a push would publish, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unpublished: Option<Unpublished>,
    /// What git is in the middle of, if anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation: Option<Operation>,
}

impl GitStatus {
    /// The status of `path`: its own, or that of the untracked folder it
    /// is in. Only what git names is marked; folders above a changed file
    /// are not, like in editors.
    #[must_use]
    pub fn of(&self, path: &Path) -> Option<FileStatus> {
        if let Some(status) = self.files.get(path) {
            return Some(*status);
        }
        path.ancestors()
            .skip(1)
            .find_map(|folder| self.files.get(folder))
            .filter(|status| **status == FileStatus::Untracked)
            .copied()
    }

    /// The commits to update with and to push, `(behind, ahead)`: none
    /// to update with while the branch is unpublished or its upstream is
    /// gone.
    #[must_use]
    pub fn commits_to_sync(&self) -> (usize, usize) {
        if let Some(unpublished) = &self.unpublished {
            return (0, unpublished.commits);
        }
        match &self.upstream {
            Some(upstream) if !upstream.gone => (upstream.behind, upstream.ahead),
            _ => (0, 0),
        }
    }
}

/// What a user interface knows of version control: the status of each
/// repository, by its work tree.
pub type Changes = HashMap<PathBuf, Arc<GitStatus>>;

/// The status of `path`, from the innermost repository it is in.
fn row_status(path: &Path, changes: &Changes) -> Option<FileStatus> {
    let (_, status) = changes
        .iter()
        .filter(|(work_tree, _)| path.starts_with(work_tree))
        .max_by_key(|(work_tree, _)| work_tree.as_os_str().len())?;
    status.of(path)
}

/// A row of the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeRow {
    pub path: PathBuf,
    pub name: String,
    /// Levels below the roots, which are at 0.
    pub depth: usize,
    pub kind: RowKind,
    /// Left out of version control, itself or a folder above it.
    pub ignored: bool,
    pub link: bool,
    /// What version control says about it.
    pub status: Option<FileStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowKind {
    /// A folder shown at the top: where terminals of the tab are.
    Root {
        expanded: bool,
    },
    Folder {
        expanded: bool,
    },
    File,
    /// Stands for the entries of a folder not listed yet.
    Loading,
    /// Stands for the entries of a folder that could not be read.
    Unreadable(String),
}

impl TreeRow {
    /// Whether the row is a folder, which unfolds.
    #[must_use]
    pub fn is_folder(&self) -> bool {
        matches!(self.kind, RowKind::Root { .. } | RowKind::Folder { .. })
    }

    #[must_use]
    pub fn expanded(&self) -> bool {
        matches!(self.kind, RowKind::Root { expanded: true } | RowKind::Folder { expanded: true })
    }

    /// Whether the row stands for an entry of the file system.
    #[must_use]
    pub fn is_entry(&self) -> bool {
        !matches!(self.kind, RowKind::Loading | RowKind::Unreadable(_))
    }
}

/// The tree below `roots`, and the folders it shows the entries of, which
/// are those to list and watch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tree {
    pub rows: Vec<TreeRow>,
    pub folders: Vec<PathBuf>,
}

impl Tree {
    /// Builds the tree. `expanded` tells whether a folder is unfolded,
    /// given whether it would be by default: roots are, others are not.
    #[must_use]
    pub fn build(
        roots: &[PathBuf],
        listings: &Listings,
        changes: &Changes,
        expanded: impl Fn(&Path, bool) -> bool,
    ) -> Self {
        let mut tree = Self::default();
        let sources = Sources { listings, changes, expanded: &expanded };
        for root in roots {
            let open = expanded(root, true);
            tree.rows.push(TreeRow {
                path: root.clone(),
                name: folder_name(root),
                depth: 0,
                kind: RowKind::Root { expanded: open },
                ignored: false,
                link: false,
                status: row_status(root, changes),
            });
            if open {
                tree.add_entries(root, 1, false, &sources);
            }
        }
        tree
    }

    fn add_entries<F: Fn(&Path, bool) -> bool>(
        &mut self,
        folder: &Path,
        depth: usize,
        ignored: bool,
        sources: &Sources<'_, F>,
    ) {
        let Sources { listings, changes, expanded } = *sources;
        self.folders.push(folder.to_owned());
        let placeholder = |kind| TreeRow {
            path: folder.to_owned(),
            name: String::new(),
            depth,
            kind,
            ignored,
            link: false,
            status: None,
        };
        let Some(listing) = listings.get(folder) else {
            self.rows.push(placeholder(RowKind::Loading));
            return;
        };
        if let Some(error) = &listing.error {
            self.rows.push(placeholder(RowKind::Unreadable(error.clone())));
            return;
        }
        for entry in &listing.entries {
            let path = folder.join(&entry.name);
            let ignored = ignored || entry.ignored;
            let open = entry.kind == EntryKind::Folder && expanded(&path, false);
            self.rows.push(TreeRow {
                path: path.clone(),
                name: entry.name.clone(),
                depth,
                kind: match entry.kind {
                    EntryKind::Folder => RowKind::Folder { expanded: open },
                    EntryKind::File => RowKind::File,
                },
                ignored,
                link: entry.link,
                status: row_status(&path, changes),
            });
            if open {
                self.add_entries(&path, depth + 1, ignored, sources);
            }
        }
    }

    /// The row of `path`, if shown.
    #[must_use]
    pub fn position(&self, path: &Path) -> Option<usize> {
        self.rows.iter().position(|row| row.is_entry() && row.path == path)
    }

    /// The row of the folder that holds the row at `index`.
    #[must_use]
    pub fn parent(&self, index: usize) -> Option<usize> {
        let depth = self.rows.get(index)?.depth;
        self.rows[..index].iter().rposition(|row| row.depth < depth)
    }
}

/// What a tree is built from.
struct Sources<'a, F> {
    listings: &'a Listings,
    changes: &'a Changes,
    expanded: &'a F,
}

/// The last part of a path, or all of it for `/`.
fn folder_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.to_string_lossy().into_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// Orders names as people read them: case aside, and numbers by value.
#[must_use]
pub fn natural_order(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let number = |chars: &mut std::iter::Peekable<std::str::Chars<'_>>| {
                    let mut digits = String::new();
                    while let Some(c) = chars.peek().copied().filter(char::is_ascii_digit) {
                        digits.push(c);
                        chars.next();
                    }
                    digits
                };
                let (x, y) = (number(&mut a), number(&mut b));
                let (x_trimmed, y_trimmed) = (x.trim_start_matches('0'), y.trim_start_matches('0'));
                let order = x_trimmed
                    .len()
                    .cmp(&y_trimmed.len())
                    .then_with(|| x_trimmed.cmp(y_trimmed))
                    .then_with(|| x.len().cmp(&y.len()));
                if order.is_ne() {
                    return order;
                }
            }
            (Some(x), Some(y)) => {
                let order = x.to_lowercase().cmp(y.to_lowercase());
                if order.is_ne() {
                    return order;
                }
                a.next();
                b.next();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Unpublished, Upstream};

    #[test]
    fn commits_to_sync_follow_the_upstream_unless_unpublished_or_gone() {
        let upstream = |gone| Upstream { name: "origin/main".into(), ahead: 2, behind: 14, gone };
        let status =
            |upstream, unpublished| GitStatus { upstream, unpublished, ..GitStatus::default() };
        assert_eq!(status(Some(upstream(false)), None).commits_to_sync(), (14, 2));
        assert_eq!(status(Some(upstream(true)), None).commits_to_sync(), (0, 0));
        let unpublished = Unpublished { remote: "origin".into(), commits: 3 };
        assert_eq!(status(None, Some(unpublished)).commits_to_sync(), (0, 3));
        assert_eq!(GitStatus::default().commits_to_sync(), (0, 0));
    }

    fn entry(name: &str, kind: EntryKind) -> FolderEntry {
        FolderEntry { name: name.into(), kind, ignored: name == "target", link: false }
    }

    #[test]
    fn files_show_their_status_and_folders_only_their_own() {
        let status = GitStatus {
            files: HashMap::from([
                (PathBuf::from("/r/src/main.rs"), FileStatus::Modified),
                (PathBuf::from("/r/new"), FileStatus::Untracked),
            ]),
            ..GitStatus::default()
        };
        assert_eq!(status.of(Path::new("/r/src/main.rs")), Some(FileStatus::Modified));
        // Everything in an untracked folder is untracked.
        assert_eq!(status.of(Path::new("/r/new")), Some(FileStatus::Untracked));
        assert_eq!(status.of(Path::new("/r/new/deep/a.txt")), Some(FileStatus::Untracked));
        assert_eq!(status.of(Path::new("/r/src/lib.rs")), None);
        let changes = Changes::from([(PathBuf::from("/r"), Arc::new(status))]);
        // A folder holding a changed file is not marked.
        assert_eq!(row_status(Path::new("/r/src"), &changes), None);
        assert_eq!(row_status(Path::new("/elsewhere/new"), &changes), None);
    }

    #[test]
    fn names_sort_like_people_read_them() {
        let mut names = vec!["file10", "File2", "file1", "b", "A", "file02"];
        names.sort_by(|a, b| natural_order(a, b));
        assert_eq!(names, ["A", "b", "file1", "File2", "file02", "file10"]);
    }

    #[test]
    fn the_tree_shows_unfolded_folders_and_what_is_not_listed_yet() {
        let root = PathBuf::from("/p");
        let mut listings = Listings::new();
        listings.insert(
            root.clone(),
            Arc::new(Folder {
                entries: vec![
                    entry("src", EntryKind::Folder),
                    entry("target", EntryKind::Folder),
                    entry("README.md", EntryKind::File),
                ],
                error: None,
            }),
        );
        let open = [PathBuf::from("/p/src"), PathBuf::from("/p/target")];
        let tree = Tree::build(
            std::slice::from_ref(&root),
            &listings,
            &Changes::new(),
            |path, default| default || open.iter().any(|o| o == path),
        );
        let rows: Vec<_> =
            tree.rows.iter().map(|r| (r.depth, r.name.as_str(), r.ignored)).collect();
        assert_eq!(
            rows,
            [
                (0, "p", false),
                (1, "src", false),
                (2, "", false),
                (1, "target", true),
                (2, "", true),
                (1, "README.md", false)
            ]
        );
        assert_eq!(tree.rows[2].kind, RowKind::Loading);
        assert_eq!(tree.folders, [root, open[0].clone(), open[1].clone()]);
        assert_eq!(tree.parent(5), Some(0));
        assert_eq!(tree.position(Path::new("/p/README.md")), Some(5));
    }
}
