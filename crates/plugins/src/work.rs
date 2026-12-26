//! What a plugin's program is given while it runs: what the user chose,
//! its settings, and which of its views show.

use engine::{Due, WireClient};
use protocol::{ErrorCode, PluginCall, ShownView};
use tokio::sync::{mpsc, watch};

use crate::settings::Values;

/// Something a plugin is to do, and the answer due for it.
pub(crate) struct Job {
    pub(crate) call: PluginCall,
    pub(crate) due: Due,
}

/// How many jobs a plugin may be busy with; more wait.
const MOST_AT_ONCE: usize = 16;
/// How many may wait besides.
const MOST_WAITING: usize = 64;

/// The end of a run's work that gives it.
#[derive(Clone)]
pub(crate) struct Giver(mpsc::Sender<Job>);

impl Giver {
    /// Has the plugin do `job`, once it runs.
    pub(crate) fn give(&self, job: Job) {
        if let Err(refused) = self.0.try_send(job) {
            let (why, job) = match refused {
                mpsc::error::TrySendError::Full(job) => ("It has too much to do already", job),
                mpsc::error::TrySendError::Closed(job) => ("It does not run", job),
            };
            job.due.fail(ErrorCode::PluginRefused, why);
        }
    }
}

/// The end of a run's work that does it.
pub(crate) struct Work {
    jobs: mpsc::Receiver<Job>,
    /// One seen, but not started on.
    next: Option<Job>,
    settings: watch::Receiver<Values>,
    /// Its views that show.
    shown: watch::Receiver<Vec<ShownView>>,
    /// It ended while these showed: no reason to start again.
    ended_with: Option<Vec<ShownView>>,
}

/// What there is new for a program that runs.
pub(crate) enum News {
    Jobs,
    Settings,
    Shown,
}

pub(crate) fn work(
    settings: watch::Receiver<Values>,
    shown: watch::Receiver<Vec<ShownView>>,
) -> (Giver, Work) {
    let (giver, jobs) = mpsc::channel(MOST_WAITING);
    (Giver(giver), Work { jobs, next: None, settings, shown, ended_with: None })
}

impl Work {
    /// Waits until there is something to do or to show, and leaves it
    /// there. Never ends once no more can come.
    pub(crate) async fn wait(&mut self) {
        while self.next.is_none() && !self.has_to_show() {
            tokio::select! {
                Some(job) = self.jobs.recv() => self.next = Some(job),
                Ok(()) = self.shown.changed() => {}
                else => std::future::pending().await,
            }
        }
    }

    fn has_to_show(&self) -> bool {
        let shown = self.shown.borrow();
        !shown.is_empty() && self.ended_with.as_ref() != Some(&*shown)
    }

    /// Whether any of its views shows.
    pub(crate) fn is_shown(&self) -> bool {
        !self.shown.borrow().is_empty()
    }

    /// It ended by itself: what shows now does not start it again, only
    /// what shows later, or something to do.
    pub(crate) fn ended(&mut self) {
        self.ended_with = Some(self.shown.borrow().clone());
    }

    /// Hands over all there is to do, once [`wait`](Self::wait) said so.
    pub(crate) fn hand_over(&mut self, client: &mut WireClient) {
        while Self::can_take_more(client) {
            let Some(job) = self.next.take().or_else(|| self.jobs.try_recv().ok()) else { return };
            client.call(job.call, job.due);
        }
    }

    pub(crate) fn can_take_more(client: &WireClient) -> bool {
        client.calls() < MOST_AT_ONCE
    }

    /// Waits until there is something to do, if `more` can be taken, or
    /// until the settings changed since they were last told.
    pub(crate) async fn news(&mut self, more: bool) -> News {
        tokio::select! {
            job = self.jobs.recv(), if more && self.next.is_none() && !self.jobs.is_closed() => {
                self.next = job;
                News::Jobs
            }
            () = std::future::ready(()), if more && self.next.is_some() => News::Jobs,
            Ok(()) = self.settings.changed() => News::Settings,
            Ok(()) = self.shown.changed() => News::Shown,
            else => std::future::pending().await,
        }
    }

    pub(crate) fn tell_settings(&mut self, client: &mut WireClient) {
        client.tell_settings(self.settings.borrow_and_update().clone());
    }

    pub(crate) fn tell_shown(&mut self, client: &mut WireClient) {
        client.tell_shown(self.shown.borrow_and_update().clone());
    }

    /// Says of all that is left to do that nothing comes of it, and why.
    pub(crate) fn refuse(&mut self, why: &str) {
        while let Some(job) = self.next.take().or_else(|| self.jobs.try_recv().ok()) {
            job.due.fail(ErrorCode::PluginFailed, why);
        }
    }

    /// Takes no more, for good.
    pub(crate) fn close(mut self, why: &str) {
        self.jobs.close();
        self.refuse(why);
    }
}
