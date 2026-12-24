//! The transactions kept open, by id, as the user began them: each holds
//! a connection of its database, as opened, in a task of its own, which
//! runs its statements in order until it is committed or rolled back.
//! Left unused for [`IDLE`], or once its database closes, it is rolled
//! back: changes wait for a commit, never forever.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use tokio::sync::{mpsc, oneshot};

use crate::{
    driver::{Error, Ran, Result, Transaction, Writes},
    open::Opened,
};

/// How long a transaction waits for its next statement.
const IDLE: Duration = Duration::from_secs(30 * 60);

/// Most transactions open of one database: each holds one of its
/// connections.
pub(crate) const MOST: usize = 2;

pub(crate) struct Transactions {
    open: Mutex<HashMap<u64, Kept>>,
    next: AtomicU64,
}

struct Kept {
    database: Arc<Opened>,
    jobs: mpsc::Sender<Job>,
}

enum Job {
    Run { sql: String, reply: oneshot::Sender<Result<Ran>> },
    End { commit: bool, reply: oneshot::Sender<Result<()>> },
}

impl Default for Transactions {
    fn default() -> Self {
        Self { open: Mutex::default(), next: AtomicU64::new(1) }
    }
}

/// Said of a transaction that is gone.
const GONE: &str = "The transaction is over: what was not committed is rolled back.";

impl Transactions {
    /// Begins a transaction of `database`: its id.
    pub async fn begin(&self, database: &Arc<Opened>) -> Result<u64> {
        let of_one =
            self.lock().values().filter(|kept| Arc::ptr_eq(&kept.database, database)).count();
        if of_one >= MOST {
            return Err("Too many transactions are open: commit or roll one back.".into());
        }
        let transaction = database.driver.begin(Writes::Statements).await?;
        let (jobs, waiting) = mpsc::channel(4);
        tokio::spawn(serve(transaction, waiting));
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        self.lock().insert(id, Kept { database: Arc::clone(database), jobs });
        Ok(id)
    }

    /// Runs `sql` in transaction `id`, of `database` as opened now; if it
    /// ends the transaction, that is [`Error::Over`].
    pub async fn run(&self, id: u64, database: &Arc<Opened>, sql: &str) -> Result<Ran> {
        let jobs = self.jobs(id, Some(database))?;
        let (reply, answer) = oneshot::channel();
        jobs.send(Job::Run { sql: sql.to_owned(), reply }).await.map_err(|_| self.gone(id))?;
        let ran = answer.await.map_err(|_| self.gone(id))?;
        if matches!(ran, Err(Error::Over(_))) {
            self.lock().remove(&id);
        }
        ran
    }

    /// Commits transaction `id`, or rolls it back: it ends either way.
    pub async fn end(&self, id: u64, commit: bool) -> Result<()> {
        let jobs = self.jobs(id, None)?;
        self.lock().remove(&id);
        let (reply, answer) = oneshot::channel();
        jobs.send(Job::End { commit, reply }).await.map_err(|_| self.gone(id))?;
        answer.await.map_err(|_| self.gone(id))?
    }

    /// Rolls back those of `database`: it closes.
    pub fn close_of(&self, database: &Arc<Opened>) {
        self.lock().retain(|_, kept| !Arc::ptr_eq(&kept.database, database));
    }

    fn jobs(&self, id: u64, database: Option<&Arc<Opened>>) -> Result<mpsc::Sender<Job>> {
        let open = self.lock();
        let kept = open.get(&id).ok_or_else(|| Error::Over(GONE.into()))?;
        if database.is_some_and(|database| !Arc::ptr_eq(&kept.database, database)) {
            return Err(Error::Over(GONE.into()));
        }
        Ok(kept.jobs.clone())
    }

    /// Forgets `id`, its task ended: what to say.
    fn gone(&self, id: u64) -> Error {
        self.lock().remove(&id);
        Error::Over(GONE.into())
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<u64, Kept>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Runs the jobs of `transaction` until it ends; rolled back once idle,
/// or once nobody can send it more.
async fn serve(mut transaction: Box<dyn Transaction>, mut jobs: mpsc::Receiver<Job>) {
    loop {
        let Ok(Some(job)) = tokio::time::timeout(IDLE, jobs.recv()).await else {
            let _ = transaction.rollback().await;
            return;
        };
        match job {
            Job::Run { sql, reply } => {
                let ran = transaction.step(&sql).await;
                let over = matches!(ran, Err(Error::Over(_)));
                let _ = reply.send(ran);
                if over {
                    return;
                }
            }
            Job::End { commit, reply } => {
                let ended =
                    if commit { transaction.commit().await } else { transaction.rollback().await };
                let _ = reply.send(ended);
                return;
            }
        }
    }
}
