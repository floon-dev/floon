//! A statement's rows, read on as they are asked for: a task holds the
//! statement's transaction and where it read to, so that the next page
//! costs only its rows. The last rows read are kept, for the last page
//! after counting and for a step back; further back, the statement
//! starts again.
//!
//! The task lets go of its connection once nobody asked for a while, or
//! once its [`Cursor`] is dropped.

use std::{collections::VecDeque, time::Duration};

use futures::{StreamExt, future::BoxFuture};
use protocol::{Cell, ColumnInfo};
use sqlx::{AssertSqlSafe, Database, Executor, Pool};
use tokio::sync::{mpsc, oneshot};

use super::{Result, sql_message};

/// How long a cursor waits to be asked again.
const IDLE: Duration = Duration::from_secs(120);

/// Rows kept of those read last.
const TAIL: usize = 1_000;

/// What a statement started.
#[derive(Debug)]
pub enum Started {
    /// Rows, to read through the cursor.
    Rows(Cursor),
    /// No rows: done, having changed as many.
    Done { changed: u64 },
}

/// The rows of a running statement.
#[derive(Debug)]
pub struct Cursor {
    pub columns: Vec<ColumnInfo>,
    wants: mpsc::Sender<Want>,
}

/// The cursor's task is gone: the statement is to be started again.
pub const GONE: &str = "The rows are no longer open.";

#[derive(Debug)]
enum Ask {
    /// `limit` rows from `offset`, and whether more follow.
    Page { offset: u64, limit: u32 },
    /// How many rows there are.
    Count,
}

#[derive(Debug)]
enum Answer {
    Page(Vec<Vec<Cell>>, bool),
    Count(u64),
}

#[derive(Debug)]
struct Want {
    ask: Ask,
    reply: oneshot::Sender<Result<Answer>>,
}

impl Want {
    /// Whether it starts before what `read` still has.
    fn is_behind(&self, read: &Read) -> bool {
        match self.ask {
            Ask::Page { offset, .. } => offset < read.first_kept(),
            // Counting reads on to the end.
            Ask::Count => false,
        }
    }
}

impl Cursor {
    /// `limit` rows from `offset`, and whether more follow.
    pub async fn page(&self, offset: u64, limit: u32) -> Result<(Vec<Vec<Cell>>, bool)> {
        match self.ask(Ask::Page { offset, limit }).await? {
            Answer::Page(rows, more) => Ok((rows, more)),
            Answer::Count(_) => Err(GONE.into()),
        }
    }

    /// How many rows there are; reads them all.
    pub async fn count(&self) -> Result<u64> {
        match self.ask(Ask::Count).await? {
            Answer::Count(rows) => Ok(rows),
            Answer::Page(..) => Err(GONE.into()),
        }
    }

    async fn ask(&self, ask: Ask) -> Result<Answer> {
        let (reply, answer) = oneshot::channel();
        self.wants.send(Want { ask, reply }).await.map_err(|_| GONE.to_owned())?;
        answer.await.map_err(|_| GONE.to_owned())?
    }
}

/// Rows read one at a time, from the first.
pub(super) trait Rows: Send {
    /// The next row, if there is one.
    fn next(&mut self) -> BoxFuture<'_, Result<Option<Vec<Cell>>>>;
}

/// How far the rows were read, and the last of them.
#[derive(Debug, Default)]
struct Read {
    /// Rows read.
    position: u64,
    /// The last rows read, up to [`TAIL`].
    tail: VecDeque<Vec<Cell>>,
    /// The last row was read.
    done: bool,
}

impl Read {
    /// The first row still kept.
    fn first_kept(&self) -> u64 {
        self.position - self.tail.len() as u64
    }

    /// Reads the next row, if there is one.
    async fn next(&mut self, rows: &mut dyn Rows) -> Result<Option<&Vec<Cell>>> {
        if self.done {
            return Ok(None);
        }
        let Some(row) = rows.next().await? else {
            self.done = true;
            return Ok(None);
        };
        if self.tail.len() == TAIL {
            self.tail.pop_front();
        }
        self.tail.push_back(row);
        self.position += 1;
        Ok(self.tail.back())
    }
}

/// Answers `ask` from the rows kept and those read on from `rows`.
async fn serve(rows: &mut dyn Rows, read: &mut Read, ask: &Ask) -> Result<Answer> {
    match *ask {
        Ask::Page { offset, limit } => {
            let end = offset + u64::from(limit);
            let first = read.first_kept();
            let mut page: Vec<Vec<Cell>> = (offset.max(first)..end.min(read.position))
                .map(|at| read.tail[usize::try_from(at - first).unwrap_or(usize::MAX)].clone())
                .collect();
            // On to one past the page, which tells whether more follow.
            while read.position <= end {
                let at = read.position;
                let Some(row) = read.next(rows).await? else { break };
                if (offset..end).contains(&at) {
                    page.push(row.clone());
                }
            }
            Ok(Answer::Page(page, read.position > end))
        }
        Ask::Count => {
            while read.next(rows).await?.is_some() {}
            Ok(Answer::Count(read.position))
        }
    }
}

/// Waits for the next ask; none once idle or dropped.
async fn wait(wants: &mut mpsc::Receiver<Want>) -> Option<Want> {
    tokio::time::timeout(IDLE, wants.recv()).await.ok().flatten()
}

/// The cursor of `sql` on a server: its rows read in a transaction begun
/// with `begin`, each turned into cells by `cells`.
pub(super) fn server<DB>(
    pool: Pool<DB>,
    begin: &'static str,
    sql: String,
    columns: Vec<ColumnInfo>,
    cells: fn(&DB::Row, &[ColumnInfo]) -> Vec<Cell>,
) -> Cursor
where
    DB: Database,
    for<'c> &'c mut DB::Connection: Executor<'c, Database = DB>,
{
    let (sender, mut wants) = mpsc::channel(4);
    let kept = columns.clone();
    tokio::spawn(async move {
        let mut pending = None;
        loop {
            let Some(want) = (match pending.take() {
                Some(want) => Some(want),
                None => wait(&mut wants).await,
            }) else {
                return;
            };
            let mut transaction = match pool.begin_with(begin).await {
                Ok(transaction) => transaction,
                Err(err) => {
                    let _ = want.reply.send(Err(sql_message(err)));
                    continue;
                }
            };
            {
                let stream = sqlx::raw_sql(AssertSqlSafe(sql.clone())).fetch(&mut *transaction);
                let mut rows = Stream { rows: stream, columns: &kept, cells };
                let mut read = Read::default();
                let mut want = Some(want);
                loop {
                    let Some(next) = (match want.take() {
                        Some(want) => Some(want),
                        None => wait(&mut wants).await,
                    }) else {
                        return;
                    };
                    // Behind what was kept: started again.
                    if next.is_behind(&read) {
                        pending = Some(next);
                        break;
                    }
                    let answer = serve(&mut rows, &mut read, &next.ask).await;
                    let failed = answer.is_err();
                    let _ = next.reply.send(answer);
                    if failed {
                        break;
                    }
                }
            }
            let _ = transaction.rollback().await;
        }
    });
    Cursor { columns, wants: sender }
}

struct Stream<'a, S, R> {
    rows: S,
    columns: &'a [ColumnInfo],
    cells: fn(&R, &[ColumnInfo]) -> Vec<Cell>,
}

impl<S, R> Rows for Stream<'_, S, R>
where
    S: futures::Stream<Item = std::result::Result<R, sqlx::Error>> + Unpin + Send,
    R: Send,
{
    fn next(&mut self) -> BoxFuture<'_, Result<Option<Vec<Cell>>>> {
        Box::pin(async move {
            match self.rows.next().await {
                Some(Ok(row)) => Ok(Some((self.cells)(&row, self.columns))),
                Some(Err(err)) => Err(sql_message(err)),
                None => Ok(None),
            }
        })
    }
}

/// A cursor whose pages are each read by `read` afresh, as of a local
/// file: skipping rows costs little there.
pub(super) fn reread(
    columns: Vec<ColumnInfo>,
    read: impl Fn(u64, Option<u32>) -> BoxFuture<'static, Result<(Vec<Vec<Cell>>, bool, u64)>>
    + Send
    + 'static,
) -> Cursor {
    let (sender, mut wants) = mpsc::channel::<Want>(4);
    tokio::spawn(async move {
        while let Some(want) = wait(&mut wants).await {
            let answer = match want.ask {
                Ask::Page { offset, limit } => {
                    read(offset, Some(limit)).await.map(|(rows, more, _)| Answer::Page(rows, more))
                }
                Ask::Count => read(0, None).await.map(|(_, _, count)| Answer::Count(count)),
            };
            let _ = want.reply.send(answer);
        }
    });
    Cursor { columns, wants: sender }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Numbered rows, `n` of them.
    struct Numbers(u64, u64);

    impl Rows for Numbers {
        fn next(&mut self) -> BoxFuture<'_, Result<Option<Vec<Cell>>>> {
            let row = (self.0 < self.1).then(|| vec![Cell::Number(self.0.to_string())]);
            self.0 += 1;
            Box::pin(async move { Ok(row) })
        }
    }

    fn page(answer: Answer) -> (Vec<String>, bool) {
        let Answer::Page(rows, more) = answer else { panic!() };
        (rows.iter().map(|row| row[0].text().unwrap().to_owned()).collect(), more)
    }

    #[tokio::test]
    async fn pages_read_on_and_the_last_rows_are_kept() {
        let mut rows = Numbers(0, 5000);
        let mut read = Read::default();
        let ask = |offset, limit| Ask::Page { offset, limit };
        let first = serve(&mut rows, &mut read, &ask(0, 2)).await.unwrap();
        assert_eq!(page(first), (vec!["0".into(), "1".into()], true));
        // The row read to tell more follow is kept for the next page.
        let next = serve(&mut rows, &mut read, &ask(2, 2)).await.unwrap();
        assert_eq!(page(next), (vec!["2".into(), "3".into()], true));
        let Answer::Count(count) = serve(&mut rows, &mut read, &Ask::Count).await.unwrap() else {
            panic!()
        };
        assert_eq!(count, 5000);
        // The last page after counting, without starting again.
        let want = Want { ask: ask(4990, 20), reply: oneshot::channel().0 };
        assert!(!want.is_behind(&read));
        let last = serve(&mut rows, &mut read, &ask(4990, 20)).await.unwrap();
        assert_eq!(page(last).0.len(), 10);
        let far = Want { ask: ask(10, 20), reply: oneshot::channel().0 };
        assert!(far.is_behind(&read), "too far back: started again");
    }
}
