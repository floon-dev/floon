//! Going to a prompt: looks at the screen, says how to move on, and looks
//! again, until the prompt is at the top. It only decides: the session does
//! the moving, in its history or by nudging a program that scrolls by
//! itself.

use crate::{Goal, Nudge, PromptRows, Prompts, Screen, prompts::Words};

/// The most moves until a seek gives up: far more than the longest sessions
/// take, so that a program that behaves oddly does not scroll for ever.
const MOVES: usize = 4000;

/// The most moves to bring a prompt found to the top.
const AIMS: usize = 12;

/// How many moves in a row may do nothing while the prompt is out of sight:
/// Claude Code ignores the wheel once after a click.
const IDLE: usize = 2;

/// The rows below the top in which a prompt still counts as shown there,
/// where the program scrolls by several rows at once.
const CLOSE: u16 = 2;

/// How to move on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Move {
    /// As many screens or halves of one, up or down, each no further than
    /// what shows.
    Pages { up: bool, count: u16 },
    /// By as many rows; negative scrolls up.
    Rows(isize),
    /// By as many turns of the wheel, where the program scrolls by itself:
    /// how far each goes is the program's to say.
    Wheel { up: bool, turns: u16 },
    /// To the end.
    End,
    /// As the program does it.
    Leap(Nudge),
}

impl Move {
    fn page(up: bool) -> Self {
        Self::Pages { up, count: 1 }
    }
}

/// What comes next.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Move(Move),
    /// The prompt shows.
    Shown(Place),
    /// Nothing follows the last prompt: the end shows.
    End,
    /// There is no such prompt; the one shown in its place, if any.
    NotFound(Option<Place>),
}

/// A prompt that showed, and the row it was in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    words: Words,
    row: u16,
    /// What is above and below it, as far as it showed: users say `yes`
    /// more than once.
    before: Option<String>,
    after: Option<String>,
    /// Nothing was found before it.
    first: bool,
    /// It is not a prompt, but a heading in the answer to one.
    is_heading: bool,
}

/// Where the last seek led, until the user does something else.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) enum Stand {
    #[default]
    Anywhere,
    At {
        at: Place,
        later: Later,
    },
    /// At the end, past the last prompt.
    End,
}

/// The prompts after one, the last one first; `None` where it is not known
/// how many there are.
type Later = Option<Vec<Words>>;

/// The most prompts gone back over from the end to get to a later one:
/// further away, the way down is shorter.
const FROM_THE_END: usize = 6;

/// How often a program is sent to its end: one that still goes through the
/// pages it was sent before moves away from there again.
const ENDS: usize = 5;

/// How far from a prompt what is above and below it is looked for: programs
/// leave some rows empty.
const NEAR: u16 = 4;

/// What shows of the program, as the program reads it.
#[derive(Clone, Copy)]
struct View<'a> {
    screen: &'a Screen,
    program: &'a dyn Prompts,
    /// Rows that read like this are looked for in place of prompts.
    heading: Option<&'a Words>,
    /// The first row below what scrolls, and the first column right of it.
    bottom: u16,
    right: u16,
}

impl<'a> View<'a> {
    fn new(screen: &'a Screen, program: &'a dyn Prompts, heading: Option<&'a Words>) -> Self {
        let (bottom, right) = (program.bottom(screen), program.right(screen));
        Self { screen, program, heading, bottom, right }
    }

    /// The prompts whose beginning shows, or what is looked for in their
    /// place.
    fn prompts(&self) -> impl DoubleEndedIterator<Item = PromptRows> + use<'a> {
        let (bottom, heading) = (self.bottom, self.heading);
        let headings = heading.map(|heading| self.headings(heading)).unwrap_or_default();
        let prompts = self.screen.info().prompts.iter().copied();
        let prompts =
            prompts.filter(move |prompt| heading.is_none() && !prompt.cut && prompt.row < bottom);
        prompts.chain(headings)
    }

    /// The rows below the header that read like `heading`.
    fn headings(&self, heading: &Words) -> Vec<PromptRows> {
        let reads = |row: &u16| self.text(*row).is_some_and(|text| heading.begin_with(&text));
        let rows = (self.top()..self.bottom).filter(reads);
        rows.map(|row| PromptRows { row, rows: 1, cut: false }).collect()
    }

    /// The text of a row, if there is some.
    fn text(&self, row: u16) -> Option<String> {
        let last = self.right.saturating_sub(1);
        let text = self.screen.text_between((0, row), (last, row));
        Some(text.trim().to_owned()).filter(|text| !text.is_empty())
    }

    fn place(&self, prompt: PromptRows) -> Place {
        // A header may cover the first row of a program that scrolls by
        // itself.
        let first = u16::from(by_itself(self.screen)).max(prompt.row.saturating_sub(NEAR));
        let next = (prompt.row + prompt.rows).min(self.bottom);
        let shown: Vec<_> = (prompt.row..next).filter_map(|row| self.text(row)).collect();
        let shown = || Words::shown(&shown.join("\n"), next == self.bottom);
        Place {
            words: self.heading.cloned().unwrap_or_else(shown),
            row: prompt.row,
            before: (first..prompt.row).rev().find_map(|row| self.text(row)),
            after: (next..self.bottom.min(next + NEAR)).find_map(|row| self.text(row)),
            first: false,
            is_heading: self.heading.is_some(),
        }
    }

    /// What the header says: the prompt above what shows.
    fn header(&self) -> Option<String> {
        let row = self.program.header(self.screen).filter(|_| by_itself(self.screen))?;
        self.text(row)
    }

    /// Whether what shows is the end, as far as it tells.
    fn is_end(&self) -> bool {
        by_itself(self.screen) && self.program.more(self.screen, false) == Some(false)
    }

    /// How to get back to the prompt `at`, which went out of sight right
    /// above: by the header, if that repeats this one.
    fn back(&self, at: &Place) -> Move {
        let repeats = |nudge: &Nudge| match nudge {
            Nudge::Click(row) => {
                self.text(*row).is_some_and(|text| at.words.same(&Words::shown(&text, true)))
            }
            Nudge::Key(_) | Nudge::Wheel { .. } => false,
        };
        let leap = self.program.leap(self.screen).filter(|_| by_itself(self.screen));
        leap.filter(repeats).map_or(Move::Wheel { up: true, turns: 1 }, Move::Leap)
    }

    /// The first row that no header covers. One of a program that scrolls by
    /// itself makes way for a prompt alone, which it would repeat.
    fn top(&self) -> u16 {
        self.program.top().max(u16::from(self.heading.is_some() && by_itself(self.screen)))
    }

    /// The row a prompt is brought to, and whether that can be done to the
    /// row.
    fn goal(&self) -> (u16, bool) {
        if by_itself(self.screen) {
            (self.top(), self.program.line(false).is_some())
        } else {
            (0, true)
        }
    }
}

impl Place {
    /// Whether `other` is the same prompt, seen another time. What is above
    /// it tells more than what is below, where the agent may still write.
    fn is(&self, other: &Self) -> bool {
        self.words.same(&other.words)
            && match (&self.before, &other.before, &self.after, &other.after) {
                (Some(before), Some(other), ..) => before == other,
                (.., Some(after), Some(other)) => after == other,
                _ => true,
            }
    }

    /// Where it is on `screen`, which moved down since, or not at all; of
    /// several that say the same, the nearest.
    fn further_down(&self, view: &View<'_>) -> Option<Self> {
        self.among(view, view.prompts().filter(|prompt| prompt.row >= self.row))
    }

    /// The same where the screen moved up.
    fn further_up(&self, view: &View<'_>) -> Option<Self> {
        self.among(view, view.prompts().rev().filter(|prompt| prompt.row <= self.row))
    }

    /// Follows it on `screen`, where the agent may have written since;
    /// returns its rows, if it shows.
    pub(crate) fn follow(&mut self, screen: &Screen, program: &dyn Prompts) -> Option<PromptRows> {
        let words = self.words.clone();
        let view = View::new(screen, program, self.is_heading.then_some(&words));
        let same = view.prompts().filter(|prompt| self.is(&view.place(*prompt)));
        let rows = same.min_by_key(|prompt| prompt.row.abs_diff(self.row))?;
        self.row = rows.row;
        Some(rows)
    }

    fn among(
        &self,
        view: &View<'_>,
        mut prompts: impl Iterator<Item = PromptRows>,
    ) -> Option<Self> {
        let found = prompts.find_map(|prompt| Some(view.place(prompt)).filter(|at| self.is(at)))?;
        // What is known best: at an edge, only some of it shows.
        Some(Self {
            words: if found.words.is_cut() { self.words.clone() } else { found.words },
            row: found.row,
            before: found.before.or_else(|| self.before.clone()),
            after: found.after.or_else(|| self.after.clone()),
            first: self.first,
            is_heading: self.is_heading,
        })
    }
}

/// A prompt being sought.
#[derive(Debug)]
pub(crate) struct Seek {
    goal: Goal,
    /// The prompt passed last: the next one is on its other side.
    passed: Option<Place>,
    /// The same one, once it is out of sight.
    lost: Option<Place>,
    /// Those passed since the end, or known to be after where it starts.
    later: Later,
    /// A later prompt that is known, sought from the end.
    known: Option<Known>,
    /// The prompt is found: now a heading in the answer to it is sought.
    below: Option<Below>,
    phase: Phase,
    /// It turned back at the beginning, to the first prompt.
    turned: bool,
    /// What showed when the last move was made.
    before: Option<Shape>,
    moves: usize,
    strides: Strides,
}

/// Going through a long answer, faster and faster as long as the header says
/// that it is the same one: programs take many pages as fast as one.
#[derive(Debug)]
struct Strides {
    /// The header: whose answer it is.
    of: Option<String>,
    /// The pages of the next stride, and the most of one.
    next: u16,
    most: u16,
    /// Those of the last one, if a prompt may have been passed unseen.
    unseen: u16,
    /// There was no header after it: a page before, there may be.
    probed: bool,
    /// Those of the last one, if it seemed to pass none.
    last: u16,
    /// Many pages were taken at once since it was last seen not to move.
    many: bool,
    /// It passed one, and is on its way back; how many more times it tries.
    back: Option<u8>,
}

impl Strides {
    /// The most pages at once.
    const MOST: u16 = 64;

    /// A program that is slow may still have been on its way when it seemed
    /// to be there: then it takes more than one time back.
    const BACK: u8 = 4;

    fn new() -> Self {
        Self {
            of: None,
            next: 1,
            most: Self::MOST,
            unseen: 0,
            probed: false,
            last: 0,
            many: false,
            back: None,
        }
    }

    /// Whether a program that does not move has nowhere to go. After many
    /// pages, the last of them may have made up for the next move.
    fn are_over(&mut self) -> bool {
        !std::mem::take(&mut self.many) && self.back.is_none()
    }

    /// Back over the `count` pages of the last one, which went `up`.
    fn go_back(&mut self, count: u16, up: bool) -> Move {
        self.back = Some(Self::BACK);
        self.next = 1;
        self.most = (self.most / 2).max(1);
        self.unseen = count;
        self.many = true;
        Move::Pages { up: !up, count }
    }
}

/// A prompt known to have so many after it, at least: some may have come
/// since.
#[derive(Debug)]
struct Known {
    words: Words,
    after: usize,
}

/// A heading sought below a prompt.
#[derive(Debug)]
struct Below {
    prompt: Place,
    heading: Words,
}

#[derive(Debug)]
enum Phase {
    /// At the start: nothing moved yet.
    Start,
    Looking,
    /// The program was asked to go there by itself.
    Leaping,
    /// This one shows, and moves to the top.
    Aiming(Aim),
}

/// Bringing a prompt to the top.
#[derive(Debug)]
struct Aim {
    at: Place,
    tries: usize,
    /// Moves in a row that moved nothing, while it is out of sight.
    idle: usize,
    /// A move went past it.
    missed: bool,
    /// How many rows a turn of the wheel moved it, and the turns made last.
    rows_per_turn: u16,
    turns: u16,
}

impl Aim {
    fn at(at: Place) -> Self {
        Self { at, tries: 0, idle: 0, missed: false, rows_per_turn: ROWS_PER_TURN, turns: 0 }
    }
}

/// Rows a turn of the wheel moves at first, as most programs do at most.
const ROWS_PER_TURN: u16 = 3;

/// What tells whether a screen moved: its upper part, as programs animate
/// what is below, and where the history is.
#[derive(Debug, PartialEq, Eq)]
struct Shape {
    upper: String,
    /// A header reads like the prompt it repeats.
    prompts: Vec<PromptRows>,
    offset: u64,
}

impl Shape {
    fn of(screen: &Screen) -> Self {
        let upper = screen.text_between((0, 0), (u16::MAX, screen.size().rows / 2));
        let info = screen.info();
        Self { upper, prompts: info.prompts.clone(), offset: info.scroll.offset }
    }
}

impl Seek {
    /// Seeks `goal`, from where the last seek led.
    pub(crate) fn new(goal: Goal, from: Stand) -> Self {
        let (passed, later) = match from {
            Stand::At { at, later } => (Some(at), later),
            Stand::End => (None, Some(Vec::new())),
            Stand::Anywhere => (None, None),
        };
        Self {
            goal,
            passed,
            lost: None,
            later,
            known: None,
            below: None,
            phase: Phase::Start,
            turned: false,
            before: None,
            moves: 0,
            strides: Strides::new(),
        }
    }

    /// What to do now that `screen` shows, where the last move led.
    pub(crate) fn next(&mut self, screen: &Screen, program: &dyn Prompts) -> Step {
        let moved = self.moved(screen);
        let heading = self.below.as_ref().map(|below| below.heading.clone());
        let step = self.decide(&View::new(screen, program, heading.as_ref()), moved);
        if let Step::Move(_) = step {
            self.before = Some(Shape::of(screen));
            self.moves += 1;
            if self.moves > MOVES {
                return Step::NotFound(None);
            }
        }
        step
    }

    /// Whether `screen` is another than the last move was made on.
    pub(crate) fn moved(&self, screen: &Screen) -> bool {
        self.before.as_ref().is_none_or(|before| *before != Shape::of(screen))
    }

    /// Whether it starts from the end, wherever the user was.
    fn starts_at_the_end(&self) -> bool {
        matches!(self.goal, Goal::Said { .. })
    }

    fn up(&self) -> bool {
        (self.known.is_some() || !matches!(self.goal, Goal::Later)) && self.below.is_none()
    }

    /// Where it led, once `at` shows.
    pub(crate) fn stand(&mut self, at: Place) -> Stand {
        let mut later = self.later.take();
        // On the way down, or back to where it came from, that one is passed.
        if matches!(self.goal, Goal::Later) && self.known.is_none() {
            later = later.filter(|later| !later.is_empty());
            later.as_mut().and_then(Vec::pop);
        }
        Stand::At { at, later }
    }

    /// Goes on past `at`.
    fn pass(&mut self, at: Place) {
        if let Some(later) = &mut self.later {
            later.push(at.words.clone());
        }
        self.passed = Some(at);
    }

    /// From the end, whose prompts are the last there are.
    fn start_at_the_end(&mut self, view: &View<'_>) -> Step {
        self.passed = None;
        self.later = Some(Vec::new());
        if view.is_end() { self.look(view) } else { Step::Move(Move::End) }
    }

    /// The way to the next prompt from the end, if it is known and that is
    /// the shorter one.
    fn known_from_the_end(&mut self, view: &View<'_>) -> Option<Step> {
        let later = self.later.as_ref().filter(|_| matches!(self.goal, Goal::Later))?;
        let Some(next) = later.last() else { return Some(Step::End) };
        let near = by_itself(view.screen) && later.len() <= view.program.leaps().min(FROM_THE_END);
        self.known = near.then(|| Known { words: next.clone(), after: later.len() - 1 });
        near.then(|| self.start_at_the_end(view))
    }

    fn decide(&mut self, view: &View<'_>, moved: bool) -> Step {
        let top = view.program.top() + CLOSE;
        match std::mem::replace(&mut self.phase, Phase::Looking) {
            _ if matches!(self.goal, Goal::End) => {
                let there = view.is_end() || (self.moves > 0 && !moved) || self.moves > ENDS;
                if there { Step::End } else { Step::Move(Move::End) }
            }
            Phase::Start if self.starts_at_the_end() => self.start_at_the_end(view),
            Phase::Start if let Some(step) = self.known_from_the_end(view) => step,
            Phase::Start => {
                if self.passed.is_none() && view.is_end() {
                    self.later = Some(Vec::new());
                }
                let from = self.passed.take();
                let was_at = from.is_some();
                let shown = from.and_then(|at| at.further_up(view).or(at.further_down(view)));
                if let Some(at) = shown.as_ref().filter(|at| at.first && self.up()) {
                    return Step::NotFound(Some(at.clone()));
                }
                // Or one at the top already: showing it again changes nothing.
                let mut prompts = view.prompts();
                let at_top = if self.up() { prompts.next_back() } else { prompts.next() };
                let at_top = at_top.filter(|prompt| prompt.row <= top);
                if was_at && shown.is_none() {
                    self.later = None;
                }
                match shown.or_else(|| at_top.map(|at| view.place(at))) {
                    Some(at) if self.up() => self.pass(at),
                    at => self.passed = at,
                }
                self.look(view)
            }
            Phase::Leaping => {
                let lost = self.lost.take().filter(|_| moved);
                self.passed = lost.and_then(|at| at.among(view, view.prompts()));
                match view.prompts().next().filter(|prompt| prompt.row <= top) {
                    // Those below it may be ones that a header leaves out.
                    Some(_) if moved => self.look(view),
                    // It may stand right at the edge.
                    None if moved
                        && view.screen.info().prompts.first().is_some_and(|at| at.cut) =>
                    {
                        Step::Move(Move::Rows(-1))
                    }
                    _ => Step::Move(Move::page(true)),
                }
            }
            Phase::Looking if !moved && self.moves > 1 && self.strides.are_over() => {
                self.at_edge(view)
            }
            Phase::Looking if let Some(back) = self.passed_unseen(view) => Step::Move(back),
            Phase::Looking if let Some(below) = self.below.take() => self.look_below(view, below),
            Phase::Looking => {
                // The prompt passed last moved along, maybe off the screen.
                if let Some(at) = self.passed.take() {
                    self.passed =
                        if self.up() { at.further_down(view) } else { at.further_up(view) };
                    self.lost = Some(at);
                }
                self.look(view)
            }
            Phase::Aiming(aim) => self.aim(view, aim, moved),
        }
    }

    /// Looks for the next prompt on `screen`, past the one passed last.
    fn look(&mut self, view: &View<'_>) -> Step {
        let passed = self.passed.as_ref().map(|at| at.row);
        let mut prompts = view.prompts();
        let next = if self.up() {
            prompts.rfind(|prompt| passed.is_none_or(|row| prompt.row < row))
        } else {
            prompts.find(|prompt| passed.is_none_or(|row| prompt.row > row))
        };
        if let Some(prompt) = next {
            return self.weigh(view, prompt);
        }
        if !self.up() && view.is_end() {
            return self.at_edge(view);
        }
        // While the prompt passed last shows, another may be close above, which
        // a header leaves out: such as a command of the program. No one seeks
        // that by what it says.
        let by_words = matches!(self.goal, Goal::Said { .. }) || self.known.is_some();
        let far =
            |nudge: &Nudge| passed.is_none() || (by_words && matches!(nudge, Nudge::Click(_)));
        let leap = view.program.leap(view.screen).filter(far);
        if let Some(nudge) = leap.filter(|_| self.up() && by_itself(view.screen)) {
            self.phase = Phase::Leaping;
            self.lost = self.passed.take().or(self.lost.take());
            return Step::Move(Move::Leap(nudge));
        }
        Step::Move(self.stride(view))
    }

    /// It cannot go on.
    fn at_edge(&mut self, view: &View<'_>) -> Step {
        match self.goal {
            Goal::Later if self.turned || self.known.is_some() => Step::NotFound(None),
            Goal::Later | Goal::End => Step::End,
            Goal::Said { .. } => Step::NotFound(None),
            Goal::Earlier => self.turn(view),
        }
    }

    /// On through an answer in which nothing was found yet.
    fn stride(&mut self, view: &View<'_>) -> Move {
        let strides = &mut self.strides;
        let of = view.header();
        let same = of.is_some() && of == strides.of;
        let count = if same { strides.next.min(strides.most) } else { 1 };
        strides.next = if same { count * 2 } else { 1 };
        strides.unseen = if count > 1 { count } else { 0 };
        strides.many |= count > 1;
        strides.of = of;
        Move::Pages { up: self.up(), count }
    }

    /// How to get back after a stride that passed a prompt: the header then
    /// repeats another. At an edge there may be none, but a page before it.
    fn passed_unseen(&mut self, view: &View<'_>) -> Option<Move> {
        let up = self.up();
        let strides = &mut self.strides;
        let unseen = std::mem::take(&mut strides.unseen);
        let probed = std::mem::take(&mut strides.probed);
        let header = view.header();
        if unseen == 0 || (header.is_some() && header == strides.of) {
            strides.back = None;
            strides.last = unseen;
            return None;
        }
        strides.last = 0;
        if let Some(tries) = strides.back {
            // Back at the prompt itself, there is no header.
            let of = strides.of.as_deref().map(|of| Words::shown(of, true));
            let shown = view.prompts().next().map(|prompt| view.place(prompt).words);
            if tries == 0 || matches!((of, shown), (Some(of), Some(shown)) if of.same(&shown)) {
                strides.back = None;
                return None;
            }
            let again = strides.go_back(unseen, up);
            strides.back = Some(tries - 1);
            return Some(again);
        }
        if header.is_none() && !probed {
            strides.next = 1;
            strides.probed = true;
            strides.unseen = unseen;
            return Some(Move::page(!up));
        }
        Some(strides.go_back(unseen, up))
    }

    /// Looks for the heading, down to the next prompt.
    fn look_below(&mut self, view: &View<'_>, below: Below) -> Step {
        let sent = View { heading: None, ..*view };
        let prompt = below.prompt.among(&sent, sent.prompts());
        let from = prompt.map_or(0, |at| at.row + 1);
        let next = sent.prompts().map(|prompt| prompt.row).find(|row| *row >= from);
        let answer = from..next.unwrap_or(view.bottom);
        let view = View { heading: Some(&below.heading), ..*view };
        let found = view.prompts().find(|heading| answer.contains(&heading.row));
        let step = match (found, next) {
            (Some(heading), _) => self.aim(&view, Aim::at(view.place(heading)), true),
            (None, Some(_)) => Step::NotFound(None),
            (None, None) => Step::Move(Move::page(false)),
        };
        self.below = Some(below);
        step
    }

    /// Nothing is before the first prompt: shows that one again.
    fn turn(&mut self, view: &View<'_>) -> Step {
        self.goal = Goal::Later;
        self.turned = true;
        self.passed = None;
        self.look(view)
    }

    /// The prompt `at` shows.
    fn shown(&self, at: Place) -> Step {
        if self.turned {
            Step::NotFound(Some(Place { first: true, ..at }))
        } else {
            Step::Shown(at)
        }
    }

    /// Takes `prompt` if it is the one sought, else passes it.
    fn weigh(&mut self, view: &View<'_>, prompt: PromptRows) -> Step {
        let at = view.place(prompt);
        if let Some(known) = &mut self.known
            && (known.after > 0 || !known.words.same(&at.words))
        {
            known.after = known.after.saturating_sub(1);
            self.pass(at);
            return self.look(view);
        }
        if let Goal::Said { text, later, heading } = &mut self.goal {
            let said = at.words.same(&Words::of(text));
            if !said || *later > 0 {
                *later -= usize::from(said);
                self.pass(at);
                return self.look(view);
            }
            if let Some(heading) = heading.take() {
                return self.look_below(view, Below { prompt: at, heading: Words::of(&heading) });
            }
        }
        self.aim(view, Aim::at(at), true)
    }

    /// Brings the prompt aimed at to the top; or as far as it goes, where
    /// too little follows it.
    fn aim(&mut self, view: &View<'_>, mut aim: Aim, moved: bool) -> Step {
        let was = aim.at.row;
        let Some(at) = aim.at.further_up(view).or(aim.at.further_down(view)) else {
            let late = std::mem::take(&mut self.strides.last);
            if late > 0 {
                // It was still on its way when the prompt showed.
                self.phase = Phase::Looking;
                return Step::Move(self.strides.go_back(late, self.up()));
            }
            // A turn went further than thought: the prompt is right above.
            aim.idle = if moved { 0 } else { aim.idle + 1 };
            if aim.tries >= AIMS || aim.idle > IDLE {
                return self.shown(aim.at);
            }
            aim.tries += 1;
            aim.rows_per_turn = u16::MAX;
            aim.missed = true;
            let back = view.back(&aim.at);
            self.phase = Phase::Aiming(aim);
            return Step::Move(back);
        };
        aim.at = at;
        let row = aim.at.row;
        let (top, exact) = view.goal();
        let close = match (exact, aim.missed) {
            (true, _) => top,
            (false, false) => top + CLOSE,
            // Better a bit too low than to and fro.
            (false, true) => top + 2 * CLOSE,
        };
        if row <= close || aim.tries >= AIMS || (aim.tries > 0 && !moved) {
            return self.shown(aim.at);
        }
        if aim.turns > 0 && row < was {
            aim.rows_per_turn = aim.rows_per_turn.min((was - row).div_ceil(aim.turns));
        }
        aim.tries += 1;
        let down = row - top;
        aim.turns = if exact { 0 } else { (down / aim.rows_per_turn).max(1) };
        let turns = aim.turns;
        self.phase = Phase::Aiming(aim);
        Step::Move(if exact {
            Move::Rows(isize::try_from(down).unwrap_or(0))
        } else {
            Move::Wheel { up: false, turns }
        })
    }
}

/// Whether the program scrolls what it shows by itself.
pub(crate) fn by_itself(screen: &Screen) -> bool {
    screen.info().alternate_screen
}

#[cfg(test)]
mod tests;
