//! Git: the current branch of a folder, read directly from `.git` (no
//! `git` process, so it is cheap enough to sample every second); what
//! changed in a repository and how its branch stands, which takes
//! `git status`; and the safe operations of [`ops`] with their diffs.

pub(crate) mod branches;
#[cfg(test)]
mod branches_tests;
pub(crate) mod commits;
mod copy;
pub(crate) mod diff;
#[cfg_attr(not(test), expect(dead_code, reason = "session sync's engine uses it"))]
pub(crate) mod local_copy;
#[cfg(test)]
mod local_copy_tests;
pub(crate) mod ops;
#[cfg(test)]
mod ops_tests;
mod run;
mod sign_in;
pub(crate) mod words;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use protocol::{Described, FileStatus, GitStatus, Operation, Remote, Unpublished, Upstream};

pub use copy::{copy_repository, newest_commit, pushed};
pub(crate) use run::{Git, Network};
pub use sign_in::sign_in;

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

/// What is checked out in the repository containing `dir`, and its remotes.
pub(crate) fn describe(dir: &Path) -> Result<Described, String> {
    let folder = repository(dir).ok_or("There is no git repository")?.work_tree;
    let git = |args: &[&str]| Git::new(&folder).args(args).read();
    let known = |args: &[&str]| git(args).ok().filter(|said| !said.is_empty());
    let branch = known(&["symbolic-ref", "--short", "--quiet", "HEAD"]);
    let head = known(&["rev-parse", "--verify", "--quiet", "HEAD"]);
    let mut remotes = read_remotes(&git(&["remote", "-v"])?);
    let first = branch.as_deref().and_then(|branch| ops::push_remote(&folder, branch));
    remotes.sort_by_key(|remote| Some(&remote.name) != first.as_ref());
    Ok(Described { folder, branch, head, remotes })
}

/// Reads `git remote -v`: a line for fetching and one for pushing, each
/// `name<tab>address (what for)`.
fn read_remotes(printed: &str) -> Vec<Remote> {
    let read = |line: &str| {
        let (name, address) = line.strip_suffix(" (fetch)")?.split_once('\t')?;
        Some(Remote { name: name.to_owned(), address: without_password(address) })
    };
    printed.lines().filter_map(read).collect()
}

/// `address` without who signs in there, which may be a token; over ssh the
/// name before the `@` is part of where it is.
fn without_password(address: &str) -> String {
    let web = address.split_once("://").filter(|(scheme, _)| scheme.starts_with("http"));
    let Some((scheme, rest)) = web else { return address.to_owned() };
    let host = rest.split('/').next().unwrap_or(rest);
    let from = host.rfind('@').map_or(0, |at| at + 1);
    format!("{scheme}://{}", &rest[from..])
}

/// What git is in the middle of in the repository whose git folder is
/// `git_dir`, by the files it keeps meanwhile.
pub(crate) fn operation(git_dir: &Path) -> Option<Operation> {
    let has = |name: &str| git_dir.join(name).exists();
    if has("rebase-merge") || has("rebase-apply") {
        Some(Operation::Rebase)
    } else if has("MERGE_HEAD") {
        Some(Operation::Merge)
    } else if has("CHERRY_PICK_HEAD") {
        Some(Operation::CherryPick)
    } else if has("REVERT_HEAD") {
        Some(Operation::Revert)
    } else if has("BISECT_LOG") {
        Some(Operation::Bisect)
    } else {
        None
    }
}

/// What `git status` says of a repository.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Report {
    pub(crate) status: GitStatus,
    /// Where renamed files were before, by where they are.
    pub(crate) origins: HashMap<PathBuf, PathBuf>,
}

impl Report {
    /// The branch checked out, unless detached.
    pub(crate) fn branch(&self) -> Option<&str> {
        self.status.branch.as_deref().filter(|_| !self.status.detached)
    }
}

/// What differs from the last commit in the repository checked out at
/// `work_tree`, by absolute path, and how its branch stands. Untracked
/// files are listed one by one, like editors list them for a commit.
/// Takes no lock, so that it never gets in the way of the user's git.
pub(crate) fn status(work_tree: &Path) -> std::io::Result<Report> {
    let output = Git::new(work_tree)
        .args([
            "--no-optional-locks",
            "status",
            "--porcelain=v2",
            "-z",
            "--branch",
            "--untracked-files=all",
        ])
        .output()?;
    let mut status = parse_status(work_tree, &output.stdout);
    status.status.operation = repository(work_tree).and_then(|r| operation(&r.git_dir));
    status.status.unpublished = unpublished(work_tree, &status);
    Ok(status)
}

/// For a branch that tracks none, the commits pushing it would publish:
/// those on no branch of the remote it would go to, as the push plans.
fn unpublished(work_tree: &Path, report: &Report) -> Option<Unpublished> {
    if report.status.upstream.is_some() || report.status.head.is_none() {
        return None;
    }
    let remote = ops::push_remote(work_tree, report.branch()?)?;
    let count = Git::new(work_tree)
        .args(["rev-list", "--count", "HEAD", "--not"])
        .arg(format!("--remotes={remote}"))
        .arg("--")
        .read()
        .ok()?;
    let commits = count.trim().parse().ok().filter(|commits| *commits > 0)?;
    Some(Unpublished { remote, commits })
}

/// Reads `git status --porcelain=v2 -z --branch`: headers on the branch
/// (`# branch.head main`), then an entry per file: its kind (`1` changed,
/// `2` renamed or copied, `u` unmerged, `?` untracked, `!` ignored), two
/// status letters (the index's, then the work tree's; `.` for none), and
/// fields up to its path, relative to the work tree. A rename is followed
/// by the path it had.
///
/// Like editors, it says how the files on disk differ from the last
/// commit, whatever is staged: a file added and then deleted is no change
/// at all, and one renamed and then deleted is its old path gone.
fn parse_status(work_tree: &Path, output: &[u8]) -> Report {
    let mut parsed = Report::default();
    let mut ahead_behind = None;
    let path_of = |path: &[u8]| {
        let path = String::from_utf8_lossy(path);
        work_tree.join(path.trim_end_matches('/'))
    };
    let mut entries = output.split(|byte| *byte == 0).filter(|entry| !entry.is_empty());
    while let Some(entry) = entries.next() {
        // Fields before the path, by kind of entry.
        let fields = match entry.first() {
            Some(b'#') => {
                let header = String::from_utf8_lossy(entry);
                read_header(&header, &mut parsed, &mut ahead_behind);
                continue;
            }
            Some(b'1') => 8,
            Some(b'2') => 9,
            Some(b'u') => 10,
            Some(b'?') => 1,
            _ => continue,
        };
        let mut parts = entry.splitn(fields + 1, |byte| *byte == b' ');
        let kind = parts.next().unwrap_or_default();
        let letters =
            if kind == b"?" { b"??".as_slice() } else { parts.next().unwrap_or_default() };
        let Some(path) = parts.nth(fields.saturating_sub(2)) else { continue };
        let from = if kind == b"2" { entries.next() } else { None };
        let (x, y) = match letters {
            [x, y] => (*x, *y),
            _ => continue,
        };
        let Some(status) = file_status(kind == b"u", x, y) else {
            // Renamed, then deleted: its old path is what is gone.
            if (x, y) == (b'R', b'D')
                && let Some(from) = from
            {
                parsed.status.files.insert(path_of(from), FileStatus::Deleted);
            }
            continue;
        };
        let path = path_of(path);
        if let Some(from) = from {
            parsed.origins.insert(path.clone(), path_of(from));
        }
        parsed.status.files.insert(path, status);
    }
    if let Some(upstream) = &mut parsed.status.upstream {
        match ahead_behind {
            Some((ahead, behind)) => (upstream.ahead, upstream.behind) = (ahead, behind),
            None => upstream.gone = true,
        }
    }
    parsed
}

/// How a file differs from the last commit, by its two status letters;
/// `None` where nothing on disk differs.
fn file_status(unmerged: bool, x: u8, y: u8) -> Option<FileStatus> {
    Some(match (x, y) {
        _ if unmerged => FileStatus::Conflicted,
        (b'?', b'?') => FileStatus::Untracked,
        // Added, copied or renamed, then deleted: nothing on disk.
        (b'A' | b'C' | b'R', b'D') => return None,
        (_, b'D') | (b'D', _) => FileStatus::Deleted,
        (b'A', _) => FileStatus::Added,
        (b'R' | b'C', _) => FileStatus::Renamed,
        _ => FileStatus::Modified,
    })
}

/// Reads a `# branch.…` header.
fn read_header(header: &str, parsed: &mut Report, ahead_behind: &mut Option<(usize, usize)>) {
    let Some((key, value)) = header.trim_start_matches("# ").split_once(' ') else { return };
    match key {
        "branch.oid" if value != "(initial)" => parsed.status.head = Some(value.to_owned()),
        "branch.head" if value == "(detached)" => parsed.status.detached = true,
        "branch.head" => parsed.status.branch = Some(value.to_owned()),
        "branch.upstream" => {
            parsed.status.upstream =
                Some(Upstream { name: value.to_owned(), ..Upstream::default() });
        }
        "branch.ab" => {
            let mut counts = value.split(' ').map(|n| n.trim_start_matches(['+', '-']).parse());
            if let (Some(Ok(ahead)), Some(Ok(behind))) = (counts.next(), counts.next()) {
                *ahead_behind = Some((ahead, behind));
            }
        }
        _ => {}
    }
    // Detached, the branch is named by its commit.
    if parsed.status.detached && parsed.status.branch.is_none() {
        parsed.status.branch =
            parsed.status.head.as_ref().and_then(|head| head.get(..7)).map(str::to_owned);
    }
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

    const H: &str = "0123456789abcdef0123456789abcdef01234567";

    /// An entry of kind `1` or `2` with `letters`.
    fn entry(kind: char, letters: &str, path: &str) -> String {
        let score = if kind == '2' { " R100" } else { "" };
        format!("{kind} {letters} N... 100644 100644 100644 {H} {H}{score} {path}\0")
    }

    #[test]
    fn status_says_how_each_file_changed() {
        let output = [
            format!("# branch.oid {H}\0# branch.head main\0"),
            "# branch.upstream origin/main\0# branch.ab +2 -3\0".to_owned(),
            entry('1', ".M", "src/main.rs"),
            entry('1', "A.", "new.rs"),
            "? scratch/a b.txt\0".to_owned(),
            entry('2', "R.", "to.rs\0from.rs"),
            format!("u UU N... 100644 100644 100644 100644 {H} {H} {H} both.rs\0"),
            entry('1', ".D", "gone.rs"),
            entry('1', "AD", "staged_then_deleted.rs"),
            entry('2', "RD", "moved.rs\0moved_from.rs"),
            entry('1', "MD", "edited_then_deleted.rs"),
        ]
        .concat();
        let parsed = parse_status(Path::new("/r"), output.as_bytes());
        let files = &parsed.status.files;
        let status = |path: &str| files.get(Path::new(path)).copied();
        assert_eq!(status("/r/src/main.rs"), Some(FileStatus::Modified));
        assert_eq!(status("/r/new.rs"), Some(FileStatus::Added));
        assert_eq!(status("/r/scratch/a b.txt"), Some(FileStatus::Untracked));
        assert_eq!(status("/r/to.rs"), Some(FileStatus::Renamed));
        assert_eq!(status("/r/from.rs"), None);
        assert_eq!(parsed.origins[Path::new("/r/to.rs")], Path::new("/r/from.rs"));
        assert_eq!(status("/r/both.rs"), Some(FileStatus::Conflicted));
        assert_eq!(status("/r/gone.rs"), Some(FileStatus::Deleted));
        // Only the files on disk count against the last commit.
        assert_eq!(status("/r/staged_then_deleted.rs"), None);
        assert_eq!(status("/r/moved.rs"), None);
        assert_eq!(status("/r/moved_from.rs"), Some(FileStatus::Deleted));
        assert_eq!(status("/r/edited_then_deleted.rs"), Some(FileStatus::Deleted));
        assert_eq!(parsed.status.branch.as_deref(), Some("main"));
        assert_eq!(parsed.status.head.as_deref(), Some(H));
        let upstream = parsed.status.upstream.unwrap();
        assert_eq!(
            (upstream.name.as_str(), upstream.ahead, upstream.behind),
            ("origin/main", 2, 3)
        );
    }

    #[test]
    fn detached_heads_and_gone_upstreams_are_told() {
        let output = format!("# branch.oid {H}\0# branch.head (detached)\0");
        let parsed = parse_status(Path::new("/r"), output.as_bytes());
        assert!(parsed.status.detached);
        assert_eq!(parsed.status.branch.as_deref(), Some("0123456"));
        assert_eq!(parsed.branch(), None);

        let output = "# branch.oid (initial)\0# branch.head main\0# branch.upstream origin/main\0";
        let parsed = parse_status(Path::new("/r"), output.as_bytes());
        assert_eq!(parsed.status.head, None);
        assert!(parsed.status.upstream.unwrap().gone);
    }

    #[test]
    fn remotes_are_told_without_a_password() {
        let printed = "origin\thttps://ada:to@ken@github.com/ada/shop.git (fetch)\n\
                       origin\thttps://github.com/ada/shop.git (push)\n\
                       fork\tgit@github.com:bob/shop.git (fetch)\n\
                       fork\tgit@github.com:bob/shop.git (push)";
        let remotes = read_remotes(printed);
        let told: Vec<_> = remotes.iter().map(|r| (r.name.as_str(), r.address.as_str())).collect();
        let web = "https://github.com/ada/shop.git";
        assert_eq!(told, [("origin", web), ("fork", "git@github.com:bob/shop.git")]);
    }

    #[test]
    fn status_reads_a_real_repository() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path().canonicalize().unwrap();
        if !Git::new(&root).args(["init", "-q"]).succeeds() {
            return; // No git here.
        }
        std::fs::write(root.join("new.txt"), "").unwrap();
        let parsed = status(&root).unwrap();
        assert_eq!(parsed.status.files.get(&root.join("new.txt")), Some(&FileStatus::Untracked));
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

    #[test]
    fn operations_in_progress_are_found() {
        let git_dir = tempfile::tempdir().unwrap();
        assert_eq!(operation(git_dir.path()), None);
        std::fs::write(git_dir.path().join("MERGE_HEAD"), H).unwrap();
        assert_eq!(operation(git_dir.path()), Some(Operation::Merge));
        std::fs::create_dir(git_dir.path().join("rebase-merge")).unwrap();
        assert_eq!(operation(git_dir.path()), Some(Operation::Rebase));
    }
}
