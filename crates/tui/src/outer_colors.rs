//! Follows the colors of the terminal floon runs in, so that floon turns
//! light or dark with it while it runs.
//!
//! Terminals that can tell of a change (mode 2031) do so with a sequence
//! crossterm does not know: it would wait for its end and swallow what the
//! user types. So floon asks again: a while after the keys went elsewhere,
//! which they do when the terminal's menu or its settings open, when they
//! come back, and now and then while the user is at the window. The answers
//! arrive as if they were typed, which is how crossterm reads what it does
//! not know, and are taken out of the input here.

use std::time::{Duration, Instant};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};

use crate::theme::{Palette, Rgb};

/// Asks for the foreground, then for the background.
const QUESTIONS: &str = "\x1b]10;?\x07\x1b]11;?\x07";
const ANSWERS: usize = 2;

/// How long a question stands: while the user is at the window it is not
/// asked again before, and an answer that did not come is given up.
const ASK_AGAIN: Duration = Duration::from_secs(5);

/// How often it is asked once the keys went elsewhere, so that floon turns
/// while the menu is still open, and for how long: who did not change the
/// colors by then went to do something else.
const WATCH_EACH: Duration = Duration::from_millis(200);
const WATCH: Duration = Duration::from_secs(60);

/// How long a key that could begin an answer waits for what follows it: an
/// answer is sent in one piece, though a slow connection may split it.
const BEGINNING: Duration = Duration::from_millis(50);
/// The same once it can hardly be anything else.
const REST: Duration = Duration::from_secs(1);

/// Longest color an answer may hold, with room to spare.
const LONGEST_COLOR: usize = 40;

/// The colors of the outer terminal, as it told them last.
#[derive(Debug)]
pub struct OuterColors {
    /// None if the terminal does not tell; it is not asked again then.
    known: Option<Palette>,
    asked: Instant,
    /// Answers still to come.
    awaited: usize,
    /// The first half of the answers to a question.
    foreground: Option<Rgb>,
    /// Keys which so far read like an answer.
    held: Vec<Event>,
    held_at: Instant,
    /// Since when the keys are elsewhere.
    left: Option<Instant>,
}

/// What is to be done without input.
#[derive(Debug, PartialEq, Eq)]
pub enum Due {
    /// This is to be written to the terminal.
    Ask(&'static str),
    /// The user typed these after all; they are no answer.
    Typed(Vec<Event>),
}

impl OuterColors {
    /// `known` is what the terminal told as floon started.
    pub fn new(known: Option<Palette>) -> Self {
        let now = Instant::now();
        Self {
            known,
            asked: now,
            awaited: 0,
            foreground: None,
            held: Vec::new(),
            held_at: now,
            left: None,
        }
    }

    /// What the terminal told last.
    pub fn known(&self) -> Option<Palette> {
        self.known
    }

    /// What to write to the terminal after the user did `event`, if its
    /// colors may have changed since it was asked.
    pub fn question(&mut self, event: &Event) -> Option<&'static str> {
        self.known?;
        match event {
            Event::FocusGained => self.left = None,
            Event::FocusLost => self.left = Some(Instant::now()),
            _ => {}
        }
        let stale = self.asked.elapsed() >= ASK_AGAIN;
        let due = match event {
            Event::FocusGained => stale || self.awaited == 0,
            Event::Key(_) | Event::Mouse(_) | Event::Paste(_) => stale,
            Event::FocusLost | Event::Resize(..) => false,
        };
        due.then(|| self.ask())
    }

    fn ask(&mut self) -> &'static str {
        self.asked = Instant::now();
        self.awaited += ANSWERS;
        self.foreground = None;
        QUESTIONS
    }

    /// When to ask next while the keys are elsewhere: not before the answer to
    /// the last question came, which over a slow connection takes a while.
    fn ask_at(&self) -> Option<Instant> {
        let wait = if self.awaited == 0 { WATCH_EACH } else { ASK_AGAIN };
        let left = self.left?;
        let at = self.asked.max(left) + wait;
        (at <= left + WATCH).then_some(at)
    }

    /// Takes answers out of the input: returns what the user did, and the
    /// colors if they are others than before.
    pub fn sift(&mut self, event: Event) -> (Vec<Event>, Option<Palette>) {
        if self.awaited == 0 {
            return (vec![event], None);
        }
        self.held.push(event);
        self.held_at = Instant::now();
        match read(&self.held) {
            Reading::Begun => (Vec::new(), None),
            Reading::Answer(which, color) => {
                self.held.clear();
                self.awaited -= 1;
                (Vec::new(), self.told(which, color))
            }
            Reading::Typed => {
                // The last key may begin an answer itself.
                let last = self.held.split_off(self.held.len() - 1);
                let mut typed = std::mem::replace(&mut self.held, last);
                if !matches!(read(&self.held), Reading::Begun) {
                    typed.append(&mut self.held);
                }
                (typed, None)
            }
        }
    }

    fn told(&mut self, which: Which, color: Rgb) -> Option<Palette> {
        match which {
            Which::Foreground => {
                self.foreground = Some(color);
                None
            }
            Which::Background => {
                let foreground = self.foreground.take()?;
                let now = Palette { foreground, background: color };
                (self.known.replace(now) != Some(now)).then_some(now)
            }
        }
    }

    /// Waits until there is something to do without input; for good if there
    /// is nothing.
    pub async fn due(&mut self) -> Due {
        // Keys first: an answer begun is not one that did not come.
        match (self.held_until(), self.ask_at()) {
            (Some(until), _) => {
                tokio::time::sleep_until(until.into()).await;
                Due::Typed(std::mem::take(&mut self.held))
            }
            (None, Some(at)) => {
                tokio::time::sleep_until(at.into()).await;
                Due::Ask(self.ask())
            }
            (None, None) => std::future::pending().await,
        }
    }

    fn held_until(&self) -> Option<Instant> {
        let wait = match self.held.len() {
            0 => return None,
            1 | 2 => BEGINNING,
            _ => REST,
        };
        Some(self.held_at + wait)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Which {
    Foreground,
    Background,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reading {
    /// It may become an answer.
    Begun,
    Answer(Which, Rgb),
    /// The user typed it.
    Typed,
}

/// Reads keys as the bytes they came from: `ESC ] 11 ; rgb:1e1e/1e1e/1e1e`,
/// ended by BEL or `ESC \`.
fn read(keys: &[Event]) -> Reading {
    let mut text = String::with_capacity(keys.len() + 2);
    for key in keys {
        let Event::Key(key) = key else { return Reading::Typed };
        if !write_bytes(key, &mut text) {
            return Reading::Typed;
        }
    }
    let mut rest = text.as_str();
    for expected in ["\x1b", "]", "1"] {
        if rest.is_empty() {
            return Reading::Begun;
        }
        let Some(after) = rest.strip_prefix(expected) else { return Reading::Typed };
        rest = after;
    }
    let mut chars = rest.chars();
    let which = match chars.next() {
        None => return Reading::Begun,
        Some('0') => Which::Foreground,
        Some('1') => Which::Background,
        Some(_) => return Reading::Typed,
    };
    match chars.next() {
        None => return Reading::Begun,
        Some(';') => {}
        Some(_) => return Reading::Typed,
    }
    let rest = chars.as_str();
    if let Some(color) = rest.strip_suffix('\x07').or_else(|| rest.strip_suffix("\x1b\\")) {
        return parse(color).map_or(Reading::Typed, |color| Reading::Answer(which, color));
    }
    let color = rest.strip_suffix('\x1b').unwrap_or(rest);
    let fits = |c: char| c.is_ascii_alphanumeric() || matches!(c, ':' | '/' | '#');
    if color.len() <= LONGEST_COLOR && color.chars().all(fits) {
        Reading::Begun
    } else {
        Reading::Typed
    }
}

/// Appends what the terminal sent for `key`; false if no answer has it.
fn write_bytes(key: &KeyEvent, text: &mut String) -> bool {
    let modifiers = key.modifiers.difference(KeyModifiers::SHIFT);
    match key.code {
        KeyCode::Esc if modifiers.is_empty() => text.push('\x1b'),
        KeyCode::Char('g') if modifiers == KeyModifiers::CONTROL => text.push('\x07'),
        KeyCode::Char(c) if modifiers == KeyModifiers::ALT => text.extend(['\x1b', c]),
        KeyCode::Char(c) if modifiers.is_empty() => text.push(c),
        _ => return false,
    }
    true
}

fn parse(color: &str) -> Option<Rgb> {
    let color = xterm_color::Color::parse(color.as_bytes()).ok()?;
    Some(terminal_colorsaurus::Color::rgb(color.red, color.green, color.blue).scale_to_8bit())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DARK: Palette = Palette { foreground: (221, 221, 221), background: (17, 17, 17) };
    const LIGHT: Palette = Palette { foreground: (34, 34, 34), background: (255, 255, 255) };

    fn key(code: KeyCode, modifiers: KeyModifiers) -> Event {
        Event::Key(KeyEvent::new(code, modifiers))
    }

    /// `bytes` as crossterm reads them.
    fn keys(bytes: &str) -> Vec<Event> {
        let mut keys = Vec::new();
        let mut chars = bytes.chars();
        while let Some(c) = chars.next() {
            keys.push(match c {
                '\x1b' => match chars.next() {
                    Some(c) => key(KeyCode::Char(c), KeyModifiers::ALT),
                    None => key(KeyCode::Esc, KeyModifiers::NONE),
                },
                '\x07' => key(KeyCode::Char('g'), KeyModifiers::CONTROL),
                c if c.is_uppercase() => key(KeyCode::Char(c), KeyModifiers::SHIFT),
                c => key(KeyCode::Char(c), KeyModifiers::NONE),
            });
        }
        keys
    }

    fn sift(colors: &mut OuterColors, events: Vec<Event>) -> (Vec<Event>, Option<Palette>) {
        let (mut typed, mut changed) = (Vec::new(), None);
        for event in events {
            let (events, palette) = colors.sift(event);
            typed.extend(events);
            changed = palette.or(changed);
        }
        (typed, changed)
    }

    fn asked() -> OuterColors {
        let mut colors = OuterColors::new(Some(DARK));
        assert_eq!(colors.question(&Event::FocusGained), Some(QUESTIONS));
        colors
    }

    #[test]
    fn a_terminal_that_turned_light_is_followed_and_typing_goes_on() {
        for (end, digits) in [("\x07", ["2222", "FFFF"]), ("\x1b\\", ["22", "ff"])] {
            let mut colors = asked();
            let [text, ground] = digits.map(|d| format!("rgb:{d}/{d}/{d}{end}"));
            let mut input = keys("a");
            input.extend(keys(&format!("\x1b]10;{text}\x1b]11;{ground}")));
            input.extend(keys("b"));
            assert_eq!(sift(&mut colors, input), (keys("ab"), Some(LIGHT)), "ended by {end:?}");
            assert_eq!(colors.held_until(), None);
        }
    }

    #[test]
    fn the_same_colors_are_no_change() {
        let mut colors = asked();
        let answers = keys("\x1b]10;rgb:dddd/dddd/dddd\x07\x1b]11;rgb:1111/1111/1111\x07");
        assert_eq!(sift(&mut colors, answers), (Vec::new(), None));
    }

    #[test]
    fn an_answer_split_by_the_connection_is_put_together() {
        // Alone at the end of what arrived, ESC reads as the Esc key.
        let mut colors = asked();
        let mut input = keys("\x1b");
        input.extend(keys("]10;rgb:2222/2222/2222\x1b"));
        input.extend(keys("\\"));
        input.extend(keys("\x1b]11;rgb:ffff/ffff/ffff\x07"));
        assert_eq!(sift(&mut colors, input), (Vec::new(), Some(LIGHT)));
    }

    #[test]
    fn what_the_user_types_while_an_answer_is_awaited_stays_theirs() {
        for typed in ["\x1b]x", "\x1b]1x", "\x1b]12;", "]11;", "\x1bb", "\x1b]11;no color\x07"] {
            let mut colors = asked();
            assert_eq!(sift(&mut colors, keys(typed)), (keys(typed), None), "{typed:?}");
        }
        // Esc just before the answer.
        let mut colors = asked();
        let mut input = vec![key(KeyCode::Esc, KeyModifiers::NONE)];
        input.extend(keys("\x1b]10;rgb:22/22/22\x07\x1b]11;rgb:ff/ff/ff\x07"));
        let esc = vec![key(KeyCode::Esc, KeyModifiers::NONE)];
        assert_eq!(sift(&mut colors, input), (esc, Some(LIGHT)));
    }

    #[tokio::test]
    async fn a_key_that_no_answer_follows_is_given_back() {
        let mut colors = asked();
        assert_eq!(sift(&mut colors, keys("\x1b]")), (Vec::new(), None));
        assert_eq!(colors.due().await, Due::Typed(keys("\x1b]")));
        assert_eq!(colors.held_until(), None);
    }

    #[tokio::test]
    async fn it_asks_over_and_over_while_the_keys_are_elsewhere_and_stops() {
        let mut colors = OuterColors::new(Some(DARK));
        assert_eq!(colors.ask_at(), None);
        assert_eq!(colors.question(&Event::FocusLost), None);
        assert_eq!(colors.due().await, Due::Ask(QUESTIONS));
        let next = colors.ask_at().unwrap();
        assert!(next >= colors.asked + ASK_AGAIN, "not while an answer is on its way");
        let answers = "\x1b]10;rgb:22/22/22\x07\x1b]11;rgb:ff/ff/ff\x07";
        assert_eq!(sift(&mut colors, keys(answers)), (Vec::new(), Some(LIGHT)));
        assert_eq!(colors.ask_at(), Some(colors.asked + WATCH_EACH));
        colors.asked += WATCH;
        assert_eq!(colors.ask_at(), None, "the minute is over");

        colors.question(&Event::FocusLost);
        colors.question(&Event::FocusGained);
        assert_eq!(colors.ask_at(), None, "the user is back");

        let mut silent = OuterColors::new(None);
        silent.question(&Event::FocusLost);
        assert_eq!(silent.ask_at(), None);
    }

    #[test]
    fn it_asks_on_return_and_now_and_then_but_not_a_terminal_that_does_not_tell() {
        let typed = key(KeyCode::Char('a'), KeyModifiers::NONE);
        let mut colors = OuterColors::new(Some(DARK));
        assert_eq!(colors.question(&typed), None, "asked just now");
        assert!(colors.question(&Event::FocusGained).is_some());
        assert_eq!(colors.question(&Event::FocusGained), None, "an answer is on its way");
        colors.asked = Instant::now().checked_sub(ASK_AGAIN).unwrap();
        assert!(colors.question(&typed).is_some());
        // Both questions are answered; neither answer is taken for typing.
        let answers = "\x1b]10;rgb:22/22/22\x07\x1b]11;rgb:ff/ff/ff\x07".repeat(2);
        assert_eq!(sift(&mut colors, keys(&answers)), (Vec::new(), Some(LIGHT)));

        assert_eq!(OuterColors::new(None).question(&Event::FocusGained), None);
    }
}
