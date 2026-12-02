//! Git: the current branch of a folder, read directly from `.git` (no
//! `git` process, so it is cheap enough to sample every second), and what
//! changed in a repository, which takes `git status`.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use protocol::FileStatus;

/// Branch checked out in the repository containing `dir`, or the short
/// commit hash when detached. `None` outside of repositories.
pub(crate) fn branch(dir: &Path) -> Option<String> {
    let head = std::fs::read_to_string(git_dir(dir)?.join("HEAD")).ok()?;
    let head = head.trim();
    match head.strip_prefix("ref: ") {
        Some(reference) => {
            Some(reference.strip_prefix("refs/heads/").unwrap_or(reference).to_owned())
        }
        None => head.get(..7).map(str::to_owned),
    }
}

/// The `.git` folder of the repository containing `dir`.
fn git_dir(dir: &Path) -> Option<PathBuf> {
    repository(dir).map(|repository| repository.git_dir)
}

/// A repository: where its files are checked out, and where git keeps
/// what it knows about them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Repository {
    pub(crate) work_tree: PathBuf,
    pub(crate) git_dir: PathBuf,
}

/// The repository containing `dir`; follows the `gitdir:` file of
/// worktrees and submodules.
pub(crate) fn repository(dir: &Path) -> Option<Repository> {
    dir.ancestors().find_map(|folder| {
        let dot_git = folder.join(".git");
        let git_dir = if dot_git.is_dir() {
            dot_git
        } else {
            let link = std::fs::read_to_string(&dot_git).ok()?;
            let target = PathBuf::from(link.strip_prefix("gitdir:")?.trim());
            if target.is_absolute() { target } else { folder.join(target) }
        };
        Some(Repository { work_tree: folder.to_owned(), git_dir })
    })
}

/// What differs from the last commit in the repository checked out at
/// `work_tree`, by absolute path. Untracked folders are listed as a whole.
/// Takes no lock, so that it never gets in the way of the user's git.
pub(crate) fn status(work_tree: &Path) -> std::io::Result<HashMap<PathBuf, FileStatus>> {
    let output = Command::new("git")
        .arg("-C")
        .arg(work_tree)
        .args(["--no-optional-locks", "status", "--porcelain=v1", "-z", "--untracked-files=normal"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()?;
    if !output.status.success() {
        return Err(std::io::Error::other(format!("git status failed: {}", output.status)));
    }
    Ok(parse_status(work_tree, &output.stdout))
}

/// Reads `git status --porcelain=v1 -z`: entries of two status letters, a
/// space and a path relative to the work tree; a rename is followed by
/// the path it had.
fn parse_status(work_tree: &Path, output: &[u8]) -> HashMap<PathBuf, FileStatus> {
    let mut files = HashMap::new();
    let mut entries = output.split(|byte| *byte == 0).filter(|entry| !entry.is_empty());
    while let Some(entry) = entries.next() {
        let (Some(&[x, y]), Some(path)) = (entry.get(..2), entry.get(3..)) else { continue };
        if matches!(x, b'R' | b'C') {
            entries.next();
        }
        let status = match (x, y) {
            (b'U', _) | (_, b'U') | (b'A', b'A') | (b'D', b'D') => FileStatus::Conflicted,
            (b'?', b'?') => FileStatus::Untracked,
            (b'!', b'!') => continue,
            (b'A', _) => FileStatus::Added,
            (b'R' | b'C', _) => FileStatus::Renamed,
            (b'D', _) | (_, b'D') => FileStatus::Deleted,
            _ => FileStatus::Modified,
        };
        let path = String::from_utf8_lossy(path);
        files.insert(work_tree.join(path.trim_end_matches('/')), status);
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branches_and_detached_heads_are_read() {
        let repo = tempfile::tempdir().unwrap();
        let git = repo.path().join(".git");
        std::fs::create_dir(&git).unwrap();
        std::fs::write(git.join("HEAD"), "ref: refs/heads/feature/x\n").unwrap();
        let nested = repo.path().join("src/deep");
        std::fs::create_dir_all(&nested).unwrap();
        assert_eq!(branch(&nested).as_deref(), Some("feature/x"));

        std::fs::write(git.join("HEAD"), "0123456789abcdef\n").unwrap();
        assert_eq!(branch(repo.path()).as_deref(), Some("0123456"));
    }

    #[test]
    fn status_says_how_each_file_changed() {
        let output =
            b" M src/main.rs\0A  new.rs\0?? scratch/\0R  to.rs\0from.rs\0UU both.rs\0 D gone.rs\0";
        let files = parse_status(Path::new("/r"), output);
        let status = |path: &str| files.get(Path::new(path)).copied();
        assert_eq!(status("/r/src/main.rs"), Some(FileStatus::Modified));
        assert_eq!(status("/r/new.rs"), Some(FileStatus::Added));
        assert_eq!(status("/r/scratch"), Some(FileStatus::Untracked));
        assert_eq!(status("/r/to.rs"), Some(FileStatus::Renamed));
        assert_eq!(status("/r/from.rs"), None);
        assert_eq!(status("/r/both.rs"), Some(FileStatus::Conflicted));
        assert_eq!(status("/r/gone.rs"), Some(FileStatus::Deleted));
    }

    #[test]
    fn status_reads_a_real_repository() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path().canonicalize().unwrap();
        let git = |args: &[&str]| {
            Command::new("git").arg("-C").arg(&root).args(args).output().unwrap().status.success()
        };
        if !git(&["init", "-q"]) {
            return; // No git here.
        }
        std::fs::write(root.join("new.txt"), "").unwrap();
        let files = status(&root).unwrap();
        assert_eq!(files.get(&root.join("new.txt")), Some(&FileStatus::Untracked));
        assert_eq!(repository(&root).map(|r| r.work_tree), Some(root.clone()));
    }

    #[test]
    fn worktrees_follow_their_gitdir() {
        let root = tempfile::tempdir().unwrap();
        let real = root.path().join("main/.git/worktrees/wt");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("HEAD"), "ref: refs/heads/wt-branch\n").unwrap();
        let worktree = root.path().join("wt");
        std::fs::create_dir(&worktree).unwrap();
        std::fs::write(worktree.join(".git"), format!("gitdir: {}\n", real.display())).unwrap();
        assert_eq!(branch(&worktree).as_deref(), Some("wt-branch"));
    }
}
