//! A terminal session as an actor on its own thread.

use std::{
    io::Read,
    sync::{
        Arc,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use arc_swap::ArcSwap;

use crate::{
    Emulator, EmulatorFactory, Error, GridSize, KeyInput, MouseInput, Result, Screen, Scroll,
    SpawnSpec, TerminalColors,
    pty::{self, Pty, SharedMaster},
    status::{ProgramStatus, QUERY_REPLY, StatusMessage, StatusScanner},
};

/// Size of one read from the PTY.
const READ_BUFFER: usize = 64 * 1024;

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
    Kill,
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
        let (pty, output) = Pty::spawn(spec, size)?;
        let (tx, rx) = mpsc::channel();
        let screen = Arc::new(ArcSwap::from_pointee(Screen::blank(size)));
        let master = pty.master();
        let child_pid = pty.child_pid();

        spawn_reader(output, tx.clone())?;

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
                emulator,
                screen: actor_screen,
                events,
                status,
                exited: false,
                shown: true,
                stale_since: None,
            }
            .run(&rx);
        })?;
        ready_rx.recv().map_err(|_| Error::Terminated)??;

        Ok(TerminalHandle { tx, screen, master, child_pid })
    }
}

/// Forwards PTY output to the actor until the child closes it.
fn spawn_reader(mut output: Box<dyn Read + Send>, tx: Sender<Message>) -> Result<()> {
    thread::Builder::new().name("terminal-reader".into()).spawn(move || {
        let mut buf = vec![0; READ_BUFFER];
        loop {
            match output.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if tx.send(Message::Output(buf[..n].to_vec())).is_err() {
                        return;
                    }
                }
            }
        }
        let _ = tx.send(Message::OutputClosed);
    })?;
    Ok(())
}

/// Owns the PTY and the (`!Send`) emulator; runs on the session thread.
struct Actor {
    pty: Pty,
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
}

impl Actor {
    fn run(mut self, rx: &Receiver<Message>) {
        let mut to_child = Vec::new();
        loop {
            let wait = if self.stale_since.is_some() { HIDDEN_QUIET } else { EXIT_CHECK };
            let first = match rx.recv_timeout(wait) {
                Ok(first) => first,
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
            // Process everything that is queued before publishing a snapshot,
            // so bursts of output result in one screen update.
            let mut outcome = Outcome::default();
            for message in std::iter::once(first).chain(rx.try_iter()) {
                self.handle(message, &mut to_child, &mut outcome);
            }

            if !to_child.is_empty() {
                log_error("write to child", self.pty.write(&to_child));
                to_child.clear();
            }
            if outcome.screen_changed {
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

    fn exit(&mut self, code: u32) {
        self.exited = true;
        (self.events)(TerminalEvent::Exited { code });
    }

    fn handle(&mut self, message: Message, to_child: &mut Vec<u8>, outcome: &mut Outcome) {
        match message {
            Message::Output(bytes) => {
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
        use crate::{KeyCode, MouseAction};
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
        match self.emulator.snapshot() {
            Ok(Some(screen)) => {
                self.screen.store(Arc::new(screen));
                (self.events)(TerminalEvent::ScreenChanged { output });
            }
            Ok(None) => {}
            Err(err) => tracing::error!(%err, "failed to snapshot terminal screen"),
        }
    }
}

impl Drop for Actor {
    /// A session that ends without its program exiting (it panicked, or its
    /// handles are gone) still reports the end, so its pane does not stay
    /// frozen.
    fn drop(&mut self) {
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
