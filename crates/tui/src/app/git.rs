//! Git from the interface: sending requests, what their replies open or
//! say, the branch picker's branches, and the commits dialog and diff
//! viewer.
//!
//! The workflow keeps every step visible and cancellable: an update that
//! only moves the branch forward runs right away; one that merges asks
//! first; one that cannot run safely says why. Push always shows what it
//! sends first. Commit takes the ticked files and the message typed.
//! Deleting a branch says first what stays; a history only shows.

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use crossterm::event::KeyEvent;
use protocol::{
    BranchPlace, Command, DeletePlan, DiffSource, FileStatus, GitAction, GitReply, GitRequest,
    History, PushPlan, Refusal, RequestId, SwitchPlan, UpdatePlan, ViewCommand, count,
};

use super::App;
use crate::{
    actions::Action,
    hit::{GitButton, Hit},
    views::{
        changes::{ChangeOutcome, Part},
        commits_dialog::{Commits, CommitsDialog, CommitsOutcome},
        dialog::Dialog,
        diff_view::{DiffOutcome, DiffViewer},
        picker::{Choice, Picker},
        toast::ToastKind,
    },
};

/// A git operation asked for.
#[derive(Debug)]
pub(super) struct GitAsk {
    repository: PathBuf,
    /// A commit whose push is offered once it is made.
    push: bool,
}

impl App {
    /// Sends a git request; one that changes something keeps its
    /// repository busy until the reply.
    pub(super) fn send_git(&mut self, request: GitRequest) {
        self.ask_git(request, false);
    }

    fn ask_git(&mut self, request: GitRequest, push: bool) {
        let operation = request.action().map(|action| (request.repository().to_owned(), action));
        let id = self.engine.send(Command::Git(request));
        if let Some((repository, action)) = operation {
            self.tools.changes.asked.insert(repository.clone(), action);
            self.git_asks.insert(id, GitAsk { repository, push });
        }
    }

    /// The git operation `request`, if it is one, was not even begun.
    pub(super) fn git_failed(&mut self, request: RequestId) {
        if let Some(ask) = self.git_asks.remove(&request) {
            self.tools.changes.asked.remove(&ask.repository);
        }
    }

    /// A button of the git panel.
    pub(super) fn on_git_button(&mut self, button: GitButton) {
        let Some(repository) = self.tools.changes.repository().map(Path::to_owned) else { return };
        if self.tools.changes.busy(&repository).is_some()
            && matches!(button, GitButton::Update | GitButton::Push)
        {
            return;
        }
        match button {
            GitButton::History => {
                let branch = self.tools.changes.status(&repository).and_then(|s| s.branch.clone());
                let request = GitRequest::History { repository, branch, remote: false };
                self.engine.send(Command::Git(request));
            }
            GitButton::Update => self.send_git(GitRequest::CheckUpdate { repository }),
            GitButton::Push => self.send_git(GitRequest::CheckPush { repository }),
            GitButton::Commit => self.commit(false),
            GitButton::CommitAndPush => self.commit(true),
        }
    }

    /// Opens the branch picker of the repository at `index` of the git
    /// panel's list, and has the remotes fetched for the latest branches.
    pub(super) fn open_branches(&mut self, index: usize) {
        let repositories = &self.tools.changes.list.repositories;
        let Some((repository, _)) = repositories.get(index) else { return };
        let repository = repository.clone();
        self.picker = Some(Picker::branches(repository.clone()));
        // The branches known now first, then those after fetching.
        self.engine.send(Command::Git(GitRequest::Branches { repository, fetch: false }));
        self.fetch_branches();
    }

    /// Fetches the remotes of the branch picker's repository, unless
    /// something runs there.
    pub(super) fn fetch_branches(&mut self) {
        let Some(choice) = self.picker.as_mut().and_then(Picker::branch_choice) else { return };
        let repository = choice.repository.clone();
        if choice.fetching || self.tools.changes.busy(&repository).is_some() {
            return;
        }
        choice.fetching = true;
        self.send_git(GitRequest::Branches { repository, fetch: true });
    }

    /// Takes the branches of a repository, for the picker showing them.
    fn on_branches(
        &mut self,
        repository: &Path,
        fetched: bool,
        result: Result<protocol::Branches, String>,
    ) {
        let Some(choice) = self.picker.as_mut().and_then(Picker::branch_choice) else { return };
        if choice.repository != repository {
            return;
        }
        if fetched {
            choice.fetching = false;
        }
        match result {
            Ok(branches) => choice.branches = Some(branches),
            Err(message) => {
                self.toast(format!("Could not list branches: {message}"), ToastKind::Error);
            }
        }
        // The list may have shrunk.
        let (total, rows) = self.picker_size();
        if let Some(picker) = &mut self.picker {
            picker.clamp(total, rows);
        }
    }

    /// Shows the incoming commits of the repository at `index` of the git
    /// panel's list, as of the last fetch: what an update brings in.
    pub(super) fn show_incoming(&mut self, index: usize) {
        let repositories = &self.tools.changes.list.repositories;
        let Some((repository, _)) = repositories.get(index) else { return };
        let request = GitRequest::Incoming { repository: repository.clone() };
        self.engine.send(Command::Git(request));
    }

    /// Shows the outgoing commits of the repository at `index` of the git
    /// panel's list, as of the last fetch: what a push sends. Only shows
    /// them, also where a push has to wait for an update.
    pub(super) fn show_outgoing(&mut self, index: usize) {
        let repositories = &self.tools.changes.list.repositories;
        let Some((repository, _)) = repositories.get(index) else { return };
        let request = GitRequest::Outgoing { repository: repository.clone() };
        self.engine.send(Command::Git(request));
    }

    /// Shows the commits of the branch picker's branch at `index`.
    pub(super) fn branch_history(&mut self, index: usize) {
        let Some((repository, _, branch)) = self.picker_branch(index) else { return };
        let remote = branch.remote.is_some();
        let request = GitRequest::History { repository, branch: Some(branch.name), remote };
        self.engine.send(Command::Git(request));
    }

    /// Checks deleting the branch picker's branch at `index`, which then
    /// asks first; only local branches are deleted here.
    pub(super) fn delete_branch(&mut self, index: usize) {
        let Some((repository, place, branch)) = self.picker_branch(index) else { return };
        if place == BranchPlace::Remote {
            let text = format!("“{}” is a remote's branch: delete it there", branch.name);
            self.toast(text, ToastKind::Info);
            return;
        }
        if self.tools.changes.busy(&repository).is_some() {
            return;
        }
        self.send_git(GitRequest::CheckDelete { repository, branch: branch.name });
    }

    /// The branch picker's branch at `index`, with its repository.
    fn picker_branch(
        &self,
        index: usize,
    ) -> Option<(std::path::PathBuf, BranchPlace, protocol::Branch)> {
        let picker = self.picker.as_ref()?;
        let (place, branch) = picker.branch_at(index, &self.view_context())?;
        let Choice::Branch(choice) = &picker.of else { return None };
        Some((choice.repository.clone(), place, branch))
    }

    /// Lists the branch picker's branches again, e.g. after one was
    /// deleted, if it shows those of `repository`.
    fn relist_branches(&mut self, repository: &Path) {
        if let Some(choice) = self.picker.as_mut().and_then(Picker::branch_choice)
            && choice.repository == repository
        {
            let repository = repository.to_owned();
            self.engine.send(Command::Git(GitRequest::Branches { repository, fetch: false }));
        }
    }

    /// Asks before deleting a branch, saying where its commits stay.
    fn offer_delete(&mut self, plan: DeletePlan) {
        let title = format!("Delete branch “{}”?", plan.branch);
        let lines = plan.explain();
        let delete = Action::Command(Command::Git(GitRequest::Delete { plan }));
        self.pop_up(Dialog::confirm(&title, lines, "Delete", delete));
    }

    /// Shows a history, unless the commits of a push show.
    fn show_history(&mut self, history: History) {
        if self.commits.as_ref().is_some_and(|open| matches!(open.of, Commits::Push(_))) {
            return;
        }
        self.commits = Some(CommitsDialog::new(Commits::History(history)));
        self.request_commit_files();
    }

    /// Switches as planned; first asks, where changes come along or agents
    /// run in the repository.
    fn offer_switch(&mut self, plan: SwitchPlan) {
        let agents = self.snapshot().agents_in(&plan.repository);
        if !plan.asks(&agents) {
            self.send_git(GitRequest::Switch { plan });
            return;
        }
        let title = format!("Switch to “{}”?", plan.branch);
        let lines = plan.explain(&agents);
        let switch = Action::Command(Command::Git(GitRequest::Switch { plan }));
        self.pop_up(Dialog::ask(&title, lines, "Switch", switch));
    }

    /// Commits the ticked files with the message typed; then pushes, if
    /// asked. What is missing is said below the message.
    pub(super) fn commit(&mut self, push: bool) {
        let changes = &mut self.tools.changes;
        match changes.commits() {
            Ok(commits) => {
                changes.error = None;
                changes.commit_missed = false;
                for commit in commits {
                    self.ask_git(commit, push);
                }
            }
            Err(error) => {
                changes.error = Some(error);
                changes.focused = true;
                changes.part = Part::Message;
            }
        }
    }

    pub(super) fn on_git_reply(&mut self, request: RequestId, reply: GitReply) {
        let ask = self.git_asks.remove(&request);
        if let Some((repository, _)) = reply.finishes() {
            self.tools.changes.asked.remove(repository);
        }
        match reply {
            // For plugins.
            GitReply::Described { .. } => {}
            GitReply::UpdateChecked { repository, result } => match result {
                Ok(None) => {
                    let branch = self.branch_of(&repository);
                    self.toast(format!("{branch} is up to date"), ToastKind::Info);
                }
                Ok(Some(plan)) if plan.merges() => self.ask_to_merge(plan),
                Ok(Some(plan)) => self.send_git(GitRequest::Update { plan }),
                Err(refusal) => self.refused(&repository, GitAction::Update, &refusal),
            },
            GitReply::PushChecked { repository, result } => match result {
                Ok(plan) => self.offer_push(plan),
                Err(Refusal::NothingToPush) => {
                    self.toast("Nothing to push: every commit is pushed", ToastKind::Info);
                }
                Err(refusal) => self.refused(&repository, GitAction::Push, &refusal),
            },
            GitReply::Branches { repository, fetched, result } => {
                self.on_branches(&repository, fetched, result);
            }
            GitReply::SwitchChecked { repository, result } => match result {
                Ok(plan) => self.offer_switch(plan),
                Err(Refusal::AlreadyOn { branch }) => {
                    self.toast(format!("“{branch}” is checked out already"), ToastKind::Info);
                }
                Err(refusal) => self.refused(&repository, GitAction::Switch, &refusal),
            },
            GitReply::DeleteChecked { repository, result } => match result {
                Ok(plan) => self.offer_delete(plan),
                Err(refusal) => self.refused(&repository, GitAction::Delete, &refusal),
            },
            GitReply::History { result, .. } => match result {
                Ok(history) => self.show_history(history),
                Err(message) => {
                    self.toast(format!("Could not list commits: {message}"), ToastKind::Error);
                }
            },
            // A fetch for the branch picker: its list stays as it was.
            GitReply::Failed { repository, action: GitAction::Fetch, message } => {
                if let Some(choice) = self.picker.as_mut().and_then(Picker::branch_choice)
                    && choice.repository == repository
                {
                    choice.fetching = false;
                }
                let first = message.lines().next().unwrap_or_default();
                self.toast(format!("Could not fetch: {first}"), ToastKind::Error);
            }
            GitReply::Done { repository, action, summary } => {
                self.toast(summary, ToastKind::Info);
                if action == GitAction::Delete {
                    self.relist_branches(&repository);
                }
                if action == GitAction::Commit {
                    let changes = &mut self.tools.changes;
                    // The message is used up once every commit is made.
                    let waiting = changes.runs(GitAction::Commit);
                    if !waiting && !changes.commit_missed {
                        changes.message.clear();
                        changes.part = Part::List;
                    }
                    // The push dialog opens on the reply.
                    if ask.is_some_and(|ask| ask.push) {
                        self.send_git(GitRequest::CheckPush { repository });
                    }
                }
            }
            GitReply::Refused { repository, action, refusal } => {
                let changes = &mut self.tools.changes;
                changes.commit_missed |= action == GitAction::Commit;
                self.refused(&repository, action, &refusal);
            }
            GitReply::Failed { action, message, .. } => {
                let changes = &mut self.tools.changes;
                changes.commit_missed |= action == GitAction::Commit;
                let title = format!("Could not {}", action.verb());
                let lines: Vec<String> = message.lines().map(str::to_owned).collect();
                self.pop_up(Dialog::notice(&title, &lines));
            }
            GitReply::Diff { source, diff } => {
                if let Some(viewer) = &mut self.diff {
                    viewer.answer(source, diff);
                    self.request_diff();
                }
            }
            GitReply::CommitFiles { repository, commit, since, files, message } => {
                if let Some(push) = &mut self.commits {
                    push.answer(&repository, commit, since, files, message);
                }
            }
        }
    }

    /// The branch checked out in `repository`, as people read it.
    fn branch_of(&self, repository: &Path) -> String {
        let branch = self.tools.changes.status(repository).and_then(|s| s.branch.clone());
        branch.map_or_else(|| "The branch".to_owned(), |branch| format!("“{branch}”"))
    }

    /// Says why `action` is not carried out.
    fn refused(&mut self, repository: &Path, action: GitAction, refusal: &Refusal) {
        let lines = refusal.explain(action, repository);
        self.pop_up(Dialog::notice(&refusal.title(action), &lines));
    }

    /// Shows a dialog that opens on its own, while the user may be typing
    /// elsewhere: it ignores Enter for a moment.
    fn pop_up(&mut self, dialog: Dialog) {
        self.dialog = Some(dialog);
        self.popped_up = Some(Instant::now());
    }

    /// Asks before an update that makes a merge commit.
    fn ask_to_merge(&mut self, plan: UpdatePlan) {
        let lines = vec![
            format!("“{}” and “{}” have both moved on:", plan.branch, plan.upstream),
            format!(
                "{} here, {} incoming.",
                count(plan.ahead, "local commit"),
                count(plan.behind, "commit")
            ),
            String::new(),
            "They merge without conflicts, in a merge commit.".into(),
        ];
        let update = Action::Command(Command::Git(GitRequest::Update { plan }));
        self.pop_up(Dialog::ask("Merge incoming commits?", lines, "Merge", update));
    }

    /// Shows the push dialog for `plan`; while one is open, after it. A
    /// plan for the repository shown is left: it is checked again anyway.
    fn offer_push(&mut self, plan: PushPlan) {
        match &self.commits {
            Some(open) if open.pushes(&plan.repository) => {}
            Some(_) => {
                self.waiting_pushes.retain(|waiting| waiting.repository != plan.repository);
                self.waiting_pushes.push_back(plan);
            }
            None => {
                self.commits = Some(CommitsDialog::new(Commits::Push(plan)));
                self.popped_up = Some(Instant::now());
                self.request_commit_files();
            }
        }
    }

    /// Closes the push dialog; the next waiting one shows.
    fn close_commits(&mut self) {
        self.commits = None;
        if let Some(plan) = self.waiting_pushes.pop_front() {
            self.offer_push(plan);
        }
    }

    /// Shows the changes of every changed file, from `path`.
    pub(super) fn show_changes(&mut self, path: &Path) {
        let files = self.tools.changes.files();
        let start = files.iter().position(|(_, file, _)| file == path).unwrap_or(0);
        let entries: Vec<_> = files
            .into_iter()
            .map(|(repository, path, status)| (DiffSource::WorkTree { repository, path }, status))
            .collect();
        if entries.is_empty() {
            return;
        }
        let title = format!("{} changed", count(entries.len(), "file"));
        self.open_diff(title, entries, start);
    }

    /// Opens the diff viewer of `entries` at the one at `start`, its files
    /// listed as in the git panel.
    fn open_diff(&mut self, title: String, entries: Vec<(DiffSource, FileStatus)>, start: usize) {
        let mut viewer = DiffViewer::new(title, entries, start);
        viewer.set_by_folder(self.view.changes_by_folder());
        viewer.set_files_width(self.diff_files_width);
        self.diff = Some(viewer);
        self.request_diff();
    }

    /// Lists changed files in their folders, or plainly, in the git panel
    /// and the diff viewer; the view keeps it for the next start.
    pub(super) fn group_changes_by_folder(&mut self, by_folder: bool) {
        self.tools.changes.set_by_folder(by_folder);
        if let Some(viewer) = &mut self.diff {
            viewer.set_by_folder(by_folder);
        }
        self.engine.send(ViewCommand::GroupChangesByFolder { by_folder }.into());
    }

    /// Asks for the diff the viewer shows, if it lacks it.
    pub(super) fn request_diff(&mut self) {
        if let Some(request) = self.diff.as_mut().and_then(DiffViewer::request) {
            self.engine.send(Command::Git(request));
        }
    }

    /// Asks for the files of the push dialog's commit, if it lacks them.
    fn request_commit_files(&mut self) {
        if let Some(request) = self.commits.as_mut().and_then(CommitsDialog::request) {
            self.engine.send(Command::Git(request));
        }
    }

    /// Takes the git panel's request to show changes or commit.
    pub(super) fn on_changes_git(&mut self, outcome: &ChangeOutcome) {
        match outcome {
            ChangeOutcome::Diff(path) => self.show_changes(path),
            ChangeOutcome::Commit { push } => self.commit(*push),
            _ => {}
        }
    }

    pub(super) fn on_diff_key(&mut self, key: KeyEvent) {
        let Some(viewer) = &mut self.diff else { return };
        let outcome = viewer.key(key);
        self.on_diff_outcome(outcome);
    }

    pub(super) fn on_diff_press(&mut self, hit: Option<Hit>, double: bool) {
        let Some(viewer) = &mut self.diff else { return };
        let Some(hit) = hit else { return };
        let outcome = viewer.click(hit, double);
        self.on_diff_outcome(outcome);
    }

    fn on_diff_outcome(&mut self, outcome: DiffOutcome) {
        match outcome {
            DiffOutcome::None => self.request_diff(),
            DiffOutcome::Close => self.diff = None,
            DiffOutcome::GroupByFolder(by_folder) => self.group_changes_by_folder(by_folder),
            DiffOutcome::Open(file) => {
                self.diff = None;
                let cwd = self.tools.files.root_containing(&file).map(Path::to_owned);
                self.edit(file, cwd, false);
            }
        }
    }

    pub(super) fn on_commits_key(&mut self, key: KeyEvent) {
        let Some(push) = &mut self.commits else { return };
        let outcome = push.key(key);
        self.on_commits_outcome(&outcome);
    }

    pub(super) fn on_commits_press(&mut self, hit: Option<Hit>, double: bool) {
        let Some(push) = &mut self.commits else { return };
        let Some(hit) = hit else { return };
        let outcome = push.click(hit, double);
        self.on_commits_outcome(&outcome);
    }

    fn on_commits_outcome(&mut self, outcome: &CommitsOutcome) {
        match outcome {
            CommitsOutcome::None => {}
            CommitsOutcome::Push => match self.commits.take().map(|open| open.of) {
                Some(Commits::Push(plan)) => {
                    self.send_git(GitRequest::Push { plan });
                    self.close_commits();
                }
                // Outgoing commits: the push is checked first, and shows
                // its own dialog, or why it has to wait.
                Some(Commits::History(history)) => {
                    let repository = history.repository;
                    self.close_commits();
                    if self.tools.changes.busy(&repository).is_none() {
                        self.send_git(GitRequest::CheckPush { repository });
                    }
                }
                None => self.close_commits(),
            },
            CommitsOutcome::Close => self.close_commits(),
            CommitsOutcome::Mark(mark) => {
                if self.open_mark(*mark) {
                    self.close_commits();
                }
            }
            CommitsOutcome::Update => {
                if let Some(open) = &self.commits {
                    let repository = open.of.repository().to_owned();
                    self.close_commits();
                    if self.tools.changes.busy(&repository).is_none() {
                        self.send_git(GitRequest::CheckUpdate { repository });
                    }
                }
            }
            CommitsOutcome::Diff => {
                if let Some((title, entries, start)) =
                    self.commits.as_ref().and_then(CommitsDialog::diff_files)
                {
                    self.open_diff(title, entries, start);
                }
            }
        }
        self.request_commit_files();
    }
}
