//! One run of a plugin's program: floon speaks the protocol with it over
//! its standard input and output, until either ends. It is held to a pace,
//! so that one gone wrong does not slow down floon.

use std::{io, time::Duration};

use engine::{OutgoingLine, WireClient};
use rustix::process::{Pid, Signal, kill_process_group};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, BufReader},
    process::Child,
    sync::oneshot,
    time::{Instant, sleep, sleep_until, timeout},
};

use crate::{
    log::Log,
    manifest::Starts,
    sandbox::Started,
    work::{News, Work},
};

/// How long it may take to say `initialize`.
const INITIALIZE: Duration = Duration::from_secs(15);
/// How long it may leave what floon says unread, before it counts as hung.
const READS: Duration = Duration::from_secs(30);
/// How long it may take to end once its input ends.
const END: Duration = Duration::from_secs(2);
/// The longest line it may say. A prompt with files stays out of reach:
/// plugins bring none.
const MOST_LINE: usize = 4 * 1024 * 1024;
/// A message this much longer counts for one more.
const MANY_BYTES: usize = 8 * 1024;
/// How many requests may wait for their answers; more are read later.
const MOST_WAITING: usize = 64;
/// How long after its last word one that starts when it is used ends.
const REST: Duration = Duration::from_secs(30);

/// How a run ended.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum End {
    /// By itself, and without an error.
    Done,
    /// It had nothing to do for a while.
    Rested,
    /// As floon wanted it to.
    Stopped,
    /// With an error, for people: a next run may go better.
    Crashed(String),
}

impl End {
    /// How one ended that floon did not end: `by_itself`, or once it said
    /// nothing any more.
    fn of(by_itself: bool, code: Option<i32>) -> Self {
        match (by_itself, code) {
            (true, Some(0)) => Self::Done,
            (true, Some(code)) => Self::Crashed(format!("It stopped with exit code {code}")),
            (true, None) => Self::Crashed("It was killed".into()),
            (false, _) => Self::Crashed("It closed its output and went on running".into()),
        }
    }
}

/// Speaks with the program as `client` until it ends or `stop` is dropped.
/// `ready` hears of it once it said who it is.
pub(crate) async fn run(
    started: Started,
    mut client: WireClient,
    (work, starts): (&mut Work, Starts),
    log: &Log,
    stop: &mut oneshot::Receiver<()>,
    ready: impl FnOnce(),
) -> io::Result<End> {
    let Started { child, stderr, .. } = started;
    let mut program = Group::of(child);
    stderr.set_nonblocking(true)?;
    let stderr = tokio::net::UnixStream::from_std(stderr)?;
    let mut printing = tokio::spawn(print(stderr, log.clone()));
    let (Some(mut input), Some(output)) =
        (program.program.stdin.take(), program.program.stdout.take())
    else {
        return Err(io::Error::other("no pipes"));
    };
    let mut said = Lines::new(output);

    let mut ready = Some(ready);
    let mut line = OutgoingLine::default();
    let mut pace = Pace::new(500.0);
    let initialize_by = Instant::now() + INITIALIZE;
    // When what is being written was last taken from.
    let mut read_last = Instant::now();
    let mut said_last = Instant::now();
    let end = loop {
        let read = async {
            sleep_until(pace.next()).await;
            said.next().await
        };
        let more = Work::can_take_more(&client);
        tokio::select! {
            read = read, if client.owes() < MOST_WAITING => match read {
                Ok(Some(message)) if is_message(message) => {
                    pace.take_for(message.len());
                    said_last = Instant::now();
                    client.receive(message);
                    if client.initialized() && let Some(ready) = ready.take() {
                        ready();
                        work.tell_settings(&mut client);
                        if work.is_shown() {
                            work.tell_shown(&mut client);
                        }
                    }
                }
                Ok(Some(printed)) => {
                    pace.take();
                    log.line(printed);
                }
                Ok(None) => break None,
                Err(err) => break Some(End::Crashed(err.to_string())),
            },
            sent = line.write_some(&mut input), if !line.is_sent() => match sent {
                Ok(()) => read_last = Instant::now(),
                // It reads no more: how it ends says why.
                Err(_) => break None,
            },
            message = client.next(), if line.is_sent() => match message {
                Some(message) => {
                    line.put(&message);
                    read_last = Instant::now();
                }
                // floon stopped, or did not let it in.
                None => break if client.initialized() { Some(End::Stopped) } else { None },
            },
            news = work.news(more), if client.initialized() => match news {
                News::Jobs => work.hand_over(&mut client),
                News::Settings => work.tell_settings(&mut client),
                News::Shown => {
                    // It rests a while after the last was closed.
                    said_last = Instant::now();
                    work.tell_shown(&mut client);
                }
            },
            () = sleep_until(said_last + REST),
                if starts == Starts::WhenUsed
                    && client.initialized()
                    && client.calls() == 0
                    && client.owes() == 0
                    && !work.is_shown() =>
            {
                break Some(End::Rested);
            }
            () = sleep_until(initialize_by), if !client.initialized() => {
                let seconds = INITIALIZE.as_secs();
                break Some(End::Crashed(format!("It did not initialize within {seconds} seconds")));
            }
            () = sleep_until(read_last + READS), if !line.is_sent() => {
                break Some(End::Crashed("It hangs: it no longer reads what floon says".into()));
            }
            _ = &mut *stop => break Some(End::Stopped),
        }
    };
    // The end of its input tells it to end.
    drop(input);
    let ended = timeout(END, program.program.wait()).await;
    program.kill();
    let (status, by_itself) = match ended {
        Ok(status) => (status?, true),
        Err(_) => (program.program.wait().await?, false),
    };
    // Its last words, unless something it started still holds on to them.
    let _ = timeout(Duration::from_millis(500), &mut printing).await;
    printing.abort();
    let end = end.unwrap_or_else(|| End::of(by_itself, status.code()));
    client.give_up_calls(match &end {
        End::Crashed(why) => why,
        End::Done | End::Rested => "It ended before it was done",
        End::Stopped => "It was stopped before it was done",
    });
    Ok(end)
}

/// Whether a line is a message of the protocol, and not something printed.
fn is_message(line: &[u8]) -> bool {
    line.starts_with(b"{") && line.windows(9).any(|part| part == b"\"jsonrpc\"")
}

/// A program with all it started: they end together.
struct Group {
    program: Child,
    /// Its process group, until that was ended.
    id: Option<Pid>,
}

impl Group {
    fn of(program: Child) -> Self {
        let id = program.id().and_then(|id| Pid::from_raw(id.cast_signed()));
        Self { program, id }
    }

    /// Ends what still runs of it.
    fn kill(&mut self) {
        if let Some(id) = self.id.take() {
            let _ = kill_process_group(id, Signal::KILL);
        }
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Keeps what the program prints for people.
async fn print(from: impl AsyncRead + Unpin, log: Log) {
    let mut lines = Lines::new(from);
    let mut pace = Pace::new(1000.0);
    while let Ok(Some(line)) = lines.next().await {
        log.line(line);
        pace.take();
        sleep_until(pace.next()).await;
    }
}

/// Reads lines, each at most [`MOST_LINE`] long.
struct Lines<R> {
    from: BufReader<R>,
    line: Vec<u8>,
    /// Whether `line` was given out: the next starts anew.
    given: bool,
}

impl<R: AsyncRead + Unpin> Lines<R> {
    fn new(from: R) -> Self {
        Self { from: BufReader::new(from), line: Vec::new(), given: false }
    }

    /// The next line; none at the end. Nothing is lost when this is given
    /// up before it is there.
    async fn next(&mut self) -> io::Result<Option<&[u8]>> {
        if std::mem::take(&mut self.given) {
            self.line.clear();
        }
        loop {
            let read = self.from.fill_buf().await?;
            let end = read.iter().position(|byte| *byte == b'\n');
            self.line.extend_from_slice(&read[..end.unwrap_or(read.len())]);
            let (bytes, over) = (end.map_or(read.len(), |end| end + 1), read.is_empty());
            self.from.consume(bytes);
            if self.line.len() > MOST_LINE {
                let most = MOST_LINE / 1024 / 1024;
                return Err(io::Error::other(format!("It said a line longer than {most} MB")));
            }
            if end.is_some() || (over && !self.line.is_empty()) {
                self.given = true;
                return Ok(Some(&self.line));
            }
            if over {
                return Ok(None);
            }
        }
    }
}

/// So many things a second, and as many at once after a rest.
struct Pace {
    each: Duration,
    burst: Duration,
    /// When all that was taken would be paid for, at that pace.
    paid: Instant,
}

impl Pace {
    fn new(a_second: f64) -> Self {
        let each = Duration::from_secs_f64(1.0 / a_second);
        Self { each, burst: Duration::from_secs(1), paid: Instant::now() }
    }

    fn take(&mut self) {
        self.paid = self.paid.max(Instant::now()) + self.each;
    }

    /// Takes a message of so many bytes: a long one counts for several.
    fn take_for(&mut self, bytes: usize) {
        let more = u32::try_from(bytes / MANY_BYTES).unwrap_or(u32::MAX);
        self.take();
        self.paid += self.each * more;
    }

    /// When the next may be taken.
    fn next(&self) -> Instant {
        self.paid.checked_sub(self.burst).unwrap_or(self.paid)
    }
}

/// Waits `pause`, or until `stop` is dropped: whether it was.
pub(crate) async fn stopped_within(pause: Duration, stop: &mut oneshot::Receiver<()>) -> bool {
    tokio::select! {
        () = sleep(pause) => false,
        _ = stop => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn lines_come_whole_and_not_too_long() {
        let mut lines = Lines::new(&b"one\n\ntwo"[..]);
        for line in ["one", "", "two"] {
            assert_eq!(lines.next().await.unwrap(), Some(line.as_bytes()));
        }
        assert_eq!(lines.next().await.unwrap(), None);
        let long = vec![b'x'; MOST_LINE + 1];
        assert!(Lines::new(&long[..]).next().await.is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn a_burst_is_let_through_and_a_flood_held_back() {
        let mut pace = Pace::new(500.0);
        let start = Instant::now();
        for _ in 0..1500 {
            sleep_until(pace.next()).await;
            pace.take();
        }
        let took = start.elapsed().as_secs_f64();
        assert!((1.9..2.1).contains(&took), "{took}");
    }

    #[test]
    fn what_is_printed_is_no_message() {
        assert!(is_message(br#"{"jsonrpc":"2.0","method":"x"}"#));
        assert!(!is_message(b"{ a: 1 }") && !is_message(b"started") && !is_message(b""));
    }
}
