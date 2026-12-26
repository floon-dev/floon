//! Git beyond the status of files: how a branch stands against the one it
//! tracks, the few operations floon carries out itself — update, commit,
//! push, fetch, and switching, making and deleting branches — and diffs
//! and histories to review changes.
//!
//! Every operation is checked before it runs, and checked again right
//! before it changes anything. Where it could lose work, break the
//! repository or need a decision only a person can make (a conflict, a
//! detached HEAD, a merge in progress), floon refuses with a
//! [`Refusal`] that says why, and leaves it to a full git tool. Nothing is
//! ever forced: no force push, no reset, no discarded changes.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{
    DeletePlan, FileStatus, History, SwitchPlan,
    branches::{Branches, file_lines},
};

/// How the checked-out branch stands against the branch it tracks, as of
/// the last fetch.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Upstream {
    /// The branch tracked, e.g. `origin/main`.
    pub name: String,
    /// Commits here that it lacks: to push.
    pub ahead: usize,
    /// Commits there that are not here: to update with.
    pub behind: usize,
    /// Tracked, but gone from the remote.
    #[serde(default)]
    pub gone: bool,
}

/// A branch that tracks none yet: the commits a push would publish, as a
/// new branch on `remote`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Unpublished {
    /// Where it would be pushed, e.g. `origin`.
    pub remote: String,
    /// Commits here that the remote has on no branch.
    pub commits: usize,
}

/// An operation git is in the middle of. floon leaves finishing it to git
/// tools, and does nothing else in the repository meanwhile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    Merge,
    Rebase,
    CherryPick,
    Revert,
    Bisect,
}

impl Operation {
    /// "a merge", "a rebase", …
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Merge => "a merge",
            Self::Rebase => "a rebase",
            Self::CherryPick => "a cherry-pick",
            Self::Revert => "a revert",
            Self::Bisect => "a bisect",
        }
    }
}

/// A commit, as lists show it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
pub struct CommitInfo {
    /// The full hash.
    pub id: String,
    /// The first line of its message.
    pub summary: String,
    pub author: String,
    /// When it was made, in seconds since the Unix epoch.
    pub time: i64,
}

impl CommitInfo {
    /// The hash as people read it.
    #[must_use]
    pub fn short_id(&self) -> &str {
        self.id.get(..7).unwrap_or(&self.id)
    }
}

/// What the user asks of git.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "method", content = "params")]
pub enum GitRequest {
    /// Fetches, then checks whether and how the branch can be updated with
    /// what came in.
    #[serde(rename = "git.check_update")]
    CheckUpdate { repository: PathBuf },
    /// Brings in the incoming commits, as checked.
    #[serde(rename = "git.update")]
    Update { plan: UpdatePlan },
    /// Commits `files` (changed files of `repository`, by absolute path)
    /// as they are on disk, with `message`; other changes, staged or not,
    /// stay as they are.
    #[serde(rename = "git.commit")]
    Commit { repository: PathBuf, files: Vec<PathBuf>, message: String },
    /// Checks what pushing would send.
    #[serde(rename = "git.check_push")]
    CheckPush { repository: PathBuf },
    /// Pushes, as checked. Never forced.
    #[serde(rename = "git.push")]
    Push { plan: PushPlan },
    /// The changes of a file.
    #[serde(rename = "git.diff")]
    Diff { source: DiffSource },
    /// The files a commit changed, or the commits from `since` up to it
    /// together.
    #[serde(rename = "git.commit_files")]
    CommitFiles {
        repository: PathBuf,
        commit: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        since: Option<String>,
    },
    /// What is checked out in the repository a folder is in, and where its
    /// remotes are.
    #[serde(rename = "git.describe")]
    Describe {
        /// The repository, or a folder in it.
        repository: PathBuf,
    },
    /// The branches; with `fetch`, after fetching every remote.
    #[serde(rename = "git.branches")]
    Branches { repository: PathBuf, fetch: bool },
    /// Checks what switching to `branch` does: a local branch, or with
    /// `remote` a remote's (e.g. `origin/dev`), which gets a local branch.
    #[serde(rename = "git.check_switch")]
    CheckSwitch { repository: PathBuf, branch: String, remote: bool },
    /// Switches, as checked.
    #[serde(rename = "git.switch")]
    Switch { plan: SwitchPlan },
    /// Makes a branch `name` from the commit checked out, and switches to
    /// it; uncommitted changes come along.
    #[serde(rename = "git.create_branch")]
    CreateBranch { repository: PathBuf, name: String },
    /// Checks what deleting the local branch `branch` does.
    #[serde(rename = "git.check_delete_branch")]
    CheckDelete { repository: PathBuf, branch: String },
    /// Deletes a branch, as checked.
    #[serde(rename = "git.delete_branch")]
    Delete { plan: DeletePlan },
    /// The commits of `branch`, a local branch or with `remote` a remote's,
    /// or without one of the commit checked out.
    #[serde(rename = "git.history")]
    History {
        repository: PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        branch: Option<String>,
        #[serde(default)]
        remote: bool,
    },
    /// The commits an update would bring in, as of the last fetch: those of
    /// the upstream the branch checked out lacks.
    #[serde(rename = "git.incoming")]
    Incoming { repository: PathBuf },
    /// The commits a push would send, as of the last fetch: those of the
    /// branch checked out its upstream lacks, also while a push has to wait
    /// for an update. Only shows them.
    #[serde(rename = "git.outgoing")]
    Outgoing { repository: PathBuf },
}

/// A repository in short.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Described {
    /// The folder it is checked out in.
    pub folder: PathBuf,
    /// The branch checked out; none for a commit without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// The commit checked out, by its full hash; none before the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    /// The one the branch is pushed to first.
    pub remotes: Vec<Remote>,
}

/// Another copy of a repository, such as the one on GitHub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Remote {
    /// E.g. `origin`.
    pub name: String,
    /// Where it is, as git has it but for a password in it.
    pub address: String,
}

/// What a request changes, for showing that it runs and what failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GitAction {
    Update,
    Commit,
    Push,
    Fetch,
    Switch,
    /// Making a branch.
    Branch,
    /// Deleting a branch.
    Delete,
}

impl GitAction {
    /// "Updating", "Committing", "Pushing".
    #[must_use]
    pub fn doing(self) -> &'static str {
        match self {
            Self::Update => "Updating",
            Self::Commit => "Committing",
            Self::Push => "Pushing",
            Self::Fetch => "Fetching",
            Self::Switch => "Switching",
            Self::Branch => "Making the branch",
            Self::Delete => "Deleting",
        }
    }

    /// "update", "commit", "push".
    #[must_use]
    pub fn verb(self) -> &'static str {
        match self {
            Self::Update => "update",
            Self::Commit => "commit",
            Self::Push => "push",
            Self::Fetch => "fetch",
            Self::Switch => "switch",
            Self::Branch => "make the branch",
            Self::Delete => "delete the branch",
        }
    }
}

impl GitRequest {
    /// The repository the request is about.
    #[must_use]
    pub fn repository(&self) -> &Path {
        match self {
            Self::CheckUpdate { repository }
            | Self::Commit { repository, .. }
            | Self::CheckPush { repository }
            | Self::Describe { repository }
            | Self::CommitFiles { repository, .. }
            | Self::Branches { repository, .. }
            | Self::CheckSwitch { repository, .. }
            | Self::CreateBranch { repository, .. }
            | Self::CheckDelete { repository, .. }
            | Self::History { repository, .. }
            | Self::Incoming { repository }
            | Self::Outgoing { repository } => repository,
            Self::Update { plan } => &plan.repository,
            Self::Delete { plan } => &plan.repository,
            Self::Push { plan } => &plan.repository,
            Self::Switch { plan } => &plan.repository,
            Self::Diff { source } => source.repository(),
        }
    }

    /// Whether it changes nothing, not even what git knows of a remote.
    #[must_use]
    pub fn only_reads(&self) -> bool {
        self.action().is_none()
    }

    /// What the request changes, if anything: the repository is busy
    /// with it until the reply comes.
    #[must_use]
    pub fn action(&self) -> Option<GitAction> {
        match self {
            Self::CheckUpdate { .. } | Self::Update { .. } => Some(GitAction::Update),
            Self::Commit { .. } => Some(GitAction::Commit),
            Self::CheckPush { .. } | Self::Push { .. } => Some(GitAction::Push),
            Self::Branches { fetch: true, .. } => Some(GitAction::Fetch),
            Self::CheckSwitch { .. } | Self::Switch { .. } => Some(GitAction::Switch),
            Self::CreateBranch { .. } => Some(GitAction::Branch),
            Self::CheckDelete { .. } | Self::Delete { .. } => Some(GitAction::Delete),
            Self::Diff { .. }
            | Self::Describe { .. }
            | Self::CommitFiles { .. }
            | Self::Branches { fetch: false, .. }
            | Self::History { .. }
            | Self::Incoming { .. }
            | Self::Outgoing { .. } => None,
        }
    }
}

/// How to bring in incoming commits, as checked: safe to carry out as long
/// as the branch and its upstream are still where they were.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct UpdatePlan {
    pub repository: PathBuf,
    pub branch: String,
    /// The branch tracked, e.g. `origin/main`.
    pub upstream: String,
    /// Where the branch was when checked.
    pub head: String,
    /// Where the upstream was when checked: what is brought in.
    pub target: String,
    /// The commits coming in, newest first; at most a few dozen.
    pub incoming: Vec<CommitInfo>,
    /// How many commits come in.
    pub behind: usize,
    /// Local commits not pushed yet: with some, updating merges.
    pub ahead: usize,
}

impl UpdatePlan {
    /// Whether updating makes a merge commit, rather than moving the
    /// branch forward. A merge is asked for first.
    #[must_use]
    pub fn merges(&self) -> bool {
        self.ahead > 0
    }
}

/// What pushing would send, as checked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PushPlan {
    pub repository: PathBuf,
    pub branch: String,
    pub remote: String,
    /// The branch pushed to on the remote.
    pub remote_branch: String,
    /// The remote has no such branch yet: it is created and tracked.
    pub new_branch: bool,
    /// Where the branch was when checked.
    pub head: String,
    /// The commits sent, newest first; at most a few hundred.
    pub commits: Vec<CommitInfo>,
}

/// Why floon does not carry out an operation. Each is one a full git tool
/// deals with better, or that needs something done first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", tag = "refusal")]
pub enum Refusal {
    /// No branch is checked out.
    Detached,
    /// Git is in the middle of something.
    InProgress {
        operation: Operation,
    },
    /// The branch tracks no other.
    NoUpstream {
        branch: String,
    },
    /// The branch it tracks is gone from the remote.
    UpstreamGone {
        upstream: String,
    },
    /// No remote to push to.
    NoRemote,
    /// The branch tracks a branch of another name, or the repository's
    /// settings push it to another remote: git itself would not push it
    /// there without being told.
    PushElsewhere {
        branch: String,
        upstream: String,
    },
    /// Changes are staged, which merging the incoming commits would need
    /// out of the way.
    StagedBeforeMerge,
    /// Updating would overwrite uncommitted changes to these files.
    WouldOverwrite {
        files: Vec<PathBuf>,
    },
    /// Merging the incoming commits would conflict in these files.
    WouldConflict {
        files: Vec<PathBuf>,
    },
    /// Files with unresolved conflicts.
    Unmerged {
        files: Vec<PathBuf>,
    },
    NothingToCommit,
    EmptyMessage,
    NothingToPush,
    /// The remote has commits that are not here: a push would be rejected.
    Behind {
        upstream: String,
        commits: usize,
    },
    /// The repository changed since it was checked.
    Changed,
    /// The branch is checked out already.
    AlreadyOn {
        branch: String,
    },
    /// A local branch has the name already, and tracks another branch.
    BranchExists {
        branch: String,
    },
    /// The commit checked out is on no branch: switching away would leave
    /// it behind.
    DetachedCommits,
    /// A branch has the name already.
    NameTaken {
        branch: String,
    },
    /// The branch to delete is checked out here.
    CurrentBranch {
        branch: String,
    },
    /// The branch to delete is checked out in another worktree.
    CheckedOutElsewhere {
        branch: String,
        worktree: PathBuf,
    },
    /// The branch to delete has commits on no other branch or tag: they
    /// would be lost.
    UniqueCommits {
        branch: String,
        commits: usize,
    },
    /// The git installed is too old for a check.
    OldGit,
}

impl Refusal {
    /// A title for it, e.g. of a dialog.
    #[must_use]
    pub fn title(&self, action: GitAction) -> String {
        match self {
            Self::WouldConflict { .. } => "Update would conflict".into(),
            Self::WouldOverwrite { .. } if action == GitAction::Switch => {
                "Switching would overwrite changes".into()
            }
            Self::WouldOverwrite { .. } => "Update would overwrite changes".into(),
            Self::NothingToPush => "Nothing to push".into(),
            Self::NothingToCommit => "Nothing to commit".into(),
            _ => format!("Cannot {} here", action.verb()),
        }
    }

    /// What is wrong with `action` and what to do, in a few lines. Files
    /// are named relative to `repository`; long lists are cut short.
    #[must_use]
    pub fn explain(&self, action: GitAction, repository: &Path) -> Vec<String> {
        const USE_A_GIT_TOOL: &str = "Resolve it with a git tool, then try again.";
        match self {
            Self::Detached => vec![
                "No branch is checked out (detached HEAD).".into(),
                "Check out a branch first.".into(),
            ],
            Self::InProgress { operation } => vec![
                format!("Git is in the middle of {}.", operation.name()),
                "Finish or abort it with a git tool first.".into(),
            ],
            Self::NoUpstream { branch } => vec![
                format!("“{branch}” does not track a remote branch."),
                "Push it first, or set its upstream with a git tool.".into(),
            ],
            Self::UpstreamGone { upstream } => {
                vec![format!("“{upstream}” is gone from the remote."), USE_A_GIT_TOOL.into()]
            }
            Self::NoRemote => vec!["The repository has no remote to push to.".into()],
            Self::PushElsewhere { branch, upstream } => vec![
                format!("“{branch}” tracks “{upstream}”, which has another name or remote."),
                "Push it with a git tool, where you choose where it goes.".into(),
            ],
            Self::StagedBeforeMerge => vec![
                "Incoming commits need a merge, and changes are staged.".into(),
                "Commit or unstage them first, or use a git tool.".into(),
            ],
            Self::WouldOverwrite { files } => {
                let mut lines = vec![if action == GitAction::Switch {
                    "That branch has other versions of files you changed:".into()
                } else {
                    "Incoming commits change files you changed too:".into()
                }];
                lines.extend(file_lines(repository, files));
                lines.push("Commit your changes first, or use a git tool.".into());
                lines
            }
            Self::WouldConflict { files } => {
                let mut lines = vec!["Merging the incoming commits would conflict in:".into()];
                lines.extend(file_lines(repository, files));
                lines.push(USE_A_GIT_TOOL.into());
                lines
            }
            Self::Unmerged { files } => {
                let mut lines = vec!["These files have unresolved conflicts:".into()];
                lines.extend(file_lines(repository, files));
                lines.push(USE_A_GIT_TOOL.into());
                lines
            }
            Self::NothingToCommit => vec!["Select the files to commit.".into()],
            Self::EmptyMessage => vec!["Enter a commit message.".into()],
            Self::NothingToPush => vec!["Every commit is pushed already.".into()],
            Self::Behind { upstream, commits } => vec![
                format!(
                    "“{upstream}” has {} not here yet; a push would be rejected.",
                    count(*commits, "commit")
                ),
                "Update first, then push.".into(),
            ],
            Self::Changed => vec!["The repository changed meanwhile. Try again.".into()],
            Self::AlreadyOn { branch } => vec![format!("“{branch}” is checked out already.")],
            Self::BranchExists { branch } => vec![
                format!("A local branch “{branch}” exists already, tracking another one."),
                "Switch to it, or use a git tool.".into(),
            ],
            Self::DetachedCommits => vec![
                "The commit checked out is on no branch; switching away would lose track of it."
                    .into(),
                "Make a branch for it with a git tool first.".into(),
            ],
            Self::NameTaken { branch } => vec![format!("A branch “{branch}” exists already.")],
            Self::CurrentBranch { branch } => vec![
                format!("“{branch}” is checked out."),
                "Switch to another branch first.".into(),
            ],
            Self::CheckedOutElsewhere { branch, worktree } => vec![
                format!("“{branch}” is checked out in another worktree:"),
                format!("  {}", worktree.display()),
            ],
            Self::UniqueCommits { branch, commits } => vec![
                format!(
                    "“{branch}” has {} on no other branch: deleting it would lose {}.",
                    count(*commits, "commit"),
                    if *commits == 1 { "it" } else { "them" }
                ),
                "Merge or push them first. A branch merged by squashing or rebasing looks like \
                 this too: delete it with a git tool, where you decide."
                    .into(),
            ],
            Self::OldGit => vec!["This needs git 2.38 or newer.".into()],
        }
    }
}

/// "1 commit", "3 commits".
#[must_use]
pub fn count(n: usize, noun: &str) -> String {
    if n == 1 { format!("1 {noun}") } else { format!("{n} {noun}s") }
}

/// The engine's answer to a [`GitRequest`]: exactly one per request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitReply {
    /// How the branch can be updated: `Ok(None)` when it is up to date.
    UpdateChecked {
        repository: PathBuf,
        result: Result<Option<UpdatePlan>, Refusal>,
    },
    /// What pushing would send.
    PushChecked {
        repository: PathBuf,
        result: Result<PushPlan, Refusal>,
    },
    /// The branches of the repository; `fetched` after fetching.
    Branches {
        repository: PathBuf,
        fetched: bool,
        result: Result<Branches, String>,
    },
    /// What switching to a branch does.
    SwitchChecked {
        repository: PathBuf,
        result: Result<SwitchPlan, Refusal>,
    },
    /// What deleting a branch does.
    DeleteChecked {
        repository: PathBuf,
        result: Result<DeletePlan, Refusal>,
    },
    /// The commits of a branch, or those incoming.
    History {
        repository: PathBuf,
        result: Result<History, String>,
    },
    /// What is checked out, and the remotes.
    Described {
        repository: PathBuf,
        result: Result<Described, String>,
    },
    /// An operation was carried out; `summary`
    /// says what it did, e.g. "Pushed 2 commits to origin/main".
    Done {
        repository: PathBuf,
        action: GitAction,
        summary: String,
    },
    /// It was not carried out, for a reason found right before.
    Refused {
        repository: PathBuf,
        action: GitAction,
        refusal: Refusal,
    },
    /// Git failed; `message` is what it said.
    Failed {
        repository: PathBuf,
        action: GitAction,
        message: String,
    },
    Diff {
        source: DiffSource,
        diff: Result<FileDiff, String>,
    },
    CommitFiles {
        repository: PathBuf,
        commit: String,
        since: Option<String>,
        files: Result<Vec<(PathBuf, FileStatus)>, String>,
        /// The commit's whole message, for one commit alone.
        message: Option<String>,
    },
}

impl GitReply {
    /// The repository and action a reply ends, if it ends one.
    #[must_use]
    pub fn finishes(&self) -> Option<(&Path, GitAction)> {
        match self {
            Self::UpdateChecked { repository, .. } => Some((repository, GitAction::Update)),
            Self::PushChecked { repository, .. } => Some((repository, GitAction::Push)),
            Self::SwitchChecked { repository, .. } => Some((repository, GitAction::Switch)),
            Self::DeleteChecked { repository, .. } => Some((repository, GitAction::Delete)),
            Self::Branches { repository, fetched: true, .. } => {
                Some((repository, GitAction::Fetch))
            }
            Self::Done { repository, action, .. }
            | Self::Refused { repository, action, .. }
            | Self::Failed { repository, action, .. } => Some((repository, *action)),
            Self::Diff { .. }
            | Self::CommitFiles { .. }
            | Self::History { .. }
            | Self::Described { .. }
            | Self::Branches { fetched: false, .. } => None,
        }
    }
}

/// Whose changes a diff shows.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", tag = "of")]
pub enum DiffSource {
    /// A file on disk, against the last commit.
    WorkTree { repository: PathBuf, path: PathBuf },
    /// A file as a commit changed it; with `since`, as the commits from
    /// that one up to `commit` changed it together, e.g. all those a push
    /// sends.
    Commit {
        repository: PathBuf,
        commit: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        since: Option<String>,
        path: PathBuf,
    },
}

impl DiffSource {
    #[must_use]
    pub fn repository(&self) -> &Path {
        match self {
            Self::WorkTree { repository, .. } | Self::Commit { repository, .. } => repository,
        }
    }

    /// The file, by absolute path.
    #[must_use]
    pub fn path(&self) -> &Path {
        match self {
            Self::WorkTree { path, .. } | Self::Commit { path, .. } => path,
        }
    }
}

/// The changes of one file, in hunks of lines.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct FileDiff {
    /// Where it was before, if it moved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<PathBuf>,
    /// A binary file: no lines to show.
    #[serde(default)]
    pub binary: bool,
    pub hunks: Vec<Hunk>,
    /// Too long to show whole: only its start is here.
    #[serde(default)]
    pub truncated: bool,
}

impl FileDiff {
    /// Lines added and removed.
    #[must_use]
    pub fn counts(&self) -> (usize, usize) {
        let lines = self.hunks.iter().flat_map(|hunk| &hunk.lines);
        lines.fold((0, 0), |(added, removed), line| match line.kind {
            LineKind::Added => (added + 1, removed),
            LineKind::Removed => (added, removed + 1),
            LineKind::Context => (added, removed),
        })
    }
}

/// Changed lines and the unchanged ones around them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Hunk {
    pub old_start: u32,
    pub new_start: u32,
    /// The line git names it by, e.g. the function it is in.
    pub context: String,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct DiffLine {
    pub kind: LineKind,
    /// Its number before, if it was there.
    pub old: Option<u32>,
    /// Its number after, if it is there.
    pub new: Option<u32>,
    pub text: String,
    /// The parts of a changed line that differ from the line it replaced
    /// or that replaced it, as byte ranges of `text`; empty where the whole
    /// line changed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<(u32, u32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LineKind {
    Context,
    Added,
    Removed,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusals_name_a_few_files_relative_to_the_repository() {
        let files: Vec<PathBuf> = (0..7).map(|n| PathBuf::from(format!("/r/src/{n}.rs"))).collect();
        let lines = Refusal::WouldConflict { files }.explain(GitAction::Update, Path::new("/r"));
        assert_eq!(lines[1], "  src/0.rs");
        assert_eq!(lines[6], "  and 2 more");
        assert_eq!(lines.len(), 8);
    }

    #[test]
    fn requests_that_change_something_keep_the_repository_busy() {
        let repository = PathBuf::from("/r");
        let check = GitRequest::CheckPush { repository: repository.clone() };
        assert_eq!(check.action(), Some(GitAction::Push));
        let diff =
            GitRequest::Diff { source: DiffSource::WorkTree { repository, path: "/r/a".into() } };
        assert_eq!(diff.action(), None);
        assert_eq!(diff.repository(), Path::new("/r"));
    }
}
