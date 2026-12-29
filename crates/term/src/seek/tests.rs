//! Seeks in a program made up for it, which scrolls as the agents do.

use super::*;
use crate::{Cell, GridSize, KeyCode, KeyInput, Modifiers, ScreenInfo, ScrollPosition};

const COLS: u16 = 40;
const ROWS: u16 = 10;

/// Prompts begin with `>` in the first column.
struct Marked {
    /// The first row repeats the prompt above what shows.
    header: bool,
    /// A click on that leads to the prompt, and it says whether there is
    /// more below.
    click: bool,
    /// A key leads to the prompt before, but passes over one that begins
    /// right above what shows.
    key: bool,
}

/// How far above that key looks from.
const RIGHT_ABOVE: usize = 6;

impl Prompts for Marked {
    fn find(&self, screen: &Screen) -> Vec<PromptRows> {
        let sign = |row: u16| screen.row(row).map(|cells| cells[0].symbol.clone());
        let starts =
            |row: u16| sign(row).is_some_and(|sign| sign == ">" || row == 0 && sign == "|");
        (0..screen.size().rows)
            .filter(|row| starts(*row))
            .map(|row| {
                let follows =
                    |row: &u16| screen.row(*row).is_some_and(|cells| cells[0].symbol == "|");
                let more = (row + 1..ROWS).take_while(follows).count();
                PromptRows {
                    row,
                    rows: 1 + u16::try_from(more).unwrap(),
                    cut: sign(row).unwrap() == "|",
                }
            })
            .collect()
    }

    fn header(&self, screen: &Screen) -> Option<u16> {
        screen.row(0).is_some_and(|cells| cells[0].symbol == "^").then_some(0)
    }

    fn more(&self, screen: &Screen, up: bool) -> Option<bool> {
        let below =
            screen.row(ROWS - 1).is_some_and(|cells| cells[COLS as usize - 1].symbol == "v");
        (!up && self.click).then_some(below)
    }

    fn right(&self, _screen: &Screen) -> u16 {
        COLS - 1
    }

    fn leap(&self, screen: &Screen) -> Option<Nudge> {
        let begins_above = self.find(screen).first().is_some_and(|prompt| prompt.cut);
        let key = (self.key && !begins_above)
            .then(|| Nudge::Key(KeyInput::new(KeyCode::Up, Modifiers::ALT)));
        self.header(screen).filter(|_| self.click).map(Nudge::Click).or(key)
    }

    fn leaps(&self) -> usize {
        if self.header && self.click { usize::MAX } else { usize::from(self.key) }
    }

    fn end(&self) -> KeyInput {
        KeyInput::new(KeyCode::End, Modifiers::CTRL)
    }
}

/// What a terminal shows, and where it is scrolled to.
struct Shown {
    lines: Vec<String>,
    at: usize,
    program: Marked,
    /// It scrolls by itself, by as many rows for each turn of the wheel.
    rows_per_turn: Option<usize>,
    /// It ignores the wheel once after a click.
    clicked: bool,
    /// It is slow: of many pages, it draws half of them late.
    slow: bool,
    owed: isize,
    moves: usize,
}

impl Shown {
    fn new(lines: Vec<String>, rows_per_turn: Option<usize>, header: bool) -> Self {
        let mut shown = Self {
            lines,
            at: 0,
            program: Marked { header, click: header, key: false },
            rows_per_turn,
            clicked: false,
            slow: false,
            owed: 0,
            moves: 0,
        };
        shown.at = shown.last();
        shown
    }

    fn last(&self) -> usize {
        self.lines.len().saturating_sub(usize::from(ROWS))
    }

    /// The prompt above what shows, repeated in the first row. Commands are
    /// left out.
    fn header(&self) -> Option<usize> {
        let above =
            |at: &usize| self.lines[*at].starts_with('>') && !self.lines[*at].starts_with("> /");
        let covered = self.program.header
            && self.lines.get(self.at).is_some_and(|line| !line.starts_with('>'));
        (covered && self.at < self.last()).then(|| (0..self.at).rev().find(above)).flatten()
    }

    fn screen(&self) -> Screen {
        let mut lines: Vec<String> =
            self.lines[self.at..].iter().take(usize::from(ROWS)).cloned().collect();
        lines.resize(usize::from(ROWS), String::new());
        if let Some(header) = self.header() {
            lines[0] = self.lines[header].replacen('>', "^", 1);
        }
        let mut cells: Vec<Cell> = lines
            .iter()
            .flat_map(|line| {
                let mut row: Vec<Cell> = line
                    .chars()
                    .map(|c| Cell { symbol: c.to_string().into(), ..Cell::default() })
                    .collect();
                row.resize(usize::from(COLS), Cell::default());
                row
            })
            .collect();
        if self.program.click && self.at < self.last() {
            cells.last_mut().unwrap().symbol = "v".into();
        }
        let scroll = ScrollPosition {
            total: self.lines.len() as u64,
            offset: if self.rows_per_turn.is_some() { 0 } else { self.at as u64 },
            visible: u64::from(ROWS),
        };
        let info = ScreenInfo {
            alternate_screen: self.rows_per_turn.is_some(),
            scroll,
            ..ScreenInfo::default()
        };
        let screen = Screen::new(GridSize::new(COLS, ROWS), cells, None, info);
        let prompts = self.program.find(&screen);
        screen.with_prompts(prompts)
    }

    fn by(&mut self, rows: isize) {
        self.at = self.at.saturating_add_signed(rows).min(self.last());
    }

    fn follow(&mut self, step: Move) {
        self.moves += 1;
        let owed = std::mem::take(&mut self.owed);
        self.by(owed);
        let clicked = std::mem::replace(&mut self.clicked, matches!(step, Move::Leap(_)));
        let page = isize::try_from(ROWS).unwrap() - 2;
        match step {
            Move::Pages { up, count } => {
                let rows = page * isize::try_from(count).unwrap();
                let rows = if up { -rows } else { rows };
                self.owed = if self.slow && count > 1 { rows / 2 } else { 0 };
                self.by(rows - self.owed);
            }
            Move::Rows(rows) => self.by(rows),
            Move::Wheel { .. } if clicked => {}
            Move::Wheel { up, turns } => {
                let rows = isize::try_from(self.rows_per_turn.unwrap() * usize::from(turns));
                self.by(if up { -rows.unwrap() } else { rows.unwrap() });
            }
            Move::End => self.at = self.last(),
            Move::Leap(Nudge::Key(_)) => {
                let mut above = self.lines[..self.at.saturating_sub(RIGHT_ABOVE)].iter();
                self.at = above.rposition(|line| line.starts_with('>')).unwrap_or(0);
            }
            Move::Leap(_) => self.at = self.header().unwrap(),
        }
    }

    /// Goes to `goal`; returns the line at the top, or why not.
    fn seek(&mut self, goal: Goal, stand: &mut Stand) -> Result<String, Step> {
        let mut seek = Seek::new(goal, std::mem::take(stand));
        loop {
            match seek.next(&self.screen(), &self.program) {
                Step::Move(step) => self.follow(step),
                Step::Shown(at) => {
                    let line = self.lines[self.at + usize::from(at.row)].clone();
                    *stand = seek.stand(at);
                    return Ok(line);
                }
                Step::NotFound(Some(at)) => {
                    *stand = seek.stand(at.clone());
                    return Err(Step::NotFound(Some(at)));
                }
                other => {
                    // As the session does.
                    self.follow(Move::End);
                    *stand = Stand::End;
                    return Err(other);
                }
            }
        }
    }
}

fn row_of(stand: &Stand) -> u16 {
    let Stand::At { at, .. } = stand else { panic!("{stand:?}") };
    at.row
}

/// Prompts, each followed by an answer of as many lines.
fn talk(prompts: &[(&str, usize)]) -> Vec<String> {
    let mut lines = Vec::new();
    for (at, (prompt, answer)) in prompts.iter().enumerate() {
        lines.extend(
            prompt
                .lines()
                .enumerate()
                .map(|(line, text)| format!("{} {text}", if line == 0 { ">" } else { "|" })),
        );
        lines.extend((0..*answer).map(|line| format!("  answer {at}.{line}")));
    }
    lines
}

/// As every kind of terminal shows it: with a history, and by programs
/// that scroll by themselves, slow and fast, with and without a header.
fn each_way(lines: &[String], test: impl Fn(&mut Shown)) {
    for (rows_per_turn, header) in
        [(None, false), (Some(1), false), (Some(3), false), (Some(2), true), (Some(5), true)]
    {
        test(&mut Shown::new(lines.to_vec(), rows_per_turn, header));
    }
    let mut only_shown = Shown::new(lines.to_vec(), Some(1), true);
    only_shown.program.click = false;
    test(&mut only_shown);
}

#[test]
fn goes_back_prompt_by_prompt_and_forward_again() {
    let lines = talk(&[("one", 30), ("two\nof two lines", 3), ("three", 50), ("four", 25)]);
    each_way(&lines, |shown| {
        let mut at = Stand::default();
        for wanted in ["> four", "> three", "> two", "> one"] {
            assert_eq!(shown.seek(Goal::Earlier, &mut at).unwrap(), wanted);
            let row = row_of(&at);
            assert!(row <= CLOSE, "{wanted} is in row {row}");
        }
        // Nothing is before the first: that one shows again.
        assert!(matches!(shown.seek(Goal::Earlier, &mut at), Err(Step::NotFound(Some(_)))));
        assert!(shown.at <= usize::from(CLOSE));
        for wanted in ["> two", "> three", "> four"] {
            assert_eq!(shown.seek(Goal::Later, &mut at).unwrap(), wanted);
        }
        // Once there, it stays there.
        for _ in 0..2 {
            assert_eq!(shown.seek(Goal::Later, &mut at), Err(Step::End));
            assert_eq!(shown.at, shown.last());
        }
        assert_eq!(shown.seek(Goal::Earlier, &mut at).unwrap(), "> four");
    });
}

#[test]
fn prompts_with_short_answers_are_passed_one_by_one() {
    // None but the first can come to the top: they are at the end.
    let lines = talk(&[("one", 20), ("two", 1), ("three", 1), ("four", 1)]);
    each_way(&lines, |shown| {
        let mut at = Stand::default();
        for wanted in ["> four", "> three", "> two", "> one"] {
            assert_eq!(shown.seek(Goal::Earlier, &mut at).unwrap(), wanted);
        }
    });
}

#[test]
fn starts_from_what_shows_once_the_user_scrolled() {
    let lines = talk(&[("one", 30), ("two", 30), ("three", 30)]);
    each_way(&lines, |shown| {
        shown.at = 45;
        assert_eq!(shown.seek(Goal::Earlier, &mut Stand::default()).unwrap(), "> two");
        // It is at the top: again would change nothing.
        assert_eq!(shown.seek(Goal::Earlier, &mut Stand::default()).unwrap(), "> one");
        shown.at = 45;
        assert_eq!(shown.seek(Goal::Later, &mut Stand::default()).unwrap(), "> three");
    });
}

#[test]
fn a_prompt_is_found_by_what_it_says() {
    let lines = talk(&[("yes", 12), ("fix it", 40), ("yes", 9), ("go on", 9), ("yes", 30)]);
    each_way(&lines, |shown| {
        let said = |text: &str, later| Goal::Said { text: text.into(), later, heading: None };
        assert_eq!(shown.seek(said("fix it", 0), &mut Stand::default()).unwrap(), "> fix it");
        let line = shown.at;
        for (later, at) in [(0, 74), (1, 54), (2, 0)] {
            shown.at = line;
            assert_eq!(shown.seek(said("yes", later), &mut Stand::default()).unwrap(), "> yes");
            assert!(shown.at.abs_diff(at) <= usize::from(CLOSE), "{later}: {}", shown.at);
        }
        assert_eq!(
            shown.seek(said("fix that", 0), &mut Stand::default()),
            Err(Step::NotFound(None))
        );
        assert_eq!(shown.seek(said("yes", 3), &mut Stand::default()), Err(Step::NotFound(None)));
    });
}

#[test]
fn a_heading_is_found_in_the_answer_to_a_prompt() {
    let mut lines = talk(&[("one", 40), ("two", 60), ("three", 30)]);
    let why = "Why it is as it is, and not another way";
    for (line, text) in [(20, "Next"), (45, "• `Next`"), (80, "Next"), (110, "Later"), (90, why)]
    {
        lines[line] = text.into();
    }
    each_way(&lines, |shown| {
        let mut go = |prompt: &str, heading: &str| {
            let heading = Some(heading.into());
            let found = shown
                .seek(Goal::Said { text: prompt.into(), later: 0, heading }, &mut Stand::default());
            found.map(|_| shown.at)
        };
        for (prompt, heading, at) in [("one", "Next", 20), ("two", "Next", 45), ("two", why, 90)] {
            let shown = go(prompt, heading).unwrap();
            assert!(shown.abs_diff(at) <= usize::from(2 * CLOSE), "{heading}: {shown}");
        }
        assert_eq!(go("two", "Later"), Err(Step::NotFound(None)), "it is in the next answer");
        assert_eq!(go("three", "Next"), Err(Step::NotFound(None)));
    });
}

#[test]
fn a_prompt_right_above_the_one_it_came_from_is_not_missed() {
    let lines = talk(&[("one", 30), ("two", 2), ("three", 2), ("four\nof two lines", 40)]);
    each_way(&lines, |shown| {
        let mut at = Stand::default();
        for wanted in ["> four", "> three", "> two", "> one"] {
            assert_eq!(shown.seek(Goal::Earlier, &mut at).unwrap(), wanted);
        }
    });
}

#[test]
fn a_long_prompt_that_begins_above_what_shows_is_not_leapt_over() {
    let long = (0..12).map(|line| format!("line {line}")).collect::<Vec<_>>().join("\n");
    let lines = talk(&[("one", 30), (&long, 2), ("three", 30), (&long, 2)]);
    each_way(&lines, |shown| {
        for key in [false, true] {
            shown.program.key = key && shown.rows_per_turn.is_some();
            shown.at = shown.last();
            let mut at = Stand::default();
            for wanted in ["> line 0", "> three", "> line 0", "> one"] {
                assert_eq!(shown.seek(Goal::Earlier, &mut at).unwrap(), wanted);
            }
            let said = |later| Goal::Said { text: long.clone(), later, heading: None };
            for later in [0, 1] {
                assert_eq!(shown.seek(said(later), &mut Stand::default()).unwrap(), "> line 0");
                assert_eq!(shown.at < shown.last() / 2, later == 1);
            }
        }
    });
}

#[test]
fn a_command_that_the_header_leaves_out_is_not_passed() {
    let lines = talk(&[("one", 4), ("/clear", 3), ("two", 30), ("/model", 2), ("three", 40)]);
    each_way(&lines, |shown| {
        let mut at = Stand::default();
        for wanted in ["> three", "> /model", "> two", "> /clear", "> one"] {
            assert_eq!(shown.seek(Goal::Earlier, &mut at).unwrap(), wanted);
        }
    });
}

#[test]
fn prompts_that_say_the_same_are_told_apart() {
    let lines = talk(&[("one", 9), ("yes", 6), ("yes", 25), ("yes", 6), ("yes", 40)]);
    each_way(&lines, |shown| {
        let mut at = Stand::default();
        for line in [50, 43, 17, 10, 0] {
            shown.seek(Goal::Earlier, &mut at).unwrap();
            assert_eq!(shown.at + usize::from(row_of(&at)), line);
        }
    });
}

#[test]
fn it_is_known_where_the_prompt_shown_moves_to() {
    let lines = talk(&[("one", 30), ("yes", 2), ("yes", 2), ("yes", 2)]);
    each_way(&lines, |shown| {
        let mut stand = Stand::default();
        for _ in 0..2 {
            shown.seek(Goal::Earlier, &mut stand).unwrap();
        }
        let Stand::At { mut at, .. } = stand else { panic!("{stand:?}") };
        let row = at.row;
        assert_eq!(at.follow(&shown.screen(), &shown.program).unwrap().row, row);
        // The agent writes on, and everything moves up.
        shown.lines.extend(["  answer 3.2".into(), "  answer 3.3".into()]);
        shown.by(2);
        assert_eq!(at.follow(&shown.screen(), &shown.program).unwrap().row, row - 2);
        shown.at = 0;
        assert_eq!(at.follow(&shown.screen(), &shown.program), None, "it is out of sight");
    });
}

#[test]
fn a_header_leads_there_at_once() {
    let lines = talk(&[("one", 30), ("two", 5000)]);
    let mut with = Shown::new(lines.clone(), Some(2), true);
    with.seek(Goal::Earlier, &mut Stand::default()).unwrap();
    assert!(with.moves <= 3, "{} moves", with.moves);
    let mut without = Shown::new(lines, Some(2), false);
    without.seek(Goal::Earlier, &mut Stand::default()).unwrap();
    assert!(without.moves > 500);
}

#[test]
fn a_later_prompt_that_is_known_is_reached_from_the_end() {
    let lines = talk(&[("one", 2000), ("yes", 3000), ("yes", 9), ("four", 4000)]);
    let mut shown = Shown::new(lines, Some(2), true);
    let mut at = Stand::default();
    for _ in 0..4 {
        shown.seek(Goal::Earlier, &mut at).unwrap();
    }
    assert_eq!(shown.at, 0);
    for line in [2001, 5002, 5012] {
        shown.moves = 0;
        shown.seek(Goal::Later, &mut at).unwrap();
        assert_eq!(shown.at + usize::from(row_of(&at)), line);
        assert!(shown.moves < 16, "{} moves", shown.moves);
    }
    // One that was sent since is not taken for it.
    let said = |text: &str| Goal::Said { text: text.into(), later: 1, heading: None };
    shown.seek(said("yes"), &mut at).unwrap();
    shown.lines.extend(talk(&[("five", 30)]));
    shown.seek(Goal::Later, &mut at).unwrap();
    assert_eq!(shown.at + usize::from(row_of(&at)), 5002);
}

#[test]
fn a_slow_program_is_not_taken_to_be_there_too_early() {
    for after in 0..40 {
        let lines = talk(&[("one", 2000 + 7 * after), ("two", after), ("three", 900)]);
        let mut shown = Shown::new(lines, Some(2), true);
        shown.slow = true;
        shown.at = 5;
        let found = shown.seek(Goal::Later, &mut Stand::default());
        assert_eq!(found.unwrap(), "> two", "{after}");
    }
}

#[test]
fn a_long_answer_takes_few_strides_and_none_passes_a_prompt() {
    for after in 0..40 {
        let lines = talk(&[("one", 30), ("two", 2000 + 7 * after), ("three", after), ("four", 90)]);
        for click in [false, true] {
            let mut shown = Shown::new(lines.clone(), Some(2), true);
            shown.program.click = click;
            let mut at = Stand::default();
            for wanted in ["> four", "> three", "> two"] {
                assert_eq!(shown.seek(Goal::Earlier, &mut at).unwrap(), wanted);
            }
            shown.moves = 0;
            for wanted in ["> three", "> four"] {
                assert_eq!(shown.seek(Goal::Later, &mut at).unwrap(), wanted, "{after}");
            }
            assert_eq!(shown.seek(Goal::Later, &mut at), Err(Step::End));
            assert!(shown.moves < 90, "{after}: {} moves for some 270 pages", shown.moves);
        }
    }
}

#[test]
fn without_prompts_there_is_nothing_to_show() {
    each_way(&talk(&[]), |shown| {
        assert_eq!(shown.seek(Goal::Earlier, &mut Stand::default()), Err(Step::NotFound(None)));
        assert_eq!(shown.seek(Goal::Later, &mut Stand::default()), Err(Step::End));
    });
}

#[test]
fn a_stop_goes_to_the_end_of_a_program_that_still_moves() {
    each_way(&talk(&[("one", 30), ("two", 30)]), |shown| {
        shown.at = 3;
        let mut seek = Seek::new(Goal::End, Stand::Anywhere);
        let mut ends = 0;
        loop {
            match seek.next(&shown.screen(), &shown.program) {
                Step::Move(Move::End) => ends += 1,
                Step::End => break,
                step => panic!("{step:?}"),
            }
            shown.at = shown.last();
            if ends == 1 && shown.program.header {
                // A page that it was sent before.
                shown.by(-5);
            }
        }
        assert_eq!(shown.at, shown.last());
        assert!(ends <= 3, "{ends}");
    });
}
