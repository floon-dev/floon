//! Git requests of user interfaces, and fetching in the background.
//!
//! Requests run on blocking threads, one operation at a time per
//! repository, and each is answered with exactly one [`Event::Git`] to the
//! client that asked, also when the job panics; every client learns which
//! repositories are busy. A commit asked to go on to a push is followed by
//! the push's check, answered to the same request. The repositories shown
//! are fetched now and then, so that their incoming commits show without
//! the user asking; an operation asked for meanwhile waits for the fetch,
//! as git would refuse two at once.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
    time::{Duration, Instant},
};

use protocol::{Event, GitAction, GitReply, GitRequest};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use crate::{
    Engine, Route,
    background::unwinding,
    git::{
        branches, diff,
        ops::{self, Stop},
    },
};

/// How often the repositories shown are fetched.
const FETCH_EVERY: Duration = Duration::from_secs(5 * 60);

/// What a blocking git job finished.
#[derive(Debug)]
pub(crate) enum Finished {
    /// The answer to a client's request; with `check_push`, a commit made
    /// goes on to the check of its push.
    Reply { route: Route, reply: GitReply, check_push: bool },
    /// A background fetch of the repository ended, well or not.
    Fetched(PathBuf),
}

pub(crate) struct GitWork {
    /// Repositories with an operation running, and which.
    busy: BTreeMap<PathBuf, GitAction>,
    /// Repositories being fetched in the background.
    fetching: HashSet<PathBuf>,
    /// When each repository was last fetched in the background.
    fetched: HashMap<PathBuf, Instant>,
    /// Operations that wait for a background fetch of their repository.
    waiting: Vec<(Route, GitRequest)>,
    finished: UnboundedSender<Finished>,
}

impl GitWork {
    pub(crate) fn new() -> (Self, UnboundedReceiver<Finished>) {
        let (finished, receiver) = mpsc::unbounded_channel();
        let work = Self {
            busy: BTreeMap::new(),
            fetching: HashSet::new(),
            fetched: HashMap::new(),
            waiting: Vec::new(),
            finished,
        };
        (work, receiver)
    }

    /// Answers `request` on a blocking thread; the reply comes back as
    /// finished. A job that panics fails its operation, which frees the
    /// repository.
    fn spawn(&self, route: Route, request: GitRequest) {
        let finished = self.finished.clone();
        let check_push = matches!(request, GitRequest::Commit { check_push: true, .. });
        tokio::task::spawn_blocking(move || {
            let reply = unwinding("git", || answer(&request)).map_or_else(
                || failed(&request, "git could not be asked: floon ran into a bug."),
                Some,
            );
            if let Some(reply) = reply {
                let _ = finished.send(Finished::Reply { route, reply, check_push });
            }
        });
    }

    /// The repositories with an operation running, and which.
    pub(crate) fn busy(&self) -> BTreeMap<PathBuf, GitAction> {
        self.busy.clone()
    }

    /// Forgets repositories no longer shown.
    fn keep(&mut self, shown: &HashSet<PathBuf>) {
        self.fetched.retain(|repository, _| shown.contains(repository));
    }
}

/// The reply that fails `request`'s operation; none for questions.
fn failed(request: &GitRequest, message: &str) -> Option<GitReply> {
    let action = request.action()?;
    let repository = request.repository().to_owned();
    Some(GitReply::Failed { repository, action, message: message.to_owned() })
}

impl Engine {
    /// Carries out a git request in the background.
    pub(crate) fn git(&mut self, route: Route, request: GitRequest) {
        let repository = request.repository().to_owned();
        if let Some(action) = request.action() {
            if self.git_work.busy.contains_key(&repository) {
                let reply = failed(&request, "Another git operation is still running here.");
                let reply = reply.expect("an operation");
                self.clients.to(route.client, Event::Git { request: route.request, reply });
                return;
            }
            self.git_work.busy.insert(repository.clone(), action);
            self.emit(&Event::GitBusy { busy: self.git_work.busy() });
            if self.git_work.fetching.contains(&repository) {
                self.git_work.waiting.push((route, request));
                return;
            }
        }
        self.git_work.spawn(route, request);
    }

    /// Takes a finished git job: the repository is free again and shows
    /// what changed.
    pub(crate) fn on_git_finished(&mut self, finished: Finished) {
        match finished {
            Finished::Reply { route, reply, check_push } => {
                if let Some((repository, _)) = reply.finishes() {
                    self.git_work.busy.remove(repository);
                    self.folders.refresh_status(repository);
                    self.emit(&Event::GitBusy { busy: self.git_work.busy() });
                }
                let push = match &reply {
                    GitReply::Done { repository, action: GitAction::Commit, .. } if check_push => {
                        Some(GitRequest::CheckPush { repository: repository.clone() })
                    }
                    _ => None,
                };
                self.clients.to(route.client, Event::Git { request: route.request, reply });
                if let Some(push) = push {
                    self.git(route, push);
                }
            }
            Finished::Fetched(repository) => {
                let work = &mut self.git_work;
                work.fetching.remove(&repository);
                let (ready, waiting) = std::mem::take(&mut work.waiting)
                    .into_iter()
                    .partition(|(_, request)| request.repository() == repository);
                work.waiting = waiting;
                for (route, request) in ready {
                    work.spawn(route, request);
                }
                self.folders.refresh_status(&repository);
            }
        }
    }

    /// Fetches the repositories shown that track a remote branch and were
    /// not fetched for a while, unless something else runs in them.
    pub(crate) fn fetch_in_background(&mut self) {
        let now = Instant::now();
        let tracking = self.folders.tracking();
        let work = &mut self.git_work;
        work.keep(&tracking.iter().cloned().collect());
        for repository in tracking {
            let due = work.fetched.get(&repository).is_none_or(|at| now - *at >= FETCH_EVERY);
            if !due || work.busy.contains_key(&repository) || work.fetching.contains(&repository) {
                continue;
            }
            work.fetched.insert(repository.clone(), now);
            work.fetching.insert(repository.clone());
            let finished = work.finished.clone();
            tokio::task::spawn_blocking(move || {
                if let Some(Err(err)) = unwinding("fetch", || ops::fetch_upstream(&repository)) {
                    tracing::debug!(%err, repository = %repository.display(), "not fetched");
                }
                let _ = finished.send(Finished::Fetched(repository));
            });
        }
    }
}

/// Carries out `request`; blocks.
fn answer(request: &GitRequest) -> GitReply {
    let repository = request.repository().to_owned();
    let action = request.action();
    // The reply to an operation that ended, well or not.
    let ended = |result: Result<String, Stop>| {
        let action = action.expect("operations have an action");
        match result {
            Ok(summary) => GitReply::Done { repository: repository.clone(), action, summary },
            Err(Stop::Refused(refusal)) => {
                GitReply::Refused { repository: repository.clone(), action, refusal }
            }
            Err(Stop::Failed(message)) => {
                GitReply::Failed { repository: repository.clone(), action, message }
            }
        }
    };
    match request {
        GitRequest::CheckUpdate { .. } => match ops::check_update(&repository) {
            Ok(plan) => GitReply::UpdateChecked { repository, result: Ok(plan) },
            Err(Stop::Refused(refusal)) => {
                GitReply::UpdateChecked { repository, result: Err(refusal) }
            }
            Err(failed) => ended(Err(failed)),
        },
        GitRequest::Update { plan } => ended(ops::update(plan)),
        GitRequest::Commit { files, message, .. } => {
            ended(ops::commit(&repository, files, message))
        }
        GitRequest::CheckPush { .. } => match ops::check_push(&repository) {
            Ok(plan) => GitReply::PushChecked { repository, result: Ok(plan) },
            Err(Stop::Refused(refusal)) => {
                GitReply::PushChecked { repository, result: Err(refusal) }
            }
            Err(failed) => ended(Err(failed)),
        },
        GitRequest::Push { plan } => ended(ops::push(plan)),
        GitRequest::Diff { source } => {
            GitReply::Diff { source: source.clone(), diff: diff::diff(source) }
        }
        GitRequest::Branches { fetch, .. } => {
            if *fetch && let Err(message) = branches::fetch_all(&repository) {
                return ended(Err(Stop::Failed(message)));
            }
            GitReply::Branches { result: branches::list(&repository), repository, fetched: *fetch }
        }
        GitRequest::CheckSwitch { branch, remote, .. } => {
            match branches::check_switch(&repository, branch, *remote) {
                Ok(plan) => GitReply::SwitchChecked { repository, result: Ok(plan) },
                Err(Stop::Refused(refusal)) => {
                    GitReply::SwitchChecked { repository, result: Err(refusal) }
                }
                Err(failed) => ended(Err(failed)),
            }
        }
        GitRequest::Switch { plan } => ended(branches::switch(plan)),
        GitRequest::CreateBranch { name, .. } => ended(branches::create_branch(&repository, name)),
        GitRequest::CheckDelete { branch, .. } => {
            match branches::check_delete(&repository, branch) {
                Ok(plan) => GitReply::DeleteChecked { repository, result: Ok(plan) },
                Err(Stop::Refused(refusal)) => {
                    GitReply::DeleteChecked { repository, result: Err(refusal) }
                }
                Err(failed) => ended(Err(failed)),
            }
        }
        GitRequest::Delete { plan } => ended(branches::delete(plan)),
        GitRequest::History { branch, remote, .. } => GitReply::History {
            result: branches::history(&repository, branch.as_deref(), *remote),
            repository,
        },
        GitRequest::Incoming { .. } => {
            GitReply::History { result: branches::incoming(&repository), repository }
        }
        GitRequest::Outgoing { .. } => {
            GitReply::History { result: branches::outgoing(&repository), repository }
        }
        GitRequest::CommitFiles { commit, since, .. } => GitReply::CommitFiles {
            files: diff::commit_files(&repository, commit, since.as_deref()),
            message: since.is_none().then(|| diff::commit_message(&repository, commit)).flatten(),
            repository,
            commit: commit.clone(),
            since: since.clone(),
        },
    }
}
