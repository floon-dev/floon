//! Branches: those a repository has, in the order lists show them; what
//! switching to one, making one or deleting one does; and the commits of
//! one, its history.
//!
//! Switching is checked like every git operation: it only happens where
//! nothing can be lost. Uncommitted changes come along to the other branch
//! when it leaves the files they are in alone; where it would overwrite
//! them, switching is refused. Nothing is stashed, forced or merged. A
//! branch is only deleted where every commit of it is on another branch or
//! tag too: nothing but its name goes.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{AgentKind, CommitInfo};

/// A branch, local or of a remote.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Branch {
    /// As git names it, e.g. `main`, or `origin/main` for a remote's.
    pub name: String,
    /// The remote it is on, for a remote's branch, e.g. `origin`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
    /// The branch a local one tracks, e.g. `origin/main`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream: Option<String>,
    /// Commits it has that its upstream lacks, as of the last fetch.
    #[serde(default)]
    pub ahead: usize,
    /// Commits its upstream has that it lacks.
    #[serde(default)]
    pub behind: usize,
    /// Its upstream is gone from the remote.
    #[serde(default)]
    pub gone: bool,
    /// When its last commit was made, in seconds since the Unix epoch.
    pub time: i64,
}

impl Branch {
    /// The local branch it is, or becomes when switched to: a remote's
    /// branch without its remote, e.g. `main` for `origin/main`.
    #[must_use]
    pub fn local_name(&self) -> &str {
        self.remote
            .as_deref()
            .and_then(|remote| self.name.strip_prefix(remote)?.strip_prefix('/'))
            .unwrap_or(&self.name)
    }
}

/// The branches of a repository.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Branches {
    /// The branch checked out; `None` on a detached commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
    /// Local branches switched to lately, latest first; not the current.
    pub recent: Vec<String>,
    /// The local branches, with the latest commit first.
    pub local: Vec<Branch>,
    /// The remotes' branches that have no local branch yet, with the latest
    /// commit first: switching to one makes a local branch that tracks it.
    pub remote: Vec<Branch>,
}

/// Where a branch stands in a list of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BranchPlace {
    /// Checked out.
    Current,
    /// Switched to lately.
    Recent,
    Local,
    /// A remote's, with no local branch yet.
    Remote,
}

impl Branches {
    /// The branches in the order a list shows them, those matching every
    /// word of `query`: the current, those switched to lately, the other
    /// local ones and the remotes'.
    #[must_use]
    pub fn listed(&self, query: &str) -> Vec<(BranchPlace, &Branch)> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let matches = |branch: &Branch| {
            let name = branch.name.to_lowercase();
            words.iter().all(|word| name.contains(word.as_str()))
        };
        let local = |name: &str| self.local.iter().find(|branch| branch.name == name);
        let mut listed = Vec::new();
        if let Some(current) = self.current.as_deref().and_then(local) {
            listed.push((BranchPlace::Current, current));
        }
        let recent: Vec<&Branch> = self.recent.iter().filter_map(|name| local(name)).collect();
        listed.extend(recent.iter().map(|branch| (BranchPlace::Recent, *branch)));
        let others = self.local.iter().filter(|branch| {
            self.current.as_deref() != Some(branch.name.as_str())
                && !recent.iter().any(|seen| seen.name == branch.name)
        });
        listed.extend(others.map(|branch| (BranchPlace::Local, branch)));
        listed.extend(self.remote.iter().map(|branch| (BranchPlace::Remote, branch)));
        listed.retain(|(_, branch)| matches(branch));
        listed
    }
}

/// What switching to a branch does, as checked: safe to carry out as long
/// as the repository is still as it was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SwitchPlan {
    pub repository: PathBuf,
    /// The branch checked out when checked; `None` on a detached commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// The commit checked out when checked.
    pub head: String,
    /// The local branch switched to.
    pub branch: String,
    /// The remote's branch it is made from, and then tracks, when there is
    /// no local branch yet, e.g. `origin/main`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub create_from: Option<String>,
    /// The commit switched to.
    pub target: String,
    /// Files with uncommitted changes, by absolute path: they come along,
    /// unchanged.
    pub carried: Vec<PathBuf>,
}

impl SwitchPlan {
    /// Whether to ask before switching: when uncommitted changes come
    /// along, or `agents` run in the repository, whose files change under
    /// them.
    #[must_use]
    pub fn asks(&self, agents: &[AgentKind]) -> bool {
        !self.carried.is_empty() || !agents.is_empty()
    }

    /// What switching does, in a few lines, for asking: the changes that
    /// come along and the agents that see their files change.
    #[must_use]
    pub fn explain(&self, agents: &[AgentKind]) -> Vec<String> {
        let mut lines = Vec::new();
        if let Some(from) = &self.create_from {
            lines.push(format!("A local branch “{}” is made from “{from}”.", self.branch));
        }
        if !self.carried.is_empty() {
            lines.push(match self.carried.len() {
                1 => "Your changed file comes along, as it is:".to_owned(),
                n => format!("Your {n} changed files come along, as they are:"),
            });
            lines.extend(file_lines(&self.repository, &self.carried));
        }
        for agent in agents {
            lines.push(format!("{} runs in this repository: its files change.", agent.name()));
        }
        lines
    }
}

/// Why `name` cannot name a new branch, following git's rules for branch
/// names; `None` where it can. Spaces and slashes at either end are the
/// user's to remove, so they count too.
#[must_use]
pub fn branch_name_problem(name: &str) -> Option<String> {
    if name.is_empty() {
        return Some("Enter a name for the branch.".into());
    }
    if let Some(c) = name.chars().find(|c| c.is_whitespace()) {
        return Some(if c == ' ' {
            "Branch names have no spaces; use “-” instead.".into()
        } else {
            "Branch names have no spaces or tabs.".into()
        });
    }
    if let Some(c) = name.chars().find(|c| c.is_control() || "~^:?*[\\".contains(*c)) {
        return Some(format!("“{}” cannot be part of a branch name.", c.escape_default()));
    }
    if name.starts_with('-') {
        return Some("A branch name cannot start with “-”.".into());
    }
    if name == "HEAD" || name == "@" {
        return Some(format!("“{name}” is a name git keeps for itself."));
    }
    for bad in ["..", "@{"] {
        if name.contains(bad) {
            return Some(format!("A branch name cannot contain “{bad}”."));
        }
    }
    if name.ends_with('.') {
        return Some("A branch name cannot end with “.”.".into());
    }
    let parts = || name.split('/');
    if parts().any(str::is_empty) {
        return Some("No part between “/” can be empty.".into());
    }
    if parts().any(|part| part.starts_with('.')) {
        return Some("No part of a branch name can start with “.”.".into());
    }
    if parts().any(|part| part.strip_suffix(".lock").is_some()) {
        return Some("No part of a branch name can end with “.lock”.".into());
    }
    None
}

impl Branches {
    /// Why `name` cannot name a new branch here: git's rules, a branch of
    /// the name, or one it would have to be a folder of; `None` where it
    /// can.
    #[must_use]
    pub fn new_branch_problem(&self, name: &str) -> Option<String> {
        if let Some(problem) = branch_name_problem(name) {
            return Some(problem);
        }
        for branch in &self.local {
            let existing = branch.name.as_str();
            if existing == name {
                return Some(format!("A branch “{name}” exists already."));
            }
            // Git keeps `a/b` as a file `b` in a folder `a`: no branch `a`
            // can be next to it.
            if name.strip_prefix(existing).is_some_and(|rest| rest.starts_with('/')) {
                return Some(format!("“{existing}” is a branch, so “{existing}/…” cannot be."));
            }
            if existing.strip_prefix(name).is_some_and(|rest| rest.starts_with('/')) {
                return Some(format!("“{existing}” is a branch, so “{name}” cannot be."));
            }
        }
        None
    }
}

/// The commits of a branch, newest first, for looking through them; or
/// only those that one side has of a branch and the remote branch it goes
/// with: incoming, which an update brings in, or outgoing, which a push
/// sends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct History {
    pub repository: PathBuf,
    /// The branch, e.g. `main`, or `origin/dev` for a remote's; `None` for
    /// the commit checked out on no branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// At most a few hundred.
    pub commits: Vec<CommitInfo>,
    /// The ids of those listed that no remote has yet: not pushed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unpushed: Vec<String>,
    /// Older commits are not listed.
    #[serde(default)]
    pub more: bool,
    /// Which way the commits listed go, where they are incoming or
    /// outgoing; `None` for all of a branch's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<Direction>,
}

/// Which way commits go between a branch and its remote branch, as of the
/// last fetch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// Those of the upstream, e.g. `origin/main`, that the branch lacks.
    Incoming { upstream: String },
    /// Those of the branch that its upstream lacks; without an upstream,
    /// those no remote has, as the branch is on none yet.
    Outgoing {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        upstream: Option<String>,
    },
}

impl History {
    /// Whether no remote has the commit `id` yet.
    #[must_use]
    pub fn is_unpushed(&self, id: &str) -> bool {
        self.unpushed.iter().any(|unpushed| unpushed == id)
    }
}

/// What deleting a local branch does, as checked: only its name goes, as
/// every commit of it is on another branch or tag too.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct DeletePlan {
    pub repository: PathBuf,
    pub branch: String,
    /// The commit it points at, when checked.
    pub commit: String,
    /// A branch or tag that has all its commits, e.g. `main` or
    /// `origin/feature`.
    pub kept_on: String,
    /// The branch it tracked is gone from the remote.
    #[serde(default)]
    pub gone: bool,
}

impl DeletePlan {
    /// What deleting does, in a few lines, for asking first.
    #[must_use]
    pub fn explain(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if self.gone {
            lines.push("It is gone from the remote.".to_owned());
        }
        lines.push(format!("Its commits are all on “{}”: no commit is lost.", self.kept_on));
        let short = self.commit.get(..7).unwrap_or(&self.commit);
        lines.push(format!("To bring it back: git branch {} {short}", self.branch));
        lines
    }
}

/// At most this many files are named in an explanation.
pub(crate) const NAMED_FILES: usize = 5;

/// Files relative to `repository`, a few of them.
pub(crate) fn file_lines(repository: &Path, files: &[PathBuf]) -> Vec<String> {
    let mut lines: Vec<String> = files
        .iter()
        .take(NAMED_FILES)
        .map(|file| format!("  {}", file.strip_prefix(repository).unwrap_or(file).display()))
        .collect();
    if files.len() > NAMED_FILES {
        lines.push(format!("  and {} more", files.len() - NAMED_FILES));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn branch(name: &str, remote: Option<&str>) -> Branch {
        Branch { name: name.into(), remote: remote.map(Into::into), ..Branch::default() }
    }

    #[test]
    fn the_current_branch_comes_first_then_recent_local_and_remote_ones() {
        let branches = Branches {
            current: Some("main".into()),
            recent: vec!["dev".into(), "gone".into()],
            local: vec![branch("feature/x", None), branch("dev", None), branch("main", None)],
            remote: vec![branch("origin/backup/y", Some("origin"))],
        };
        let names = |query| -> Vec<(BranchPlace, &str)> {
            branches
                .listed(query)
                .into_iter()
                .map(|(place, branch)| (place, branch.name.as_str()))
                .collect()
        };
        assert_eq!(
            names(""),
            [
                (BranchPlace::Current, "main"),
                (BranchPlace::Recent, "dev"),
                (BranchPlace::Local, "feature/x"),
                (BranchPlace::Remote, "origin/backup/y"),
            ]
        );
        assert_eq!(names("BACK y"), [(BranchPlace::Remote, "origin/backup/y")]);
        assert_eq!(branches.remote[0].local_name(), "backup/y");
    }

    #[test]
    fn new_branch_names_follow_git_rules_and_fit_among_the_branches() {
        for good in ["fix-login", "feature/x", "v1.2", "über_ß", "a@b"] {
            assert_eq!(branch_name_problem(good), None, "{good}");
        }
        for bad in [
            "",
            "a b",
            "a\tb",
            "a~1",
            "a^",
            "a:b",
            "a?",
            "a*",
            "a[b",
            "a\\b",
            "-x",
            "HEAD",
            "@",
            "a..b",
            "a@{1}",
            "a.",
            "a/",
            "/a",
            "a//b",
            ".a",
            "a/.b",
            "a.lock",
            "a/b.lock/c",
        ] {
            assert!(branch_name_problem(bad).is_some(), "{bad:?}");
        }
        let branches = Branches {
            local: vec![branch("main", None), branch("feature/x", None)],
            ..Branches::default()
        };
        assert_eq!(branches.new_branch_problem("dev"), None);
        assert_eq!(branches.new_branch_problem("feature/y"), None);
        for taken in ["main", "main/sub", "feature"] {
            assert!(branches.new_branch_problem(taken).is_some(), "{taken}");
        }
        // The remotes' branches are no obstacle: a local one may be named
        // like them, and then tracks nothing.
        let remote = Branches { remote: vec![branch("origin/dev", Some("origin"))], ..branches };
        assert_eq!(remote.new_branch_problem("dev"), None);
    }

    #[test]
    fn deleting_says_where_the_commits_stay_and_how_to_get_the_branch_back() {
        let plan = DeletePlan {
            repository: "/r".into(),
            branch: "old".into(),
            commit: "0123456789abcdef".into(),
            kept_on: "main".into(),
            gone: true,
        };
        assert_eq!(
            plan.explain(),
            [
                "It is gone from the remote.",
                "Its commits are all on “main”: no commit is lost.",
                "To bring it back: git branch old 0123456",
            ]
        );
    }

    #[test]
    fn switching_asks_when_changes_come_along_or_agents_run() {
        let mut plan = SwitchPlan {
            repository: "/r".into(),
            from: Some("main".into()),
            head: "a".into(),
            branch: "dev".into(),
            create_from: None,
            target: "b".into(),
            carried: Vec::new(),
        };
        assert!(!plan.asks(&[]));
        assert!(plan.asks(&[AgentKind::ClaudeCode]));
        plan.carried = vec!["/r/src/a.rs".into()];
        assert!(plan.asks(&[]));
        assert_eq!(plan.explain(&[]), ["Your changed file comes along, as it is:", "  src/a.rs"]);
    }
}
