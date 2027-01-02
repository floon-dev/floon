//! A terminal session as an actor on its own thread.

mod seeking;

use std::{
    io::{ErrorKind, Read, Write},
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use arc_swap::ArcSwap;

use crate::{
    Emulator, EmulatorFactory, Error, Goal, GridSize, KeyCode, KeyInput, MouseAction, MouseInput,
    Prompts, Result, Screen, Scroll, SpawnSpec, TerminalColors,
    pty::{self, Pty, SharedMaster},
    session::seeking::Seeking,
    status::{ProgramStatus, QUERY_REPLY, StatusMessage, StatusScanner},
};

/// Size of one read from the PTY.
const READ_BUFFER: usize = 64 * 1024;

/// The most output read but not yet fed to the emulator. Beyond it the
/// reader waits, and the program with it: one that writes without end
/// (`yes`) cannot fill the memory.
const MAX_UNFED: usize = 4 * 1024 * 1024;

/// The most output fed in one go before the screen is taken and input is
/// passed on: a flood of output still shows, and Ctrl+C still gets through.
const MAX_BATCH: usize = 1024 * 1024;

/// How often a quiet session checks whether its program ended. Output
/// usually tells, by ending; but a job the program left running in the
/// background keeps it open.
const EXIT_CHECK: Duration = Duration::from_millis(500);

/// How long a hidden session's output rests before its screen is taken:
/// no one sees it, so it is taken when the program pauses, not on every
/// chunk.
const HIDDEN_QUIET: Duration = Duration::from_millis(100);

/// The longest a hidden session's screen lags behind its output, for
/// those that read it (e.g. whether an agent asks something).
const HIDDEN_LAG: Duration = Duration::from_millis(500);

/// Notifications from a session. They carry no payload: the receiver reads
/// the latest state through its [`TerminalHandle`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalEvent {
    /// The screen changed. `output` tells whether the program's output
    /// changed it, rather than only input, a resize or scrolling. While the
    /// session is hidden, the snapshot follows a little later.
    ScreenChanged { output: bool },
    /// The program reported its state (OSC 7501).
    Status(ProgramStatus),
    /// The child process has exited.
    Exited { code: u32 },
}

/// Told once a prompt sought shows, or `false` when there is no such prompt;
/// called from the session thread.
pub type Sought = Box<dyn FnOnce(bool) + Send>;

/// Receives the events of one session; called from the session thread.
pub type EventSink = Box<dyn Fn(TerminalEvent) + Send>;

enum Message {
    Output(Vec<u8>),
    OutputClosed,
    Key(KeyInput),
    Mouse(MouseInput),
    Paste(String),
    Colors(Option<TerminalColors>),
    Resize(GridSize),
    Scroll(Scroll),
    Shown(bool),
    Focused(bool),
    Program(Option<&'static dyn Prompts>),
    Seek(Goal, Sought),
    StopSeeking,
    Kill,
}

impl Message {
    /// Whether the user does something in the terminal: more than moving
    /// the mouse across it.
    fn is_by_the_user(&self) -> bool {
        match self {
            Self::Mouse(mouse) => mouse.action != MouseAction::Move,
            Self::Key(_) | Self::Paste(_) | Self::Scroll(_) => true,
            _ => false,
        }
    }
}

/// Cloneable, thread-safe access to a running session.
#[derive(Clone)]
pub struct TerminalHandle {
    tx: Sender<Message>,
    screen: Arc<ArcSwap<Screen>>,
    master: SharedMaster,
    child_pid: Option<u32>,
}

impl std::fmt::Debug for TerminalHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TerminalHandle").finish_non_exhaustive()
    }
}

impl TerminalHandle {
    /// The most recent screen snapshot.
    #[must_use]
    pub fn screen(&self) -> Arc<Screen> {
        self.screen.load_full()
    }

    pub fn send_key(&self, key: KeyInput) -> Result<()> {
        self.send(Message::Key(key))
    }

    /// Forwards a mouse event to the program if it requested mouse reporting.
    pub fn send_mouse(&self, mouse: MouseInput) -> Result<()> {
        self.send(Message::Mouse(mouse))
    }

    /// Sets the terminal's default colors; `None` restores the built-in ones.
    pub fn set_colors(&self, colors: Option<TerminalColors>) -> Result<()> {
        self.send(Message::Colors(colors))
    }

    /// Process id of the program started in this terminal (usually the shell).
    #[must_use]
    pub fn child_pid(&self) -> Option<u32> {
        self.child_pid
    }

    /// Process id of the program currently in the foreground of the terminal.
    #[must_use]
    pub fn foreground_pid(&self) -> Option<u32> {
        pty::foreground_pid(&self.master)
    }

    pub fn paste(&self, text: String) -> Result<()> {
        self.send(Message::Paste(text))
    }

    pub fn resize(&self, size: GridSize) -> Result<()> {
        self.send(Message::Resize(size))
    }

    pub fn scroll(&self, scroll: Scroll) -> Result<()> {
        self.send(Message::Scroll(scroll))
    }

    /// Tells whether the screen is on display. A hidden session takes
    /// snapshots only when its output pauses, and at least every half
    /// second; shown again, it takes one at once.
    pub fn set_shown(&self, shown: bool) -> Result<()> {
        self.send(Message::Shown(shown))
    }

    /// Tells whether the keys go to the program, which a new session takes
    /// for granted; the program hears of it if it asked to.
    pub fn set_focused(&self, focused: bool) -> Result<()> {
        self.send(Message::Focused(focused))
    }

    /// Tells what the program shows its prompts by, when it is one that
    /// takes some: its screens then say where they are
    /// ([`ScreenInfo::prompts`](crate::ScreenInfo)).
    pub fn set_program(&self, program: Option<&'static dyn Prompts>) -> Result<()> {
        self.send(Message::Program(program))
    }

    /// Scrolls to a prompt, and then tells `done`. What the user does
    /// meanwhile ends it. One asked for meanwhile comes after it, or in its
    /// place if it does not depend on where that leads.
    pub fn seek(&self, goal: Goal, done: Sought) -> Result<()> {
        self.send(Message::Seek(goal, done))
    }

    /// Seeks no more, and goes to the end.
    pub fn stop_seeking(&self) -> Result<()> {
        self.send(Message::StopSeeking)
    }

    /// Terminates the child process; an [`TerminalEvent::Exited`] follows.
    pub fn kill(&self) -> Result<()> {
        self.send(Message::Kill)
    }

    fn send(&self, message: Message) -> Result<()> {
        self.tx.send(message).map_err(|_| Error::Terminated)
    }
}

/// Entry point for starting sessions.
#[derive(Debug)]
pub struct TerminalSession;

impl TerminalSession {
    /// Starts `spec` in a new pseudo-terminal of the given size.
    pub fn spawn(
        spec: &SpawnSpec,
        size: GridSize,
        emulator: EmulatorFactory,
        events: EventSink,
    ) -> Result<TerminalHandle> {
        let size = size.clamped();
        let (pty, streams) = Pty::spawn(spec, size)?;
        let (tx, rx) = mpsc::channel();
        let screen = Arc::new(ArcSwap::from_pointee(Screen::blank(size)));
        let master = pty.master();
        let child_pid = pty.child_pid();

        let unfed = Arc::new(Unfed::default());
        spawn_reader(streams.output, tx.clone(), Arc::clone(&unfed))?;
        let input = spawn_writer(streams.input)?;

        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let actor_screen = Arc::clone(&screen);
        thread::Builder::new().name("terminal".into()).spawn(move || {
            let emulator = match emulator(size) {
                Ok(emulator) => {
                    let _ = ready_tx.send(Ok(()));
                    emulator
                }
                Err(err) => {
                    let _ = ready_tx.send(Err(err));
                    return;
                }
            };
            let status = StatusScanner::default();
            Actor {
                pty,
                input,
                unfed,
                emulator,
                screen: actor_screen,
                events,
                status,
                exited: false,
                shown: true,
                stale_since: None,
                latest: Arc::new(Screen::blank(size)),
                prompts: Seeking::default(),
            }
            .run(&rx);
        })?;
        ready_rx.recv().map_err(|_| Error::Terminated)??;

        Ok(TerminalHandle { tx, screen, master, child_pid })
    }
}

/// Forwards PTY output to the actor until the child closes it.
fn spawn_reader(
    mut output: Box<dyn Read + Send>,
    tx: Sender<Message>,
    unfed: Arc<Unfed>,
) -> Result<()> {
    thread::Builder::new().name("terminal-reader".into()).spawn(move || {
        let mut buf = vec![0; READ_BUFFER];
        loop {
            match output.read(&mut buf) {
                Err(err) if err.kind() == ErrorKind::Interrupted => {}
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if !unfed.add(n) || tx.send(Message::Output(buf[..n].to_vec())).is_err() {
                        return;
                    }
                }
            }
        }
        let _ = tx.send(Message::OutputClosed);
    })?;
    Ok(())
}

/// Passes input on to the program on a thread of its own: a program that
/// does not read its input (busy, or stopped) makes the writes wait once
/// the terminal's buffer is full, and the session must not wait with them.
/// Ends when the session drops its sender, or the program is gone.
fn spawn_writer(mut input: Box<dyn Write + Send>) -> Result<Sender<Vec<u8>>> {
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    thread::Builder::new().name("terminal-writer".into()).spawn(move || {
        for bytes in rx {
            if let Err(err) = input.write_all(&bytes).and_then(|()| input.flush()) {
                tracing::debug!(%err, "write to child failed");
                return;
            }
        }
    })?;
    Ok(tx)
}

/// How much output the reader passed on that the session has not fed yet.
#[derive(Default)]
struct Unfed {
    /// The bytes, and whether the session ended.
    state: Mutex<(usize, bool)>,
    changed: Condvar,
}

impl Unfed {
    /// Counts `n` bytes read, after waiting while too many are unfed;
    /// false once the session ended.
    fn add(&self, n: usize) -> bool {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let mut state = self
            .changed
            .wait_while(state, |(unfed, ended)| *unfed >= MAX_UNFED && !*ended)
            .unwrap_or_else(PoisonError::into_inner);
        state.0 += n;
        !state.1
    }

    fn fed(&self, n: usize) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.0 = state.0.saturating_sub(n);
        self.changed.notify_all();
    }

    /// Lets a waiting reader go.
    fn end(&self) {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).1 = true;
        self.changed.notify_all();
    }
}

/// Owns the PTY and the (`!Send`) emulator; runs on the session thread.
struct Actor {
    pty: Pty,
    /// The program's input, written on a thread of its own.
    input: Sender<Vec<u8>>,
    /// Output read but not yet fed.
    unfed: Arc<Unfed>,
    emulator: Box<dyn Emulator>,
    screen: Arc<ArcSwap<Screen>>,
    events: EventSink,
    status: StatusScanner,
    /// Whether [`TerminalEvent::Exited`] was sent.
    exited: bool,
    /// Whether the screen is on display.
    shown: bool,
    /// Since when the snapshot of a hidden session lags behind.
    stale_since: Option<Instant>,
    /// The screen as taken last; published, but on the way to a prompt.
    latest: Arc<Screen>,
    prompts: Seeking,
}

/// What a batch of messages requires afterwards.
#[derive(Default)]
struct Outcome {
    screen_changed: bool,
    /// Program output came in.
    output: bool,
    /// The program's last status report.
    status: Option<ProgramStatus>,
    closed: bool,
    /// Bytes of output fed.
    fed: usize,
}

impl Actor {
    fn run(mut self, rx: &Receiver<Message>) {
        let mut to_child = Vec::new();
        loop {
            let wait = if self.stale_since.is_some() { HIDDEN_QUIET } else { EXIT_CHECK };
            let wait = self.prompts.wait().map_or(wait, |seeking| seeking.min(wait));
            let first = match rx.recv_timeout(wait) {
                Ok(first) => first,
                Err(RecvTimeoutError::Timeout) if self.prompts.wait().is_some() => {
                    self.seek_on(&mut to_child);
                    self.pass_on(&mut to_child);
                    continue;
                }
                Err(RecvTimeoutError::Timeout) => {
                    // The output paused: the hidden screen catches up.
                    if self.stale_since.is_some() {
                        self.publish_screen(false);
                        continue;
                    }
                    if let Some(code) = self.pty.try_wait() {
                        return self.exit(code);
                    }
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            };
            // Process what is queued before publishing a snapshot, so bursts
            // of output result in one screen update; up to a limit, so that
            // a flood still shows and takes input.
            let mut outcome = Outcome::default();
            self.handle(first, &mut to_child, &mut outcome);
            while outcome.fed < MAX_BATCH
                && let Ok(message) = rx.try_recv()
            {
                self.handle(message, &mut to_child, &mut outcome);
            }

            if outcome.output {
                self.prompts.drew();
            }
            self.seek_on(&mut to_child);
            self.pass_on(&mut to_child);
            // On the way to a prompt, the seek says what shows.
            if outcome.screen_changed && self.prompts.wait().is_none() {
                let lagging = self.stale_since.is_some_and(|since| since.elapsed() >= HIDDEN_LAG);
                if self.shown || lagging {
                    self.publish_screen(outcome.output);
                } else {
                    // Hidden: noted now, taken once the output pauses.
                    self.stale_since.get_or_insert_with(Instant::now);
                    (self.events)(TerminalEvent::ScreenChanged { output: outcome.output });
                }
            }
            if let Some(status) = outcome.status {
                (self.events)(TerminalEvent::Status(status));
            }
            if outcome.closed {
                let code = self.pty.wait().unwrap_or(1);
                return self.exit(code);
            }
        }
    }

    /// Hands the program its input.
    fn pass_on(&self, to_child: &mut Vec<u8>) {
        if !to_child.is_empty() && self.input.send(std::mem::take(to_child)).is_err() {
            tracing::debug!("input dropped: the program's input is closed");
        }
    }

    fn exit(&mut self, code: u32) {
        self.exited = true;
        (self.events)(TerminalEvent::Exited { code });
    }

    fn handle(&mut self, message: Message, to_child: &mut Vec<u8>, outcome: &mut Outcome) {
        // Not one for the program: an agent would stop its work.
        if let Message::Key(key) = &message
            && key.code == KeyCode::Escape
            && self.stop_seeking()
        {
            return;
        }
        if message.is_by_the_user() {
            outcome.screen_changed |= self.prompts.leave();
            if self.latest.info().taken_to.is_some() {
                self.mark_again();
                outcome.screen_changed = true;
            }
        }
        match message {
            Message::Output(bytes) => {
                self.unfed.fed(bytes.len());
                outcome.fed += bytes.len();
                let mut found = Vec::new();
                self.status.scan(&bytes, &mut found);
                for message in found {
                    match message {
                        StatusMessage::Query => to_child.extend_from_slice(QUERY_REPLY),
                        StatusMessage::Report(status) => outcome.status = Some(status),
                    }
                }
                self.emulator.feed(&bytes, to_child);
                outcome.screen_changed = true;
                outcome.output = true;
            }
            Message::OutputClosed => outcome.closed = true,
            Message::Key(key) => {
                self.emulator.scroll(Scroll::Bottom);
                log_error("encode key", self.emulator.encode_key(key, to_child));
                outcome.screen_changed = true;
            }
            Message::Mouse(mouse) => match self.emulator.encode_mouse(mouse, to_child) {
                Ok(true) => {}
                Ok(false) => self.scroll_with_wheel(mouse, to_child, outcome),
                Err(err) => tracing::warn!(%err, "encode mouse failed"),
            },
            Message::Colors(colors) => {
                log_error("set colors", self.emulator.set_colors(colors.as_ref()));
                outcome.screen_changed = true;
            }
            Message::Paste(text) => {
                self.emulator.scroll(Scroll::Bottom);
                log_error("encode paste", self.emulator.encode_paste(&text, to_child));
                outcome.screen_changed = true;
            }
            Message::Resize(size) => {
                log_error("resize pty", self.pty.resize(size));
                log_error("resize emulator", self.emulator.resize(size));
                outcome.screen_changed = true;
            }
            Message::Scroll(scroll) => {
                self.emulator.scroll(scroll);
                outcome.screen_changed = true;
            }
            Message::Shown(shown) => {
                self.shown = shown;
                // Shown again: the screen as it is now, at once.
                if shown && self.stale_since.is_some() {
                    outcome.screen_changed = true;
                }
            }
            Message::Focused(focused) => {
                log_error("encode focus", self.emulator.encode_focus(focused, to_child));
            }
            Message::Program(program) => {
                self.prompts.set_program(program);
                self.mark_again();
                self.publish(false);
            }
            Message::Seek(goal, done) => self.prompts.ask(goal, done),
            Message::StopSeeking => {
                self.stop_seeking();
            }
            Message::Kill => {
                log_error("kill child", self.pty.kill());
                // Done without waiting for the output to close: a job the
                // shell left running in the background may hold it open.
                outcome.closed = true;
            }
        }
    }

    /// Wheel events the program did not ask for: scroll the history, or move
    /// the cursor in full-screen programs (like other terminals do).
    fn scroll_with_wheel(
        &mut self,
        mouse: MouseInput,
        to_child: &mut Vec<u8>,
        outcome: &mut Outcome,
    ) {
        const LINES_PER_NOTCH: isize = 3;
        let (lines, key) = match mouse.action {
            MouseAction::ScrollUp => (-LINES_PER_NOTCH, KeyCode::Up),
            MouseAction::ScrollDown => (LINES_PER_NOTCH, KeyCode::Down),
            _ => return,
        };
        if self.screen.load().info().alternate_screen {
            for _ in 0..LINES_PER_NOTCH {
                log_error(
                    "encode key",
                    self.emulator.encode_key(KeyInput::new(key, mouse.modifiers), to_child),
                );
            }
        } else {
            self.emulator.scroll(Scroll::Lines(lines));
            outcome.screen_changed = true;
        }
    }

    fn publish_screen(&mut self, output: bool) {
        self.stale_since = None;
        // One taken on the way to a prompt may not have been published.
        if self.take_screen() || !Arc::ptr_eq(&self.latest, &self.screen.load()) {
            self.publish(output);
        }
    }

    /// Takes the screen as it is now; returns whether it changed.
    fn take_screen(&mut self) -> bool {
        match self.emulator.snapshot() {
            Ok(Some(screen)) => {
                self.latest = Arc::new(self.prompts.mark(screen));
                true
            }
            Ok(None) => false,
            Err(err) => {
                tracing::error!(%err, "failed to snapshot terminal screen");
                false
            }
        }
    }

    fn publish(&self, output: bool) {
        self.screen.store(Arc::clone(&self.latest));
        (self.events)(TerminalEvent::ScreenChanged { output });
    }
}

impl Drop for Actor {
    /// A session that ends without its program exiting (it panicked, or its
    /// handles are gone) still reports the end, so its pane does not stay
    /// frozen.
    fn drop(&mut self) {
        self.unfed.end();
        if !self.exited {
            log_error("kill child", self.pty.kill());
            (self.events)(TerminalEvent::Exited { code: 1 });
        }
    }
}

fn log_error(action: &str, result: Result<()>) {
    if let Err(err) = result {
        tracing::warn!(%err, "{action} failed");
    }
}
