//! Git from the interface: sending requests, what their replies open or
//! say, and the push dialog and diff viewer.
//!
//! The workflow keeps every step visible and cancellable: an update that
//! only moves the branch forward runs right away; one that merges asks
//! first; one that cannot run safely says why. Push always shows what it
//! sends first. Commit takes the ticked files and the message typed.

use std::{path::Path, time::Instant};

use crossterm::event::KeyEvent;
use protocol::{
    Command, DiffSource, GitAction, GitReply, GitRequest, PushPlan, Refusal, UpdatePlan, count,
};

use super::App;
use crate::{
    actions::Action,
    hit::{GitButton, Hit},
    views::{
        changes::{ChangeOutcome, Part},
        dialog::Dialog,
        diff_view::{DiffOutcome, DiffViewer},
        push_dialog::{PushDialog, PushOutcome},
        toast::ToastKind,
    },
};

impl App {
    /// Sends a git request; one that changes something keeps its
    /// repository busy until the reply.
    pub(super) fn send_git(&mut self, request: GitRequest) {
        if let Some(action) = request.action() {
            let repository = request.repository().to_owned();
            self.tools.changes.busy.insert(repository, action);
        }
        self.engine.send(Command::Git(request));
    }

    /// A button of the git panel.
    pub(super) fn on_git_button(&mut self, button: GitButton) {
        let Some(repository) = self.tools.changes.repository().map(Path::to_owned) else { return };
        if self.tools.changes.busy.contains_key(&repository)
            && matches!(button, GitButton::Update | GitButton::Push)
        {
            return;
        }
        match button {
            GitButton::Update => self.send_git(GitRequest::CheckUpdate { repository }),
            GitButton::Push => self.send_git(GitRequest::CheckPush { repository }),
            GitButton::Commit => self.commit(false),
            GitButton::CommitAndPush => self.commit(true),
        }
    }

    /// Commits the ticked files with the message typed; then pushes, if
    /// asked. What is missing is said below the message.
    pub(super) fn commit(&mut self, push: bool) {
        let changes = &mut self.tools.changes;
        match changes.commits() {
            Ok(commits) => {
                changes.error = None;
                changes.commit_missed = false;
                if push {
                    let repositories = commits.iter().map(|c| c.repository().to_owned());
                    changes.push_after_commit.extend(repositories);
                }
                for commit in commits {
                    self.send_git(commit);
                }
            }
            Err(error) => {
                changes.error = Some(error);
                changes.focused = true;
                changes.part = Part::Message;
            }
        }
    }

    pub(super) fn on_git_reply(&mut self, reply: GitReply) {
        if let Some((repository, _)) = reply.finishes() {
            self.tools.changes.busy.remove(repository);
        }
        match reply {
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
            GitReply::Done { repository, action, summary } => {
                self.toast(summary, ToastKind::Info);
                if action == GitAction::Commit {
                    let changes = &mut self.tools.changes;
                    // The message is used up once every commit is made.
                    let waiting = changes.busy.values().any(|action| *action == GitAction::Commit);
                    if !waiting && !changes.commit_missed {
                        changes.message.clear();
                        changes.part = Part::List;
                    }
                    if changes.push_after_commit.remove(&repository) {
                        self.send_git(GitRequest::CheckPush { repository });
                    }
                }
            }
            GitReply::Refused { repository, action, refusal } => {
                let changes = &mut self.tools.changes;
                changes.push_after_commit.remove(&repository);
                changes.commit_missed |= action == GitAction::Commit;
                self.refused(&repository, action, &refusal);
            }
            GitReply::Failed { repository, action, message } => {
                let changes = &mut self.tools.changes;
                changes.push_after_commit.remove(&repository);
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
                if let Some(push) = &mut self.push {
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
        let lines = refusal.explain(repository);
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
        match &self.push {
            Some(open) if open.plan.repository == plan.repository => {}
            Some(_) => {
                self.waiting_pushes.retain(|waiting| waiting.repository != plan.repository);
                self.waiting_pushes.push_back(plan);
            }
            None => {
                self.push = Some(PushDialog::new(plan));
                self.popped_up = Some(Instant::now());
                self.request_commit_files();
            }
        }
    }

    /// Closes the push dialog; the next waiting one shows.
    fn close_push(&mut self) {
        self.push = None;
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
        self.diff = Some(DiffViewer::new(title, entries, start));
        self.request_diff();
    }

    /// Asks for the diff the viewer shows, if it lacks it.
    pub(super) fn request_diff(&mut self) {
        if let Some(request) = self.diff.as_mut().and_then(DiffViewer::request) {
            self.engine.send(Command::Git(request));
        }
    }

    /// Asks for the files of the push dialog's commit, if it lacks them.
    fn request_commit_files(&mut self) {
        if let Some(request) = self.push.as_mut().and_then(PushDialog::request) {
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
            DiffOutcome::Open(file) => {
                self.diff = None;
                let cwd = self.tools.files.root_containing(&file).map(Path::to_owned);
                self.edit(file, cwd, false);
            }
        }
    }

    pub(super) fn on_push_key(&mut self, key: KeyEvent) {
        let Some(push) = &mut self.push else { return };
        let outcome = push.key(key);
        self.on_push_outcome(&outcome);
    }

    pub(super) fn on_push_press(&mut self, hit: Option<Hit>, double: bool) {
        let Some(push) = &mut self.push else { return };
        let Some(hit) = hit else { return };
        let outcome = push.click(hit, double);
        self.on_push_outcome(&outcome);
    }

    fn on_push_outcome(&mut self, outcome: &PushOutcome) {
        match outcome {
            PushOutcome::None => {}
            PushOutcome::Push => {
                if let Some(push) = self.push.take() {
                    self.send_git(GitRequest::Push { plan: push.plan });
                }
                self.close_push();
            }
            PushOutcome::Cancel => self.close_push(),
            PushOutcome::Diff => {
                if let Some((title, entries, start)) =
                    self.push.as_ref().and_then(PushDialog::diff_files)
                {
                    self.diff = Some(DiffViewer::new(title, entries, start));
                    self.request_diff();
                }
            }
        }
        self.request_commit_files();
    }
}
