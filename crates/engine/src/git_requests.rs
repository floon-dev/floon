//! Git requests of user interfaces, and fetching in the background.
//!
//! Requests run on blocking threads, one operation at a time per
//! repository, and each is answered with exactly one [`Event::Git`]. The
//! repositories shown are fetched now and then, so that their incoming
//! commits show without the user asking.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::{Duration, Instant},
};

use protocol::{Event, GitReply, GitRequest};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use crate::{
    Engine,
    git::{
        diff,
        ops::{self, Stop},
    },
};

/// How often the repositories shown are fetched.
const FETCH_EVERY: Duration = Duration::from_secs(5 * 60);

/// What a blocking git job finished.
#[derive(Debug)]
pub(crate) enum Finished {
    Reply(GitReply),
    /// A background fetch of the repository ended, well or not.
    Fetched(PathBuf),
}

pub(crate) struct GitWork {
    /// Repositories with an operation running.
    busy: HashSet<PathBuf>,
    /// Repositories being fetched in the background.
    fetching: HashSet<PathBuf>,
    /// When each repository was last fetched in the background.
    fetched: HashMap<PathBuf, Instant>,
    finished: UnboundedSender<Finished>,
}

impl GitWork {
    pub(crate) fn new() -> (Self, UnboundedReceiver<Finished>) {
        let (finished, receiver) = mpsc::unbounded_channel();
        let work = Self {
            busy: HashSet::new(),
            fetching: HashSet::new(),
            fetched: HashMap::new(),
            finished,
        };
        (work, receiver)
    }

    /// Runs `job` on a blocking thread; its reply comes back as finished.
    fn spawn(&self, job: impl FnOnce() -> GitReply + Send + 'static) {
        let finished = self.finished.clone();
        tokio::task::spawn_blocking(move || {
            let _ = finished.send(Finished::Reply(job()));
        });
    }
}

impl Engine {
    /// Carries out a git request in the background.
    pub(crate) fn git(&mut self, request: GitRequest) {
        let repository = request.repository().to_owned();
        if let Some(action) = request.action()
            && !self.git_work.busy.insert(repository.clone())
        {
            let message = "Another git operation is still running here.".to_owned();
            self.emit(Event::Git(GitReply::Failed { repository, action, message }));
            return;
        }
        self.git_work.spawn(move || answer(&request));
    }

    /// Takes a finished git job: the repository is free again and shows
    /// what changed.
    pub(crate) fn on_git_finished(&mut self, finished: Finished) {
        match finished {
            Finished::Reply(reply) => {
                if let Some((repository, _)) = reply.finishes() {
                    self.git_work.busy.remove(repository);
                    self.folders.refresh_status(repository);
                }
                self.emit(Event::Git(reply));
            }
            Finished::Fetched(repository) => {
                self.git_work.fetching.remove(&repository);
                self.folders.refresh_status(&repository);
            }
        }
    }

    /// Fetches the repositories shown that track a remote branch and were
    /// not fetched for a while, unless something else runs in them.
    pub(crate) fn fetch_in_background(&mut self) {
        let now = Instant::now();
        let work = &mut self.git_work;
        for repository in self.folders.tracking() {
            let due = work.fetched.get(&repository).is_none_or(|at| now - *at >= FETCH_EVERY);
            if !due || work.busy.contains(&repository) || work.fetching.contains(&repository) {
                continue;
            }
            work.fetched.insert(repository.clone(), now);
            work.fetching.insert(repository.clone());
            let finished = work.finished.clone();
            tokio::task::spawn_blocking(move || {
                if let Err(err) = ops::fetch_upstream(&repository) {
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
        GitRequest::CommitFiles { commit, since, .. } => GitReply::CommitFiles {
            files: diff::commit_files(&repository, commit, since.as_deref()),
            message: since.is_none().then(|| diff::commit_message(&repository, commit)).flatten(),
            repository,
            commit: commit.clone(),
            since: since.clone(),
        },
    }
}
