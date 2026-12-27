//! What a plugin shows, in the tools panel or in a tab of its own: the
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
//! What narrows it down is in [`plugin_filters`].
//!
//! Rows and buttons are what the user can choose: with a click, or with the
//! arrows and Enter; Right and Left open and close a row. What else a row can
//! do is its menu: a right click, or Space. Where there is a field to search
//! in, other keys type into it, and `/` goes there.

use std::{ops::Range, sync::Arc};

use crossterm::event::{KeyCode, KeyEvent};
use model::ProjectColor;
use protocol::{
    PluginAction, PluginBlock, PluginColumn, PluginContent, PluginId, PluginPoint, PluginRow,
    PluginSearch, PluginTone,
};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Color, Modifier, Style},
};
use unicode_width::UnicodeWidthChar;

use super::{
    Align, Button, Row, ViewContext, fill_rounded, letter_tile, lift_text, list_scrollbar,
    plugin_chart,
    plugin_filters::{self, Place, Search, Typed},
    put,
    sheet::tab_sheet,
    text_width, truncate, wrap,
};
use crate::{
    hit::{Hit, HitMap, PluginHit, PluginSpot},
    widgets::ListScroll,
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
/// The most lines one line of it takes.
const MOST_BROKEN: usize = 5;
/// Widest a detail is that always stays beside its title, such as a time.
const SHORT_DETAIL: u16 = 8;
/// Columns between a table's columns, and the fewest one shrinks to.
const GAP: u16 = 2;
const MIN_COLUMN: u16 = 6;
/// The same of a table's first column.
const MIN_FIRST_COLUMN: u16 = 16;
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
    /// Its title has no room for all of it.
    cut: bool,
}

/// A line of the content, by what it shows. Blocks, rows and stops are by
/// their index.
#[derive(Debug, Clone, PartialEq)]
enum Line {
    Blank,
    Heading {
        block: usize,
    },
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
    /// To open the menu of this stop.
    Menu(usize),
    /// To ask the plugin for what the field says now.
    Search,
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
    /// The widths of each table's columns, by its block.
    columns: Vec<Vec<u16>>,
    /// The width it is laid out for.
    width: Option<u16>,
    selected: Option<usize>,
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
}

impl PluginViewer {
    /// Shows `content` in place of what showed; the selection stays on what
    /// is called the same.
    pub fn show(&mut self, content: Arc<PluginContent>) {
        self.moves = moves(&content);
        self.content = Some(content);
        let typing = self.typing();
        if let Some(search) = field_of(self.content.as_deref()) {
            self.search.show(search, typing);
        }
        self.width = None;
    }

    /// Whether it needs frames for its spinners.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        self.moves || self.acting.is_some()
    }

    /// The list, for the wheel and its scrollbar, with how many lines it has.
    pub fn list(&mut self) -> (&mut ListScroll, usize) {
        (&mut self.scroll, self.lines.len())
    }

    /// What was chosen, the stop selected or from its menu, is on its way.
    pub fn acts(&mut self) {
        self.acting = self.selected;
    }

    /// What was chosen is done.
    pub fn acted(&mut self) {
        self.acting = None;
    }

    /// Chooses `stop`; what it does, if it does something.
    pub fn choose(&mut self, stop: usize) -> PluginOutcome {
        let Some(chosen) = self.stops.get(stop) else { return PluginOutcome::None };
        self.selected = Some(stop);
        if self.field == Some(stop) {
            return PluginOutcome::None;
        }
        match &chosen.action {
            Some(action) => PluginOutcome::Act(action.clone()),
            None if chosen.more.is_empty() => PluginOutcome::None,
            None => PluginOutcome::Menu(stop),
        }
    }

    /// The menu of `stop`, which is selected.
    pub fn menu(&mut self, stop: usize) -> &[PluginAction] {
        let Some(chosen) = self.stops.get(stop) else { return &[] };
        self.selected = Some(stop);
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

    /// Pastes into the field; whether there is one.
    pub fn paste(&mut self, text: &str) -> bool {
        let Some(field) = self.field else { return false };
        self.select(field);
        self.search.insert(text);
        true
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
        if self.typing() {
            return self.type_key(key);
        }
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
            None => (!self.stops.is_empty()).then_some(0),
            Some(at) if by > 0 => (at + 1..self.stops.len()).find(|stop| line(*stop) != line(at)),
            // The first one of the line before.
            Some(at) => (0..at).rev().find(|stop| line(*stop) != line(at)).map(|above| {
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
            return self.choose(at);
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
        let line = to(from.map_or(self.scroll.offset, |stop| stop.lines.start));
        let after = self.stops.iter().position(|stop| stop.lines.start >= line);
        match after.or(self.stops.len().checked_sub(1)) {
            Some(stop) => self.select(stop),
            None => self.scroll.offset = line.min(self.lines.len()),
        }
    }

    fn select(&mut self, stop: usize) {
        self.selected = Some(stop);
        if stop == 0 {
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
        let seen = self.scroll.offset..self.scroll.offset + self.scroll.page();
        if before.is_some_and(|stop| seen.contains(&stop.lines.start)) {
            self.scroll.reveal();
        }
        let before = before.map(|stop| (stop.title.clone(), self.selected.unwrap_or(0)));
        let typing = self.typing();
        self.width = Some(width);
        self.acting = None;
        (self.lines, self.stops, self.columns) = match self.content.as_deref() {
            Some(PluginContent::Blocks(blocks)) => Layout::of(blocks, width).done(),
            Some(PluginContent::Failed(_)) | None => Default::default(),
        };
        self.field = self.lines.iter().find_map(|line| match line {
            Line::Search { stop, .. } => Some(*stop),
            _ => None,
        });
        if typing && self.field.is_some() {
            self.selected = self.field;
            return;
        }
        self.selected = before.and_then(|(title, at)| {
            // The one of that name nearest to where it was.
            let same = self.stops.iter().enumerate().filter(|(_, stop)| stop.title == title);
            let same = same.min_by_key(|(index, _)| index.abs_diff(at)).map(|(index, _)| index);
            same.or(self.stops.len().checked_sub(1).map(|last| at.min(last)))
        });
    }

    fn block(&self, index: usize) -> Option<&PluginBlock> {
        match self.content.as_deref() {
            Some(PluginContent::Blocks(blocks)) => blocks.get(index),
            _ => None,
        }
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

fn moves(content: &PluginContent) -> bool {
    let PluginContent::Blocks(blocks) = content else { return false };
    blocks.iter().any(|block| match block {
        PluginBlock::List { rows, .. } => {
            rows.iter().any(|row| row.status == Some(PluginTone::Busy))
        }
        PluginBlock::Progress { done, .. } => done.is_none(),
        _ => false,
    })
}

/// Laying blocks out.
struct Layout {
    width: u16,
    lines: Vec<Line>,
    stops: Vec<Stop>,
    columns: Vec<Vec<u16>>,
}

impl Layout {
    fn of(blocks: &[PluginBlock], width: u16) -> Self {
        let mut layout = Self { width, lines: Vec::new(), stops: Vec::new(), columns: Vec::new() };
        for (index, block) in blocks.iter().enumerate() {
            // Blocks stand apart, but for a heading and what it names.
            let headed = index > 0 && matches!(blocks[index - 1], PluginBlock::Heading { .. });
            if index > 0 && !headed {
                layout.lines.push(Line::Blank);
            }
            layout.columns.push(Vec::new());
            layout.add(index, block);
        }
        layout
    }

    fn done(self) -> (Vec<Line>, Vec<Stop>, Vec<Vec<u16>>) {
        (self.lines, self.stops, self.columns)
    }

    fn add(&mut self, index: usize, block: &PluginBlock) {
        match block {
            PluginBlock::Heading { .. } => self.lines.push(Line::Heading { block: index }),
            PluginBlock::Text { text, tone } => self.text(text, *tone),
            PluginBlock::List { rows, empty } => {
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
                self.columns[index] = shrunk(widths, room);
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
                let (beside, _) = plugin_chart::tiles(figures, self.width.saturating_sub(2 * SIGN));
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

    fn rows(&mut self, block: usize, rows: &[PluginRow]) {
        // In a tree every row has room for an arrow, so that signs line up.
        let arrow = if rows.iter().any(|row| row.expanded.is_some()) { LEVEL } else { 0 };
        let start = |row: &PluginRow| SIGN + LEVEL * u16::from(row.level) + arrow;
        let detail = |row: &PluginRow| row.detail.as_deref().map_or(0, text_width);
        let needs = |row: &PluginRow, detail: u16| {
            let gap = if detail > 0 { GAP } else { 0 };
            title_start(start(row), row) + text_width(&row.title) + gap + detail + SIGN
        };
        // Details line up: long ones below their titles as soon as one has no
        // room beside it. Short ones stay, and the title gives way.
        let widest = rows.iter().map(detail).max().unwrap_or(0);
        let stacked =
            widest > SHORT_DETAIL && rows.iter().any(|row| needs(row, detail(row)) > self.width);
        for (at, row) in rows.iter().enumerate() {
            let x = start(row);
            let below = stacked && detail(row) > SHORT_DETAIL;
            let beside = if below { 0 } else { detail(row) };
            let stop = self.stop(&row.title, row.action.as_ref(), &row.actions, below);
            self.lines.push(Line::Row { block, row: at, stop, x, stacked: below });
            if below {
                self.lines.push(Line::Detail { block, row: at, stop, x });
            }
            if let Some(output) = &row.output {
                let tone = row.status.unwrap_or(PluginTone::Quiet);
                let room = usize::from(self.width.saturating_sub(OUTPUT + LEVEL + SIGN));
                let lines = output.lines().enumerate().flat_map(|(at, line)| {
                    broken(line, room).into_iter().map(move |text| (at == 0, text))
                });
                self.lines.extend(lines.map(|(first, text)| Line::Output { text, tone, first }));
            }
            let end = self.lines.len();
            let stop = &mut self.stops[stop];
            (stop.level, stop.expanded) = (row.level, row.expanded);
            stop.cut = needs(row, beside) > self.width;
            stop.lines.end = end;
        }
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
            cut: false,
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
            next.push(symbol);
            lines.push(next);
        }
    }
    lines
}

/// Where the title of a row starts that starts at `x`: after its sign.
fn title_start(x: u16, row: &PluginRow) -> u16 {
    if row.status.is_some() { x + TEXT - SIGN } else { x }
}

/// `widths` of columns made to fit `room` with the gaps between them: the
/// widest give way first, but the first, which says what a line is, stays
/// readable. Those without room at the end are left out.
fn shrunk(mut widths: Vec<u16>, room: u16) -> Vec<u16> {
    let gaps = |count: usize| GAP * u16::try_from(count.saturating_sub(1)).unwrap_or(u16::MAX);
    let least = |widths: &[u16]| {
        let least = widths.iter().enumerate().map(|(at, width)| {
            u32::from(*width.min(if at == 0 { &MIN_FIRST_COLUMN } else { &MIN_COLUMN }))
        });
        least.sum::<u32>() + u32::from(gaps(widths.len()))
    };
    while widths.len() > 1 && least(&widths) > u32::from(room) {
        widths.pop();
    }
    let room = room.saturating_sub(gaps(widths.len()));
    let fits = widest_that_fits(&widths, room);
    match widths.split_first() {
        Some((first, rest)) if !rest.is_empty() && fits < MIN_FIRST_COLUMN.min(*first) => {
            let first = MIN_FIRST_COLUMN.min(*first);
            let fits = widest_that_fits(rest, room.saturating_sub(first));
            std::iter::once(first).chain(rest.iter().map(|width| *width.min(&fits))).collect()
        }
        _ => widths.iter().map(|width| *width.min(&fits)).collect(),
    }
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
        PluginTone::Busy => Style::new().fg(ctx.theme.accent),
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
            PluginSpot::Panel => ctx.theme.bar_color(),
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
    let PluginArea { spot, area, track, .. } = at;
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
    let selected = viewer.selected.and_then(|stop| viewer.stops.get(stop));
    let selected = selected.map(|stop| stop.lines.clone());
    let first = viewer.scroll.layout_lines(area.height, track, viewer.lines.len(), selected);
    let rows = (area.y..area.bottom()).map(|y| Rect::new(area.x, y, area.width, 1));
    let mut cursor = None;
    for (row, line) in rows.zip(viewer.lines.iter().skip(first)) {
        cursor = draw_line(viewer, line, row, at, buf, ctx, hits).or(cursor);
    }
    viewer.cursor = cursor;
    let scrollbar = match spot {
        PluginSpot::Panel => Hit::ToolScrollbar,
        PluginSpot::Page => Hit::Plugin(spot, PluginHit::Scrollbar),
    };
    list_scrollbar(&viewer.scroll, viewer.lines.len(), scrollbar, buf, ctx, hits);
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
        Line::Blank => {}
        Line::Heading { block } => {
            if let Some(PluginBlock::Heading { text }) = viewer.block(*block) {
                let room = usize::from(row.width.saturating_sub(2 * SIGN));
                let text = truncate(&text.to_uppercase(), room);
                put(buf, row.x + SIGN, row.y, &text, ctx.theme.heading, right);
            }
        }
        Line::Text { text, tone } => {
            put(buf, row.x + SIGN, row.y, text, tone_style(*tone, ctx), right);
        }
        Line::Row { .. } => row_line(viewer, line, row, at, buf, ctx, hits),
        Line::Detail { block, row: index, stop, x } => {
            let shown = viewer.row(*block, *index)?;
            let lit = highlight(viewer, *stop, row, at, buf, ctx, hits);
            let start = title_start(row.x + x, shown);
            let detail = shown.detail.as_deref().unwrap_or_default();
            Row::new(row, start, right).label(buf, detail, ctx.theme.muted);
            if let Some(style) = lit {
                lift_text(buf, row, style);
            }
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
                return viewer.search.draw(search, *stop, typing, row, at, buf, ctx, hits);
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
                let (_, width) = plugin_chart::tiles(all, inner.width);
                plugin_chart::figures(&all[figures.clone()], *line, width, inner, buf, ctx);
            }
        }
        Line::Chart { block, part } => chart(viewer, (*block, part), row, at, buf, ctx, hits),
    }
    None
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
    let x = row.x + x;
    if let Some(expanded) = shown.expanded {
        let icons = ctx.theme.icons;
        let arrow = if expanded { icons.expanded } else { icons.collapsed };
        put(buf, x.saturating_sub(LEVEL), row.y, arrow, ctx.theme.muted, right);
    }
    if let Some(tone) = shown.status {
        put(buf, x, row.y, sign(tone, ctx), sign_style(tone, ctx), right);
    }
    let start = title_start(x, shown);
    let mut text = Row::new(row, start, right).min_label(0);
    more_button(viewer, *stop, &mut text, at, buf, ctx, hits);
    if let Some(detail) = shown.detail.as_deref().filter(|_| !stacked) {
        text.detail(buf, detail, ctx.theme.muted);
    }
    text.label(buf, &shown.title, Style::new());
    finish(viewer, *stop, row, lit, buf, ctx);
    // Its sign keeps its color where the highlight lets it be read.
    if let Some(tone) = shown.status.filter(|_| lit.is_some() && ctx.theme.is_washed()) {
        put(buf, x, row.y, sign(tone, ctx), sign_style(tone, ctx), right);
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
    let hit = Hit::Plugin(at.spot, PluginHit::Stop(stop));
    let does = viewer.stops.get(stop).is_some_and(|s| s.action.is_some() || !s.more.is_empty());
    let pointed = ctx.hovered(hit) || ctx.hovered(Hit::Plugin(at.spot, PluginHit::More(stop)));
    let outside = at.outside(ctx);
    if does {
        hits.add(row, hit);
    }
    let style = if viewer.selected == Some(stop) {
        if at.focused { ctx.theme.highlight } else { ctx.theme.highlight_dim }
    } else if pointed {
        fill_rounded(buf, row, ctx.theme.hover, outside);
        return None;
    } else {
        return None;
    };
    fill_rounded(buf, row, style, outside);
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
    if viewer.stops.get(stop).is_none_or(|stop| stop.more.is_empty()) {
        return;
    }
    let hit = Hit::Plugin(at.spot, PluginHit::More(stop));
    let pointed = ctx.hovered(hit) || ctx.hovered(Hit::Plugin(at.spot, PluginHit::Stop(stop)));
    if (pointed || viewer.selected == Some(stop))
        && let Some(x) = text.reserve(super::ICON_BUTTON)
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
        let x = row.right().saturating_sub(2);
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
    use protocol::PluginChoice;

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
        PluginBlock::List { rows, empty: None }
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
        assert_eq!(broken("a/very/long/path", 9), ["a/very/lo", "ng/path"]);
        assert_eq!(broken("a very_long_word", 9), ["a very_lo", "ng_word"]);
        assert_eq!(broken("", 5), [""]);
        assert_eq!(broken("日本語", 4), ["日本", "語"]);
        let long = broken(&"x".repeat(99), 4);
        assert_eq!((long.len(), long.last().unwrap().as_str()), (5, "xxx…"));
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
        assert!(viewer.paste("x"));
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
        assert_eq!(shrunk(vec![5, 10], 40), [5, 10]);
        assert_eq!(shrunk(vec![5, 40, 30], 45), [5, 18, 18]);
        assert_eq!(shrunk(vec![20, 20, 20], 25), [16, 7]);
        assert_eq!(shrunk(vec![20, 20, 20], 15), [15]);
        assert_eq!(shrunk(vec![40, 7, 7, 5], 34), [16, 7, 7]);
        assert_eq!(shrunk(vec![50], 10), [10]);
        assert_eq!(shrunk(Vec::new(), 10), Vec::<u16>::new());
    }
}
