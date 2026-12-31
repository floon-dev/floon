//! What a plugin shows, in a sidebar or in a tab of its own: the
//! blocks it is made of, laid out below each other for the width there is.
//!
//! ```text
//! OPEN
//! ✓ Faster start                      #12
//! ✗ Fix the login                     #14
//!   checks failed
//!
//!  Show more   Refresh
//! ```
//!
//! Rows of a list may be a tree, each below what it is part of, with what
//! was printed below it:
//!
//! ```text
//! ▾ ✗ Faster start              3m
//!   ▾ ✗ Tests
//!       ✗ cargo test
//!       ▎ assertion failed
//!   ▸ ✓ Lint
//! ```
//!
//! How much a row is stands at its end:
//!
//! ```text
//! ▸ Shorter checkout
//!   4 min · 6 files          $0.60
//! ```
//!
//! What narrows it down is in [`plugin_filters`], a part that opens and closes
//! in [`plugin_section`], a row that does so as a card in [`plugin_card`].
//!
//! Rows and buttons are what the user can choose: with a click, or with the
//! arrows and Enter; Right and Left open and close a row. What else a row can
//! do is its menu: a right click, or Space. Where there is a field to search
//! in, other keys type into it, and `/` goes there. A text the user writes
//! has all keys, but for those named at the bottom: see [`plugin_text`] and
//! [`plugin_keys`].
//!
//! [`plugin_text`]: super::plugin_text

use std::{borrow::Cow, ops::Range, sync::Arc};

use crossterm::event::{KeyCode, KeyEvent};
use model::ProjectColor;
use protocol::{
    PluginAction, PluginBlock, PluginColumn, PluginContent, PluginEditor, PluginIcon, PluginId,
    PluginKeyChoice, PluginPoint, PluginRow, PluginSearch, PluginTone,
};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Color, Modifier, Style},
};
use unicode_width::UnicodeWidthChar;

use super::{
    Align, Button, ICON_BUTTON, Row, ViewContext,
    draw::fill_row,
    fill_rounded, letter_tile, lift_text, list_scrollbar,
    plugin_card::{self, Card},
    plugin_chart,
    plugin_filters::{self, Place, Search, Typed},
    plugin_keys::{self, Does, ViewKeys},
    plugin_section,
    plugin_text::{TextChange, Told, ViewText},
    put,
    sheet::tab_sheet,
    text_width, truncate, wrap,
};
use crate::{
    hit::{Hit, HitMap, PluginHit, PluginSpot},
    theme::symbols,
    widgets::{EditorOutcome, ListScroll, ProseEditor},
};

/// Columns before a line's text: a gap where a running action shows, the
/// sign of a row and another gap.
const SIGN: u16 = 1;
const TEXT: u16 = 3;
/// Columns a row stands further in for each level of a tree, and those of
/// the arrow before it.
const LEVEL: u16 = 2;
/// Where what was printed below a row starts, however deep the row stands:
/// it needs the width.
const OUTPUT: u16 = SIGN + LEVEL;
/// The most lines one line of it takes: a long paragraph has room.
const MOST_BROKEN: usize = 20;
/// Widest a detail is that always stays beside its title, such as a time.
const SHORT_DETAIL: u16 = 8;
/// Between the parts of a detail.
const PART: &str = " · ";
/// Columns between a table's columns, and the fewest one shrinks to.
const GAP: u16 = 2;
const MIN_COLUMN: u16 = 6;
/// The same of a table's first column.
const MIN_FIRST_COLUMN: u16 = 24;
/// Columns the bar of something under way gets at least beside its title.
const MIN_BAR: u16 = 12;
/// Widest a tab's content gets: further apart, a row's ends no longer read
/// as one.
const MAX_PAGE: u16 = 120;

/// Something the user can choose.
#[derive(Debug, Clone, PartialEq)]
struct Stop {
    /// Its lines, among all.
    lines: Range<usize>,
    /// What it is called, to find it again once the content changed.
    title: String,
    action: Option<String>,
    /// What else it does: its menu.
    more: Vec<PluginAction>,
    /// How deep it stands in a tree, and whether what is in it shows.
    level: u8,
    expanded: Option<bool>,
    /// What shows and hides it, where that is not its action.
    fold: Option<String>,
    /// Its title has no room for all of it.
    cut: bool,
    /// It is a card: that alone says that it is chosen.
    card: bool,
    /// It opens as a card.
    opens: bool,
}

/// A line of the content, by what it shows. Blocks, rows and stops are by
/// their index.
#[derive(Debug, Clone, PartialEq)]
enum Line {
    Blank,
    /// A heading from the column `x` on, with its stop if it can be chosen.
    Heading {
        block: usize,
        stop: Option<usize>,
        x: u16,
    },
    /// The end of what an open heading names.
    End,
    Text {
        text: String,
        tone: PluginTone,
    },
    /// A row of a list, from the column `x` on; `stacked`, its detail has
    /// the next line.
    Row {
        block: usize,
        row: usize,
        stop: usize,
        x: u16,
        stacked: bool,
    },
    Detail {
        block: usize,
        row: usize,
        stop: usize,
        x: u16,
    },
    /// A line of the text of the card of `stop`, or of a row in it that only
    /// tells something, from the column `x` on.
    Said {
        text: String,
        tone: PluginTone,
        stop: usize,
        x: u16,
        first: bool,
    },
    /// Shows all of a card's text, so many lines, or less of it again.
    Whole {
        stop: usize,
        x: u16,
        lines: Option<usize>,
    },
    /// A line of what was printed below a row.
    Output {
        text: String,
        tone: PluginTone,
        /// Whether it is of the first line printed.
        first: bool,
    },
    Columns {
        block: usize,
    },
    Cells {
        block: usize,
        row: usize,
        stop: usize,
    },
    Search {
        block: usize,
        stop: usize,
    },
    /// What there is to choose from in a block, each with its stop.
    Choices {
        block: usize,
        places: Vec<(usize, Place)>,
    },
    /// Buttons, each with its stop and where it starts.
    Buttons(Vec<(usize, u16)>),
    /// The title over a bar that has no room beside it.
    Title {
        block: usize,
    },
    Bar {
        block: usize,
        titled: bool,
    },
    /// Figures beside each other, and which of their lines.
    Figures {
        block: usize,
        figures: Range<usize>,
        line: u8,
    },
    Chart {
        block: usize,
        part: ChartPart,
    },
}

/// A line of a chart.
#[derive(Debug, Clone, PartialEq)]
enum ChartPart {
    /// The names of these series.
    Legend(Range<usize>),
    /// How much its highest column is, above it.
    Highest,
    /// A line of its columns, from the top.
    Columns(u16),
    Titles,
    /// A point as a bar.
    Bar(usize),
}

/// What a key asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginOutcome {
    None,
    /// To do this, as the plugin named it.
    Act(String),
    /// To do this as well, for the user went on: nothing they wait for.
    Close(String),
    /// To open the menu of this stop.
    Menu(usize),
    /// To ask the plugin for what the field says now.
    Search,
    /// To tell the plugin what the user wrote.
    Wrote,
    /// To copy this.
    Copy(String),
    /// What this line at the bottom does.
    Key(usize),
    /// Not a key for a view.
    Leave,
}

/// A plugin's view as this window shows it.
#[derive(Debug, Default)]
pub struct PluginViewer {
    /// What the plugin last said it shows.
    content: Option<Arc<PluginContent>>,
    lines: Vec<Line>,
    stops: Vec<Stop>,
    cards: Vec<Card>,
    /// What stands in a frame: the lines from its heading up to its end.
    sections: Vec<Range<usize>>,
    /// Whether some of it opens and closes: what stands at the right then
    /// lines up with what is within the frames.
    folds: bool,
    /// How many parts of their details all headings that open and close have
    /// room for: what one of them does not tell, none does.
    parts: usize,
    /// The title of the card that shows all of its text.
    whole: Option<String>,
    /// The widths of each table's columns, by its block; of a list those of its
    /// amounts, and of the room for one beside what has none.
    columns: Vec<Vec<u16>>,
    /// The width it is laid out for.
    width: Option<u16>,
    selected: Option<usize>,
    chosen_by: ChosenBy,
    pub scroll: ListScroll,
    /// What was chosen and is not done yet, by its stop.
    acting: Option<usize>,
    /// Whether something in it moves: a sign of something under way.
    moves: bool,
    search: Search,
    /// The stop of its field: the user types there while it is selected.
    field: Option<usize>,
    /// Where the field's cursor was drawn.
    pub cursor: Option<Position>,
    follow: Follow,
    /// The lines at the top that stay where they are, and how many of them
    /// did in the last frame: a low view has no room for that.
    head: usize,
    pinned: usize,
    /// What the user writes in it.
    text: Option<ViewText>,
    /// The text it showed before, while the plugin does not have all of it.
    late: Option<ViewText>,
    keys: ViewKeys,
    /// Lines of the text something is about to be done with.
    marked: Option<Range<usize>>,
    /// What waits for the plugin to have all the user wrote.
    waits: Option<Chosen>,
}

/// Something the user chose: the plugin's name for it, and the lines of
/// their text it is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chosen {
    pub action: String,
    pub text: Option<String>,
}

/// What a key at the bottom does.
#[derive(Debug, Clone, PartialEq)]
pub enum KeyDoes {
    Nothing,
    Act(Chosen),
    /// To choose from these first, each with more about it; they are below
    /// this title.
    Choose {
        title: String,
        choices: Vec<(PluginKeyChoice, Chosen)>,
        /// The lines of the text it is about, and the cursor there.
        about: Option<(Rect, Position)>,
    },
    /// The lines say nothing.
    Empty,
}

/// What selected something, and so whether that shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum ChosenBy {
    #[default]
    Keys,
    Mouse,
    /// The mouse, which closed it again: the user is done with it. Keys go on
    /// from there.
    MouseDone,
}

/// So many lines below what shows, the user is still at the end, unless they
/// scrolled there.
const NEAR_END: usize = 3;

/// Staying at the end of a list whose newest row is the last.
#[derive(Debug, Default)]
struct Follow {
    /// What its rows are of, as the plugin names it.
    of: Option<String>,
    /// Whether the user is at the end, and did not scroll away.
    on: bool,
    /// How the list ended: the title of its last row, how many lines that
    /// takes and how many rows there are.
    end: (String, usize, usize),
    /// How far it was scrolled in the last frame.
    offset: usize,
}

impl PluginViewer {
    /// Shows `content` in place of what showed; the selection stays on what
    /// is called the same.
    pub fn show(&mut self, content: Arc<PluginContent>) {
        self.moves = moves(&content);
        self.keys = ViewKeys::of(&content);
        self.show_text(text_of(&content));
        self.content = Some(content);
        let typing = self.typing();
        if let Some(search) = field_of(self.content.as_deref()) {
            self.search.show(search, typing);
        }
        self.width = None;
    }

    fn show_text(&mut self, of: Option<&PluginEditor>) {
        if let (Some(text), Some(of)) = (&mut self.text, of)
            && text.id() == of.id
        {
            text.show(of);
            return;
        }
        self.marked = None;
        let before = std::mem::replace(&mut self.text, of.map(ViewText::new));
        if let Some(mut before) = before.filter(|before| !before.is_settled()) {
            before.retry();
            self.late = Some(before);
        }
    }

    /// The next change of the text to tell the plugin, if there is one now.
    pub fn change(&mut self) -> Option<TextChange> {
        let texts = self.late.iter_mut().chain(&mut self.text);
        texts.into_iter().find_map(ViewText::change)
    }

    /// The plugin was told a change of the text `id`; what the user chose
    /// since, if that failed: they still get on, as why is said.
    pub fn told(&mut self, id: &str, told: Told) -> Option<Chosen> {
        if let Some(late) = self.late.as_mut().filter(|late| late.id() == id) {
            late.told(told);
            // Nothing more is heard of a text that does not show.
            if late.is_settled() || told != Told::Taken {
                self.late = None;
            }
        } else if let Some(text) = self.text.as_mut().filter(|text| text.id() == id) {
            text.told(told);
        }
        if told == Told::Failed { self.waits.take() } else { None }
    }

    /// What the user chose, once the plugin has all they wrote before.
    pub fn ready(&mut self) -> Option<Chosen> {
        if self.is_settled() { self.waits.take() } else { None }
    }

    fn is_settled(&self) -> bool {
        self.late.iter().chain(&self.text).all(ViewText::is_settled)
    }

    /// `chosen`, unless the plugin does not have all the user wrote yet:
    /// then it is [`PluginViewer::ready`] after that. What could not be told
    /// is to be told again.
    pub fn when_told(&mut self, chosen: Chosen) -> Option<Chosen> {
        if self.is_settled() {
            return Some(chosen);
        }
        self.late.iter_mut().chain(&mut self.text).for_each(ViewText::retry);
        self.waits = Some(chosen);
        None
    }

    /// What the line `index` at the bottom does.
    pub fn press_key(&mut self, index: usize) -> KeyDoes {
        let key = match self.keys.get(index) {
            Some(Does::Key(key)) => key.clone(),
            Some(Does::Task) => {
                if let Some(text) = &mut self.text {
                    text.editor.step_task();
                }
                return KeyDoes::Nothing;
            }
            None => return KeyDoes::Nothing,
        };
        let editor = self.text.as_ref().map(|text| &text.editor);
        let lines = editor.filter(|_| plugin_keys::is_of_lines(&key)).map(ProseEditor::chosen);
        let text = match (editor, &lines) {
            (Some(editor), Some(lines)) => match editor.lines_text(lines.clone()) {
                Some(text) => Some(text),
                None => return KeyDoes::Empty,
            },
            _ => None,
        };
        let chosen = |action: String| Chosen { action, text: text.clone() };
        if let Some(action) = key.action {
            return KeyDoes::Act(chosen(action));
        }
        let title = plugin_keys::titled(&key.title, editor);
        let of = |choice: PluginKeyChoice| (choice.clone(), chosen(choice.action));
        let choices = key.choices.into_iter().map(of).collect();
        let text = self.text.as_mut().zip(lines.as_ref());
        let about = text.map(|(text, lines)| text.editor.show_lines(lines));
        self.marked = lines;
        KeyDoes::Choose { title, choices, about }
    }

    /// Nothing is about to be done with lines of the text any more.
    pub fn unmark(&mut self) {
        self.marked = None;
    }

    /// What the lines at the bottom say, each with its key.
    #[must_use]
    pub fn key_titles(&self) -> Vec<(String, String)> {
        self.keys.titles(self.text.as_ref().map(|text| &text.editor))
    }

    /// The text the user writes, for the mouse.
    pub fn editor(&mut self) -> Option<&mut ProseEditor> {
        self.text.as_mut().map(|text| &mut text.editor)
    }

    /// Whether `key` is for it, though it is one with Ctrl or Alt.
    #[must_use]
    pub fn takes(&self, key: &KeyEvent) -> bool {
        self.text.is_some() || self.keys.pressed(key).is_some()
    }

    fn write_key(&mut self, key: KeyEvent) -> PluginOutcome {
        let Some(text) = &mut self.text else { return PluginOutcome::Leave };
        if key.code == KeyCode::Esc {
            let leave = text.leave().map(ToOwned::to_owned);
            return leave.map_or(PluginOutcome::Leave, PluginOutcome::Act);
        }
        let before = text.editor.version();
        match text.editor.key(key) {
            EditorOutcome::Copy(copied) => PluginOutcome::Copy(copied),
            _ if text.editor.version() != before => PluginOutcome::Wrote,
            _ => PluginOutcome::None,
        }
    }

    /// Whether it needs frames for its spinners.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        self.moves || self.acting.is_some()
    }

    /// The list, for the wheel and its scrollbar, with how many lines of it
    /// scroll.
    pub fn list(&mut self) -> (&mut ListScroll, usize) {
        if let Some(text) = &mut self.text {
            let total = text.editor.total();
            return (&mut text.editor.scroll, total);
        }
        let total = self.lines.len() - self.pinned.min(self.lines.len());
        (&mut self.scroll, total)
    }

    /// What was chosen, the stop selected or from its menu, is on its way.
    pub fn acts(&mut self) {
        self.acting = self.selected;
    }

    /// What was chosen is done.
    pub fn acted(&mut self) {
        self.acting = None;
    }

    /// What a click on `stop` does, or on its arrow.
    pub fn click(&mut self, stop: usize, arrow: bool) -> PluginOutcome {
        self.chosen_by = ChosenBy::Mouse;
        if arrow { self.fold(stop) } else { self.choose(stop) }
    }

    /// Whether `stop` shows as selected: not beside a text, which has the keys.
    fn is_chosen(&self, stop: usize) -> bool {
        self.text.is_none() && self.selected == Some(stop) && self.chosen_by != ChosenBy::MouseDone
    }

    /// Chooses `stop`; what it does, if it does something.
    fn choose(&mut self, stop: usize) -> PluginOutcome {
        let Some(chosen) = self.stops.get(stop) else { return PluginOutcome::None };
        self.selected = Some(stop);
        // A heading that stayed in view while what it names scrolled.
        if (self.pinned..self.pinned + self.scroll.offset).contains(&chosen.lines.start) {
            self.scroll.reveal();
        }
        if self.field == Some(stop) {
            return PluginOutcome::None;
        }
        if let Some(Line::Whole { lines, .. }) = self.lines.get(chosen.lines.start) {
            let card = self.cards.iter().find(|card| card.lines.contains(&chosen.lines.start));
            // Its beginning stays where it is.
            self.selected = card.map(|card| card.stop);
            let title = card.map(|card| self.stops[card.stop].title.clone());
            self.whole = title.filter(|_| lines.is_some());
            self.width = None;
            return PluginOutcome::None;
        }
        // A card that is open closes again.
        let does = chosen.fold.as_ref().filter(|_| chosen.card).or(chosen.action.as_ref());
        match does {
            Some(action) => PluginOutcome::Act(action.clone()),
            None if chosen.more.is_empty() => PluginOutcome::None,
            None => PluginOutcome::Menu(stop),
        }
    }

    /// Shows what is in the row of `stop`, or hides it.
    fn fold(&mut self, stop: usize) -> PluginOutcome {
        match self.stops.get(stop).and_then(|stop| stop.fold.clone()) {
            Some(fold) => {
                self.selected = Some(stop);
                PluginOutcome::Act(fold)
            }
            None => self.choose(stop),
        }
    }

    /// The menu of `stop`, which is selected.
    pub fn menu(&mut self, stop: usize) -> &[PluginAction] {
        let Some(chosen) = self.stops.get(stop) else { return &[] };
        // While another row is open, that one stays the one chosen.
        if !chosen.opens || chosen.card || self.cards.is_empty() {
            self.selected = Some(stop);
            self.chosen_by = ChosenBy::Keys;
        }
        &chosen.more
    }

    /// Whether the user types into its field.
    fn typing(&self) -> bool {
        self.field.is_some() && self.selected == self.field
    }

    /// What the plugin is to be asked for, by its name for it, if the field
    /// says something else than it was last asked for.
    pub fn ask(&mut self) -> Option<(String, String)> {
        let action = field_of(self.content.as_deref())?.action.clone();
        self.search.ask().map(|text| (action, text))
    }

    /// The plugin is done with what it was asked for.
    pub fn answered(&mut self) {
        self.search.answered();
    }

    /// Pastes into the text or the field, if there is one.
    pub fn paste(&mut self, text: &str) -> PluginOutcome {
        if let Some(editor) = self.editor() {
            editor.insert(text);
            return PluginOutcome::Wrote;
        }
        let Some(field) = self.field else { return PluginOutcome::None };
        self.select(field);
        self.search.insert(text);
        PluginOutcome::Search
    }

    /// The place of what is chosen in the menu of `stop`, if it is that of a
    /// choice.
    #[must_use]
    pub fn chosen(&self, stop: usize) -> Option<usize> {
        let Some(Line::Choices { block, places }) =
            self.lines.get(self.stops.get(stop)?.lines.start)
        else {
            return None;
        };
        let (_, place) = places.iter().find(|(at, _)| *at == stop)?;
        let Some(PluginBlock::Filters { choices, .. }) = self.block(*block) else { return None };
        Some(choices.get(place.choice)?.chosen.unwrap_or(0))
    }

    fn type_key(&mut self, key: KeyEvent) -> PluginOutcome {
        match self.search.key(key) {
            Typed::Edited => return PluginOutcome::Search,
            Typed::Taken => {}
            Typed::Left => self.selected = None,
            Typed::Below => self.step(1),
            Typed::Found => {
                let found = |stop: &Stop| {
                    matches!(
                        self.lines.get(stop.lines.start),
                        Some(Line::Row { .. } | Line::Cells { .. })
                    ) && (stop.action.is_some() || !stop.more.is_empty())
                };
                if let Some(stop) = self.stops.iter().position(found) {
                    self.select(stop);
                }
            }
        }
        PluginOutcome::None
    }

    pub fn key(&mut self, key: KeyEvent) -> PluginOutcome {
        if let Some(pressed) = self.keys.pressed(&key) {
            return PluginOutcome::Key(pressed);
        }
        if self.text.is_some() {
            return self.write_key(key);
        }
        self.chosen_by = ChosenBy::Keys;
        if self.typing() {
            return self.type_key(key);
        }
        let open = self.card_chosen();
        let outcome = self.go(key);
        // Only what is chosen is open.
        if outcome == PluginOutcome::None
            && !self.typing()
            && let Some(card) = open
            && self.card_chosen() != Some(card)
            && let Some(close) = self.stops.get(card).and_then(|stop| stop.fold.clone())
        {
            return PluginOutcome::Close(close);
        }
        outcome
    }

    /// The card that is selected, or that what is selected is in, by its stop.
    fn card_chosen(&self) -> Option<usize> {
        self.card_with(self.selected?)
    }

    /// The card `stop` is or is in, by its stop.
    fn card_with(&self, stop: usize) -> Option<usize> {
        let at = self.stops.get(stop)?.lines.start;
        self.cards.iter().find(|card| card.lines.contains(&at)).map(|card| card.stop)
    }

    fn go(&mut self, key: KeyEvent) -> PluginOutcome {
        let key = key.code;
        let page = self.scroll.page();
        match key {
            KeyCode::Char(typed) if typed != ' ' => {
                let Some(field) = self.field else { return PluginOutcome::Leave };
                self.select(field);
                if typed == '/' {
                    return PluginOutcome::None;
                }
                self.search.insert(typed.encode_utf8(&mut [0; 4]));
                return PluginOutcome::Search;
            }
            KeyCode::Down => self.step(1),
            KeyCode::Up => self.step(-1),
            KeyCode::Right | KeyCode::Left if self.on_branch() => {
                return self.unfold(key == KeyCode::Right);
            }
            KeyCode::Right => self.beside(1),
            KeyCode::Left => self.beside(-1),
            KeyCode::PageDown => self.jump(|line| line + page),
            KeyCode::PageUp => self.jump(|line| line.saturating_sub(page)),
            KeyCode::Home => self.jump(|_| 0),
            KeyCode::End => self.jump(|_| usize::MAX),
            KeyCode::Enter => {
                return self.selected.map_or(PluginOutcome::None, |stop| self.choose(stop));
            }
            KeyCode::Char(' ') => {
                let more = |stop: &usize| self.stops.get(*stop).is_some_and(|s| !s.more.is_empty());
                return self.selected.filter(more).map_or(PluginOutcome::None, PluginOutcome::Menu);
            }
            _ => return PluginOutcome::Leave,
        }
        PluginOutcome::None
    }

    /// Selects the next stop on another line, or the one before; without
    /// one, the content scrolls.
    fn step(&mut self, by: isize) {
        let line = |stop: usize| self.stops.get(stop).map(|stop| stop.lines.start);
        let next = match self.selected {
            None if by < 0 && self.follow.of.is_some() => self.stops.len().checked_sub(1),
            None => (!self.stops.is_empty()).then_some(0),
            Some(at) if by > 0 => (at + 1..self.stops.len())
                .find(|stop| line(*stop) != line(at) && !self.only_tells(*stop)),
            // The first one of the line before.
            Some(at) => (0..at)
                .rev()
                .find(|stop| line(*stop) != line(at) && !self.only_tells(*stop))
                .map(|above| {
                    (0..above)
                        .rev()
                        .take_while(|stop| line(*stop) == line(above))
                        .last()
                        .unwrap_or(above)
                }),
        };
        match next {
            Some(stop) => self.select(stop),
            None => self.scroll.by(by),
        }
    }

    /// Whether `stop` is a row in a card that does nothing: there is no reason
    /// to go there.
    fn only_tells(&self, stop: usize) -> bool {
        let Some(row) = self.stops.get(stop).filter(|row| row.action.is_none()) else {
            return false;
        };
        row.more.is_empty()
            && matches!(self.lines.get(row.lines.start), Some(Line::Row { .. }))
            && self.card_with(stop).is_some()
    }

    /// Selects the button before or after the one selected, also where that
    /// is on another line.
    fn beside(&mut self, by: isize) {
        let Some(at) = self.selected else { return };
        let next = at.saturating_add_signed(by);
        let button = |stop: usize| {
            let line = self.stops.get(stop).and_then(|stop| self.lines.get(stop.lines.start));
            matches!(line, Some(Line::Buttons(_) | Line::Choices { .. }))
        };
        if next != at && button(at) && button(next) {
            self.select(next);
        }
    }

    /// Whether the row selected is part of a tree.
    fn on_branch(&self) -> bool {
        let selected = self.selected.and_then(|stop| self.stops.get(stop));
        selected.is_some_and(|stop| stop.expanded.is_some() || stop.level > 0)
    }

    /// Opens the row selected, or closes it; one that is not open goes to
    /// the row it is part of.
    fn unfold(&mut self, open: bool) -> PluginOutcome {
        let Some(at) = self.selected.filter(|at| *at < self.stops.len()) else {
            return PluginOutcome::None;
        };
        if self.stops[at].expanded == Some(!open) {
            return self.fold(at);
        }
        if !open {
            let level = self.stops[at].level;
            if let Some(of) = (0..at).rev().find(|stop| self.stops[*stop].level < level) {
                self.select(of);
            }
        }
        PluginOutcome::None
    }

    /// The title of `stop`, if only some of it shows.
    #[must_use]
    pub fn cut_title(&self, stop: usize) -> Option<&str> {
        self.stops.get(stop).filter(|stop| stop.cut).map(|stop| stop.title.as_str())
    }

    /// What a point of a chart is.
    #[must_use]
    pub fn point_hint(&self, block: usize, point: usize) -> Option<String> {
        let PluginBlock::Chart { points, .. } = self.block(block)? else { return None };
        let PluginPoint { title, detail, hint, .. } = points.get(point)?;
        let more = hint.as_ref().or(detail.as_ref());
        Some(more.map_or_else(|| title.clone(), |more| format!("{title} · {more}")))
    }

    /// What choosing a point of a chart does.
    #[must_use]
    pub fn point_action(&self, block: usize, point: usize) -> Option<&str> {
        let PluginBlock::Chart { points, .. } = self.block(block)? else { return None };
        points.get(point)?.action.as_deref()
    }

    /// Selects the stop closest to the line `to` gives for the one selected.
    fn jump(&mut self, to: impl Fn(usize) -> usize) {
        let from = self.selected.and_then(|stop| self.stops.get(stop));
        let line = to(from.map_or(self.pinned + self.scroll.offset, |stop| stop.lines.start));
        let after = self.stops.iter().position(|stop| stop.lines.start >= line);
        match after.or(self.stops.len().checked_sub(1)) {
            Some(stop) => self.select(stop),
            None => self.scroll.offset = line.min(self.lines.len()),
        }
    }

    fn select(&mut self, stop: usize) {
        self.selected = Some(stop);
        let scrolls = |stop: &Stop| stop.lines.start >= self.pinned;
        if stop == 0 || self.stops.iter().position(scrolls) == Some(stop) {
            // With what stands above it, such as a heading.
            self.scroll.offset = 0;
        }
        self.scroll.reveal();
    }

    /// Lays the content out for `width`, unless it is.
    fn lay_out(&mut self, width: u16) {
        if self.width == Some(width) {
            return;
        }
        let before = self.selected.and_then(|stop| self.stops.get(stop));
        // What the user looks at stays in view, whatever comes above it.
        let first = self.pinned + self.scroll.offset;
        let seen = first..first + self.scroll.page();
        if before.is_some_and(|stop| seen.contains(&stop.lines.start)) {
            self.scroll.reveal();
        }
        let was_open = before.is_some_and(|stop| stop.expanded == Some(true));
        let before = before.map(|stop| {
            let start = stop.lines.start;
            (stop.title.clone(), self.selected.unwrap_or(0), start, seen.contains(&start))
        });
        let typing = self.typing();
        let were_open = self.open_titles();
        self.width = Some(width);
        self.acting = None;
        let layout = match self.content.as_deref() {
            Some(PluginContent::Blocks(blocks)) => Layout::of(blocks, width, self.whole.as_deref()),
            Some(PluginContent::Failed(_)) | None => Layout::default(),
        };
        (self.lines, self.stops) = (layout.lines, layout.stops);
        (self.cards, self.columns) = (layout.cards, layout.columns);
        (self.sections, self.folds) = (layout.sections, layout.folds);
        self.parts = layout.parts.unwrap_or(usize::MAX);
        self.field = self.lines.iter().find_map(|line| match line {
            Line::Search { stop, .. } => Some(*stop),
            _ => None,
        });
        self.head = self.field.map_or(0, |_| self.head_lines());
        if typing && self.field.is_some() {
            self.selected = self.field;
        } else {
            let mut gone = false;
            self.selected = before.and_then(|(title, at, start, seen)| {
                // The one of that name nearest to where it was.
                let same = self.stops.iter().enumerate().filter(|(_, stop)| stop.title == title);
                let same = same.min_by_key(|(index, _)| index.abs_diff(at)).map(|(index, _)| index);
                if let Some(same) = same.filter(|_| seen) {
                    self.stay_at(start, self.stops[same].lines.start);
                }
                gone = same.is_none();
                same.or(self.stops.len().checked_sub(1).map(|last| at.min(last)))
            });
            let closed = self.selected.is_some_and(|at| self.stops[at].expanded == Some(false));
            // The keys go on from what stands there now, but nobody clicked it.
            if self.chosen_by == ChosenBy::Mouse && (gone || was_open && closed) {
                self.chosen_by = ChosenBy::MouseDone;
            }
            // What opened is what is chosen, whatever opened it.
            let opened = |card: &&Card| !were_open.contains(&self.stops[card.stop].title);
            if let Some(stop) = self.cards.iter().find(opened).map(|card| card.stop)
                && self.card_chosen() != Some(stop)
            {
                self.selected = Some(stop);
                self.chosen_by = ChosenBy::Mouse;
                self.scroll.reveal();
            }
        }
        self.follow_on();
    }

    fn open_titles(&self) -> Vec<String> {
        self.cards.iter().map(|card| self.stops[card.stop].title.clone()).collect()
    }

    /// Scrolls so that what was on the line `from` and now is on `to` stays
    /// under the eyes of the user, such as where something above it closed. At
    /// the top nothing goes out of view for that.
    fn stay_at(&mut self, from: usize, to: usize) {
        if self.scroll.offset == 0 {
            return;
        }
        let moved = |offset: usize| (offset + to).saturating_sub(from);
        self.scroll.offset = moved(self.scroll.offset);
        self.follow.offset = moved(self.follow.offset);
    }

    /// The lines up to the end of the block with the field, and the blank one
    /// below it.
    fn head_lines(&self) -> usize {
        let of = |line: &Line| match line {
            Line::Search { block, .. } | Line::Choices { block, .. } => Some(*block),
            _ => None,
        };
        let field = self.lines.iter().find(|line| matches!(line, Line::Search { .. })).and_then(of);
        self.lines
            .iter()
            .rposition(|line| of(line) == field && field.is_some())
            .map_or(0, |at| at + 2)
    }

    /// Goes to the end of a list that goes on there, if the user was there.
    fn follow_on(&mut self) {
        let Some(PluginContent::Blocks(blocks)) = self.content.as_deref() else { return };
        let list = blocks.iter().rev().find_map(|block| match block {
            PluginBlock::List { rows, follow: Some(of), .. } => Some((rows, of)),
            _ => None,
        });
        // While it is closed, nothing changes.
        let Some((rows, of)) = list else { return };
        let newest = rows.iter().rposition(|row| row.level == 0);
        let title = newest.map(|at| rows[at].title.clone()).unwrap_or_default();
        // Of a card all of it: it grows while something is under way.
        let ends = self.stops.len().checked_sub(1).map(|at| self.card_with(at).unwrap_or(at));
        let lines = ends.map_or(0, |stop| self.stops[stop].lines.len());
        let end = (title, lines, rows.iter().filter(|row| row.level == 0).count());
        if self.follow.of.as_ref() != Some(of) {
            self.follow = Follow { of: Some(of.clone()), on: true, ..Follow::default() };
        }
        if self.follow.on && self.follow.end != end {
            self.scroll.offset = usize::MAX;
            self.follow.offset = usize::MAX;
        }
        self.follow.end = end;
    }

    /// Lays out what scrolls, below what stays at the top, in `area`; returns
    /// that part and the first line in it.
    fn scroll_in(&mut self, area: Rect, track: Rect) -> (Rect, usize) {
        // What stays leaves most of the room to the rest.
        let stays = self.head < self.lines.len() && self.head * 3 <= usize::from(area.height);
        self.pinned = if stays { self.head } else { 0 };
        let pinned = u16::try_from(self.pinned).unwrap_or(0);
        let below =
            |of: Rect| Rect { y: of.y + pinned, height: of.height.saturating_sub(pinned), ..of };
        let area = below(area);
        let selected = self.selected.and_then(|stop| self.stops.get(stop));
        let selected = selected.map(|stop| {
            // The last one in a frame shows with the end of that.
            let ends = matches!(self.lines.get(stop.lines.end), Some(Line::End));
            stop.lines.start..stop.lines.end + usize::from(ends)
        });
        let selected = selected.filter(|lines| lines.start >= self.pinned);
        let selected = selected.map(|lines| lines.start - self.pinned..lines.end - self.pinned);
        let total = self.lines.len() - self.pinned;
        let asked = self.scroll.offset;
        let first = self.scroll.layout_lines(area.height, below(track), total, selected);
        let below_it = total.saturating_sub(first + usize::from(area.height));
        // A row that opened a line further up is no reason to stop.
        let stayed = self.follow.on && asked == self.follow.offset && below_it <= NEAR_END;
        self.follow.on = below_it == 0 || stayed;
        self.follow.offset = first;
        (area, self.pinned + first)
    }

    /// The heading of the frame that the line `first` is in, where that scrolled
    /// away: it takes the blank line above.
    fn named_by(&self, first: usize) -> Option<&Line> {
        let within = |lines: &&Range<usize>| {
            lines.start >= self.pinned && (lines.start + 1..lines.end).contains(&first)
        };
        let section = self.sections.iter().find(within).filter(|_| self.pinned > 0)?;
        self.lines.get(section.start)
    }

    fn block(&self, index: usize) -> Option<&PluginBlock> {
        match self.content.as_deref() {
            Some(PluginContent::Blocks(blocks)) => blocks.get(index),
            _ => None,
        }
    }

    /// The row whose detail stands on the line `at`, such as that of a card at
    /// its end.
    fn row_at(&self, at: usize) -> Option<&PluginRow> {
        let Line::Detail { block, row, .. } = self.lines.get(at)? else { return None };
        self.row(*block, *row)
    }

    fn row(&self, block: usize, row: usize) -> Option<&PluginRow> {
        match self.block(block)? {
            PluginBlock::List { rows, .. } => rows.get(row),
            _ => None,
        }
    }
}

/// The field of what a view shows.
fn field_of(content: Option<&PluginContent>) -> Option<&PluginSearch> {
    let Some(PluginContent::Blocks(blocks)) = content else { return None };
    blocks.iter().find_map(|block| match block {
        PluginBlock::Filters { search, .. } => search.as_ref(),
        _ => None,
    })
}

/// The text the user writes in it.
fn text_of(content: &PluginContent) -> Option<&PluginEditor> {
    let PluginContent::Blocks(blocks) = content else { return None };
    blocks.iter().find_map(|block| match block {
        PluginBlock::Editor(text) => Some(text),
        _ => None,
    })
}

fn moves(content: &PluginContent) -> bool {
    let PluginContent::Blocks(blocks) = content else { return false };
    blocks.iter().any(|block| match block {
        PluginBlock::List { rows, .. } => {
            rows.iter().any(|row| row.status == Some(PluginTone::Busy) || is_busy(row))
        }
        PluginBlock::Heading { status, .. } => *status == Some(PluginTone::Busy),
        PluginBlock::Progress { done, .. } => done.is_none(),
        _ => false,
    })
}

/// How the rows of a list share the width.
#[derive(Clone, Copy)]
struct Fit {
    width: u16,
    /// Where a row at `level` starts, before its arrow: at the top one, or at
    /// that of what is in a card.
    x: u16,
    level: u8,
    /// In a tree every row has room for an arrow, so that signs line up.
    arrow: u16,
    /// The widest amount, and the room kept for one beside a row without.
    amounts: u16,
    kept: u16,
    /// Details line up: long ones below their titles as soon as one has no
    /// room beside it. Short ones stay, and the title gives way.
    stacked: bool,
}

impl Fit {
    /// This one for `rows`, by whether their details go below their titles.
    fn with(mut self, rows: &[&PluginRow]) -> Self {
        let fit = &mut self;
        fit.stacked = rows.iter().any(|row| is_long(row))
            && rows.iter().any(|row| fit.needs(row, fit.beside(row)) > fit.width);
        self
    }

    fn start(&self, row: &PluginRow) -> u16 {
        self.x + LEVEL * u16::from(row.level.saturating_sub(self.level)) + self.arrow
    }

    /// What the detail and the amount of `row` take beside its title.
    fn beside(&self, row: &PluginRow) -> u16 {
        spaced(detail_width(row)) + self.for_amount(row)
    }

    fn for_amount(&self, row: &PluginRow) -> u16 {
        spaced(if row.amount.is_some() { self.amounts } else { self.kept })
    }

    fn needs(&self, row: &PluginRow, beside: u16) -> u16 {
        title_start(self.start(row), row) + text_width(&row.title) + beside + SIGN
    }
}

/// What stands at the end of a line takes with the gap before it.
fn spaced(width: u16) -> u16 {
    if width > 0 { GAP + width } else { 0 }
}

/// The widest amount of `rows`.
fn widest_amount(rows: &[PluginRow]) -> u16 {
    let amounts = rows.iter().filter_map(|row| row.amount.as_ref());
    amounts.map(|amount| text_width(&amount.text)).max().unwrap_or(0)
}

/// Whether the detail of `row` goes below its title where one has to.
fn is_long(row: &PluginRow) -> bool {
    detail_width(row) > if row.amount.is_some() { 0 } else { SHORT_DETAIL }
}

fn detail_width(row: &PluginRow) -> u16 {
    detail_text(row).map_or(0, |text| text_width(&text))
}

/// Whether `block` is the top of a frame.
fn opens(block: &PluginBlock) -> bool {
    matches!(block, PluginBlock::Heading { level: 0, expanded: Some(true), .. })
}

/// What a heading takes before its detail, with the gap after it.
fn heading_name(text: &str, has_dot: bool) -> u16 {
    text_width(text) + if has_dot { text_width(LIVE) } else { 0 } + GAP
}

/// How many of the parts of `detail` there is `room` for; one at least, which
/// is cut.
fn parts_in(detail: &str, room: u16) -> usize {
    let told = whole_parts(detail, room.into());
    if text_width(told) > room { 1 } else { told.split(PART).count() }
}

/// Laying blocks out.
#[derive(Default)]
struct Layout<'a> {
    width: u16,
    lines: Vec<Line>,
    stops: Vec<Stop>,
    cards: Vec<Card>,
    columns: Vec<Vec<u16>>,
    sections: Vec<Range<usize>>,
    /// Where the frame began that is not at its end yet.
    section: Option<usize>,
    folds: bool,
    /// How many parts of their details all that open and close have room for.
    parts: Option<usize>,
    /// The widest amount of all lists: what stands before them ends in the same
    /// column in each.
    amounts: u16,
    /// How much deeper rows stand, below a heading that opens and closes.
    under: u8,
    /// The title of the card that shows all of its text.
    whole: Option<&'a str>,
}

impl<'a> Layout<'a> {
    fn of(blocks: &[PluginBlock], width: u16, whole: Option<&'a str>) -> Self {
        let amounts = blocks.iter().map(|block| match block {
            PluginBlock::List { rows, .. } => widest_amount(rows),
            _ => 0,
        });
        let amounts = amounts.max().unwrap_or(0);
        let mut layout = Self { width, amounts, whole, ..Self::default() };
        for (index, block) in blocks.iter().enumerate() {
            // These have a place of their own, below the lines.
            if matches!(block, PluginBlock::Editor(_) | PluginBlock::Keys { .. }) {
                layout.columns.push(Vec::new());
                continue;
            }
            let level = |block: &PluginBlock| match block {
                PluginBlock::Heading { level, .. } => Some(*level),
                _ => None,
            };
            let ended = level(block) == Some(0) && layout.end_section();
            // Blocks stand apart, but for a heading and what it names. Its
            // parts do, too, unless a frame holds them together; and so does
            // a frame.
            let headed = index > 0 && level(&blocks[index - 1]).is_some();
            let is_part = level(block).is_some_and(|level| level > 0);
            let apart = if layout.section.is_some() {
                !headed && !is_part
            } else {
                !headed || is_part || ended || opens(block)
            };
            if index > 0 && apart {
                layout.lines.push(Line::Blank);
            }
            layout.columns.push(Vec::new());
            layout.add(index, block);
        }
        layout.end_section();
        layout
    }

    /// Ends the frame, if there is one.
    fn end_section(&mut self) -> bool {
        let Some(from) = self.section.take() else { return false };
        self.lines.push(Line::End);
        self.sections.push(from..self.lines.len());
        self.width += 2 * plugin_section::AROUND;
        true
    }

    fn add(&mut self, index: usize, block: &PluginBlock) {
        match block {
            PluginBlock::Editor(_) | PluginBlock::Keys { .. } => {}
            PluginBlock::Heading { text, expanded, level, action, detail, status, .. } => {
                if let (Some(_), 0, Some(detail)) = (expanded, *level, detail) {
                    let name = SIGN + LEVEL + heading_name(text, status.is_some());
                    let after = SIGN + plugin_section::AROUND;
                    let fits = parts_in(detail, self.width.saturating_sub(name + after));
                    self.parts = Some(self.parts.map_or(fits, |parts| parts.min(fits)));
                }
                self.heading(index, text, (*expanded, *level), action.as_ref());
            }
            PluginBlock::Text { text, tone } => self.text(text, *tone),
            PluginBlock::List { rows, empty, .. } => {
                if rows.is_empty() {
                    self.text(empty.as_deref().unwrap_or("Nothing here"), PluginTone::Quiet);
                }
                self.rows(index, rows);
            }
            PluginBlock::Table { columns, rows } => {
                let room = self.width.saturating_sub(2 * SIGN);
                let mut widths: Vec<u16> =
                    columns.iter().map(|column| text_width(&column.title)).collect();
                for row in rows {
                    for (width, cell) in widths.iter_mut().zip(&row.cells) {
                        *width = text_width(cell).max(*width);
                    }
                }
                self.columns[index] = shrunk(widths, columns, room);
                if columns.last().is_some_and(|column| column.number) {
                    align_right(&mut self.columns[index], columns, room);
                }
                self.lines.push(Line::Columns { block: index });
                for (at, row) in rows.iter().enumerate() {
                    let title = row.cells.first().map_or("", String::as_str);
                    let stop = self.stop(title, row.action.as_ref(), &row.actions, false);
                    self.lines.push(Line::Cells { block: index, row: at, stop });
                }
            }
            PluginBlock::Progress { title, .. } => {
                let title = title.as_deref().map_or(0, text_width);
                let beside = title > 0 && TEXT + title + GAP + MIN_BAR <= self.width;
                if title > 0 && !beside {
                    self.lines.push(Line::Title { block: index });
                }
                self.lines.push(Line::Bar { block: index, titled: beside });
            }
            PluginBlock::Buttons { buttons } => self.buttons(buttons),
            PluginBlock::Filters { search, choices } => {
                if search.is_some() {
                    let stop = self.stop("", None, &[], false);
                    self.lines.push(Line::Search { block: index, stop });
                    if !choices.is_empty() {
                        self.lines.push(Line::Blank);
                    }
                }
                for places in plugin_filters::places(choices, self.width) {
                    let stop = |place: Place| {
                        let choice = &choices[place.choice];
                        (self.stop(&choice.title, None, &choice.options, false), place)
                    };
                    let places = places.into_iter().map(stop).collect();
                    self.lines.push(Line::Choices { block: index, places });
                }
            }
            PluginBlock::Figures { figures } => {
                let beside = plugin_chart::tiles(figures, self.width.saturating_sub(2 * SIGN));
                let beside = usize::from(beside);
                let lines =
                    if figures.iter().any(|figure| figure.detail.is_some()) { 3 } else { 2 };
                for start in (0..figures.len()).step_by(beside) {
                    if start > 0 {
                        self.lines.push(Line::Blank);
                    }
                    let shown = start..(start + beside).min(figures.len());
                    let line = |line| Line::Figures { block: index, figures: shown.clone(), line };
                    self.lines.extend((0..lines).map(line));
                }
            }
            PluginBlock::Chart { series, points, over_time } => {
                let legend = plugin_chart::legend(series, self.width).into_iter();
                let mut parts: Vec<ChartPart> = legend.map(ChartPart::Legend).collect();
                if *over_time && !points.is_empty() {
                    parts.push(ChartPart::Highest);
                    parts.extend((0..plugin_chart::PLOT).map(ChartPart::Columns));
                    parts.push(ChartPart::Titles);
                } else {
                    parts.extend((0..points.len()).map(ChartPart::Bar));
                }
                let line = |part| Line::Chart { block: index, part };
                self.lines.extend(parts.into_iter().map(line));
            }
        }
    }

    fn heading(
        &mut self,
        block: usize,
        text: &str,
        (expanded, level): (Option<bool>, u8),
        action: Option<&String>,
    ) {
        self.under = level + u8::from(expanded.is_some());
        let folds = expanded.is_some() && level == 0;
        let stop = action.map(|action| self.stop(text, Some(action), &[], false));
        if let Some(stop) = stop {
            self.stops[stop].expanded = expanded;
        }
        self.folds |= folds;
        // In a frame, its parts start where its name does.
        let deeper = level.saturating_sub(self.section.is_some().into());
        let x = SIGN + LEVEL * u16::from(deeper);
        if folds && expanded == Some(true) {
            self.section = Some(self.lines.len());
            self.width = self.width.saturating_sub(2 * plugin_section::AROUND);
        }
        self.lines.push(Line::Heading { block, stop, x });
    }

    fn rows(&mut self, block: usize, rows: &[PluginRow]) {
        // In a frame, titles start where its name does: cards have no arrow.
        let framed = self.section.is_some();
        let arrows = rows.iter().any(|row| row.expanded.is_some() && !(framed && row.card));
        let arrow = if arrows { LEVEL } else { 0 };
        let groups = plugin_card::groups(rows);
        let single = groups.iter().filter(|group| !plugin_card::is_open(&rows[group.start]));
        let single: Vec<_> = single.map(|group| &rows[group.start]).collect();
        // Beside what is in a card there is room for them where all others have one.
        let all_have = groups.iter().all(|group| rows[group.start].amount.is_some());
        let (amounts, kept) = (self.amounts, if all_have { self.amounts } else { 0 });
        let fit =
            Fit { width: self.width, x: SIGN, level: 0, arrow, amounts, kept, stacked: false };
        let fit = fit.with(&single);
        self.columns[block] = vec![amounts, kept];
        for group in groups {
            if plugin_card::is_open(&rows[group.start]) {
                self.card(block, rows, group, fit);
            } else {
                self.row(block, group.start, &rows[group.start], fit);
            }
        }
    }

    fn row(&mut self, block: usize, at: usize, row: &PluginRow, fit: Fit) {
        let x = fit.start(row);
        let below = fit.stacked && is_long(row);
        let beside = if below { fit.for_amount(row) } else { fit.beside(row) };
        let stop = self.stop(&row.title, row.action.as_ref(), &row.actions, below);
        self.lines.push(Line::Row { block, row: at, stop, x, stacked: below });
        if below {
            self.lines.push(Line::Detail { block, row: at, stop, x });
        }
        if let Some(output) = &row.output {
            let tone = row.status.unwrap_or(PluginTone::Quiet);
            let room = usize::from(fit.width.saturating_sub(OUTPUT + LEVEL + SIGN));
            let lines = output.lines().enumerate().flat_map(|(at, line)| {
                broken(line, room).into_iter().map(move |text| (at == 0, text))
            });
            self.lines.extend(lines.map(|(first, text)| Line::Output { text, tone, first }));
        }
        self.finish_stop(stop, row);
        self.stops[stop].cut = fit.needs(row, beside) > fit.width;
    }

    /// What is open, on a ground of its own: its text, the rows of `group` that
    /// belong to it, and at the end how it stands and how much it is.
    fn card(&mut self, block: usize, rows: &[PluginRow], group: Range<usize>, fit: Fit) {
        let (at, row) = (group.start, &rows[group.start]);
        let from = self.lines.len();
        let stop = self.stop(&row.title, row.action.as_ref(), &row.actions, false);
        let x = fit.start(row);
        self.said(row, stop, x, fit.width.saturating_sub(spaced(fit.kept)));
        // The rows in it start where its text does.
        let parts = &rows[at + 1..group.end];
        let fit = Fit { x, level: row.level + 1, arrow: 0, ..fit }
            .with(&parts.iter().collect::<Vec<_>>());
        let ends = row.detail.is_some() || row.amount.is_some();
        if ends || !parts.is_empty() {
            self.lines.push(Line::Blank);
        }
        let mut signed = None;
        for (part, index) in parts.iter().zip(at + 1..) {
            let is_signed = part.status.is_some();
            if signed.replace(is_signed).is_some_and(|before| before != is_signed) {
                self.lines.push(Line::Blank);
            }
            if plugin_card::only_tells(part) {
                let x = fit.start(part);
                let room = fit.width.saturating_sub(x + SIGN + spaced(fit.kept));
                let line = |text| Line::Said { text, tone: part.tone, stop, x, first: false };
                self.lines.extend(plugin_card::told(&part.title, room).into_iter().map(line));
            } else {
                self.row(block, index, part, fit);
            }
        }
        if ends {
            if signed == Some(true) {
                self.lines.push(Line::Blank);
            }
            self.lines.push(Line::Detail { block, row: at, stop, x });
        }
        self.finish_stop(stop, row);
        self.stops[stop].card = true;
        self.cards.push(Card { lines: from..self.lines.len(), stop });
    }

    /// The text of a card, the beginning of a long one unless the user wants
    /// all of it.
    fn said(&mut self, row: &PluginRow, stop: usize, x: u16, width: u16) {
        let text = row.text.as_deref().unwrap_or(&row.title);
        let mut lines = wrap(text, usize::from(width.saturating_sub(x + SIGN)));
        let all = lines.len();
        let is_long = all > plugin_card::MOST_LINES + plugin_card::SPARE;
        let whole = self.whole == Some(row.title.as_str());
        if is_long && !whole {
            lines.truncate(plugin_card::MOST_LINES);
        }
        let line =
            |(at, text)| Line::Said { text, tone: PluginTone::Plain, stop, x, first: at == 0 };
        self.lines.extend(lines.into_iter().enumerate().map(line));
        if is_long {
            let more = self.stop("", None, &[], false);
            self.stops[more].level = row.level + self.under + 1;
            self.lines.push(Line::Whole { stop: more, x, lines: (!whole).then_some(all) });
        }
    }

    /// What `stop` is of `row`, all of whose lines are there.
    fn finish_stop(&mut self, stop: usize, row: &PluginRow) {
        let end = self.lines.len();
        let stop = &mut self.stops[stop];
        (stop.level, stop.expanded) = (row.level + self.under, row.expanded);
        stop.opens = row.card;
        stop.fold.clone_from(&row.fold);
        stop.lines.end = end;
    }

    fn text(&mut self, text: &str, tone: PluginTone) {
        let room = usize::from(self.width.saturating_sub(2 * SIGN));
        let lines = wrap(text, room).into_iter();
        self.lines.extend(lines.map(|text| Line::Text { text, tone }));
    }

    /// Buttons beside each other, on as many lines as they need.
    fn buttons(&mut self, buttons: &[PluginAction]) {
        let mut line = Vec::new();
        let mut x = 0;
        for button in buttons {
            let width = text_width(&button.title).saturating_add(2);
            if !line.is_empty() && x + width > self.width {
                self.lines.push(Line::Buttons(std::mem::take(&mut line)));
                x = 0;
            }
            line.push((self.stop(&button.title, Some(&button.action), &[], false), x));
            x += width + 1;
        }
        if !line.is_empty() {
            self.lines.push(Line::Buttons(line));
        }
    }

    /// A stop on the next line, or the next two.
    fn stop(
        &mut self,
        title: &str,
        action: Option<&String>,
        more: &[PluginAction],
        two: bool,
    ) -> usize {
        let start = self.lines.len();
        self.stops.push(Stop {
            lines: start..start + 1 + usize::from(two),
            title: title.to_owned(),
            action: action.cloned(),
            more: more.to_vec(),
            level: 0,
            expanded: None,
            fold: None,
            cut: false,
            card: false,
            opens: false,
        });
        self.stops.len() - 1
    }
}

/// `line` in lines of `room` columns: as it was printed, spaces included, and
/// broken before a word where that leaves no large gap. One that is empty
/// stays, as it parts what is above and below.
fn broken(line: &str, room: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for (at, symbol) in line.char_indices() {
        let full = lines.len() == MOST_BROKEN;
        let last = lines.last_mut().expect("there is one");
        let width = usize::from(text_width(last)) + symbol.width().unwrap_or(0);
        if width <= room || last.is_empty() {
            last.push(symbol);
        } else if full {
            let rest = format!("{last}{}", &line[at..]);
            *last = truncate(&rest, room);
            break;
        } else {
            let word = last.rfind(' ').map_or(0, |space| space + 1);
            let mut next = String::new();
            if symbol != ' ' && usize::from(text_width(&last[..word])) * 2 > room {
                next = last.split_off(word);
            }
            // The space it breaks at would only indent the next.
            next.extend(Some(symbol).filter(|symbol| *symbol != ' '));
            lines.push(next);
        }
    }
    lines
}

/// Before the detail of a row that is under way, and after a heading: a dot that breathes, as a
/// spinner in the middle of a list would draw the eyes to it.
const LIVE: &str = "• ";

/// The detail of `row` as it is shown.
fn detail_text(row: &PluginRow) -> Option<Cow<'_, str>> {
    let detail = row.detail.as_deref()?;
    Some(match row.detail_tone {
        PluginTone::Busy | PluginTone::New => format!("{LIVE}{detail}").into(),
        _ => detail.into(),
    })
}

/// Whether what `row` is about is under way, so that it breathes.
fn is_busy(row: &PluginRow) -> bool {
    row.detail_tone == PluginTone::Busy
}

/// The style of a row's detail: one without a tone stays behind its title.
fn detail_style(row: &PluginRow, ctx: &ViewContext<'_>) -> Style {
    let tone = row.detail_tone;
    let quiet = matches!(tone, PluginTone::Plain | PluginTone::New);
    tone_style(if quiet { PluginTone::Quiet } else { tone }, ctx)
}

/// Lets the dot before the detail of `row`, drawn at `(x, y)`, breathe; that
/// of something new only stands out.
fn breathe(row: &PluginRow, x: u16, y: u16, buf: &mut Buffer, ctx: &ViewContext<'_>) {
    let style = match row.detail_tone {
        PluginTone::New => Style::new().fg(ctx.theme.accent),
        _ if is_busy(row) => ctx.theme.glow(ctx.glow),
        _ => return,
    };
    if let Some(dot) = buf.cell_mut((x, y)).filter(|cell| LIVE.starts_with(cell.symbol())) {
        dot.set_style(style);
    }
}

/// Lets the whole of `line`, one of those of `row`, breathe while what it
/// shows is under way; but not where the user points or chooses.
fn breathing_band(
    viewer: &PluginViewer,
    row: &PluginRow,
    stop: usize,
    line: Rect,
    at: PluginArea,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    let chosen = viewer.is_chosen(stop);
    let is_card = viewer.stops[stop].card;
    let lit = is_card || (chosen && at.focused) || points_at(stop, at, ctx);
    if !is_busy(row) || lit {
        return;
    }
    if let Some(band) = ctx.theme.glow_band(ctx.glow, chosen) {
        fill(viewer, stop, line, band, at, buf, ctx);
    }
}

/// Fills the line of `stop`: up to its frame, or with rounded ends.
fn fill(
    viewer: &PluginViewer,
    stop: usize,
    row: Rect,
    style: Style,
    at: PluginArea,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    let line = viewer.stops[stop].lines.start;
    if viewer.sections.iter().any(|section| section.contains(&line)) {
        fill_row(buf, row, style);
    } else {
        fill_rounded(buf, row, style, at.outside(ctx));
    }
}

/// Whether the user points at `stop`, or at a part of it.
fn points_at(stop: usize, at: PluginArea, ctx: &ViewContext<'_>) -> bool {
    [PluginHit::Stop, PluginHit::More, PluginHit::Fold]
        .into_iter()
        .any(|part| ctx.hovered(Hit::Plugin(at.spot, part(stop))))
}

/// Where the title of a row starts that starts at `x`: after its sign.
fn title_start(x: u16, row: &PluginRow) -> u16 {
    if row.status.is_some() { x + TEXT - SIGN } else { x }
}

/// `widths` of a table's `columns` made to fit `room` with the gaps between
/// them: the widest give way first, but the first, which says what a line
/// is, stays readable, and a number is never cut. Those without room at the
/// end are left out.
fn shrunk(mut widths: Vec<u16>, columns: &[PluginColumn], room: u16) -> Vec<u16> {
    let gaps = |count: usize| GAP * u16::try_from(count.saturating_sub(1)).unwrap_or(u16::MAX);
    let stays = |at: usize| at > 0 && columns.get(at).is_some_and(|column| column.number);
    let least = |widths: &[u16]| {
        let least = widths.iter().enumerate().map(|(at, width)| {
            u32::from(match at {
                0 => *width.min(&MIN_FIRST_COLUMN),
                _ if stays(at) => *width,
                _ => *width.min(&MIN_COLUMN),
            })
        });
        least.sum::<u32>() + u32::from(gaps(widths.len()))
    };
    while widths.len() > 1 && least(&widths) > u32::from(room) {
        widths.pop();
    }
    let numbers = widths.iter().enumerate().filter(|(at, _)| stays(*at)).map(|(_, width)| width);
    let room = room.saturating_sub(gaps(widths.len()) + numbers.sum::<u16>());
    let texts = widths.iter().enumerate().filter(|(at, _)| !stays(*at)).map(|(_, width)| *width);
    let texts: Vec<u16> = texts.collect();
    let Some((first, rest)) = texts.split_first() else { return widths };
    let fits = widest_that_fits(&texts, room);
    let first = (*first).min(fits.max(MIN_FIRST_COLUMN)).min(room);
    let fits = widest_that_fits(rest, room - first);
    for (at, width) in widths.iter_mut().enumerate().filter(|(at, _)| !stays(*at)) {
        *width = if at == 0 { first } else { (*width).min(fits) };
    }
    widths
}

/// The width that cutting the wider of `widths` to makes all fit `room`.
fn widest_that_fits(widths: &[u16], room: u16) -> u16 {
    let used = |widest: u16| widths.iter().map(|width| u32::from(*width.min(&widest))).sum::<u32>();
    let (mut fits, mut over) = (0, widths.iter().copied().max().unwrap_or(0).saturating_add(1));
    while over - fits > 1 {
        let middle = fits + (over - fits) / 2;
        if used(middle) <= u32::from(room) { fits = middle } else { over = middle }
    }
    fits
}

/// Has numbers at the end of a table's lines stand at the right, as the
/// details of rows do: those of tables below each other line up.
fn align_right(widths: &mut [u16], columns: &[PluginColumn], room: u16) {
    let gaps = GAP * u16::try_from(widths.len().saturating_sub(1)).unwrap_or(u16::MAX);
    let used = widths.iter().sum::<u16>() + gaps;
    if let (Some(first), Some(false)) = (widths.first_mut(), columns.first().map(|one| one.number))
    {
        *first += room.saturating_sub(used);
    }
}

/// The color that says `tone`; the text's own for a plain one.
#[must_use]
pub fn tone_style(tone: PluginTone, ctx: &ViewContext<'_>) -> Style {
    match tone {
        PluginTone::Plain => Style::new(),
        PluginTone::Quiet => ctx.theme.muted,
        PluginTone::Good => Style::new().fg(ctx.theme.busy),
        PluginTone::Warning => Style::new().fg(ctx.theme.attention),
        PluginTone::Bad => Style::new().fg(ctx.theme.danger),
        PluginTone::Busy | PluginTone::New => Style::new().fg(ctx.theme.accent),
    }
}

/// The color a plugin has wherever it shows, by its id.
fn plugin_color(plugin: &PluginId) -> ProjectColor {
    // FNV-1a, so that ids that are alike still differ.
    let hash = plugin
        .0
        .bytes()
        .fold(0x811c_9dc5_u32, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193));
    ProjectColor::ALL[(hash >> 16) as usize % ProjectColor::ALL.len()]
}

/// The tile that stands for a plugin.
#[must_use]
pub fn plugin_tile(id: &PluginId, name: &str, ctx: &ViewContext<'_>) -> (String, Style) {
    letter_tile(name, ctx.theme.project_color(plugin_color(id)), ctx)
}

/// The sign that says `tone` before a row.
#[must_use]
pub fn sign(tone: PluginTone, ctx: &ViewContext<'_>) -> &'static str {
    match tone {
        PluginTone::Plain => "·",
        PluginTone::Quiet => "–",
        PluginTone::Good => "✓",
        PluginTone::Warning => "!",
        PluginTone::Bad => "✗",
        PluginTone::Busy => ctx.spinner,
        PluginTone::New => symbols::DOT,
    }
}

/// The color of a row's sign: a plain one stays in the background.
fn sign_style(tone: PluginTone, ctx: &ViewContext<'_>) -> Style {
    if tone == PluginTone::Plain { ctx.theme.muted } else { tone_style(tone, ctx) }
}

/// Where a view is drawn.
#[derive(Debug, Clone, Copy)]
pub struct PluginArea {
    pub spot: PluginSpot,
    pub area: Rect,
    /// Of its scrollbar.
    pub track: Rect,
    /// Whether it has the keys.
    pub focused: bool,
}

impl PluginArea {
    /// The color of the ground it is on.
    pub(super) fn outside(&self, ctx: &ViewContext<'_>) -> Color {
        match self.spot {
            PluginSpot::Panel(_) => ctx.theme.bar_color(),
            PluginSpot::Page => ctx.theme.background().unwrap_or_default(),
        }
    }
}

/// Draws a plugin's tab in place of the terminals, in `card`.
pub fn page(
    viewer: Option<&mut PluginViewer>,
    card: Rect,
    focused: bool,
    waits: Option<&str>,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let Some(main) = tab_sheet(card, buf, ctx, hits) else { return };
    let Some(viewer) = viewer else { return };
    let track = Rect { x: main.right().saturating_sub(1), width: 1, ..main };
    let width = main.width.saturating_sub(2).min(MAX_PAGE);
    let area = Rect { x: main.x + 1, y: main.y + 1, width, height: main.height - 1 };
    render(
        viewer,
        PluginArea { spot: PluginSpot::Page, area, track, focused },
        waits,
        buf,
        ctx,
        hits,
    );
}

/// Draws `viewer`; `waits` says why there is nothing to show yet.
pub fn render(
    viewer: &mut PluginViewer,
    at: PluginArea,
    waits: Option<&str>,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let PluginArea { spot, area, track, focused } = at;
    hits.add(area, Hit::Plugin(spot, PluginHit::Area));
    viewer.lay_out(area.width);
    viewer.cursor = None;
    // What failed, or is still to come, in place of the content.
    let failed = match viewer.content.as_deref() {
        Some(PluginContent::Failed(why)) => Some((why.as_str(), Style::new().fg(ctx.theme.danger))),
        Some(PluginContent::Blocks(_)) if waits.is_none() => None,
        _ => Some((waits.unwrap_or("Loading…"), ctx.theme.muted)),
    };
    if let Some((why, style)) = failed {
        let lines = wrap(why, usize::from(area.width.saturating_sub(2 * SIGN)));
        for (y, line) in (area.y..area.bottom()).zip(&lines) {
            put(buf, area.x + SIGN, y, line, style, area.right());
        }
        return;
    }
    let area = {
        let editor = viewer.text.as_ref().map(|text| &text.editor);
        viewer.keys.render(editor, at, buf, ctx, hits)
    };
    let track = Rect { height: area.bottom().saturating_sub(track.y), ..track };
    // A text has the room that is left, below a blank line.
    let lines = u16::try_from(viewer.lines.len()).unwrap_or(u16::MAX);
    let above = lines.min(area.height / 2);
    let below = above + u16::from(above > 0);
    let text = Rect { y: area.y + below, height: area.height.saturating_sub(below), ..area };
    let area = if viewer.text.is_some() { Rect { height: above, ..area } } else { area };
    let (scrolls, first) = viewer.scroll_in(area, track);
    let rows = |area: Rect| (area.y..area.bottom()).map(move |y| Rect { y, height: 1, ..area });
    let named = viewer.named_by(first);
    let stays = viewer.lines.iter().take(viewer.pinned - usize::from(named.is_some()));
    let mut cursor = None;
    for (row, line) in rows(area).zip(stays.chain(named)) {
        cursor = draw_line(viewer, line, row, at, buf, ctx, hits).or(cursor);
    }
    for (row, (index, line)) in rows(scrolls).zip(viewer.lines.iter().enumerate().skip(first)) {
        let (mut inner, mut bar) = (row, row.x);
        let framed = |lines: &Range<usize>| (lines.start + 1..lines.end).contains(&index);
        if viewer.sections.iter().any(framed) {
            (inner, bar) = (plugin_section::inside(row), plugin_section::left(row));
            if *line == Line::End {
                plugin_section::bottom(row, ctx.theme.section, buf);
            } else {
                plugin_section::sides(row, ctx.theme.section, buf);
            }
        }
        // What was a line has moved one down as it became a frame: another
        // click there closes it again.
        if let (Line::Blank, Some(Line::Heading { stop: Some(stop), .. })) =
            (line, viewer.lines.get(index + 1))
            && viewer.sections.iter().any(|lines| lines.start == index + 1)
        {
            hits.add(row, Hit::Plugin(spot, PluginHit::Stop(*stop)));
        }
        if let Some(card) = viewer.cards.iter().find(|card| card.lines.contains(&index)) {
            hits.add(inner, Hit::Plugin(spot, PluginHit::Stop(card.stop)));
            let busy = viewer.row_at(card.lines.end - 1).is_some_and(is_busy);
            let band = ctx.theme.open_glow(ctx.glow).filter(|_| busy);
            plugin_card::ground(bar, inner, band.unwrap_or(ctx.theme.open), buf, ctx);
        }
        cursor = draw_line(viewer, line, inner, at, buf, ctx, hits).or(cursor);
    }
    viewer.cursor = cursor;
    if let Some(written) = &mut viewer.text {
        let marked = viewer.marked.clone();
        let track = Rect { y: text.y, height: text.height, ..track };
        let drawn = written.render(text, track, marked, at, buf, ctx, hits);
        viewer.cursor = drawn.cursor.filter(|_| focused);
        return;
    }
    let scrollbar = Hit::Plugin(spot, PluginHit::Scrollbar);
    let total = viewer.lines.len() - viewer.pinned;
    list_scrollbar(&viewer.scroll, total, scrollbar, buf, ctx, hits);
}

/// Draws a line; returns where the cursor is, if the user types in it.
fn draw_line(
    viewer: &PluginViewer,
    line: &Line,
    row: Rect,
    at: PluginArea,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Position> {
    let right = row.right().saturating_sub(SIGN);
    match line {
        // An end is drawn with its frame.
        Line::Blank | Line::End => {}
        Line::Heading { .. } => heading_line(viewer, line, row, at, buf, ctx, hits),
        Line::Text { text, tone } => {
            put(buf, row.x + SIGN, row.y, text, tone_style(*tone, ctx), right);
        }
        Line::Row { .. } => row_line(viewer, line, row, at, buf, ctx, hits),
        Line::Detail { block, row: index, stop, x } => {
            let shown = viewer.row(*block, *index)?;
            let lit = highlight(viewer, *stop, row, at, buf, ctx, hits);
            breathing_band(viewer, shown, *stop, row, at, buf, ctx);
            let start = title_start(row.x + x, shown);
            let detail = detail_text(shown).unwrap_or_default();
            let mut text = Row::new(row, start, right).min_label(0);
            // Elsewhere it stands beside the title.
            if viewer.stops[*stop].card {
                amount(viewer, *block, shown, &mut text, buf, ctx);
            }
            let room = usize::from(text.label_end().saturating_sub(start));
            text.label(buf, whole_parts(&detail, room), detail_style(shown, ctx));
            if let Some(style) = lit {
                lift_text(buf, row, style);
            }
            breathe(shown, start, row.y, buf, ctx);
        }
        Line::Said { text, tone, stop, x, first } => {
            put(buf, row.x + x, row.y, text, tone_style(*tone, ctx), right);
            if *first {
                finish(viewer, *stop, row, None, buf, ctx);
            }
        }
        Line::Whole { stop, x, lines } => {
            whole_line(viewer, *stop, *lines, Rect { x: row.x + x, ..row }, at, buf, ctx, hits);
        }
        Line::Output { text, tone, first } => {
            // As in a terminal, set off by a bar that says how it went.
            let ground = Style::new().bg(ctx.theme.terminal_color());
            let x = row.x + OUTPUT;
            let area = Rect { x, width: right.saturating_sub(x), ..row };
            buf.set_style(area, ground);
            put(buf, x, row.y, "▎", ground.patch(tone_style(*tone, ctx)), right);
            // The first line says what it is about.
            let style = if *first { ground } else { ground.patch(ctx.theme.muted) };
            put(buf, x + LEVEL, row.y, text, style, right);
        }
        Line::Columns { block } => {
            if let Some(PluginBlock::Table { columns, .. }) = viewer.block(*block) {
                let titles = columns.iter().map(|column| (column.title.as_str(), column.number));
                cells(viewer, *block, titles, row, ctx.theme.heading, buf);
            }
        }
        Line::Cells { .. } => cells_line(viewer, line, row, at, buf, ctx, hits),
        Line::Buttons(buttons) => buttons_line(viewer, buttons, row, at, buf, ctx, hits),
        Line::Search { block, stop } => {
            if let Some(PluginBlock::Filters { search: Some(search), .. }) = viewer.block(*block) {
                let typing = at.focused && viewer.typing();
                let inset = if viewer.folds { plugin_section::AROUND } else { 0 };
                return viewer.search.draw(search, *stop, (typing, inset), row, at, buf, ctx, hits);
            }
        }
        Line::Choices { block, places } => {
            let Some(PluginBlock::Filters { choices, .. }) = viewer.block(*block) else {
                return None;
            };
            for (stop, place) in places {
                let hit = Hit::Plugin(at.spot, PluginHit::Stop(*stop));
                let selected = at.focused && viewer.selected == Some(*stop);
                let choice = &choices[place.choice];
                plugin_filters::draw(choice, place, row, selected, hit, at, buf, ctx, hits);
            }
        }
        Line::Title { block } => {
            if let Some(PluginBlock::Progress { title: Some(title), .. }) = viewer.block(*block) {
                Row::new(row, row.x + SIGN, right).label(buf, title, Style::new());
            }
        }
        Line::Bar { block, titled } => {
            if let Some(PluginBlock::Progress { title, done }) = viewer.block(*block) {
                let title = title.as_deref().filter(|_| *titled);
                bar(title, *done, row, buf, ctx);
            }
        }
        Line::Figures { block, figures, line } => {
            if let Some(PluginBlock::Figures { figures: all }) = viewer.block(*block) {
                let inner =
                    Rect { x: row.x + SIGN, width: row.width.saturating_sub(2 * SIGN), ..row };
                let beside = plugin_chart::tiles(all, inner.width);
                plugin_chart::figures(&all[figures.clone()], *line, beside, inner, buf, ctx);
            }
        }
        Line::Chart { block, part } => chart(viewer, (*block, part), row, at, buf, ctx, hits),
    }
    None
}

/// A heading: its arrow, if it opens and closes, its text and detail. A line
/// joins them where it opens and closes, and is the top of a frame while that
/// is open. One within the frame is only its text.
fn heading_line(
    viewer: &PluginViewer,
    line: &Line,
    row: Rect,
    at: PluginArea,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let Line::Heading { block, stop, x } = line else { return };
    let Some(shown) = viewer.block(*block) else { return };
    let PluginBlock::Heading { text, icon, detail, expanded, status, level, .. } = shown else {
        return;
    };
    let (is_top, folds) = (opens(shown), *level == 0 && expanded.is_some());
    let mut x = row.x + x;
    let around = row;
    let row = if folds { plugin_section::inside(row) } else { row };
    // A line has no ground to fill: its name tells that it is chosen.
    let lit = match stop {
        Some(stop) if folds => {
            hits.add(row, Hit::Plugin(at.spot, PluginHit::Stop(*stop)));
            None
        }
        _ => stop.and_then(|stop| highlight(viewer, stop, row, at, buf, ctx, hits)),
    };
    let chosen = at.focused && stop.is_some_and(|stop| viewer.is_chosen(stop));
    let pointed = stop.is_some_and(|stop| points_at(stop, at, ctx));
    let accent = Style::new().fg(ctx.theme.accent);
    // One that names all lines up with those that name a part.
    let names_all = viewer.folds && *level == 0 && !folds;
    let inset = if names_all { plugin_section::AROUND } else { 0 };
    let right = row.right().saturating_sub(SIGN + inset);
    if let Some(expanded) = expanded {
        // Open, the corner of the frame is there instead.
        if !is_top && stop.is_some() {
            let icons = ctx.theme.icons;
            let arrow = if *expanded { icons.expanded } else { icons.collapsed };
            let style = if chosen || pointed { accent } else { ctx.theme.muted };
            put(buf, x, row.y, arrow, style, right);
        }
        x += LEVEL;
    }
    let style = match level {
        0 if folds && (chosen || (is_top && pointed)) => accent,
        0 if is_top || icon.is_some() || (folds && pointed) => Style::new(),
        0 => ctx.theme.heading,
        _ => ctx.theme.muted,
    };
    if let Some(PluginIcon::Branch) = icon {
        x = put(buf, x, row.y, ctx.theme.icons.branch, ctx.theme.muted, right).right() + 1;
    }
    let mut parts = Row::new(row, x, right);
    let detail = detail.as_deref().and_then(|detail| {
        // It gives way to the name.
        let room = right.saturating_sub(x + heading_name(text, status.is_some()));
        let told = if folds { first_parts(detail, viewer.parts) } else { detail };
        parts.detail(buf, whole_parts(told, room.into()), ctx.theme.muted)
    });
    let mut name = parts.label(buf, text, style);
    if let Some(tone) = *status {
        let glows = tone == PluginTone::Busy;
        let style = if glows { ctx.theme.glow(ctx.glow) } else { tone_style(tone, ctx) };
        name = put(buf, name.right() + 1, row.y, LIVE.trim_end(), style, parts.label_end());
    }
    if folds {
        let style = if is_top { ctx.theme.section } else { ctx.theme.border };
        // Up to the corner where nothing stands before that.
        let end = if is_top { row.right() } else { right };
        let end = detail.map_or(end, |detail| detail.x.saturating_sub(1));
        plugin_section::line(name.right() + 1, end, row.y, style, buf);
    }
    if let Some(stop) = stop {
        finish(viewer, *stop, row, lit, buf, ctx);
    }
    if is_top {
        plugin_section::top(around, ctx.theme.section, buf);
    }
}

/// What shows all the `lines` of a card's text, or less of it again.
#[expect(clippy::too_many_arguments, reason = "as all that draws a line")]
fn whole_line(
    viewer: &PluginViewer,
    stop: usize,
    lines: Option<usize>,
    row: Rect,
    at: PluginArea,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let says = lines.map_or("Show less".into(), |lines| format!("Show all {lines} lines"));
    let hit = Hit::Plugin(at.spot, PluginHit::Stop(stop));
    let chosen = at.focused && viewer.selected == Some(stop);
    let style = if chosen || ctx.hovered(hit) {
        ctx.theme.secondary.add_modifier(Modifier::UNDERLINED)
    } else {
        ctx.theme.muted
    };
    hits.add(put(buf, row.x, row.y, &says, style, row.right()), hit);
}

/// The arrow of `stop`, before what starts where `row` does.
#[expect(clippy::too_many_arguments, reason = "as all that draws a line")]
fn fold_arrow(
    viewer: &PluginViewer,
    stop: usize,
    expanded: bool,
    row: Rect,
    at: PluginArea,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let icons = ctx.theme.icons;
    let arrow = if expanded { icons.expanded } else { icons.collapsed };
    let from = row.x.saturating_sub(LEVEL);
    // Only where it does something else than the row.
    let folds = viewer.stops[stop].fold.is_some();
    let hit = Hit::Plugin(at.spot, PluginHit::Fold(stop));
    let chosen = viewer.is_chosen(stop) || points_at(stop, at, ctx);
    // One on every row, for what is needed now and then, is in the way.
    if !folds || expanded || chosen {
        let over = folds && ctx.hovered(hit);
        let style = if over { ctx.theme.secondary } else { ctx.theme.muted };
        put(buf, from, row.y, arrow, style, from + LEVEL);
    }
    if folds {
        hits.add(Rect { x: from.saturating_sub(SIGN), width: SIGN + LEVEL, ..row }, hit);
    }
}

/// A row of a list: its arrow, sign, title and detail.
fn row_line(
    viewer: &PluginViewer,
    line: &Line,
    row: Rect,
    at: PluginArea,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let Line::Row { block, row: index, stop, x, stacked } = line else { return };
    let right = row.right().saturating_sub(SIGN);
    let Some(shown) = viewer.row(*block, *index) else { return };
    let lit = highlight(viewer, *stop, row, at, buf, ctx, hits);
    breathing_band(viewer, shown, *stop, row, at, buf, ctx);
    let x = row.x + x;
    // A card opens and closes with a click on it.
    if let Some(expanded) = shown.expanded.filter(|_| !shown.card) {
        fold_arrow(viewer, *stop, expanded, Rect { x, ..row }, at, buf, ctx, hits);
    }
    if let Some(tone) = shown.status {
        put(buf, x, row.y, sign(tone, ctx), sign_style(tone, ctx), right);
    }
    let start = title_start(x, shown);
    let mut text = Row::new(row, start, right).min_label(0);
    more_button(viewer, *stop, &mut text, at, buf, ctx, hits);
    amount(viewer, *block, shown, &mut text, buf, ctx);
    let detail = detail_text(shown).filter(|_| !stacked);
    let detail = detail.and_then(|detail| text.detail(buf, &detail, detail_style(shown, ctx)));
    text.label(buf, &shown.title, tone_style(shown.tone, ctx));
    finish(viewer, *stop, row, lit, buf, ctx);
    if let Some(detail) = detail {
        breathe(shown, detail.x, row.y, buf, ctx);
    }
    // Its sign keeps its color where the highlight lets it be read.
    if let Some(tone) = shown.status.filter(|_| lit.is_some() && ctx.theme.is_washed()) {
        put(buf, x, row.y, sign(tone, ctx), sign_style(tone, ctx), right);
    }
}

/// The first `count` parts of `detail`.
fn first_parts(detail: &str, count: usize) -> &str {
    let end = count.checked_sub(1).and_then(|last| detail.match_indices(PART).nth(last));
    end.map_or(detail, |(at, _)| &detail[..at])
}

/// `detail` without its last parts, between which there is a ` · `, where
/// `room` is too short for all: rather one less than one cut in a word.
pub(super) fn whole_parts(detail: &str, room: usize) -> &str {
    let ends = detail.rmatch_indices(PART).map(|(at, _)| &detail[..at]);
    std::iter::once(detail)
        .chain(ends)
        .find(|part| usize::from(text_width(part)) <= room)
        .unwrap_or(detail)
}

/// How much `row` is, at the end of its line, or the room for that: what stands
/// before it ends in the same column.
fn amount(
    viewer: &PluginViewer,
    block: usize,
    row: &PluginRow,
    text: &mut Row,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    let [width, kept] = viewer.columns[block][..] else { return };
    if let Some(amount) = &row.amount {
        text.column(buf, width, &amount.text, tone_style(amount.tone, ctx), Align::Right);
    } else if kept > 0 {
        text.reserve(kept);
    }
}

/// A row of a table.
fn cells_line(
    viewer: &PluginViewer,
    line: &Line,
    row: Rect,
    at: PluginArea,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let Line::Cells { block, row: index, stop } = line else { return };
    let right = row.right().saturating_sub(SIGN);
    let Some(PluginBlock::Table { columns, rows }) = viewer.block(*block) else { return };
    let Some(shown) = rows.get(*index) else { return };
    let lit = highlight(viewer, *stop, row, at, buf, ctx, hits);
    let texts = shown.cells.iter().map(String::as_str);
    let texts = texts.zip(columns.iter().map(|column| column.number));
    cells(viewer, *block, texts, row, Style::new(), buf);
    let mut text = Row::new(row, row.x + SIGN, right).min_label(0);
    more_button(viewer, *stop, &mut text, at, buf, ctx, hits);
    finish(viewer, *stop, row, lit, buf, ctx);
}

fn buttons_line(
    viewer: &PluginViewer,
    buttons: &[(usize, u16)],
    row: Rect,
    at: PluginArea,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    for (stop, x) in buttons {
        let Some(button) = viewer.stops.get(*stop) else { continue };
        let hit = Hit::Plugin(at.spot, PluginHit::Stop(*stop));
        let chosen = at.focused && viewer.selected == Some(*stop);
        let style = if chosen { ctx.theme.highlight } else { ctx.theme.button };
        let title = truncate(&button.title, usize::from(row.width.saturating_sub(2)));
        let drawn = Button::new(&title, hit, ctx).idle(style);
        drawn.draw(buf, row.x + x, row.y, ctx, hits);
        if viewer.acting == Some(*stop) {
            put(buf, row.x + x, row.y, ctx.spinner, style, row.right());
        }
    }
}

/// A line of a chart; its columns say more where they are pointed at.
fn chart(
    viewer: &PluginViewer,
    (block, part): (usize, &ChartPart),
    row: Rect,
    at: PluginArea,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let Some(PluginBlock::Chart { series, points, .. }) = viewer.block(block) else { return };
    let inner = Rect { x: row.x + SIGN, width: row.width.saturating_sub(2 * SIGN), ..row };
    let columns = || plugin_chart::Columns::new(points, inner.width);
    match part {
        ChartPart::Legend(names) => {
            plugin_chart::legend_line(series, names.clone(), row, buf, ctx);
        }
        ChartPart::Bar(point) => {
            if points[*point].action.is_some() {
                let hit = Hit::Plugin(at.spot, PluginHit::Point(block, *point));
                if ctx.hovered(hit) {
                    fill_rounded(buf, row, ctx.theme.hover, at.outside(ctx));
                }
                hits.add(row, hit);
            }
            plugin_chart::bar(points, *point, row, buf, ctx);
        }
        ChartPart::Highest => columns().draw_highest(inner, buf, ctx),
        ChartPart::Columns(line) => {
            let columns = columns();
            for (point, area) in columns.areas(inner) {
                let hit = Hit::Plugin(at.spot, PluginHit::Point(block, point));
                if points[point].action.is_some() && ctx.hovered(hit) {
                    buf.set_style(area, ctx.theme.hover);
                }
                hits.add(area, hit);
            }
            columns.draw(*line, inner, buf, ctx);
        }
        ChartPart::Titles => columns().draw_titles(inner, buf, ctx),
    }
}

/// Fills the row of `stop` where it is selected or pointed at, and has it
/// take clicks. Gives the highlight, for the text on it.
fn highlight(
    viewer: &PluginViewer,
    stop: usize,
    row: Rect,
    at: PluginArea,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Style> {
    // A card tells it by its ground.
    if viewer.stops.get(stop).is_some_and(|stop| stop.card) {
        return None;
    }
    let hit = Hit::Plugin(at.spot, PluginHit::Stop(stop));
    let does = viewer.stops.get(stop).is_some_and(|s| s.action.is_some() || !s.more.is_empty());
    let pointed = points_at(stop, at, ctx);
    if does {
        hits.add(row, hit);
    }
    let style = if viewer.is_chosen(stop) {
        if at.focused { ctx.theme.highlight } else { ctx.theme.highlight_dim }
    } else if pointed {
        fill(viewer, stop, row, ctx.theme.hover, at, buf, ctx);
        return None;
    } else {
        return None;
    };
    fill(viewer, stop, row, style, at, buf, ctx);
    Some(style)
}

/// The button of a row's menu, while the row is selected or pointed at.
fn more_button(
    viewer: &PluginViewer,
    stop: usize,
    text: &mut Row,
    at: PluginArea,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    // In a card, and on what opens as one, a right click is enough: nothing moves
    // where the user points.
    if viewer.stops.get(stop).is_none_or(|stop| stop.more.is_empty() || stop.opens)
        || viewer.card_with(stop).is_some()
    {
        return;
    }
    let hit = Hit::Plugin(at.spot, PluginHit::More(stop));
    let pointed = ctx.hovered(hit) || ctx.hovered(Hit::Plugin(at.spot, PluginHit::Stop(stop)));
    if (pointed || viewer.is_chosen(stop))
        && let Some(x) = text.reserve(ICON_BUTTON)
    {
        Button::new("…", hit, ctx).draw(buf, x, text.area.y, ctx, hits);
    }
}

/// What lies over a row's text: the highlight's colour, and the spinner
/// while what it does runs.
fn finish(
    viewer: &PluginViewer,
    stop: usize,
    row: Rect,
    lit: Option<Style>,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    if let Some(style) = lit {
        lift_text(buf, row, style);
    }
    if viewer.acting == Some(stop) {
        // What opens as a card has its amount at the end.
        let opens = viewer.stops.get(stop).is_some_and(|stop| stop.opens);
        let x = if opens { row.x } else { row.right().saturating_sub(2) };
        put(buf, x, row.y, ctx.spinner, tone_style(PluginTone::Busy, ctx), row.right());
    }
}

/// The cells of a table's line, each with whether it is a number.
fn cells<'a>(
    viewer: &PluginViewer,
    block: usize,
    texts: impl Iterator<Item = (&'a str, bool)>,
    row: Rect,
    style: Style,
    buf: &mut Buffer,
) {
    let mut x = row.x + SIGN;
    for (width, (text, number)) in viewer.columns[block].iter().zip(texts) {
        let text = truncate(text, usize::from(*width));
        let before = if number { width.saturating_sub(text_width(&text)) } else { 0 };
        put(buf, x + before, row.y, &text, style, row.right());
        x += width + GAP;
    }
}

/// How far something is: its title, a bar and how much of it is done.
fn bar(title: Option<&str>, done: Option<f32>, row: Rect, buf: &mut Buffer, ctx: &ViewContext<'_>) {
    let right = row.right().saturating_sub(SIGN);
    let mut x = row.x + SIGN;
    if let Some(title) = title {
        x = put(buf, x, row.y, title, Style::new(), right).right() + GAP;
    }
    let accent = Style::new().fg(ctx.theme.accent);
    let Some(done) = done else {
        let spinner = put(buf, x, row.y, ctx.spinner, accent, right);
        put(buf, spinner.right() + 1, row.y, "Under way", ctx.theme.muted, right);
        return;
    };
    let done = done.clamp(0.0, 1.0);
    let mut text = Row::new(row, x, right).min_label(0);
    text.column(buf, 4, &format!("{:.0}%", done * 100.0), ctx.theme.muted, Align::Right);
    let room = text.label_end().saturating_sub(x);
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "from 0 to 1")]
    let filled = (f32::from(room) * done).round() as u16;
    put(buf, x, row.y, &"━".repeat(usize::from(filled)), accent, x + filled);
    let rest = "─".repeat(usize::from(room - filled));
    put(buf, x + filled, row.y, &rest, ctx.theme.border.remove_modifier(Modifier::BOLD), x + room);
}

#[cfg(test)]
mod tests {
    use crossterm::event::KeyModifiers;
    use protocol::{PluginAmount, PluginChoice};

    use super::*;

    fn row(title: &str, detail: Option<&str>) -> PluginRow {
        PluginRow {
            title: title.into(),
            detail: detail.map(Into::into),
            action: Some(title.to_lowercase()),
            ..PluginRow::default()
        }
    }

    fn button(title: &str) -> PluginAction {
        PluginAction { title: title.into(), action: title.to_lowercase() }
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn viewer(blocks: Vec<PluginBlock>, width: u16) -> PluginViewer {
        let mut viewer = PluginViewer::default();
        viewer.show(Arc::new(PluginContent::Blocks(blocks)));
        viewer.lay_out(width);
        viewer
    }

    fn list(rows: Vec<PluginRow>) -> PluginBlock {
        PluginBlock::List { rows, empty: None, follow: None }
    }

    #[test]
    fn details_go_below_the_titles_where_one_has_no_room() {
        let rows = || vec![row("One", Some("a")), row("A longer title", Some("a detail"))];
        assert_eq!(viewer(vec![list(rows())], 40).lines.len(), 2);
        assert_eq!(viewer(vec![list(rows())], 20).lines.len(), 2, "short ones stay beside");
        let rows = vec![row("One", Some("a")), row("A longer title", Some("some detail"))];
        let narrow = viewer(vec![list(rows)], 20);
        assert_eq!(narrow.lines.len(), 3, "a short one does so next to a long one");
        assert_eq!(narrow.stops[1].lines, 1..3);
    }

    /// Draws `viewer` as far as it matters for where it is scrolled to; the
    /// lines that stay, and the first and last of the others.
    fn scrolled(viewer: &mut PluginViewer, height: u16) -> (usize, usize, usize) {
        let area = Rect::new(0, 0, 40, height);
        let (rest, first) = viewer.scroll_in(area, Rect::new(39, 0, 1, height));
        let last = (first + usize::from(rest.height)).min(viewer.lines.len()) - 1;
        (usize::from(rest.y), first, last)
    }

    fn chat(of: &str, rows: usize) -> Vec<PluginBlock> {
        let rows = (0..rows).map(|n| row(&format!("Row {n}"), None)).collect();
        let search = protocol::PluginSearch {
            text: String::new(),
            hint: None,
            found: None,
            action: "search".into(),
        };
        vec![
            PluginBlock::Filters { search: Some(search), choices: Vec::new() },
            PluginBlock::List { rows, empty: None, follow: Some(of.into()) },
        ]
    }

    fn show(viewer: &mut PluginViewer, blocks: Vec<PluginBlock>) {
        viewer.show(Arc::new(PluginContent::Blocks(blocks)));
        viewer.lay_out(40);
    }

    #[test]
    fn a_list_like_a_chat_stays_at_its_end_until_the_user_scrolls_away() {
        let mut viewer = viewer(chat("a", 30), 40);
        let end = |viewer: &PluginViewer| viewer.lines.len() - 1;
        let at = scrolled(&mut viewer, 12).2;
        assert_eq!(at, end(&viewer), "begins there");
        show(&mut viewer, chat("a", 31));
        let at = scrolled(&mut viewer, 12).2;
        assert_eq!(at, end(&viewer), "stays there");

        viewer.scroll.by(-5);
        let (_, first, _) = scrolled(&mut viewer, 12);
        show(&mut viewer, chat("a", 32));
        assert_eq!(scrolled(&mut viewer, 12).1, first, "does not move below the user");

        viewer.scroll.by(100);
        scrolled(&mut viewer, 12);
        show(&mut viewer, chat("a", 33));
        let at = scrolled(&mut viewer, 12).2;
        assert_eq!(at, end(&viewer), "follows again");

        viewer.scroll.by(-20);
        scrolled(&mut viewer, 12);
        show(&mut viewer, chat("b", 40));
        let at = scrolled(&mut viewer, 12).2;
        assert_eq!(at, end(&viewer), "another begins at its end");
    }

    #[test]
    fn the_field_to_search_stays_in_view_where_there_is_room() {
        let mut viewer = viewer(chat("a", 30), 40);
        let (pinned, first, _) = scrolled(&mut viewer, 12);
        assert_eq!(pinned, viewer.head);
        assert!(pinned > 0 && first > pinned);
        assert_eq!(scrolled(&mut viewer, 4).0, 0, "not in a low view");
    }

    #[test]
    fn a_heading_opens_and_closes_what_it_names() {
        let heading = PluginBlock::Heading {
            text: "Today".into(),
            icon: None,
            detail: Some("2 prompts".into()),
            expanded: Some(true),
            status: None,
            level: 0,
            action: Some("today".into()),
        };
        let viewer = viewer(vec![heading, list(vec![row("One", None)])], 40);
        assert_eq!(viewer.stops[0].action.as_deref(), Some("today"));
        assert_eq!((viewer.stops[0].level, viewer.stops[1].level), (0, 1));
    }

    #[test]
    fn rows_below_a_heading_within_another_belong_to_that_one() {
        let heading = |text: &str, expanded, level| PluginBlock::Heading {
            text: text.into(),
            icon: None,
            detail: None,
            expanded,
            status: None,
            level,
            action: expanded.map(|_| text.into()),
        };
        let blocks = vec![
            heading("Today", Some(true), 0),
            heading("10:00", None, 1),
            list(vec![row("One", None)]),
        ];
        assert_eq!(viewer(blocks, 40).stops[1].level, 1);
    }

    #[test]
    fn the_day_stays_in_view_while_its_rows_scroll() {
        let day = |text: &str| day(text, true);
        let time = PluginBlock::Heading {
            text: "10:00".into(),
            icon: None,
            detail: None,
            expanded: None,
            status: None,
            level: 1,
            action: None,
        };
        let rows = || list((0..9).map(|n| row(&format!("Row {n}"), None)).collect());
        let field = chat("a", 0).remove(0);
        let blocks = vec![field, day("Monday"), rows(), time, rows(), day("Tuesday"), rows()];
        let mut viewer = viewer(blocks, 40);
        // The field and a blank line; Monday, 19 lines, its end and a blank one.
        let named = |viewer: &mut PluginViewer, offset: usize| {
            viewer.scroll.offset = offset;
            let (pinned, first, _) = scrolled(viewer, 8);
            assert_eq!((pinned, first), (2, 2 + offset));
            let Some(Line::Heading { stop: Some(stop), .. }) = viewer.named_by(first) else {
                return None;
            };
            Some(viewer.stops[*stop].title.clone())
        };
        assert_eq!(named(&mut viewer, 0), None, "it is there itself");
        assert_eq!(named(&mut viewer, 1).as_deref(), Some("Monday"));
        assert_eq!(named(&mut viewer, 10).as_deref(), Some("Monday"), "a time is a part of it");
        assert_eq!(named(&mut viewer, 22), None, "the next one takes its place");
        assert_eq!(named(&mut viewer, 23).as_deref(), Some("Tuesday"));
        assert_eq!(viewer.choose(1), PluginOutcome::Act("Monday".into()));
        assert_eq!(scrolled(&mut viewer, 8).1, 2, "to close it, it is gone to");
    }

    fn card(title: &str, text: &str) -> PluginRow {
        PluginRow {
            card: true,
            text: Some(text.into()),
            expanded: Some(true),
            action: Some(title.into()),
            ..row(title, Some("2 min"))
        }
    }

    fn day(text: &str, expanded: bool) -> PluginBlock {
        PluginBlock::Heading {
            text: text.into(),
            icon: None,
            detail: Some("2 prompts · $3".into()),
            expanded: Some(expanded),
            status: None,
            level: 0,
            action: Some(text.into()),
        }
    }

    #[test]
    fn what_is_open_stands_in_a_frame_and_apart_from_what_is_closed() {
        let time = |text: &str| PluginBlock::Heading {
            text: text.into(),
            icon: None,
            detail: None,
            expanded: None,
            status: None,
            level: 1,
            action: None,
        };
        let of = |title: &str| list(vec![row(title, None)]);
        let blocks = vec![
            day("1", false),
            day("2", false),
            day("3", true),
            time("10:00"),
            of("One"),
            time("12:00"),
            of("Two"),
            day("4", true),
            of("Three"),
            day("5", false),
        ];
        let viewer = viewer(blocks, 40);
        let shown = viewer.lines.iter().map(|line| match line {
            // Titles in a frame stand where its name does, counted from within.
            Line::Heading { block, x, .. } => match viewer.block(*block) {
                Some(PluginBlock::Heading { text, .. }) => format!("{text} {x}"),
                other => panic!("{other:?}"),
            },
            Line::Row { x, .. } => format!("row {x}"),
            Line::End => "end".into(),
            Line::Blank => String::new(),
            other => panic!("{other:?}"),
        });
        assert_eq!(
            shown.collect::<Vec<_>>(),
            [
                "1 1", "2 1", "", "3 1", "10:00 1", "row 1", "12:00 1", "row 1", "end", "", "4 1",
                "row 1", "end", "", "5 1"
            ]
        );
        assert_eq!(viewer.sections, [3..9, 10..13]);
    }

    #[test]
    fn all_days_tell_the_same() {
        let days = || vec![day("Wed 30 Sep", false), day("Today", true)];
        let parts = |width| viewer(days(), width).parts;
        // `2 prompts · $3` beside the longest name, and what is around it.
        let room = SIGN + LEVEL + 10 + GAP + 14 + SIGN + plugin_section::AROUND;
        assert_eq!((parts(room), parts(room - 1), parts(room - 9)), (2, 1, 1));
        assert_eq!(first_parts("2 prompts · $3", 2), "2 prompts · $3");
        assert_eq!(first_parts("2 prompts · $3", 1), "2 prompts");
    }

    #[test]
    fn only_the_row_that_is_chosen_is_open() {
        let rows = |open: Option<usize>| vec![cards(open)];
        let press = |viewer: &mut PluginViewer, code| viewer.key(key(code));
        let mut viewer = viewer(rows(None), 40);
        assert_eq!(viewer.choose(1), PluginOutcome::Act("Row 1".into()));
        show(&mut viewer, rows(Some(1)));
        assert_eq!(press(&mut viewer, KeyCode::Down), PluginOutcome::Close("fold 1".into()));
        assert_eq!(press(&mut viewer, KeyCode::Down), PluginOutcome::None, "once");
        show(&mut viewer, rows(None));
        assert_eq!(viewer.selected, Some(3));
        // What a card only tells is passed over.
        let mut told = rows(Some(1));
        if let PluginBlock::List { rows, .. } = &mut told[0] {
            rows.insert(2, PluginRow { level: 1, action: None, ..row("Tokens", None) });
        }
        show(&mut viewer, told);
        viewer.choose(1);
        press(&mut viewer, KeyCode::Down);
        assert_eq!(viewer.stops[viewer.selected.unwrap()].title, "Row 2");
        show(&mut viewer, rows(None));
        // The menu of another one leaves it open, and one that opens from
        // there is chosen.
        viewer.choose(1);
        show(&mut viewer, rows(Some(1)));
        viewer.menu(3);
        assert_eq!(viewer.selected, Some(1));
        show(&mut viewer, rows(Some(3)));
        assert_eq!(viewer.selected, Some(3));
    }

    #[test]
    fn a_card_holds_a_row_with_all_that_is_in_it() {
        let part = |title: &str, status| PluginRow { level: 1, status, ..row(title, None) };
        let rows = vec![
            row("Before", None),
            card("One", "One and more"),
            part("Heading", Some(PluginTone::Quiet)),
            part("Tokens", None),
            row("After", None),
        ];
        let viewer = viewer(vec![list(rows)], 40);
        let shown = viewer.lines.iter().map(|line| match line {
            Line::Row { row, .. } => row.to_string(),
            Line::Said { text, .. } => text.clone(),
            Line::Detail { .. } => "detail".into(),
            Line::Blank => String::new(),
            other => panic!("{other:?}"),
        });
        assert_eq!(
            shown.collect::<Vec<_>>(),
            ["0", "One and more", "", "2", "", "3", "detail", "4"]
        );
        assert_eq!(viewer.cards, [Card { lines: 1..7, stop: 1 }]);
        assert_eq!(viewer.stops[1].lines, 1..7);
    }

    /// Rows that open as cards, `open` one of them.
    fn cards(open: Option<usize>) -> PluginBlock {
        let row = |n: usize| PluginRow {
            fold: Some(format!("fold {n}")),
            expanded: Some(open == Some(n)),
            ..card(&format!("Row {n}"), "One")
        };
        list((0..4).map(row).collect())
    }

    #[test]
    fn a_click_opens_a_card_and_another_closes_it() {
        let mut viewer = viewer(vec![cards(None)], 40);
        let act = |action: &str| PluginOutcome::Act(action.into());
        assert_eq!(viewer.click(1, false), act("Row 1"));
        show(&mut viewer, vec![cards(Some(1))]);
        assert_eq!(viewer.click(1, false), act("fold 1"));
        assert!(viewer.is_chosen(1));
        show(&mut viewer, vec![cards(None)]);
        assert!(!viewer.is_chosen(1), "the user is done with it");
        show(&mut viewer, vec![cards(None)]);
        assert!(!viewer.is_chosen(1), "also once there is news");
        // Keys go on from there, and need to show where they are.
        viewer.key(key(KeyCode::Down));
        assert!(viewer.is_chosen(2));
        assert_eq!(viewer.key(key(KeyCode::Enter)), act("Row 2"));
        show(&mut viewer, vec![cards(Some(2))]);
        assert_eq!(viewer.key(key(KeyCode::Enter)), act("fold 2"));
        show(&mut viewer, vec![cards(None)]);
        assert!(viewer.is_chosen(2));
    }

    #[test]
    fn a_click_that_leads_to_another_page_leaves_nothing_chosen_there() {
        let page = |names: [&str; 3]| vec![list(names.map(|name| row(name, None)).into())];
        let mut viewer = viewer(page(["A task", "Another", "The last"]), 40);
        viewer.click(1, false);
        show(&mut viewer, page(["A commit", "Another one", "The first"]));
        assert!((0..3).all(|stop| !viewer.is_chosen(stop)));
        // Keys go on from there.
        viewer.key(key(KeyCode::Down));
        assert!(viewer.is_chosen(2));
    }

    #[test]
    fn what_the_user_chose_waits_for_what_they_wrote_but_not_for_ever() {
        let note = |text: &str| {
            let (id, action) = ("1".to_owned(), "write".to_owned());
            PluginBlock::Editor(PluginEditor {
                id,
                action,
                text: text.into(),
                ..Default::default()
            })
        };
        let leave = || Chosen { action: "leave".into(), text: None };
        let mut viewer = viewer(vec![note("a")], 40);
        assert_eq!(viewer.when_told(leave()), Some(leave()));
        viewer.key(key(KeyCode::Char('b')));
        assert!(viewer.change().is_some());
        assert_eq!((viewer.when_told(leave()), viewer.ready()), (None, None));
        assert_eq!((viewer.told("1", Told::Taken), viewer.ready()), (None, Some(leave())));
        // It failed: they get on, and with the next choice it is told again.
        viewer.key(key(KeyCode::Char('c')));
        assert!(viewer.change().is_some());
        assert_eq!(viewer.told("1", Told::Failed), None);
        assert_eq!((viewer.change(), viewer.when_told(leave())), (None, None));
        assert!(viewer.change().is_some());
        assert_eq!(viewer.told("1", Told::Failed), Some(leave()));
        // Another one shows: it is tried once more, and holds up nothing then.
        show(&mut viewer, vec![list(vec![row("Back", None)])]);
        assert!(viewer.change().is_some());
        viewer.told("1", Told::Stale);
        assert_eq!(viewer.when_told(leave()), Some(leave()));
        // The plugin has it by itself: there is nothing left to tell.
        show(&mut viewer, vec![note("a")]);
        viewer.key(key(KeyCode::Char('b')));
        assert!(viewer.change().is_some());
        assert_eq!((viewer.told("1", Told::Stale), viewer.when_told(leave())), (None, None));
        show(&mut viewer, vec![note("ab")]);
        assert_eq!((viewer.change(), viewer.ready()), (None, Some(leave())));
    }

    #[test]
    fn nothing_is_chosen_beside_a_text() {
        let back = || list(vec![row("Back", None)]);
        let mut viewer = viewer(vec![back()], 40);
        viewer.key(key(KeyCode::Down));
        assert!(viewer.is_chosen(0));
        let text = PluginEditor { id: "1".into(), ..PluginEditor::default() };
        show(&mut viewer, vec![back(), PluginBlock::Editor(text)]);
        assert!(!viewer.is_chosen(0), "the keys are the text's");
        show(&mut viewer, vec![back()]);
        assert!(viewer.is_chosen(0));
    }

    #[test]
    fn a_card_that_opens_by_itself_is_chosen_and_comes_into_view() {
        let rows = |open: Option<usize>| {
            let row = |n| PluginRow { expanded: Some(open == Some(n)), ..card(&n.to_string(), "") };
            vec![list((0..30).map(row).collect())]
        };
        let mut viewer = viewer(rows(None), 40);
        scrolled(&mut viewer, 10);
        show(&mut viewer, rows(Some(29)));
        let (_, first, _) = scrolled(&mut viewer, 10);
        assert_eq!(viewer.selected, Some(29));
        assert!((first..first + 10).contains(&viewer.stops[29].lines.start));
    }

    #[test]
    fn a_list_followed_stays_at_its_end_while_its_last_card_grows() {
        let blocks = |parts: usize| {
            let mut rows: Vec<_> = (0..20).map(|n| row(&format!("Row {n}"), None)).collect();
            rows.push(card("Last", "Last"));
            rows.extend((0..parts).map(|n| PluginRow { level: 1, ..row(&format!("{n}"), None) }));
            let PluginBlock::List { empty, .. } = list(Vec::new()) else { unreachable!() };
            vec![PluginBlock::List { rows, empty, follow: Some("a".into()) }]
        };
        let mut viewer = viewer(blocks(0), 40);
        scrolled(&mut viewer, 20);
        for parts in [0, 5, 12] {
            show(&mut viewer, blocks(parts));
            viewer.selected = None;
            let (_, first, _) = scrolled(&mut viewer, 20);
            assert_eq!(first + 20, viewer.lines.len(), "{parts}");
        }
    }

    #[test]
    fn what_stands_before_amounts_ends_in_one_column() {
        let amount = |text: &str| Some(PluginAmount { text: text.into(), ..Default::default() });
        let words = "word ".repeat(12);
        let of = |open: bool, said: &str| PluginRow {
            amount: amount(said),
            expanded: Some(open),
            ..card("One", &words)
        };
        let part = PluginRow { level: 1, ..row("Tokens", None) };
        let lists = vec![
            list(vec![of(false, "$2"), of(true, "$2"), part]),
            list(vec![of(false, "$12.50")]),
        ];
        let viewer = viewer(lists, 40);
        assert_eq!(viewer.columns, [[6, 6], [6, 6]], "as wide as the widest of all");
        let widest = viewer.lines.iter().filter_map(|line| match line {
            Line::Said { text, x, .. } => Some(x + text_width(text)),
            _ => None,
        });
        assert!(widest.max().unwrap() <= 40 - SIGN - GAP - 6);
    }

    #[test]
    fn a_list_at_its_top_stays_there_when_something_opens() {
        let days = |open: bool| {
            let rows = open.then(|| list((0..30).map(|n| row(&format!("{n}"), None)).collect()));
            [day("Monday", false), day("Tuesday", open)].into_iter().chain(rows).collect()
        };
        let mut viewer = viewer(days(false), 40);
        scrolled(&mut viewer, 10);
        viewer.click(1, false);
        show(&mut viewer, days(true));
        assert_eq!(scrolled(&mut viewer, 10).1, 0, "Monday is still there");
    }

    #[test]
    fn a_card_shows_the_beginning_of_a_long_text_and_all_of_it_when_asked() {
        let text = (0..12).map(|n| format!("Line {n}")).collect::<Vec<_>>().join("\n");
        let mut viewer = viewer(vec![list(vec![card("Line 0", &text)])], 40);
        let said = |viewer: &PluginViewer| {
            viewer.lines.iter().filter(|line| matches!(line, Line::Said { .. })).count()
        };
        assert_eq!(said(&viewer), plugin_card::MOST_LINES);
        for lines in [12, plugin_card::MOST_LINES] {
            assert_eq!(viewer.choose(1), PluginOutcome::None);
            viewer.lay_out(40);
            assert_eq!((said(&viewer), viewer.selected), (lines, Some(0)));
        }
    }

    #[test]
    fn a_row_stays_where_it_is_when_a_card_above_it_closes() {
        let rows = |open: bool| {
            let mut rows: Vec<_> = (0..20).map(|n| row(&format!("Row {n}"), None)).collect();
            if open {
                rows[2] = card("Row 2", "One\nTwo\nThree");
            }
            vec![list(rows)]
        };
        let mut viewer = viewer(rows(true), 40);
        scrolled(&mut viewer, 10);
        viewer.scroll.offset = 8;
        scrolled(&mut viewer, 10);
        viewer.selected = Some(8);
        let at = |viewer: &PluginViewer| viewer.stops[8].lines.start - viewer.scroll.offset;
        let before = at(&viewer);
        show(&mut viewer, rows(false));
        scrolled(&mut viewer, 10);
        assert_eq!(at(&viewer), before);
    }

    #[test]
    fn a_title_that_is_cut_is_told_whole() {
        let rows = vec![row("One", Some("2m")), row("A longer title", Some("12m"))];
        let viewer = viewer(vec![list(rows)], 18);
        assert_eq!(viewer.cut_title(0), None);
        assert_eq!(viewer.cut_title(1), Some("A longer title"));
    }

    #[test]
    fn what_was_printed_is_broken_where_it_is_full() {
        assert_eq!(broken("one two", 5), ["one ", "two"]);
        assert_eq!(broken("one two", 3), ["one", "two"]);
        assert_eq!(broken("a/very/long/path", 9), ["a/very/lo", "ng/path"]);
        assert_eq!(broken("a very_long_word", 9), ["a very_lo", "ng_word"]);
        assert_eq!(broken("", 5), [""]);
        assert_eq!(broken("日本語", 4), ["日本", "語"]);
        let long = broken(&"x".repeat(99), 4);
        assert_eq!((long.len(), long.last().unwrap().as_str()), (MOST_BROKEN, "xxx…"));
    }

    #[test]
    fn a_tree_opens_and_closes_with_the_arrows() {
        let level = |title: &str, level, expanded| PluginRow {
            level,
            expanded,
            output: (level == 2).then(|| "one\n\ntwo".into()),
            ..row(title, None)
        };
        let rows = vec![
            level("Commit", 0, Some(true)),
            level("Job", 1, Some(true)),
            level("Step", 2, None),
            level("Other", 0, Some(false)),
        ];
        let mut viewer = viewer(vec![list(rows)], 40);
        assert_eq!(viewer.lines.len(), 7, "with three lines of output");
        assert_eq!(viewer.stops[2].lines, 2..6);
        viewer.key(key(KeyCode::End));
        assert_eq!(viewer.key(key(KeyCode::Left)), PluginOutcome::None);
        assert_eq!(viewer.key(key(KeyCode::Right)), PluginOutcome::Act("other".into()));
        viewer.key(key(KeyCode::Up));
        assert_eq!(viewer.key(key(KeyCode::Enter)), PluginOutcome::Act("step".into()));
        assert_eq!(viewer.key(key(KeyCode::Left)), PluginOutcome::None, "goes to its job");
        assert_eq!(viewer.key(key(KeyCode::Left)), PluginOutcome::Act("job".into()));
    }

    #[test]
    fn a_row_may_open_without_being_chosen() {
        let folds =
            PluginRow { expanded: Some(false), fold: Some("open".into()), ..row("A", None) };
        let mut viewer = viewer(vec![list(vec![folds])], 30);
        let act = |action: &str| PluginOutcome::Act(action.into());
        viewer.key(key(KeyCode::Down));
        assert_eq!(viewer.key(key(KeyCode::Right)), act("open"));
        assert_eq!(viewer.key(key(KeyCode::Enter)), act("a"));
        assert_eq!(viewer.fold(0), act("open"));
    }

    #[test]
    fn amounts_line_up_and_stay_beside_the_titles() {
        let amount = |text: &str| Some(PluginAmount { text: text.into(), ..Default::default() });
        let rows = vec![
            PluginRow { amount: amount("$12.50"), ..row("Quite a long title", Some("1 min")) },
            PluginRow { amount: amount("$2"), ..row("B", Some("1 min")) },
            PluginRow { amount: amount("$2"), ..row("C", None) },
        ];
        let wide = viewer(vec![list(rows.clone())], 40);
        assert_eq!((wide.lines.len(), &wide.columns), (3, &vec![vec![6, 6]]));
        let narrow = viewer(vec![list(rows)], 26);
        assert_eq!(narrow.lines.len(), 5, "without a detail there is nothing below");
        assert!(narrow.stops[0].cut && !narrow.stops[1].cut, "it ends where the amounts begin");
    }

    #[test]
    fn what_is_under_way_breathes_and_has_room_for_its_dot() {
        let working =
            |tone| PluginRow { detail_tone: tone, ..row("Shorter checkout", Some("working")) };
        assert_eq!(detail_text(&working(PluginTone::Busy)).unwrap(), "• working");
        assert_eq!(detail_text(&working(PluginTone::Warning)).unwrap(), "working");
        let lines = |tone, width| viewer(vec![list(vec![working(tone)])], width).lines.len();
        assert_eq!((lines(PluginTone::Plain, 27), lines(PluginTone::Busy, 29)), (1, 1));
        assert_eq!(lines(PluginTone::Busy, 28), 2);
        assert!(viewer(vec![list(vec![working(PluginTone::Busy)])], 40).is_busy());
        assert!(!viewer(vec![list(vec![working(PluginTone::Warning)])], 40).is_busy());
        // So does what is closed, for what is in it.
        let mut closed = day("Today", false);
        assert!(!viewer(vec![closed.clone()], 40).is_busy());
        if let PluginBlock::Heading { status, .. } = &mut closed {
            *status = Some(PluginTone::Busy);
        }
        assert!(viewer(vec![closed], 40).is_busy());
    }

    #[test]
    fn a_detail_too_long_loses_whole_parts() {
        let detail = "14:20 · 16 min · 6 files";
        assert_eq!(whole_parts(detail, 24), detail);
        assert_eq!(whole_parts(detail, 23), "14:20 · 16 min");
        assert_eq!(whole_parts(detail, 5), "14:20");
        assert_eq!(whole_parts(detail, 3), detail, "cut as any text");
    }

    #[test]
    fn keys_go_through_rows_and_buttons() {
        let buttons = PluginBlock::Buttons { buttons: vec![button("More"), button("Refresh")] };
        let mut viewer = viewer(vec![list(vec![row("A", None), row("B", None)]), buttons], 40);
        assert_eq!(viewer.key(key(KeyCode::Enter)), PluginOutcome::None, "nothing selected yet");
        viewer.key(key(KeyCode::Down));
        assert_eq!(viewer.key(key(KeyCode::Enter)), PluginOutcome::Act("a".into()));
        viewer.key(key(KeyCode::Down));
        viewer.key(key(KeyCode::Down));
        assert_eq!(viewer.key(key(KeyCode::Enter)), PluginOutcome::Act("more".into()));
        viewer.key(key(KeyCode::Right));
        assert_eq!(viewer.key(key(KeyCode::Enter)), PluginOutcome::Act("refresh".into()));
        viewer.key(key(KeyCode::Up));
        assert_eq!(viewer.key(key(KeyCode::Enter)), PluginOutcome::Act("b".into()));
        viewer.key(key(KeyCode::Right));
        assert_eq!(viewer.key(key(KeyCode::Enter)), PluginOutcome::Act("b".into()));
        viewer.key(key(KeyCode::End));
        viewer.key(key(KeyCode::Home));
        assert_eq!(viewer.key(key(KeyCode::Enter)), PluginOutcome::Act("a".into()));
        assert_eq!(viewer.key(key(KeyCode::Char('x'))), PluginOutcome::Leave);
    }

    #[test]
    fn keys_type_into_the_field_and_go_on_to_what_was_found() {
        let search = PluginSearch { action: "find".into(), ..PluginSearch::default() };
        let projects = ["shop", "docs", "site", "app", "api"].map(button).to_vec();
        let filters = PluginBlock::Filters {
            search: Some(search),
            choices: vec![
                PluginChoice {
                    title: "Time".into(),
                    options: vec![button("Week"), button("Month")],
                    chosen: Some(0),
                },
                PluginChoice { title: "Project".into(), options: projects, chosen: Some(2) },
            ],
        };
        let mut viewer = viewer(vec![filters, list(vec![row("A", None), row("B", None)])], 60);
        // From anywhere, as in the file browser.
        assert_eq!(viewer.key(key(KeyCode::Char('l'))), PluginOutcome::Search);
        assert_eq!(viewer.ask(), Some(("find".into(), "l".into())));
        assert_eq!(viewer.key(key(KeyCode::Char(' '))), PluginOutcome::Search);
        assert_eq!(viewer.ask(), None);
        viewer.answered();
        assert_eq!(viewer.ask(), Some(("find".into(), "l ".into())));
        assert_eq!(viewer.key(key(KeyCode::Enter)), PluginOutcome::None);
        assert_eq!(viewer.key(key(KeyCode::Enter)), PluginOutcome::Act("a".into()));
        assert_eq!(viewer.key(key(KeyCode::Char('/'))), PluginOutcome::None);
        // The choices are between the field and the rows.
        viewer.key(key(KeyCode::Down));
        assert_eq!(viewer.key(key(KeyCode::Enter)), PluginOutcome::Menu(1));
        viewer.key(key(KeyCode::Right));
        assert_eq!(viewer.key(key(KeyCode::Enter)), PluginOutcome::Menu(2));
        assert_eq!((viewer.chosen(2), viewer.chosen(3)), (Some(2), None));
        assert_eq!(viewer.paste("x"), PluginOutcome::Search);
    }

    #[test]
    fn keys_go_on_where_buttons_break_the_line() {
        let buttons =
            PluginBlock::Buttons { buttons: vec![button("Show more"), button("Refresh")] };
        let mut viewer = viewer(vec![buttons], 12);
        assert_eq!(viewer.lines.len(), 2);
        viewer.key(key(KeyCode::End));
        viewer.key(key(KeyCode::Left));
        assert_eq!(viewer.key(key(KeyCode::Enter)), PluginOutcome::Act("show more".into()));
    }

    #[test]
    fn the_selection_stays_on_its_row_when_others_come() {
        let mut viewer = viewer(vec![list(vec![row("A", None), row("B", None)])], 40);
        viewer.key(key(KeyCode::Down));
        viewer.key(key(KeyCode::Down));
        let rows = vec![row("New", None), row("A", None), row("B", None)];
        viewer.show(Arc::new(PluginContent::Blocks(vec![list(rows)])));
        viewer.lay_out(40);
        assert_eq!(viewer.key(key(KeyCode::Enter)), PluginOutcome::Act("b".into()));
        // Gone, it goes to what took its place.
        viewer.show(Arc::new(PluginContent::Blocks(vec![list(vec![row("C", None)])])));
        viewer.lay_out(40);
        assert_eq!(viewer.key(key(KeyCode::Enter)), PluginOutcome::Act("c".into()));
    }

    #[test]
    fn the_selection_stays_in_view_when_more_comes_above_it() {
        let rows = |count: usize| (0..count).map(|n| row(&format!("{n}"), None)).collect();
        let last = || row("Last", None);
        let mut viewer = viewer(vec![list(vec![last()])], 40);
        let draws = |viewer: &mut PluginViewer| {
            viewer.lay_out(40);
            let stop = viewer.stops[viewer.selected.unwrap()].lines.clone();
            let first = viewer.scroll.layout_lines(
                5,
                Rect::default(),
                viewer.lines.len(),
                Some(stop.clone()),
            );
            (first..first + 5).contains(&stop.start)
        };
        viewer.key(key(KeyCode::Down));
        assert!(draws(&mut viewer));
        let content = |mut before: Vec<PluginRow>| {
            before.push(last());
            Arc::new(PluginContent::Blocks(vec![list(before)]))
        };
        viewer.show(content(rows(20)));
        assert!(draws(&mut viewer));
        // Not where the user looks elsewhere.
        viewer.scroll.by(-20);
        assert!(!draws(&mut viewer));
        viewer.show(content(rows(30)));
        assert!(!draws(&mut viewer));
    }

    #[test]
    fn a_row_without_an_action_opens_its_menu() {
        let more = PluginRow { action: None, actions: vec![button("Close")], ..row("A", None) };
        let mut viewer = viewer(vec![list(vec![more, row("B", None)])], 40);
        viewer.key(key(KeyCode::Down));
        assert_eq!(viewer.key(key(KeyCode::Enter)), PluginOutcome::Menu(0));
        assert_eq!(viewer.key(key(KeyCode::Char(' '))), PluginOutcome::Menu(0));
        assert_eq!(viewer.menu(0), [button("Close")]);
        viewer.key(key(KeyCode::Down));
        assert_eq!(viewer.key(key(KeyCode::Char(' '))), PluginOutcome::None);
    }

    #[test]
    fn numbers_at_the_end_of_a_table_stand_at_the_right() {
        let table = |titles: &[(&str, bool)]| PluginBlock::Table {
            columns: titles
                .iter()
                .map(|(title, number)| PluginColumn { title: (*title).into(), number: *number })
                .collect(),
            rows: Vec::new(),
        };
        let numbers = table(&[("Task", false), ("Hours", true), ("Cost", true)]);
        let viewer = viewer(vec![numbers, table(&[("Task", false), ("Who", false)])], 42);
        assert_eq!(viewer.columns, [vec![27, 5, 4], vec![4, 3]]);
    }

    #[test]
    fn wide_columns_give_way_first_and_the_last_are_left_out() {
        let texts = |widths: &[u16], room| shrunk(widths.to_vec(), &[], room);
        assert_eq!(texts(&[5, 10], 40), [5, 10]);
        assert_eq!(texts(&[5, 40, 30], 45), [5, 18, 18]);
        assert_eq!(texts(&[30, 20, 20], 33), [24, 7]);
        assert_eq!(texts(&[20, 20, 20], 15), [15]);
        assert_eq!(texts(&[40, 7, 7, 5], 42), [24, 7, 7]);
        assert_eq!(texts(&[50], 10), [10]);
        assert_eq!(texts(&[], 10), Vec::<u16>::new());
    }

    #[test]
    fn a_number_is_whole_or_left_out() {
        let numbers = |number: bool| PluginColumn { title: String::new(), number };
        let columns = [false, false, true, true].map(numbers);
        let fit = |room| shrunk(vec![40, 20, 7, 9], &columns, room);
        assert_eq!(fit(90), [40, 20, 7, 9]);
        assert_eq!(fit(60), [24, 14, 7, 9]);
        assert_eq!(fit(52), [24, 6, 7, 9]);
        assert_eq!(fit(51), [24, 16, 7]);
    }
}
