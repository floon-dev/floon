//! Switching branches: the branches a repository has, in the order lists
//! show them, and what switching to one does.
//!
//! Switching is checked like every git operation: it only happens where
//! nothing can be lost. Uncommitted changes come along to the other branch
//! when it leaves the files they are in alone; where it would overwrite
//! them, switching is refused. Nothing is stashed, forced or merged.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::AgentKind;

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
