//! The session's part in going to a prompt: it moves its own history at
//! once, and nudges a program that scrolls by itself and waits until that
//! has drawn. What is passed on the way does not show.

use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};

use super::{Actor, Sought, TerminalEvent, log_error};
use crate::{
    Goal, KeyCode, KeyInput, Modifiers, MouseAction, MouseButton, MouseInput, Nudge, Prompts,
    Screen, Scroll,
    seek::{Move, Seek, Stand, Step, by_itself},
};

/// A program that has drawn, and then nothing for this long, is done.
const DRAWN: Duration = Duration::from_millis(10);

/// The same after many pages, which it may draw a few at a time: at least,
/// and as a part of the longest it took to move.
const DRAWN_ALL: Duration = Duration::from_millis(20);
const OF_SLOWEST: u32 = 2;

/// The longest a program that draws on and on is waited for.
const DRAWING: Duration = Duration::from_millis(120);

/// How long a program that does not move is waited for, until it is taken
/// to have nowhere to go; longer for one that took long before.
const STILL: Duration = Duration::from_millis(200);

/// The same where it says that there is more: it is busy.
const BUSY: Duration = Duration::from_secs(2);

/// How many times as long as it took before a program may take.
const SLOWER: u32 = 3;

/// How long a seek goes on in a program that scrolls by itself.
const AT_MOST: Duration = Duration::from_secs(10);

/// After this the screen says that a prompt is being sought.
const LONG: Duration = Duration::from_millis(400);

/// The prompts of the program in a session, and the one being sought.
#[derive(Default)]
pub(super) struct Seeking {
    program: Option<&'static dyn Prompts>,
    /// Where the last seek led, until the user does something else.
    stand: Stand,
    asked: VecDeque<(Goal, Sought)>,
    now: Option<Nudged>,
    clicks: u16,
    /// The longest the program took to move, since the last seek began.
    slowest: Duration,
}

/// A seek that waits for the program to follow.
struct Nudged {
    seek: Seek,
    done: Sought,
    since: Instant,
    at: Instant,
    /// How long it is waited for, should nothing move.
    still: Duration,
    /// How long it draws nothing once it is done.
    quiet: Duration,
    /// When the program drew last since.
    drew: Option<Instant>,
    /// Whether the screen says that it takes long.
    told: bool,
}

impl Nudged {
    /// Whether the program may not be done drawing.
    fn is_drawing(&self) -> bool {
        self.drew.is_some_and(|drew| drew.elapsed() < self.quiet)
            && self.at.elapsed() < DRAWING.max(self.quiet * 4)
    }
}

impl Seeking {
    pub(super) fn set_program(&mut self, program: Option<&'static dyn Prompts>) {
        self.leave();
        self.program = program;
    }

    /// `screen`, with where its prompts are, and which of them the user was
    /// taken to.
    pub(super) fn mark(&mut self, screen: Screen) -> Screen {
        let Some(program) = self.program else {
            return screen.with_prompts(Vec::new()).with_taken_to(None);
        };
        let prompts = program.find(&screen);
        let screen = screen.with_prompts(prompts);
        let taken_to = match &mut self.stand {
            Stand::At { at, .. } => at.follow(&screen, program),
            Stand::Anywhere | Stand::End => None,
        };
        screen.with_taken_to(taken_to)
    }

    /// Seeks `goal` after what is sought already; or in its place, if it does
    /// not depend on where that leads.
    pub(super) fn ask(&mut self, goal: Goal, done: Sought) {
        if matches!(goal, Goal::Said { .. }) {
            self.leave();
        }
        self.asked.push_back((goal, done));
    }

    /// The user did something else: nothing is sought any more, and the next
    /// time starts from what shows. Returns whether something was sought.
    pub(super) fn leave(&mut self) -> bool {
        self.stand = Stand::Anywhere;
        let sought = self.now.is_some();
        let asked = self.asked.drain(..).map(|(_, done)| done);
        for done in self.now.take().map(|now| now.done).into_iter().chain(asked) {
            done(true);
        }
        sought
    }

    pub(super) fn is_seeking(&self) -> bool {
        self.now.is_some() || !self.asked.is_empty()
    }

    /// The program drew something.
    pub(super) fn drew(&mut self) {
        if let Some(now) = &mut self.now {
            now.drew = Some(Instant::now());
        }
    }

    /// How long until the seek goes on; `None` when nothing is sought.
    pub(super) fn wait(&self) -> Option<Duration> {
        let now = self.now.as_ref()?;
        let until = match now.drew {
            Some(drew) => (drew + now.quiet).min(now.at + DRAWING.max(now.quiet * 4)),
            None => now.at + now.still,
        };
        let until = if now.told { until } else { until.min(now.since + LONG) };
        Some(until.saturating_duration_since(Instant::now()))
    }
}

impl Actor {
    /// Goes on with what is sought, as far as it can without waiting.
    pub(super) fn seek_on(&mut self, to_child: &mut Vec<u8>) {
        if let Some(mut nudged) = self.prompts.now.take() {
            self.take_screen();
            let took = nudged.at.elapsed();
            let moved = nudged.seek.moved(&self.latest);
            let early = took < nudged.still && !moved;
            if nudged.is_drawing() || early {
                // What it drew was something else, such as its spinner.
                nudged.drew = nudged.drew.filter(|_| !early);
                self.tell_of(&mut nudged);
                self.prompts.now = Some(nudged);
                return;
            }
            if moved {
                self.prompts.slowest = self.prompts.slowest.max(took);
            }
            self.seek(nudged, to_child);
        }
        while self.prompts.now.is_none()
            && let Some((goal, done)) = self.prompts.asked.pop_front()
        {
            self.publish_screen(false);
            let seek = Seek::new(goal, std::mem::take(&mut self.prompts.stand));
            let now = Instant::now();
            let nudged = Nudged {
                seek,
                done,
                since: now,
                at: now,
                still: STILL,
                quiet: DRAWN,
                drew: None,
                told: false,
            };
            self.prompts.slowest /= 2;
            self.seek(nudged, to_child);
        }
    }

    /// Takes the steps to a prompt until it shows, or the program has to
    /// follow.
    fn seek(&mut self, mut nudged: Nudged, to_child: &mut Vec<u8>) {
        let Some(program) = self.prompts.program else { return (nudged.done)(false) };
        loop {
            let step = match nudged.seek.next(&self.latest, program) {
                Step::Move(_) if nudged.since.elapsed() > AT_MOST => Step::NotFound(None),
                step => step,
            };
            let found = match step {
                Step::Move(step) if by_itself(&self.latest) => {
                    nudged.still = self.still(step, program);
                    nudged.quiet = match step {
                        Move::Pages { count: 2.., .. } => {
                            DRAWN_ALL.max(self.prompts.slowest / OF_SLOWEST)
                        }
                        _ => DRAWN,
                    };
                    self.nudge(step, program, to_child);
                    self.tell_of(&mut nudged);
                    nudged.at = Instant::now();
                    nudged.drew = None;
                    self.prompts.now = Some(nudged);
                    return;
                }
                Step::Move(step) => {
                    self.emulator.scroll(in_history(step, self.latest.size().rows));
                    self.take_screen();
                    continue;
                }
                Step::Shown(at) => {
                    self.prompts.stand = nudged.seek.stand(at);
                    true
                }
                // At the very end, what comes in shows again.
                Step::End => {
                    self.go_to_end(program, to_child);
                    true
                }
                Step::NotFound(Some(at)) => {
                    self.prompts.stand = nudged.seek.stand(at);
                    false
                }
                Step::NotFound(None) => {
                    self.go_to_end(program, to_child);
                    false
                }
            };
            self.mark_again();
            self.publish(false);
            return (nudged.done)(found);
        }
    }

    /// Says on the screen that `nudged` takes long, once it does; what showed
    /// before it stays.
    fn tell_of(&self, nudged: &mut Nudged) {
        if !nudged.told && nudged.since.elapsed() >= LONG {
            nudged.told = true;
            self.tell(true);
        }
    }

    fn tell(&self, seeking: bool) {
        self.screen.store(Arc::new((**self.screen.load()).clone().with_seeking(seeking)));
        (self.events)(TerminalEvent::ScreenChanged { output: false });
    }

    /// Seeks no more, and goes to the end; returns whether something was
    /// sought.
    pub(super) fn stop_seeking(&mut self) -> bool {
        let sought = self.prompts.is_seeking();
        let now = self.prompts.now.take();
        self.prompts.leave();
        if let Some(now) = now {
            (now.done)(true);
            // It may still go through the pages it was sent.
            let seek = Seek::new(Goal::End, Stand::Anywhere);
            self.prompts.now = Some(Nudged { seek, done: Box::new(|_| ()), told: true, ..now });
            self.tell(false);
        }
        sought
    }

    /// How long to wait for the program to make `step`, should it not move.
    fn still(&self, step: Move, program: &dyn Prompts) -> Duration {
        let up = match step {
            Move::Pages { up, .. } => Some(up),
            Move::Leap(Nudge::Click(_)) => Some(true),
            Move::End => Some(false),
            // The wheel may do nothing once, and a key where it leads nowhere.
            Move::Leap(_) | Move::Rows(_) | Move::Wheel { .. } => None,
        };
        if up.and_then(|up| program.more(&self.latest, up)) == Some(true) {
            BUSY
        } else {
            STILL.max(self.prompts.slowest * SLOWER).min(BUSY)
        }
    }

    fn go_to_end(&mut self, program: &dyn Prompts, to_child: &mut Vec<u8>) {
        if by_itself(&self.latest) {
            self.nudge(Move::End, program, to_child);
        } else {
            self.emulator.scroll(Scroll::Bottom);
            self.take_screen();
        }
        self.prompts.stand = Stand::End;
    }

    /// Marks the prompts on the screen taken last once more: where the user
    /// was taken changed.
    pub(super) fn mark_again(&mut self) {
        self.latest = Arc::new(self.prompts.mark((*self.latest).clone()));
    }

    /// Moves a program that scrolls by itself.
    fn nudge(&mut self, step: Move, program: &dyn Prompts, to_child: &mut Vec<u8>) {
        let key = |code| KeyInput::new(code, Modifiers::empty());
        let (nudge, times) = match step {
            Move::Pages { up, count } => {
                let page = if up { KeyCode::PageUp } else { KeyCode::PageDown };
                (Nudge::Key(key(page)), usize::from(count))
            }
            Move::End => (Nudge::Key(program.end()), 1),
            Move::Leap(nudge) => (nudge, 1),
            Move::Wheel { up, turns } => (Nudge::Wheel { up }, usize::from(turns)),
            Move::Rows(rows) => {
                let up = rows < 0;
                (program.line(up).unwrap_or(Nudge::Wheel { up }), rows.unsigned_abs())
            }
        };
        for _ in 0..times {
            match nudge {
                Nudge::Key(key) => {
                    log_error("encode key", self.emulator.encode_key(key, to_child));
                }
                Nudge::Click(row) => self.click(row, to_child),
                Nudge::Wheel { up } => self.turn_wheel(up, to_child),
            }
        }
    }

    /// Clicks somewhere in `row`: each time elsewhere, as a second click on
    /// the same cell would count as a double click.
    fn click(&mut self, y: u16, to_child: &mut Vec<u8>) {
        self.prompts.clicks = self.prompts.clicks.wrapping_add(1);
        let x = (self.prompts.clicks % 4 * 3).min(self.latest.size().cols.saturating_sub(1));
        for action in
            [MouseAction::Press(MouseButton::Left), MouseAction::Release(MouseButton::Left)]
        {
            let mouse = MouseInput { action, x, y, modifiers: Modifiers::empty() };
            log_error("click", self.emulator.encode_mouse(mouse, to_child).map(|_| ()));
        }
    }

    /// Turns the wheel over the upper part of the program, where what it
    /// says is. Agents understand it even without asking for the mouse, as
    /// Codex does not.
    fn turn_wheel(&self, up: bool, to_child: &mut Vec<u8>) {
        let size = self.latest.size();
        let (x, y) = (size.cols / 2 + 1, size.rows / 3 + 1);
        let turn = format!("\x1b[<{};{x};{y}M", if up { 64 } else { 65 });
        to_child.extend(turn.as_bytes());
    }
}

/// A move in the session's own history, on a screen of `rows`.
fn in_history(step: Move, rows: u16) -> Scroll {
    // A row stays, to see that nothing was passed.
    let page = isize::try_from(rows.saturating_sub(1).max(1)).unwrap_or(1);
    match step {
        Move::Pages { up, count } => {
            let rows = page.saturating_mul(isize::try_from(count).unwrap_or(1));
            Scroll::Lines(if up { -rows } else { rows })
        }
        Move::Rows(rows) => Scroll::Lines(rows),
        Move::Wheel { up, .. } => Scroll::Lines(if up { -1 } else { 1 }),
        Move::End | Move::Leap(_) => Scroll::Bottom,
    }
}
