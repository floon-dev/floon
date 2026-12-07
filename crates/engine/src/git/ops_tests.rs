//! The operations against real repositories: a bare remote and two clones
//! of it, `here` (where floon works) and `there` (someone else).

use std::path::{Path, PathBuf};

use protocol::{DiffSource, FileStatus, LineKind, Operation, Refusal};

use super::{
    Git, diff,
    ops::{self, Stop},
};

pub(super) struct Repos {
    _dir: tempfile::TempDir,
    pub(super) here: PathBuf,
    pub(super) there: PathBuf,
}

/// Runs git in `dir`; panics if it fails.
pub(super) fn git(dir: &Path, args: &[&str]) -> String {
    Git::new(dir).args(args).read().unwrap_or_else(|err| panic!("git {args:?}: {err}"))
}

/// Settings that keep the user's own (signing, hooks) out of the tests.
fn configure(dir: &Path) {
    for (key, value) in [
        ("user.name", "Test"),
        ("user.email", "test@example.com"),
        ("commit.gpgsign", "false"),
        ("core.hooksPath", "/dev/null"),
        ("pull.rebase", "false"),
    ] {
        git(dir, &["config", key, value]);
    }
}

pub(super) fn write(dir: &Path, file: &str, text: &str) {
    let path = dir.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

pub(super) fn commit_all(dir: &Path, message: &str) {
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", message]);
}

/// A remote with one commit on `main`, cloned twice. `None` without git
/// 2.38 or newer.
pub(super) fn repos() -> Option<Repos> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let remote = root.join("remote.git");
    std::fs::create_dir(&remote).unwrap();
    if !Git::new(&remote).args(["init", "-q", "--bare", "-b", "main"]).succeeds() {
        return None;
    }
    let seed = root.join("seed");
    std::fs::create_dir(&seed).unwrap();
    git(&seed, &["init", "-q", "-b", "main"]);
    configure(&seed);
    write(&seed, "a.txt", "one\ntwo\nthree\n");
    write(&seed, "b.txt", "b\n");
    commit_all(&seed, "first");
    git(&seed, &["remote", "add", "origin", remote.to_str().unwrap()]);
    git(&seed, &["push", "-q", "-u", "origin", "main"]);
    let clone = |name: &str| {
        git(&root, &["clone", "-q", remote.to_str().unwrap(), name]);
        let dir = root.join(name);
        configure(&dir);
        dir
    };
    let (here, there) = (clone("here"), clone("there"));
    Some(Repos { _dir: dir, here, there })
}

pub(super) fn refusal<T: std::fmt::Debug>(result: Result<T, Stop>) -> Refusal {
    match result {
        Err(Stop::Refused(refusal)) => refusal,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// Someone else commits `file` and pushes.
fn push_from_there(repos: &Repos, file: &str, text: &str) {
    write(&repos.there, file, text);
    commit_all(&repos.there, &format!("change {file}"));
    git(&repos.there, &["push", "-q"]);
}

#[test]
fn updating_moves_the_branch_forward_and_keeps_local_changes() {
    let Some(repos) = repos() else { return };
    push_from_there(&repos, "b.txt", "b2\n");
    // A change here in another file stays.
    write(&repos.here, "a.txt", "local\n");
    let plan = ops::check_update(&repos.here).unwrap().expect("incoming commits");
    assert_eq!((plan.behind, plan.ahead, plan.merges()), (1, 0, false));
    assert_eq!(plan.incoming[0].summary, "change b.txt");
    let done = ops::update(&plan).unwrap();
    assert_eq!(done, "Updated main with 1 commit from origin/main");
    assert_eq!(std::fs::read_to_string(repos.here.join("b.txt")).unwrap(), "b2\n");
    assert_eq!(std::fs::read_to_string(repos.here.join("a.txt")).unwrap(), "local\n");
    assert_eq!(ops::check_update(&repos.here).unwrap(), None);
}

#[test]
fn updating_never_overwrites_uncommitted_changes() {
    let Some(repos) = repos() else { return };
    push_from_there(&repos, "a.txt", "theirs\n");
    write(&repos.here, "a.txt", "mine\n");
    let refused = refusal(ops::check_update(&repos.here));
    assert_eq!(refused, Refusal::WouldOverwrite { files: vec![repos.here.join("a.txt")] });
    // An untracked file where one comes in counts too.
    git(&repos.here, &["checkout", "-q", "--", "a.txt"]);
    push_from_there(&repos, "new.txt", "theirs\n");
    write(&repos.here, "new.txt", "mine\n");
    let refused = refusal(ops::check_update(&repos.here));
    assert_eq!(refused, Refusal::WouldOverwrite { files: vec![repos.here.join("new.txt")] });
    assert_eq!(std::fs::read_to_string(repos.here.join("new.txt")).unwrap(), "mine\n");
}

#[test]
fn updating_never_replaces_ignored_files() {
    let Some(repos) = repos() else { return };
    let here = &repos.here;
    std::fs::write(here.join(".git/info/exclude"), "secret.env\n").unwrap();
    write(here, "secret.env", "MY SECRET\n");
    push_from_there(&repos, "secret.env", "theirs\n");
    let plan = ops::check_update(here).unwrap().expect("incoming commits");
    assert!(ops::update(&plan).is_err());
    assert_eq!(std::fs::read_to_string(here.join("secret.env")).unwrap(), "MY SECRET\n");
    assert_eq!(git(here, &["rev-parse", "HEAD"]), plan.head);
}

#[test]
fn a_merge_waits_for_staged_changes_to_be_committed() {
    let Some(repos) = repos() else { return };
    push_from_there(&repos, "b.txt", "theirs\n");
    write(&repos.here, "c.txt", "mine\n");
    commit_all(&repos.here, "mine");
    write(&repos.here, "d.txt", "staged\n");
    git(&repos.here, &["add", "d.txt"]);
    assert_eq!(refusal(ops::check_update(&repos.here)), Refusal::StagedBeforeMerge);
}

#[test]
fn a_branch_tracking_another_name_is_not_pushed_there() {
    let Some(repos) = repos() else { return };
    let here = &repos.here;
    // `git switch -c feature origin/main` tracks main.
    git(here, &["switch", "-q", "-c", "feature", "origin/main"]);
    write(here, "f.txt", "feature\n");
    commit_all(here, "feature");
    let refused = refusal(ops::check_push(here));
    let upstream = "origin/main".to_owned();
    assert_eq!(refused, Refusal::PushElsewhere { branch: "feature".into(), upstream });
    // Unless told to push to the upstream, as git would then.
    git(here, &["config", "push.default", "upstream"]);
    assert_eq!(ops::check_push(here).unwrap().remote_branch, "main");
}

#[test]
fn diverged_branches_merge_only_without_conflicts() {
    let Some(repos) = repos() else { return };
    push_from_there(&repos, "b.txt", "theirs\n");
    write(&repos.here, "c.txt", "mine\n");
    commit_all(&repos.here, "mine");
    let plan = ops::check_update(&repos.here).unwrap().unwrap();
    assert!(plan.merges());
    assert!(ops::update(&plan).unwrap().starts_with("Merged 1 commit from origin/main"));
    let parents = git(&repos.here, &["rev-list", "--parents", "-n", "1", "HEAD"]);
    assert_eq!(parents.split(' ').count(), 3, "a merge commit");

    // Now both change the same line.
    push_from_there(&repos, "a.txt", "one\nTHEIRS\nthree\n");
    write(&repos.here, "a.txt", "one\nMINE\nthree\n");
    commit_all(&repos.here, "mine again");
    let head = git(&repos.here, &["rev-parse", "HEAD"]);
    let refused = refusal(ops::check_update(&repos.here));
    assert_eq!(refused, Refusal::WouldConflict { files: vec![repos.here.join("a.txt")] });
    // Nothing was touched.
    assert_eq!(git(&repos.here, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&repos.here, &["status", "--porcelain"]), "");
}

#[test]
fn an_update_planned_before_the_branch_moved_is_not_carried_out() {
    let Some(repos) = repos() else { return };
    push_from_there(&repos, "b.txt", "theirs\n");
    let plan = ops::check_update(&repos.here).unwrap().unwrap();
    write(&repos.here, "c.txt", "mine\n");
    commit_all(&repos.here, "meanwhile");
    assert_eq!(refusal(ops::update(&plan)), Refusal::Changed);
}

#[test]
fn committing_takes_exactly_the_files_chosen() {
    let Some(repos) = repos() else { return };
    let here = &repos.here;
    write(here, "a.txt", "changed\n");
    write(here, "b.txt", "changed too\n");
    write(here, "new/c.txt", "new\n");
    // Something staged that is not chosen stays staged.
    write(here, "staged.txt", "staged\n");
    git(here, &["add", "staged.txt"]);
    let files = [here.join("a.txt"), here.join("new/c.txt")];
    let done = ops::commit(here, &files, "Two files\n\nWith a body").unwrap();
    assert_eq!(done, "Committed 2 files to main: Two files");
    let committed = git(here, &["show", "--name-only", "--format=", "HEAD"]);
    assert_eq!(committed.lines().collect::<Vec<_>>(), ["a.txt", "new/c.txt"]);
    let status = git(here, &["status", "--porcelain"]);
    assert_eq!(status.lines().collect::<Vec<_>>(), ["M b.txt", "A  staged.txt"]);
    assert_eq!(git(here, &["log", "-1", "--format=%B"]), "Two files\n\nWith a body");
}

#[test]
fn commits_need_a_message_files_and_a_branch() {
    let Some(repos) = repos() else { return };
    let here = &repos.here;
    write(here, "a.txt", "changed\n");
    let files = [here.join("a.txt")];
    assert_eq!(refusal(ops::commit(here, &files, "  \n")), Refusal::EmptyMessage);
    assert_eq!(refusal(ops::commit(here, &[here.join("b.txt")], "m")), Refusal::NothingToCommit);
    git(here, &["checkout", "-q", "--detach"]);
    assert_eq!(refusal(ops::commit(here, &files, "m")), Refusal::Detached);
    git(here, &["checkout", "-q", "main"]);
    let git_dir = here.join(".git");
    std::fs::write(git_dir.join("MERGE_HEAD"), git(here, &["rev-parse", "HEAD"])).unwrap();
    let refused = refusal(ops::commit(here, &files, "m"));
    assert_eq!(refused, Refusal::InProgress { operation: Operation::Merge });
    std::fs::remove_file(git_dir.join("MERGE_HEAD")).unwrap();
}

#[test]
fn pushing_sends_the_commits_and_is_never_forced() {
    let Some(repos) = repos() else { return };
    let here = &repos.here;
    assert_eq!(refusal(ops::check_push(here)), Refusal::NothingToPush);
    write(here, "c.txt", "mine\n");
    commit_all(here, "mine");
    let plan = ops::check_push(here).unwrap();
    assert_eq!((plan.remote.as_str(), plan.remote_branch.as_str()), ("origin", "main"));
    assert_eq!(plan.commits.len(), 1);
    assert!(!plan.new_branch);

    // Someone pushed meanwhile: the push is rejected, nothing forced.
    push_from_there(&repos, "b.txt", "theirs\n");
    let failed = ops::push(&plan);
    assert!(
        matches!(&failed, Err(Stop::Failed(message)) if message.contains("Update")),
        "{failed:?}"
    );
    // Known after a fetch, it is refused before pushing.
    git(here, &["fetch", "-q"]);
    let refused = refusal(ops::check_push(here));
    assert!(matches!(refused, Refusal::Behind { commits: 1, .. }), "{refused:?}");

    let plan = ops::check_update(here).unwrap().unwrap();
    ops::update(&plan).unwrap();
    let plan = ops::check_push(here).unwrap();
    assert_eq!(plan.commits.len(), 2, "the commit and the merge");
    assert_eq!(ops::push(&plan).unwrap(), "Pushed 2 commits to origin/main");
    assert_eq!(refusal(ops::check_push(here)), Refusal::NothingToPush);
}

#[test]
fn a_new_branch_is_pushed_and_tracked() {
    let Some(repos) = repos() else { return };
    let here = &repos.here;
    git(here, &["checkout", "-q", "-b", "feature"]);
    write(here, "f.txt", "feature\n");
    commit_all(here, "feature");
    // Before, its commits to push are counted though it tracks nothing.
    let status = super::status(here).unwrap().status;
    let unpublished = status.unpublished.unwrap();
    assert_eq!((unpublished.remote.as_str(), unpublished.commits), ("origin", 1));
    let plan = ops::check_push(here).unwrap();
    assert!(plan.new_branch);
    assert_eq!(plan.commits.len(), 1);
    assert_eq!(ops::push(&plan).unwrap(), "Pushed feature to origin/feature, a new branch");
    assert_eq!(git(here, &["rev-parse", "--abbrev-ref", "@{upstream}"]), "origin/feature");
    // Updating it is then possible too.
    assert_eq!(ops::check_update(here).unwrap(), None);
    assert_eq!(super::status(here).unwrap().status.unpublished, None);
}

#[test]
fn diffs_show_files_on_disk_and_in_commits() {
    let Some(repos) = repos() else { return };
    let here = &repos.here;
    write(here, "a.txt", "one\n2\nthree\n");
    write(here, "new.txt", "fresh\n");
    let repository = here.clone();
    let source =
        |path: &str| DiffSource::WorkTree { repository: repository.clone(), path: here.join(path) };
    let changed = diff::diff(&source("a.txt")).unwrap();
    assert_eq!(changed.counts(), (1, 1));
    let new = diff::diff(&source("new.txt")).unwrap();
    assert_eq!(new.hunks[0].lines[0].kind, LineKind::Added);
    assert_eq!(new.hunks[0].lines[0].text, "fresh");

    commit_all(here, "both");
    let commit = git(here, &["rev-parse", "HEAD"]);
    let files = diff::commit_files(here, &commit, None).unwrap();
    assert_eq!(diff::commit_message(here, &commit).as_deref(), Some("both"));
    assert_eq!(
        files,
        [(here.join("a.txt"), FileStatus::Modified), (here.join("new.txt"), FileStatus::Added)]
    );
    let first = git(here, &["rev-list", "--max-parents=0", "HEAD"]);
    let source = DiffSource::Commit {
        repository: repository.clone(),
        commit: first,
        since: None,
        path: here.join("b.txt"),
    };
    assert_eq!(diff::diff(&source).unwrap().counts(), (1, 0));

    // Two commits together: the files both changed, as one change each.
    write(here, "new.txt", "fresh\nand more\n");
    commit_all(here, "more");
    let head = git(here, &["rev-parse", "HEAD"]);
    let files = diff::commit_files(here, &head, Some(&commit)).unwrap();
    assert_eq!(
        files,
        [(here.join("a.txt"), FileStatus::Modified), (here.join("new.txt"), FileStatus::Added)]
    );
    let source = DiffSource::Commit {
        repository,
        commit: head,
        since: Some(commit),
        path: here.join("new.txt"),
    };
    assert_eq!(diff::diff(&source).unwrap().counts(), (2, 0));
}

#[test]
fn status_counts_commits_to_push_and_to_pull() {
    let Some(repos) = repos() else { return };
    push_from_there(&repos, "b.txt", "theirs\n");
    write(&repos.here, "c.txt", "mine\n");
    commit_all(&repos.here, "mine");
    ops::fetch_upstream(&repos.here).unwrap();
    let upstream = super::status(&repos.here).unwrap().status.upstream.unwrap();
    assert_eq!((upstream.name.as_str(), upstream.ahead, upstream.behind), ("origin/main", 1, 1));
}

#[test]
fn a_failed_commit_leaves_new_files_untracked() {
    let Some(repos) = repos() else { return };
    let here = &repos.here;
    let hooks = here.join(".hooks");
    write(here, ".hooks/pre-commit", "#!/bin/sh\necho 'lint failed' >&2\nexit 1\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let hook = hooks.join("pre-commit");
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    git(here, &["config", "core.hooksPath", hooks.to_str().unwrap()]);
    write(here, "new.txt", "new\n");
    let failed = ops::commit(here, &[here.join("new.txt")], "m");
    assert_eq!(failed, Err(Stop::Failed("lint failed".into())));
    let status = git(here, &["status", "--porcelain", "--untracked-files=all"]);
    assert!(status.lines().any(|line| line == "?? new.txt"), "{status}");
}
