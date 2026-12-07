//! Branches: listing them, fetching every remote, and switching to one,
//! only where nothing can be lost.
//!
//! Switching is checked like the other operations of [`ops`], and checked
//! again right before it runs. Uncommitted changes come along when the
//! branch switched to leaves their files alone; where it has other versions
//! of them, or of untracked files, switching is refused. Ignored files are
//! the user's too: git is told not to replace them. Nothing is stashed,
//! forced or merged, and a commit on no branch is never left behind.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use protocol::{Branch, Branches, Refusal, SwitchPlan, count};

use super::{
    Git, Network,
    ops::{self, Stop},
};

/// Most branches listed as switched to lately.
const RECENT: usize = 5;
/// Entries of the reflog read for them.
const REFLOG: usize = 500;

/// The repository's remotes, e.g. `origin`.
fn remotes(work_tree: &Path) -> Result<Vec<String>, String> {
    let output = Git::new(work_tree).arg("remote").read()?;
    Ok(output.lines().map(str::trim).filter(|r| !r.is_empty()).map(str::to_owned).collect())
}

/// The remote a remote's branch (e.g. `origin/feature/x`) is on, and the
/// branch's name there; the longest remote name that fits.
fn split_remote<'a>(remotes: &'a [String], name: &'a str) -> Option<(&'a str, &'a str)> {
    remotes
        .iter()
        .filter_map(|remote| {
            let branch = name.strip_prefix(remote.as_str())?.strip_prefix('/')?;
            (!branch.is_empty()).then_some((remote.as_str(), branch))
        })
        .max_by_key(|(remote, _)| remote.len())
}

/// Fetches every remote; nothing but what is known of them changes.
pub(crate) fn fetch_all(work_tree: &Path) -> Result<(), String> {
    for remote in remotes(work_tree)? {
        ops::fetch(work_tree, &remote, Network::Interactive)?;
    }
    Ok(())
}

/// The branches of the repository.
pub(crate) fn list(work_tree: &Path) -> Result<Branches, String> {
    let remotes = remotes(work_tree)?;
    let output = Git::new(work_tree)
        .args([
            "for-each-ref",
            "--format=%(refname)%1f%(upstream)%1f%(upstream:track,nobracket)%1f\
             %(committerdate:unix)%1f%(symref)",
            "refs/heads",
            "refs/remotes",
        ])
        .read()?;
    let mut local = Vec::new();
    let mut remote = Vec::new();
    for line in output.lines() {
        let mut fields = line.split('\x1f');
        let (Some(reference), Some(upstream), Some(track), Some(time), Some(symref)) =
            (fields.next(), fields.next(), fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        // `origin/HEAD` points at another branch.
        if !symref.is_empty() {
            continue;
        }
        let time = time.parse().unwrap_or(0);
        if let Some(name) = reference.strip_prefix("refs/heads/") {
            let upstream = upstream
                .strip_prefix("refs/remotes/")
                .or_else(|| upstream.strip_prefix("refs/heads/"))
                .filter(|upstream| !upstream.is_empty());
            let (ahead, behind, gone) = parse_track(track);
            local.push(Branch {
                name: name.to_owned(),
                remote: None,
                upstream: upstream.map(str::to_owned),
                ahead,
                behind,
                gone,
                time,
            });
        } else if let Some(name) = reference.strip_prefix("refs/remotes/")
            && let Some((on, _)) = split_remote(&remotes, name)
        {
            remote.push(Branch {
                name: name.to_owned(),
                remote: Some(on.to_owned()),
                time,
                ..Branch::default()
            });
        }
    }
    // A remote's branch that a local one tracks, or is named like, is
    // switched to through the local one.
    remote.retain(|branch: &Branch| {
        !local.iter().any(|mine: &Branch| {
            mine.upstream.as_deref() == Some(branch.name.as_str())
                || mine.name == branch.local_name()
        })
    });
    let newest_first = |a: &Branch, b: &Branch| b.time.cmp(&a.time).then(a.name.cmp(&b.name));
    local.sort_by(newest_first);
    remote.sort_by(newest_first);
    let current = Git::new(work_tree).args(["symbolic-ref", "--quiet", "--short", "HEAD"]).read();
    let current = current.ok().filter(|name| local.iter().any(|branch| branch.name == *name));
    let recent = recent(work_tree, current.as_deref(), &local);
    Ok(Branches { current, recent, local, remote })
}

/// How a branch stands against its upstream, from git's "ahead 1, behind
/// 2" or "gone".
fn parse_track(track: &str) -> (usize, usize, bool) {
    let (mut ahead, mut behind) = (0, 0);
    for part in track.split(", ") {
        if let Some(n) = part.strip_prefix("ahead ") {
            ahead = n.parse().unwrap_or(0);
        } else if let Some(n) = part.strip_prefix("behind ") {
            behind = n.parse().unwrap_or(0);
        }
    }
    (ahead, behind, track == "gone")
}

/// The local branches switched to lately, latest first, from the
/// reflog's "checkout: moving from a to b"; not `current`.
fn recent(work_tree: &Path, current: Option<&str>, local: &[Branch]) -> Vec<String> {
    let reflog = Git::new(work_tree)
        .args(["reflog", "show", "--format=%gs"])
        .arg(format!("-n{REFLOG}"))
        .args(["HEAD", "--"])
        .read()
        .unwrap_or_default();
    let mut recent: Vec<String> = Vec::new();
    for line in reflog.lines() {
        let Some(moved) = line.strip_prefix("checkout: moving from ") else { continue };
        let Some((from, to)) = moved.split_once(" to ") else { continue };
        for name in [to, from] {
            let known = local.iter().any(|branch| branch.name == name);
            if known && Some(name) != current && !recent.iter().any(|seen| seen == name) {
                recent.push(name.to_owned());
            }
        }
        if recent.len() >= RECENT {
            break;
        }
    }
    recent.truncate(RECENT);
    recent
}

/// Checks what switching to `branch` does: a local branch, or with
/// `remote` a remote's, which gets a local branch tracking it.
pub(crate) fn check_switch(
    work_tree: &Path,
    branch: &str,
    remote: bool,
) -> Result<SwitchPlan, Stop> {
    let status = ops::read(work_tree)?;
    ops::steady(&status)?;
    let from = status.branch().map(str::to_owned);
    let Some(head) = status.head.clone() else {
        return Err(Stop::Failed("The repository has no commits yet; use a git tool.".into()));
    };
    let (local, create_from) = if remote {
        let remotes = remotes(work_tree)?;
        let Some((_, local)) = split_remote(&remotes, branch) else {
            return Err(Stop::Failed(format!("“{branch}” is no branch of a remote.")));
        };
        if ops::commit_of(work_tree, &format!("refs/heads/{local}")).is_ok() {
            let tracked = Git::new(work_tree)
                .args(["for-each-ref", "--format=%(upstream:short)"])
                .arg(format!("refs/heads/{local}"))
                .read()
                .ok();
            if tracked.as_deref() != Some(branch) {
                return Err(Refusal::BranchExists { branch: local.to_owned() }.into());
            }
            (local.to_owned(), None)
        } else {
            (local.to_owned(), Some(branch.to_owned()))
        }
    } else {
        (branch.to_owned(), None)
    };
    if from.as_deref() == Some(local.as_str()) {
        return Err(Refusal::AlreadyOn { branch: local }.into());
    }
    let reference = match &create_from {
        Some(remote_branch) => format!("refs/remotes/{remote_branch}"),
        None => format!("refs/heads/{local}"),
    };
    let target = ops::commit_of(work_tree, &reference)
        .map_err(|_| Stop::Failed(format!("There is no branch “{branch}” anymore.")))?;
    if from.is_none() && !on_a_branch(work_tree, &head) {
        return Err(Refusal::DetachedCommits.into());
    }
    // Files the other branch has other versions of, against what changed
    // here: those would be overwritten.
    let differing = Git::new(work_tree)
        .args(["diff", "--name-only", "-z", "--no-renames", &head, &target, "--"])
        .run()?;
    let changed_here: HashSet<&Path> =
        status.status.files.keys().chain(status.origins.values()).map(PathBuf::as_path).collect();
    let overwritten: Vec<PathBuf> = differing
        .stdout
        .split(|byte| *byte == 0)
        .filter(|name| !name.is_empty())
        .map(|name| work_tree.join(String::from_utf8_lossy(name).as_ref()))
        .filter(|path| {
            changed_here.contains(path.as_path()) || ops::inside_untracked(&status, path)
        })
        .collect();
    if !overwritten.is_empty() {
        return Err(Refusal::WouldOverwrite { files: ops::sorted(overwritten) }.into());
    }
    Ok(SwitchPlan {
        repository: work_tree.to_owned(),
        from,
        head,
        branch: local,
        create_from,
        target,
        carried: ops::sorted(status.status.files.keys().cloned().collect()),
    })
}

/// Whether a branch, a remote's branch or a tag has `commit`: then
/// switching away from it, detached, loses nothing.
fn on_a_branch(work_tree: &Path, commit: &str) -> bool {
    Git::new(work_tree)
        .args(["for-each-ref", "--count=1", "--format=%(refname)", "--contains", commit])
        .args(["refs/heads", "refs/remotes", "refs/tags"])
        .read()
        .is_ok_and(|found| !found.is_empty())
}

/// Switches as planned, if nothing changed since; returns what it did.
pub(crate) fn switch(plan: &SwitchPlan) -> Result<String, Stop> {
    let work_tree = &plan.repository;
    let status = ops::read(work_tree)?;
    ops::steady(&status)?;
    if status.branch() != plan.from.as_deref() || status.head.as_deref() != Some(&plan.head) {
        return Err(Refusal::Changed.into());
    }
    // Checked again, against the files as they are now.
    let again = match &plan.create_from {
        Some(remote_branch) => check_switch(work_tree, remote_branch, true)?,
        None => check_switch(work_tree, &plan.branch, false)?,
    };
    if again.target != plan.target
        || again.branch != plan.branch
        || again.create_from != plan.create_from
    {
        return Err(Refusal::Changed.into());
    }
    // Uncommitted changes come along; git itself refuses where they
    // would be overwritten, and is told to keep ignored files too.
    let git = Git::new(work_tree).args(["switch", "--quiet", "--no-overwrite-ignore"]);
    let git = match &plan.create_from {
        Some(remote_branch) => git.args(["--track", "-c", &plan.branch, remote_branch]),
        None => git.args(["--no-guess", &plan.branch]),
    };
    git.patient().run()?;
    let switched = match &plan.create_from {
        Some(remote_branch) => {
            format!("Switched to {}, a new branch tracking {remote_branch}", plan.branch)
        }
        None => format!("Switched to {}", plan.branch),
    };
    Ok(if again.carried.is_empty() {
        switched
    } else {
        format!("{switched}; {} came along", count(again.carried.len(), "changed file"))
    })
}
