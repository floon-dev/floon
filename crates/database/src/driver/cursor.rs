//! A statement's rows, read on as they are asked for: a task holds the
//! statement's transaction and where it read to, so that the next page
//! costs only its rows. The last rows read are kept, for the last page
//! after counting and for a step back, and with them the whole text of
//! their long values, as far as [`WHOLE_BYTES`] allows; further back,
//! the statement starts again.
//!
//! The task lets go of its connection once nobody asked for a while, or
//! once its [`Cursor`] is dropped.

use std::{collections::VecDeque, time::Duration};

use futures::{StreamExt, future::BoxFuture};
use protocol::{Cell, ColumnInfo};
use sqlx::{AssertSqlSafe, Database, Executor, Pool};
use tokio::sync::{mpsc, oneshot};

use super::{Error, Ran, Result, sql_message};

/// How long a cursor waits to be asked again.
const IDLE: Duration = Duration::from_secs(120);

/// Rows kept of those read last.
const TAIL: usize = 1_000;

/// Bytes of whole long values kept with them; the oldest let go first.
pub(super) const WHOLE_BYTES: usize = 32 << 20;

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
    /// Rows after its last were given, and not kept.
    pub cut: bool,
    wants: mpsc::Sender<Want>,
}

#[derive(Debug)]
enum Ask {
    /// `limit` rows from `offset`, and whether more follow.
    Page { offset: u64, limit: u32 },
    /// How many rows there are.
    Count,
    /// The value of `row` at `column`, whole.
    Value { row: u64, column: usize },
}

#[derive(Debug)]
enum Answer {
    Page(Vec<Vec<Cell>>, bool),
    Count(u64),
    Value(Cell),
}

/// A row read: its cells, and the whole text of those cut, up to
/// [`VALUE_CHARS`].
#[derive(Debug, Default)]
pub struct Row {
    pub cells: Vec<Cell>,
    pub whole: Vec<(usize, String)>,
}

impl Row {
    /// Its value at `column`, whole; `None` if that was let go.
    fn whole_cell(&self, column: usize) -> Option<Cell> {
        match self.cells.get(column)? {
            Cell::Cut { chars, .. } => {
                let (_, text) = self.whole.iter().find(|(at, _)| *at == column)?;
                Some(super::whole_cell(text.clone(), *chars))
            }
            cell => Some(cell.clone()),
        }
    }

    pub(super) fn whole_bytes(&self) -> usize {
        self.whole.iter().map(|(_, text)| text.len()).sum()
    }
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
            Ask::Value { row, column } => {
                row < read.first_kept()
                    || read.kept(row).is_some_and(|kept| kept.whole_cell(column).is_none())
            }
        }
    }
}

impl Cursor {
    /// `limit` rows from `offset`, and whether more follow.
    pub async fn page(&self, offset: u64, limit: u32) -> Result<(Vec<Vec<Cell>>, bool)> {
        match self.ask(Ask::Page { offset, limit }).await? {
            Answer::Page(rows, more) => Ok((rows, more)),
            _ => Err(Error::Gone),
        }
    }

    /// How many rows there are; reads them all.
    pub async fn count(&self) -> Result<u64> {
        match self.ask(Ask::Count).await? {
            Answer::Count(rows) => Ok(rows),
            _ => Err(Error::Gone),
        }
    }

    /// The value of `row` at `column`, whole.
    pub async fn value(&self, row: u64, column: usize) -> Result<Cell> {
        match self.ask(Ask::Value { row, column }).await? {
            Answer::Value(cell) => Ok(cell),
            _ => Err(Error::Gone),
        }
    }

    async fn ask(&self, ask: Ask) -> Result<Answer> {
        let (reply, answer) = oneshot::channel();
        self.wants.send(Want { ask, reply }).await.map_err(|_| Error::Gone)?;
        answer.await.map_err(|_| Error::Gone)?
    }
}

/// Rows read one at a time, from the first.
pub(super) trait Rows: Send {
    /// The next row, if there is one.
    fn next(&mut self) -> BoxFuture<'_, Result<Option<Row>>>;
}

/// How far the rows were read, and the last of them.
#[derive(Debug, Default)]
struct Read {
    /// Rows read.
    position: u64,
    /// The last rows read, up to [`TAIL`].
    tail: VecDeque<Row>,
    /// Bytes of whole values the tail holds.
    whole: usize,
    /// The last row was read.
    done: bool,
}

impl Read {
    /// The first row still kept.
    fn first_kept(&self) -> u64 {
        self.position - self.tail.len() as u64
    }

    /// Row `row`, if it is still kept.
    fn kept(&self, row: u64) -> Option<&Row> {
        let at = row.checked_sub(self.first_kept())?;
        self.tail.get(usize::try_from(at).ok()?)
    }

    /// Reads the next row, if there is one.
    async fn next(&mut self, rows: &mut dyn Rows) -> Result<Option<&Row>> {
        if self.done {
            return Ok(None);
        }
        let Some(row) = rows.next().await? else {
            self.done = true;
            return Ok(None);
        };
        if self.tail.len() == TAIL
            && let Some(gone) = self.tail.pop_front()
        {
            self.whole -= gone.whole_bytes();
        }
        self.whole += row.whole_bytes();
        self.tail.push_back(row);
        self.position += 1;
        // Over budget: the oldest whole values go, never the newest's.
        let newest = self.tail.len().saturating_sub(1);
        for kept in self.tail.iter_mut().take(newest) {
            if self.whole <= WHOLE_BYTES {
                break;
            }
            self.whole -= kept.whole_bytes();
            kept.whole.clear();
        }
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
                .map(|at| {
                    read.tail[usize::try_from(at - first).unwrap_or(usize::MAX)].cells.clone()
                })
                .collect();
            // On to one past the page, which tells whether more follow.
            while read.position <= end {
                let at = read.position;
                let Some(row) = read.next(rows).await? else { break };
                if (offset..end).contains(&at) {
                    page.push(row.cells.clone());
                }
            }
            Ok(Answer::Page(page, read.position > end))
        }
        Ask::Count => {
            while read.next(rows).await?.is_some() {}
            Ok(Answer::Count(read.position))
        }
        Ask::Value { row, column } => {
            while read.position <= row {
                if read.next(rows).await?.is_none() {
                    return Err(Error::NoRow);
                }
            }
            let cell = read.kept(row).and_then(|kept| kept.whole_cell(column));
            cell.map(Answer::Value).ok_or(Error::NoRow)
        }
    }
}

/// Waits for the next ask; none once idle or dropped.
async fn wait(wants: &mut mpsc::Receiver<Want>) -> Option<Want> {
    tokio::time::timeout(IDLE, wants.recv()).await.ok().flatten()
}

/// Converts a row of the server's into cells.
type Cells<R> = fn(&R, &[ColumnInfo]) -> sqlx::Result<Row>;

/// Starts `sql` on a server: its rows read in a transaction begun with
/// `begin`, each turned into cells by `cells`. Without `columns`, the
/// first row names them, by `name`, and is the first read; without a
/// first row, it is done.
pub(super) async fn server<DB>(
    pool: Pool<DB>,
    begin: &'static str,
    sql: String,
    columns: Option<Vec<ColumnInfo>>,
    cells: Cells<DB::Row>,
    name: fn(&DB::Row) -> Vec<ColumnInfo>,
) -> Result<Started>
where
    DB: Database,
    for<'c> &'c mut DB::Connection: Executor<'c, Database = DB>,
{
    let (sender, mut wants) = mpsc::channel(4);
    let (named, naming) = oneshot::channel::<Result<Option<Vec<ColumnInfo>>>>();
    let mut named = columns.is_none().then_some(named);
    let mut kept = columns.clone().unwrap_or_default();
    tokio::spawn(async move {
        let mut pending: Option<Want> = None;
        loop {
            // Started when first asked; at once, to name the columns.
            if named.is_none() && pending.is_none() {
                pending = wait(&mut wants).await;
                if pending.is_none() {
                    return;
                }
            }
            let mut transaction = match pool.begin_with(begin).await {
                Ok(transaction) => transaction,
                Err(err) => {
                    let err = Error::from(sql_message(err));
                    if let Some(named) = named.take() {
                        let _ = named.send(Err(err));
                        return;
                    }
                    if let Some(want) = pending.take() {
                        let _ = want.reply.send(Err(err));
                    }
                    continue;
                }
            };
            {
                let mut stream = sqlx::raw_sql(AssertSqlSafe(sql.clone())).fetch(&mut *transaction);
                let mut first = None;
                if let Some(named) = named.take() {
                    let row = match stream.next().await {
                        Some(Ok(row)) => row,
                        Some(Err(err)) => {
                            let _ = named.send(Err(sql_message(err).into()));
                            return;
                        }
                        None => {
                            let _ = named.send(Ok(None));
                            return;
                        }
                    };
                    kept = name(&row);
                    match cells(&row, &kept) {
                        Ok(cells) => first = Some(cells),
                        Err(err) => {
                            let _ = named.send(Err(sql_message(err).into()));
                            return;
                        }
                    }
                    let _ = named.send(Ok(Some(kept.clone())));
                }
                let mut rows = Stream { rows: stream, first, columns: &kept, cells };
                let mut read = Read::default();
                loop {
                    let Some(next) = (match pending.take() {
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
    let columns = match columns {
        Some(columns) => columns,
        None => match naming.await.map_err(|_| Error::Gone)?? {
            Some(columns) => columns,
            // Read only: nothing it did changed a row.
            None => return Ok(Started::Done { changed: 0 }),
        },
    };
    Ok(Started::Rows(Cursor { columns, cut: false, wants: sender }))
}

struct Stream<'a, S, R> {
    rows: S,
    /// The row read to name the columns, not given yet.
    first: Option<Row>,
    columns: &'a [ColumnInfo],
    cells: Cells<R>,
}

impl<S, R> Rows for Stream<'_, S, R>
where
    S: futures::Stream<Item = std::result::Result<R, sqlx::Error>> + Unpin + Send,
    R: Send,
{
    fn next(&mut self) -> BoxFuture<'_, Result<Option<Row>>> {
        Box::pin(async move {
            if let Some(first) = self.first.take() {
                return Ok(Some(first));
            }
            match self.rows.next().await {
                Some(Ok(row)) => (self.cells)(&row, self.columns).map(Some).map_err(sql_error),
                Some(Err(err)) => Err(sql_error(err)),
                None => Ok(None),
            }
        })
    }
}

fn sql_error(err: sqlx::Error) -> Error {
    sql_message(err).into()
}

/// A cursor whose pages are each read by `read` afresh, as of a local
/// file: skipping rows costs little there; a value whole by `value`.
pub(super) fn reread(
    columns: Vec<ColumnInfo>,
    read: impl Fn(u64, Option<u32>) -> BoxFuture<'static, Result<(Vec<Vec<Cell>>, bool, u64)>>
    + Send
    + 'static,
    value: impl Fn(u64, usize) -> BoxFuture<'static, Result<Cell>> + Send + 'static,
) -> Cursor {
    let (sender, mut wants) = mpsc::channel::<Want>(4);
    tokio::spawn(async move {
        while let Some(want) = wait(&mut wants).await {
            let answer = match want.ask {
                Ask::Page { offset, limit } => {
                    read(offset, Some(limit)).await.map(|(rows, more, _)| Answer::Page(rows, more))
                }
                Ask::Count => read(0, None).await.map(|(_, _, count)| Answer::Count(count)),
                Ask::Value { row, column } => value(row, column).await.map(Answer::Value),
            };
            let _ = want.reply.send(answer);
        }
    });
    Cursor { columns, cut: false, wants: sender }
}

/// A cursor of rows read already, as a statement that wrote gave them:
/// read from memory, never by running it again.
pub(crate) fn fixed(ran: Ran) -> Cursor {
    let Ran { columns, rows, cut, .. } = ran;
    let rows = std::sync::Arc::new(rows);
    let read = {
        let rows = std::sync::Arc::clone(&rows);
        move |offset: u64, limit: Option<u32>| {
            let total = rows.len() as u64;
            let start = usize::try_from(offset).unwrap_or(usize::MAX).min(rows.len());
            let end =
                limit.map_or(start, |limit| start.saturating_add(limit as usize).min(rows.len()));
            let page: Vec<Vec<Cell>> =
                rows[start..end].iter().map(|row| row.cells.clone()).collect();
            let more = end < rows.len();
            Box::pin(async move { Ok((page, more, total)) }) as BoxFuture<'static, _>
        }
    };
    let value = move |row: u64, column: usize| {
        let found = usize::try_from(row)
            .ok()
            .and_then(|row| rows.get(row))
            .ok_or(Error::NoRow)
            .and_then(|row| {
                row.whole_cell(column).ok_or("Too much to keep whole: read this row alone.".into())
            });
        Box::pin(async move { found }) as BoxFuture<'static, _>
    };
    Cursor { cut, ..reread(columns, read, value) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Numbered rows, `n` of them.
    struct Numbers(u64, u64);

    impl Rows for Numbers {
        fn next(&mut self) -> BoxFuture<'_, Result<Option<Row>>> {
            let row = (self.0 < self.1)
                .then(|| Row { cells: vec![Cell::Number(self.0.to_string())], whole: Vec::new() });
            self.0 += 1;
            Box::pin(async move { Ok(row) })
        }
    }

    /// Rows of one long text, cut, each kept whole with it.
    struct Long(u64, u64);

    impl Rows for Long {
        fn next(&mut self) -> BoxFuture<'_, Result<Option<Row>>> {
            let row = (self.0 < self.1).then(|| {
                let whole = format!("{}{}", self.0, "x".repeat(500));
                let start = whole.chars().take(400).collect();
                let chars = whole.chars().count() as u64;
                Row { cells: vec![Cell::Cut { start, chars }], whole: vec![(0, whole)] }
            });
            self.0 += 1;
            Box::pin(async move { Ok(row) })
        }
    }

    #[tokio::test]
    async fn values_come_whole_from_the_rows_kept_else_from_a_new_start() {
        let mut rows = Long(0, 10);
        let mut read = Read::default();
        let value = |row| Ask::Value { row, column: 0 };
        // Read on to it.
        let Answer::Value(Cell::Text(whole)) =
            serve(&mut rows, &mut read, &value(5)).await.unwrap()
        else {
            panic!()
        };
        assert!(whole.starts_with("5x") && whole.len() == 501);
        // Let go of to keep within the budget: started again.
        read.tail[2].whole.clear();
        let want = Want { ask: value(2), reply: oneshot::channel().0 };
        assert!(want.is_behind(&read));
        let want = Want { ask: value(3), reply: oneshot::channel().0 };
        assert!(!want.is_behind(&read));
        assert!(serve(&mut rows, &mut read, &value(10)).await.is_err(), "past the last row");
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
