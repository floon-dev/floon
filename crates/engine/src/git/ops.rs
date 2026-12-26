//! The operations floon carries out itself: update, commit and push, each
//! only where it is safe.
//!
//! Each is checked before it is offered and checked again right before it
//! runs, against the state it was planned for: if the branch moved
//! meanwhile, nothing happens. Then:
//! - update fetches, and moves the branch forward, or merges where both
//!   sides have commits; never where it would conflict or overwrite
//!   uncommitted changes (both found out before touching anything), never
//!   with a stash, and a merge that fails anyway is aborted;
//! - commit commits exactly the files chosen, as they are on disk; what
//!   else is staged stays staged;
//! - push never forces: a remote with commits not here rejects it.
//!
//! Detached heads and operations in progress (a merge, a rebase, …) are
//! refused: those are for full git tools.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use protocol::{CommitInfo, FileStatus, PushPlan, Refusal, UpdatePlan, count};

use super::{Git, Network, Report};

/// Why an operation did not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Stop {
    /// It would not be safe, or needs something done first.
    Refused(Refusal),
    /// Git failed; what it said.
    Failed(String),
}

impl From<Refusal> for Stop {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

impl From<String> for Stop {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}

/// Most incoming commits listed for an update.
const INCOMING: usize = 50;
/// Most commits listed for a push.
const OUTGOING: usize = 300;

/// What git says of the repository now.
pub(super) fn read(work_tree: &Path) -> Result<Report, Stop> {
    super::status(work_tree).map_err(|err| Stop::Failed(format!("Could not run git: {err}")))
}

/// The branch checked out, where git is not in the middle of anything.
fn settled(status: &Report) -> Result<String, Stop> {
    steady(status)?;
    status.branch().map(str::to_owned).ok_or(Stop::Refused(Refusal::Detached))
}

/// Refuses where git is in the middle of something, or conflicts are not
/// resolved yet.
pub(super) fn steady(status: &Report) -> Result<(), Stop> {
    if let Some(operation) = status.status.operation {
        return Err(Refusal::InProgress { operation }.into());
    }
    let unmerged: Vec<PathBuf> = status
        .status
        .files
        .iter()
        .filter(|(_, status)| **status == FileStatus::Conflicted)
        .map(|(path, _)| path.clone())
        .collect();
    if !unmerged.is_empty() {
        return Err(Refusal::Unmerged { files: sorted(unmerged) }.into());
    }
    Ok(())
}

pub(super) fn sorted(mut files: Vec<PathBuf>) -> Vec<PathBuf> {
    files.sort();
    files
}

/// A setting of the repository, if set.
fn config(work_tree: &Path, key: &str) -> Option<String> {
    Git::new(work_tree).args(["config", "--get", key]).read().ok().filter(|value| !value.is_empty())
}

/// The commit `revision` names.
pub(super) fn commit_of(work_tree: &Path, revision: &str) -> Result<String, Stop> {
    let revision = format!("{revision}^{{commit}}");
    Ok(Git::new(work_tree)
        .args(["rev-parse", "--verify", "--quiet", "--end-of-options"])
        .arg(revision)
        .read()?)
}

/// Commits as `git log` lists them for `revisions`, newest first.
pub(crate) fn log(
    work_tree: &Path,
    revisions: &[&str],
    limit: usize,
) -> Result<Vec<CommitInfo>, String> {
    let output = Git::new(work_tree)
        .args(["log", "--no-show-signature", "--format=%H%x1f%an%x1f%at%x1f%s%x1e"])
        .arg(format!("--max-count={limit}"))
        .args(revisions)
        .arg("--")
        .read()?;
    Ok(output
        .split('\x1e')
        .filter_map(|record| {
            let mut fields = record.trim().split('\x1f');
            let id = fields.next().filter(|id| !id.is_empty())?.to_owned();
            let author = fields.next()?.to_owned();
            let time = fields.next()?.parse().unwrap_or(0);
            let summary = fields.next().unwrap_or_default().to_owned();
            Some(CommitInfo { id, summary, author, time })
        })
        .collect())
}

/// The remote the branch's upstream is on; `None` for a local upstream.
fn upstream_remote(work_tree: &Path, branch: &str) -> Option<String> {
    config(work_tree, &format!("branch.{branch}.remote")).filter(|remote| remote != ".")
}

/// Fetches `remote`. Fetching only updates what is known of the remote;
/// no branch or file changes. Its branches deleted there are forgotten
/// here too (pruned), so that none is offered that is gone, and local
/// branches that tracked one show that it is gone; tags stay.
pub(crate) fn fetch(work_tree: &Path, remote: &str, network: Network) -> Result<(), String> {
    Git::new(work_tree)
        .args([
            "-c",
            "maintenance.auto=false",
            "-c",
            "gc.auto=0",
            "fetch",
            "--quiet",
            "--prune",
            "--no-write-fetch-head",
        ])
        .arg("--end-of-options")
        .arg(remote)
        .network(network)
        .run()
        .map(drop)
}

/// Fetches the remote of the branch's upstream, if it has one; for the
/// counts of incoming commits. Never prompts.
pub(crate) fn fetch_upstream(work_tree: &Path) -> Result<(), String> {
    let Some(branch) = super::branch(work_tree) else { return Ok(()) };
    match upstream_remote(work_tree, &branch) {
        Some(remote) => fetch(work_tree, &remote, Network::Background),
        None => Ok(()),
    }
}

/// Fetches, then checks how the branch can be updated: `None` where it is
/// up to date.
pub(crate) fn check_update(work_tree: &Path) -> Result<Option<UpdatePlan>, Stop> {
    let status = read(work_tree)?;
    let branch = settled(&status)?;
    if status.status.upstream.is_none() {
        return Err(Refusal::NoUpstream { branch }.into());
    }
    if let Some(remote) = upstream_remote(work_tree, &branch) {
        fetch(work_tree, &remote, Network::Interactive)?;
    }
    let status = read(work_tree)?;
    let upstream = tracked(&status, &branch)?;
    if upstream.behind == 0 {
        return Ok(None);
    }
    plan_update(work_tree, &status, branch).map(Some)
}

/// The branch's upstream, if it is still there.
fn tracked(status: &Report, branch: &str) -> Result<protocol::Upstream, Stop> {
    match &status.status.upstream {
        None => Err(Refusal::NoUpstream { branch: branch.to_owned() }.into()),
        Some(upstream) if upstream.gone => {
            Err(Refusal::UpstreamGone { upstream: upstream.name.clone() }.into())
        }
        Some(upstream) => Ok(upstream.clone()),
    }
}

/// How to bring in the commits of the upstream: checks that it overwrites
/// no uncommitted change and, where it merges, that it conflicts nowhere.
fn plan_update(work_tree: &Path, status: &Report, branch: String) -> Result<UpdatePlan, Stop> {
    let upstream = tracked(status, &branch)?;
    let Some(head) = status.status.head.clone() else {
        return Err(Stop::Failed(format!("“{branch}” has no commits yet; use a git tool.")));
    };
    let target = commit_of(work_tree, "@{upstream}")?;
    let base = Git::new(work_tree).args(["merge-base", &head, &target]).read()?;
    // Files the incoming commits change, against what changed here.
    let incoming_files = Git::new(work_tree)
        .args(["diff", "--name-only", "-z", "--no-renames", &base, &target, "--"])
        .run()?;
    let changed_here: HashSet<&Path> =
        status.status.files.keys().chain(status.origins.values()).map(PathBuf::as_path).collect();
    let overwritten: Vec<PathBuf> = incoming_files
        .stdout
        .split(|byte| *byte == 0)
        .filter(|name| !name.is_empty())
        .map(|name| work_tree.join(String::from_utf8_lossy(name).as_ref()))
        .filter(|path| changed_here.contains(path.as_path()) || inside_untracked(status, path))
        .collect();
    if !overwritten.is_empty() {
        return Err(Refusal::WouldOverwrite { files: sorted(overwritten) }.into());
    }
    if upstream.ahead > 0 {
        // Git merges only with nothing staged.
        let staged =
            Git::new(work_tree).args(["diff", "--cached", "--quiet", "HEAD", "--"]).output();
        if !staged.is_ok_and(|output| output.status.success()) {
            return Err(Refusal::StagedBeforeMerge.into());
        }
        let conflicts = merge_conflicts(work_tree, &head, &target)?;
        if !conflicts.is_empty() {
            return Err(Refusal::WouldConflict { files: sorted(conflicts) }.into());
        }
    }
    let incoming = log(work_tree, &[&format!("{head}..{target}")], INCOMING)?;
    Ok(UpdatePlan {
        repository: work_tree.to_owned(),
        branch,
        upstream: upstream.name,
        head,
        target,
        incoming,
        behind: upstream.behind,
        ahead: upstream.ahead,
    })
}

/// Whether `path` lies in an untracked folder, which an incoming file
/// would land in.
pub(super) fn inside_untracked(status: &Report, path: &Path) -> bool {
    path.ancestors()
        .skip(1)
        .any(|folder| status.status.files.get(folder) == Some(&FileStatus::Untracked))
}

/// The files merging `theirs` into `ours` would conflict in, found
/// without touching the work tree or the index.
fn merge_conflicts(work_tree: &Path, ours: &str, theirs: &str) -> Result<Vec<PathBuf>, Stop> {
    let output = Git::new(work_tree)
        .args(["merge-tree", "--write-tree", "-z", "--name-only", "--no-messages", ours, theirs])
        .output()
        .map_err(|err| Stop::Failed(format!("Could not run git: {err}")))?;
    match output.status.code() {
        // Clean; or conflicts, named after the tree.
        Some(0 | 1) => Ok(output
            .stdout
            .split(|byte| *byte == 0)
            .skip(1)
            .filter(|name| !name.is_empty())
            .map(|name| work_tree.join(String::from_utf8_lossy(name).as_ref()))
            .collect()),
        // Too old to know `--write-tree`.
        Some(129) => Err(Refusal::OldGit.into()),
        _ => Err(Stop::Failed(output.error())),
    }
}

/// Carries out an update as planned, if nothing changed since; returns
/// what it did.
pub(crate) fn update(plan: &UpdatePlan) -> Result<String, Stop> {
    let work_tree = &plan.repository;
    let status = read(work_tree)?;
    let branch = settled(&status)?;
    let still = branch == plan.branch
        && status.status.head.as_deref() == Some(plan.head.as_str())
        && commit_of(work_tree, "@{upstream}")? == plan.target;
    if !still {
        return Err(Refusal::Changed.into());
    }
    // Checked again, against the files as they are now.
    let again = plan_update(work_tree, &status, branch)?;
    if again.target != plan.target || again.merges() != plan.merges() {
        return Err(Refusal::Changed.into());
    }
    let commits = count(plan.behind, "commit");
    if plan.merges() {
        let message = format!("Merge remote-tracking branch '{}'", plan.upstream);
        let merged = Git::new(work_tree)
            .args(["merge", "--no-edit", "--no-autostash", "--no-overwrite-ignore", "--no-ff"])
            .args(["-m", &message, "--end-of-options", &plan.target])
            .patient()
            .run();
        if let Err(message) = merged {
            // Not expected after the checks; nothing is left half done.
            if super::repository(work_tree)
                .and_then(|repository| super::operation(&repository.git_dir))
                .is_some()
            {
                let _ = Git::new(work_tree).args(["merge", "--abort"]).patient().run();
            }
            return Err(Stop::Failed(message));
        }
        Ok(format!("Merged {commits} from {} into {}", plan.upstream, plan.branch))
    } else {
        // Ignored files are the user's too: git would replace them.
        Git::new(work_tree)
            .args(["merge", "--ff-only", "--no-autostash", "--no-overwrite-ignore"])
            .args(["--end-of-options", &plan.target])
            .patient()
            .run()?;
        Ok(format!("Updated {} with {commits} from {}", plan.branch, plan.upstream))
    }
}

/// Commits `files` as they are on disk, with `message`; returns what it
/// did. Other changes, staged or not, stay as they are.
pub(crate) fn commit(work_tree: &Path, files: &[PathBuf], message: &str) -> Result<String, Stop> {
    if message.trim().is_empty() {
        return Err(Refusal::EmptyMessage.into());
    }
    let status = read(work_tree)?;
    let branch = settled(&status)?;
    // Only files still changed; renamed ones with where they were.
    let chosen: Vec<(&Path, FileStatus)> = files
        .iter()
        .filter_map(|file| status.status.files.get(file).map(|status| (file.as_path(), *status)))
        .collect();
    if chosen.is_empty() {
        return Err(Refusal::NothingToCommit.into());
    }
    let relative = |path: &Path| path.strip_prefix(work_tree).unwrap_or(path).to_owned();
    let untracked: Vec<PathBuf> = chosen
        .iter()
        .filter(|(_, status)| *status == FileStatus::Untracked)
        .map(|(path, _)| relative(path))
        .collect();
    let mut paths: Vec<PathBuf> = chosen.iter().map(|(path, _)| relative(path)).collect();
    paths.extend(
        chosen.iter().filter_map(|(path, _)| status.origins.get(*path)).map(|p| relative(p)),
    );
    // New files become known to git first; `--only` takes known files.
    if !untracked.is_empty() {
        Git::new(work_tree).args(["add", "--"]).args(&untracked).patient().run()?;
    }
    let committed = Git::new(work_tree)
        .args(["commit", "--only", "--no-edit", "-m", message, "--"])
        .args(&paths)
        // Hooks may run tests: stopping it early would leave its lock.
        .patient()
        .run();
    if let Err(message) = committed {
        // The new files go back to how they were: untracked.
        if !untracked.is_empty() {
            let _ = Git::new(work_tree)
                .args(["reset", "--quiet", "--"])
                .args(&untracked)
                .patient()
                .run();
        }
        return Err(Stop::Failed(message));
    }
    let summary = message.lines().next().unwrap_or_default().trim();
    Ok(format!("Committed {} to {branch}: {summary}", count(chosen.len(), "file")))
}

/// Checks what pushing the branch would send, and where.
pub(crate) fn check_push(work_tree: &Path) -> Result<PushPlan, Stop> {
    let status = read(work_tree)?;
    let branch = settled(&status)?;
    let Some(head) = status.status.head.clone() else { return Err(Refusal::NothingToPush.into()) };
    let plan = |remote: String, remote_branch: String, new_branch, commits| PushPlan {
        repository: work_tree.to_owned(),
        branch: branch.clone(),
        remote,
        remote_branch,
        new_branch,
        head: head.clone(),
        commits,
    };
    match &status.status.upstream {
        Some(upstream) if upstream.gone => {
            Err(Refusal::UpstreamGone { upstream: upstream.name.clone() }.into())
        }
        Some(upstream) => {
            let remote =
                upstream_remote(work_tree, &branch).ok_or(Stop::Refused(Refusal::NoRemote))?;
            let merge = config(work_tree, &format!("branch.{branch}.merge")).unwrap_or_default();
            let Some(remote_branch) = merge.strip_prefix("refs/heads/") else {
                return Err(Refusal::NoRemote.into());
            };
            // Only where git itself would push: the branch of the same
            // name, unless told to push to the upstream; on its remote,
            // unless pushes are set to go to another.
            let to_upstream = config(work_tree, "push.default")
                .is_some_and(|mode| mode == "upstream" || mode == "tracking");
            let elsewhere = config(work_tree, &format!("branch.{branch}.pushRemote"))
                .or_else(|| config(work_tree, "remote.pushDefault"))
                .is_some_and(|push| push != remote);
            if (remote_branch != branch && !to_upstream) || elsewhere {
                let upstream = upstream.name.clone();
                return Err(Refusal::PushElsewhere { branch, upstream }.into());
            }
            if upstream.behind > 0 {
                let upstream = upstream.name.clone();
                return Err(Refusal::Behind { upstream, commits: status_behind(&status) }.into());
            }
            let commits = log(work_tree, &["@{upstream}..HEAD"], OUTGOING)?;
            if commits.is_empty() {
                return Err(Refusal::NothingToPush.into());
            }
            Ok(plan(remote, remote_branch.to_owned(), false, commits))
        }
        None => {
            let remote = push_remote(work_tree, &branch).ok_or(Stop::Refused(Refusal::NoRemote))?;
            let known = format!("refs/remotes/{remote}/{branch}");
            let exists = commit_of(work_tree, &known).is_ok();
            let commits =
                log(work_tree, &["HEAD", "--not", &format!("--remotes={remote}")], OUTGOING)?;
            if exists && commits.is_empty() {
                return Err(Refusal::NothingToPush.into());
            }
            Ok(plan(remote, branch.clone(), !exists, commits))
        }
    }
}

fn status_behind(status: &Report) -> usize {
    status.status.upstream.as_ref().map_or(0, |upstream| upstream.behind)
}

/// Where a branch without upstream is pushed: the remote set for it, the
/// default one, the only one, or `origin`.
pub(super) fn push_remote(work_tree: &Path, branch: &str) -> Option<String> {
    if let Some(remote) = config(work_tree, &format!("branch.{branch}.pushRemote"))
        .or_else(|| config(work_tree, "remote.pushDefault"))
    {
        return Some(remote);
    }
    let remotes = Git::new(work_tree).arg("remote").read().ok()?;
    let remotes: Vec<&str> = remotes.lines().map(str::trim).filter(|r| !r.is_empty()).collect();
    match remotes.as_slice() {
        [only] => Some((*only).to_owned()),
        several => several.iter().find(|remote| **remote == "origin").map(|r| (*r).to_owned()),
    }
}

/// Pushes as planned, if the branch did not move since; returns what it
/// did. Never forced: where the remote has commits not here, it rejects
/// the push and nothing changes.
pub(crate) fn push(plan: &PushPlan) -> Result<String, Stop> {
    let work_tree = &plan.repository;
    let status = read(work_tree)?;
    let branch = settled(&status)?;
    if branch != plan.branch || status.status.head.as_deref() != Some(plan.head.as_str()) {
        return Err(Refusal::Changed.into());
    }
    // The commit planned, not whatever the branch is by then; nothing
    // else: no tags, and submodules only checked.
    let refspec = format!("{}:refs/heads/{}", plan.head, plan.remote_branch);
    let output = Git::new(work_tree)
        .args(["push", "--porcelain", "--no-follow-tags", "--recurse-submodules=check"])
        .arg("--end-of-options")
        .args([&plan.remote, &refspec])
        .network(Network::Interactive)
        .patient()
        .output()
        .map_err(|err| Stop::Failed(format!("Could not run git: {err}")))?;
    if !output.status.success() {
        let printed = output.stdout();
        if printed.contains("[rejected]") {
            return Err(Stop::Failed(
                "The remote has commits that are not here yet. Update, then push again.".into(),
            ));
        }
        return Err(Stop::Failed(output.error()));
    }
    let target = format!("{}/{}", plan.remote, plan.remote_branch);
    if plan.new_branch {
        // Tracked from now on, so that it can be updated and pushed.
        let tracked = Git::new(work_tree)
            .args(["branch", "--quiet", &format!("--set-upstream-to={target}"), &plan.branch])
            .run();
        if let Err(err) = tracked {
            return Ok(format!(
                "Pushed {} to {target}, but could not track it: {err}",
                plan.branch
            ));
        }
    }
    Ok(if plan.new_branch {
        format!("Pushed {} to {target}, a new branch", plan.branch)
    } else {
        format!("Pushed {} to {target}", count(plan.commits.len(), "commit"))
    })
}
