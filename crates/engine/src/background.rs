//! Blocking work off the engine's task, so input is never held up by it.
//!
//! A [`Worker`] owns the state of one kind of job (the process table, the
//! cache of session files, …) and runs one job at a time on Tokio's
//! blocking threads. While a job runs, its state travels with it; the
//! engine gets both back through a channel and hands the state back with
//! [`Worker::finish`].

use std::panic::{AssertUnwindSafe, catch_unwind};

use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

/// A finished job: the worker's state, and the job's result unless it
/// panicked.
pub(crate) struct Done<S, R> {
    state: S,
    result: Option<R>,
}

pub(crate) struct Worker<S, R> {
    name: &'static str,
    /// `None` while a job has it.
    state: Option<S>,
    done: UnboundedSender<Done<S, R>>,
}

impl<S, R> Worker<S, R>
where
    S: Default + Send + 'static,
    R: Send + 'static,
{
    /// A worker named `name` for logs, and where its finished jobs arrive.
    pub(crate) fn new(name: &'static str, state: S) -> (Self, UnboundedReceiver<Done<S, R>>) {
        let (done, finished) = mpsc::unbounded_channel();
        (Self { name, state: Some(state), done }, finished)
    }

    /// Whether a job runs.
    pub(crate) fn busy(&self) -> bool {
        self.state.is_none()
    }

    /// Starts `job` unless one runs already; returns whether it started.
    /// A job that panics is logged, and the worker starts over with a
    /// fresh state.
    pub(crate) fn start(&mut self, job: impl FnOnce(&mut S) -> R + Send + 'static) -> bool {
        let Some(mut state) = self.state.take() else { return false };
        let (name, done) = (self.name, self.done.clone());
        tokio::task::spawn_blocking(move || {
            let finished = if let Ok(result) = catch_unwind(AssertUnwindSafe(|| job(&mut state))) {
                Done { state, result: Some(result) }
            } else {
                tracing::error!(worker = name, "background job panicked; starting over");
                Done { state: S::default(), result: None }
            };
            // The engine stopped listening only when it shuts down.
            let _ = done.send(finished);
        });
        true
    }

    /// Takes back the state of a finished job; returns its result.
    pub(crate) fn finish(&mut self, done: Done<S, R>) -> Option<R> {
        self.state = Some(done.state);
        done.result
    }

    /// Runs `job` right here, e.g. while shutting down; `None` while a job
    /// runs in the background.
    pub(crate) fn run_here<T>(&mut self, job: impl FnOnce(&mut S) -> T) -> Option<T> {
        self.state.as_mut().map(job)
    }

    /// Waits for the running job, if any, takes its state back and returns
    /// its result.
    pub(crate) async fn settle(
        &mut self,
        finished: &mut UnboundedReceiver<Done<S, R>>,
    ) -> Option<R> {
        if !self.busy() {
            return None;
        }
        let done = finished.recv().await?;
        self.finish(done)
    }
}

/// Runs a blocking `job`; `None` if it panicked, which is logged as `what`.
/// For jobs whose completion must be reported however they end: a flag
/// that says one runs would otherwise stay set.
pub(crate) fn unwinding<R>(what: &str, job: impl FnOnce() -> R) -> Option<R> {
    catch_unwind(AssertUnwindSafe(job))
        .inspect_err(|_| tracing::error!(job = what, "background job panicked"))
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn jobs_return_their_state_and_result() {
        let (mut worker, mut finished) = Worker::<u32, u32>::new("test", 1);
        assert!(worker.start(|state| {
            *state += 1;
            *state * 10
        }));
        assert!(worker.busy());
        assert!(!worker.start(|_| 0), "one job at a time");
        let done = finished.recv().await.unwrap();
        assert_eq!(worker.finish(done), Some(20));
        assert_eq!(worker.run_here(|state| *state), Some(2));
    }

    #[tokio::test]
    async fn a_panicking_job_starts_the_worker_over() {
        let (mut worker, mut finished) = Worker::<u32, ()>::new("test", 7);
        worker.start(|_| panic!("boom"));
        let done = finished.recv().await.unwrap();
        assert_eq!(worker.finish(done), None);
        assert_eq!(worker.run_here(|state| *state), Some(0));
    }
}
