//! An editor of notes: lines that wrap at words, and of Markdown the tasks
//! as boxes to tick off, titles and links. The text stays what it is in the
//! file.
//!
//! A task's box is one thing: the cursor goes past it, and Backspace behind
//! it takes it away.

use std::ops::Range;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::Style,
};

use super::{
    ListScroll,
    code_editor::width,
    markdown::{self, Task},
    merge::merge,
    text_buffer::{Edit, EditorOutcome, Point, TextBuffer},
};

/// Columns of a box with the space behind it.
const BOX: u16 = 2;
/// Spaces Tab moves a line of a list by, and those it is elsewhere.
const LIST_INDENT: usize = 2;
const INDENT: usize = 4;

/// How it looks.
#[derive(Debug, Clone, Copy, Default)]
pub struct ProseStyle {
    pub text: Style,
    pub title: Style,
    pub link: Style,
    /// Tasks that are done, and an empty box.
    pub quiet: Style,
    pub ticked: Style,
    /// Lines the user has not seen yet.
    pub new: Style,
    pub selection: Style,
    /// Lines something is about to be done with.
    pub marked: Style,
    /// What a box looks like, open and ticked off.
    pub boxes: [&'static str; 2],
}

/// What is about the text besides what it says.
#[derive(Debug, Default)]
pub struct ProseLook<'a> {
    pub new: &'a [usize],
    pub marked: Option<Range<usize>>,
    /// In place of an empty text.
    pub hint: &'a str,
}

/// What was drawn that can be clicked, and the cursor.
#[derive(Debug, Default)]
pub struct ProseDrawn {
    pub cursor: Option<Position>,
    /// The boxes, each with its line.
    pub boxes: Vec<(Rect, usize)>,
    /// The links, each with its line and which of that.
    pub links: Vec<(Rect, usize, usize)>,
}

/// What the lines chosen become with [`ProseEditor::step_task`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskStep {
    Make,
    Tick,
    Untick,
}

/// The lines something is done with: those selected, or the cursor's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lines {
    One,
    Some(usize),
    All,
}

/// A row on screen: some chars of a line, from the column `x` on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Span {
    line: usize,
    from: usize,
    to: usize,
    x: u16,
}

#[derive(Debug, Clone, Default)]
pub struct ProseEditor {
    buffer: TextBuffer,
    markdown: bool,
    /// The column up and down keep to.
    goal: Option<u16>,
    rows: Vec<Span>,
    /// What they were laid out for: the text's version and the width.
    laid: Option<(u64, u16)>,
    pub scroll: ListScroll,
    area: Rect,
}

impl ProseEditor {
    /// An editor of `text`, the cursor at its end.
    #[must_use]
    pub fn new(text: &str, markdown: bool) -> Self {
        let mut editor =
            Self { buffer: TextBuffer::exact(text), markdown, ..ProseEditor::default() };
        editor.scroll.reveal();
        editor
    }

    #[must_use]
    pub fn text(&self) -> String {
        self.buffer.text()
    }

    /// The selected text, if any.
    #[must_use]
    pub fn selected_text(&self) -> Option<String> {
        self.buffer.selected_text()
    }

    /// Raised by every change of the text.
    #[must_use]
    pub fn version(&self) -> u64 {
        self.buffer.version()
    }

    /// Someone else changed `base` to `theirs`, while the user may have
    /// changed it as well: both changes stay, also when the user undoes theirs.
    pub fn take(&mut self, base: &str, theirs: &str) {
        let lines = |text: &str| text.split('\n').map(str::to_owned).collect::<Vec<_>>();
        let (base, theirs) = (lines(base), lines(theirs));
        self.buffer.rework(|lines, points| {
            let merged = merge(&base, lines, &theirs);
            for point in points {
                let now = merged.iter().position(|line| line.from == Some(point.line));
                // One that is gone: where it was.
                point.line = now.unwrap_or_else(|| point.line.min(merged.len() - 1));
                point.column = point.column.min(merged[point.line].text.chars().count());
            }
            *lines = merged.into_iter().map(|line| line.text).collect();
        });
        self.settle(false);
    }

    fn task(&self, line: usize) -> Option<Task> {
        self.markdown.then(|| markdown::task(&self.buffer.lines[line]))?
    }

    /// The first place of a line the cursor goes to: behind its box.
    fn start(&self, line: usize) -> Point {
        Point { line, column: self.task(line).map_or(0, |task| task.start) }
    }

    /// Takes the cursor out of a box: past it, or where it came from the
    /// `left`, to the line above.
    fn settle(&mut self, left: bool) {
        let start = self.start(self.buffer.cursor.line);
        if self.buffer.cursor >= start {
            return;
        }
        self.buffer.cursor = match start.line.checked_sub(1).filter(|_| left) {
            Some(line) => Point { line, column: self.buffer.chars(line) },
            None => start,
        };
    }

    /// The cursor moved: it comes into view, and up and down start from it.
    fn moved(&mut self) {
        self.goal = None;
        self.scroll.reveal();
    }

    /// The lines keys are about: those selected, or the cursor's.
    #[must_use]
    pub fn chosen(&self) -> Range<usize> {
        self.buffer.touched()
    }

    /// How many of them say something, as they are called.
    #[must_use]
    pub fn chosen_lines(&self) -> Lines {
        let chosen = self.chosen();
        let says = |line: &&String| !line.trim().is_empty();
        let count = self.buffer.lines[chosen.clone()].iter().filter(says).count();
        match count {
            0 | 1 => Lines::One,
            _ if self.buffer.lines.iter().filter(says).count() == count => Lines::All,
            count => Lines::Some(count),
        }
    }

    /// What these lines say, without empty ones around them; nothing if they
    /// say nothing.
    #[must_use]
    pub fn lines_text(&self, lines: Range<usize>) -> Option<String> {
        let end = lines.end.min(self.buffer.lines.len());
        let lines = &self.buffer.lines[lines.start.min(end)..end];
        let says = |line: &String| !line.trim().is_empty();
        let (first, last) = (lines.iter().position(says)?, lines.iter().rposition(says)?);
        Some(lines[first..=last].join("\n"))
    }

    /// What [`ProseEditor::step_task`] does now; nothing in a text without
    /// tasks.
    #[must_use]
    pub fn task_step(&self) -> Option<TaskStep> {
        if !self.markdown {
            return None;
        }
        let mut tasks = self.to_step().map(|line| self.task(line)).peekable();
        let mut done = tasks.peek().is_some();
        for task in tasks {
            done &= task.is_some_and(|task| task.done);
            if task.is_none() {
                return Some(TaskStep::Make);
            }
        }
        // Nothing but an empty line: a task to write.
        let none = self.to_step().next().is_none();
        Some(match (none, done) {
            (true, _) => TaskStep::Make,
            (_, true) => TaskStep::Untick,
            (_, false) => TaskStep::Tick,
        })
    }

    /// The lines chosen, of several only those that say something.
    fn to_step(&self) -> impl Iterator<Item = usize> {
        let chosen = self.chosen();
        let one = chosen.len() == 1;
        chosen.filter(move |line| one || !self.buffer.lines[*line].trim().is_empty())
    }

    /// Makes the lines chosen tasks; ticks them off, or no longer, if they are.
    pub fn step_task(&mut self) {
        let Some(step) = self.task_step() else { return };
        let lines: Vec<_> = self.to_step().collect();
        self.buffer.remember(Edit::Other);
        for line in lines {
            match step {
                TaskStep::Make if self.task(line).is_some() => {}
                TaskStep::Make => {
                    let before = self.buffer.chars(line);
                    let text = markdown::as_task(&self.buffer.lines[line], self.gap_at(line));
                    self.buffer.lines[line] = text;
                    let by = self.buffer.chars(line).cast_signed() - before.cast_signed();
                    self.buffer.shift(line, 0, by);
                }
                TaskStep::Tick | TaskStep::Untick => {
                    let now = markdown::ticked(&self.buffer.lines[line], step == TaskStep::Tick);
                    self.buffer.lines[line] = now;
                }
            }
        }
        self.settle(false);
        self.moved();
    }

    /// How far from its box the text of a new task in `line` stands: as in
    /// the last one above.
    fn gap_at(&self, line: usize) -> usize {
        let of =
            |line: usize| Some(markdown::gap(&self.buffer.lines[line], self.task(line)?.start));
        (0..line).rev().find_map(of).unwrap_or(markdown::GAP)
    }

    /// Ticks the task of `line` off, or no longer.
    pub fn tick(&mut self, line: usize) {
        if line >= self.buffer.lines.len() {
            return;
        }
        if let Some(task) = self.task(line) {
            self.buffer.remember(Edit::Other);
            self.buffer.lines[line] = markdown::ticked(&self.buffer.lines[line], !task.done);
        }
    }

    /// Inserts text at the cursor, in place of the selection: typed or
    /// pasted.
    pub fn insert(&mut self, text: &str) {
        let line = self.buffer.cursor.line;
        let empty = self.task(line).is_some_and(|task| {
            let text = &self.buffer.lines[line];
            task.start + markdown::gap(text, task.start) == self.buffer.chars(line)
        });
        if self.markdown && text == " " && self.buffer.selected().is_none() {
            let before = self.buffer.byte(self.buffer.cursor);
            if markdown::is_short_box(&self.buffer.lines[line][..before]) {
                self.buffer.remember(Edit::Other);
                let rest = self.buffer.lines[line].split_off(before);
                let dashless = self.buffer.lines[line].replace("[ ]", "").replace("[]", "");
                self.buffer.lines[line] = markdown::as_task(&dashless, self.gap_at(line));
                self.buffer.cursor.column = self.buffer.chars(line);
                self.buffer.lines[line].push_str(&rest);
                self.moved();
                return;
            }
        }
        if empty && text.split('\n').next().is_some_and(|first| markdown::task(first).is_some()) {
            // A task pasted into an empty one is that one.
            self.buffer.anchor = Some(Point { line, column: 0 });
        }
        self.buffer.insert(text);
        self.settle(false);
        self.moved();
    }

    /// A new line: after a task another one. On an empty one the list ends.
    fn new_line(&mut self) {
        self.buffer.remember(Edit::Other);
        self.buffer.delete_selection();
        let Point { line, column } = self.buffer.cursor;
        let text = &self.buffer.lines[line];
        let point = self.markdown.then(|| markdown::point(text)).flatten();
        let task = self.task(line);
        let Some(start) = task.map(|task| task.start).or(point).filter(|start| column >= *start)
        else {
            self.buffer.put("\n");
            return;
        };
        let gap = markdown::gap(text, start);
        if start + gap == self.buffer.chars(line) {
            self.buffer.lines[line].clear();
            self.buffer.cursor.column = 0;
            return;
        }
        let before: String = text.chars().take(point.unwrap_or_default()).collect();
        // Its text stands as far in as that of the one before.
        let next =
            format!("\n{before}{}{}", if task.is_some() { "[ ] " } else { "" }, " ".repeat(gap));
        let spaces = markdown::gap(text, column);
        let at = self.buffer.byte(self.buffer.cursor);
        self.buffer.lines[line].drain(at..at + spaces);
        self.buffer.put(&next);
    }

    /// Moves lines of a list further in, or out again; elsewhere, spaces go in
    /// at the cursor.
    fn indent(&mut self, more: bool) {
        let lines = self.chosen();
        let is_list = |line: &String| self.markdown && markdown::point(line).is_some();
        let one = self.buffer.selected().is_none();
        self.buffer.remember(Edit::Other);
        if more && one && !is_list(&self.buffer.lines[lines.start]) {
            self.buffer.put(&" ".repeat(INDENT));
            return;
        }
        for line in lines {
            let text = &mut self.buffer.lines[line];
            if more {
                text.insert_str(0, &" ".repeat(LIST_INDENT));
                self.buffer.shift(line, 0, LIST_INDENT.cast_signed());
            } else {
                let spaces = text.chars().take(LIST_INDENT).take_while(|c| *c == ' ').count();
                text.drain(..spaces);
                self.buffer.shift(line, 0, -spaces.cast_signed());
            }
        }
    }

    /// Backspace behind a box, and Delete before one: both are only about the
    /// box. Whether they were.
    fn delete_box(&mut self, code: KeyCode) -> bool {
        let cursor = self.buffer.cursor;
        if self.buffer.selected().is_some() {
            return false;
        }
        match code {
            KeyCode::Backspace => {
                let start = self.start(cursor.line);
                let is_there = start.column > 0 && cursor == start;
                if let Some(task) = self.task(cursor.line).filter(|_| is_there) {
                    // To undo by itself.
                    self.buffer.go(cursor, false);
                    self.buffer.delete_to(Point { column: task.indent, ..cursor });
                }
                is_there
            }
            KeyCode::Delete if cursor.column == self.buffer.chars(cursor.line) => {
                let next = cursor.line + 1;
                let is_task = next < self.buffer.lines.len() && self.task(next).is_some();
                if is_task {
                    self.buffer.delete_to(self.start(next));
                }
                is_task
            }
            _ => false,
        }
    }

    /// The text selected; a box in front of the first of several lines is
    /// part of it.
    fn select_box(&mut self) {
        let Some((start, end)) = self.buffer.selected() else { return };
        if end.line > start.line && start == self.start(start.line) {
            let first = Point { column: 0, ..start };
            if self.buffer.anchor == Some(start) {
                self.buffer.anchor = Some(first);
            } else {
                self.buffer.cursor = first;
            }
        }
    }

    /// Applies a key; says what came of it.
    pub fn key(&mut self, key: KeyEvent) -> EditorOutcome {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let page = isize::try_from(self.scroll.page()).unwrap_or(1).max(2) - 1;
        let vertical = match key.code {
            KeyCode::Up => -1,
            KeyCode::Down => 1,
            KeyCode::PageUp => -page,
            KeyCode::PageDown => page,
            _ => 0,
        };
        if vertical != 0 && !ctrl && !alt {
            self.vertical(vertical, shift);
            return EditorOutcome::Handled;
        }
        let mut outcome = EditorOutcome::Handled;
        match key.code {
            KeyCode::Home if !ctrl => {
                let start = self.row_start();
                // Behind the spaces of a task first, then before them.
                let gap = markdown::gap(&self.buffer.lines[start.line], start.column);
                let is_task = self.task(start.line).is_some_and(|task| task.start == start.column);
                let text = Point { column: start.column + gap, ..start };
                let to = if is_task && self.buffer.cursor != text { text } else { start };
                self.buffer.go(to, shift);
            }
            KeyCode::End if !ctrl => {
                let end = self.row_end();
                self.buffer.go(end, shift);
            }
            KeyCode::Char('t' | 'T') if ctrl && !alt && self.markdown => self.step_task(),
            KeyCode::Char(c) if !ctrl && !alt => self.insert(c.encode_utf8(&mut [0; 4])),
            KeyCode::Enter if !ctrl && !alt => self.new_line(),
            KeyCode::Tab => self.indent(true),
            KeyCode::BackTab => self.indent(false),
            KeyCode::Backspace | KeyCode::Delete if self.delete_box(key.code) => {}
            KeyCode::Char('c' | 'x') if ctrl => {
                let (cursor, anchor) = (self.buffer.cursor, self.buffer.anchor);
                self.select_box();
                outcome = self.buffer.key(key);
                if key.code == KeyCode::Char('c') {
                    (self.buffer.cursor, self.buffer.anchor) = (cursor, anchor);
                    return outcome;
                }
            }
            _ => outcome = self.buffer.key(key),
        }
        if outcome != EditorOutcome::Ignored {
            let word = key.code == KeyCode::Backspace;
            self.settle(key.code == KeyCode::Left || word);
            self.moved();
        }
        outcome
    }

    /// Where the cursor's row starts and ends.
    fn row_start(&mut self) -> Point {
        let (row, _) = self.place(self.buffer.cursor);
        let Span { line, from, .. } = self.rows[row];
        Point { line, column: from }
    }

    fn row_end(&mut self) -> Point {
        let (row, _) = self.place(self.buffer.cursor);
        self.end_of(row)
    }

    /// The last place on a row: one further is on the next.
    fn end_of(&self, row: usize) -> Point {
        let Span { line, from, to, .. } = self.rows[row];
        let goes_on = self.rows.get(row + 1).is_some_and(|next| next.line == line);
        Point { line, column: if goes_on { (to - 1).max(from) } else { to } }
    }

    fn vertical(&mut self, by: isize, select: bool) {
        let (row, x) = self.place(self.buffer.cursor);
        let goal = *self.goal.get_or_insert(x);
        let last = self.rows.len() - 1;
        let to = match row.checked_add_signed(by) {
            Some(to) if to <= last => self.on_row(to, goal),
            // Past the first or the last row: to its start or end.
            _ if by < 0 => self.start(0),
            _ => self.buffer.end(),
        };
        self.buffer.go(to, select);
        self.scroll.reveal();
    }

    /// The place on `row` at column `x`.
    fn on_row(&self, row: usize, x: u16) -> Point {
        let Span { line, from, to, x: start } = self.rows[row];
        let mut seen = usize::from(start);
        let mut column = from;
        for c in self.buffer.lines[line].chars().skip(from).take(to - from) {
            let w = width(c);
            // Past its middle, the cursor goes after it.
            if seen + w.div_ceil(2) > usize::from(x) {
                break;
            }
            seen += w;
            column += 1;
        }
        Point { line, column: column.min(self.end_of(row).column) }
    }

    /// The row and the column on it of a place in the text.
    fn place(&mut self, at: Point) -> (usize, u16) {
        self.lay_out(self.laid.map_or(80, |(_, width)| width));
        let after = self.rows.partition_point(|row| (row.line, row.from) <= (at.line, at.column));
        let index = after.saturating_sub(1);
        let row = self.rows[index];
        let before = self.buffer.lines[row.line].chars().skip(row.from);
        let x: usize = before.take(at.column.saturating_sub(row.from)).map(width).sum();
        (index, row.x + u16::try_from(x).unwrap_or(u16::MAX - row.x))
    }

    fn lay_out(&mut self, wide: u16) {
        let now = (self.buffer.version(), wide);
        if self.laid == Some(now) {
            return;
        }
        self.laid = Some(now);
        self.rows.clear();
        for (line, text) in self.buffer.lines.iter().enumerate() {
            let task = self.markdown.then(|| markdown::task(text)).flatten();
            let point = self.markdown.then(|| markdown::point(text)).flatten();
            let columns = |chars: usize| {
                let columns: usize = text.chars().take(chars).map(width).sum();
                // However deep it stands, text has some room.
                u16::try_from(columns).unwrap_or(u16::MAX).min(wide / 2)
            };
            let (from, first, hangs) = match (task, point) {
                (Some(task), _) => {
                    let x = columns(task.indent) + BOX;
                    let gap = u16::try_from(markdown::gap(text, task.start)).unwrap_or(u16::MAX);
                    (task.start, x, x.saturating_add(gap).min(wide / 2).max(x))
                }
                (None, Some(start)) => (0, 0, columns(start + markdown::gap(text, start))),
                (None, None) => (0, 0, 0),
            };
            wrap(text, line, from, [first, hangs], wide, &mut self.rows);
        }
    }

    /// Brings these lines into view; returns where they are then, and where
    /// the cursor is in there.
    pub fn show_lines(&mut self, lines: &Range<usize>) -> (Rect, Position) {
        let (row, x) = self.place(self.buffer.cursor);
        let first = self.rows.partition_point(|row| row.line < lines.start);
        let end = self.rows.partition_point(|row| row.line < lines.end);
        self.scroll.bring(first..end, self.rows.len());
        let area = self.area;
        let y = |row: usize| {
            let row = u16::try_from(row.saturating_sub(self.scroll.offset)).unwrap_or(u16::MAX);
            area.y + row.min(area.height)
        };
        let shown = Rect { y: y(first), height: y(end) - y(first), ..area };
        (shown, Position::new(area.x + x, y(row)))
    }

    /// How many rows it is, for its scrollbar.
    #[must_use]
    pub fn total(&self) -> usize {
        self.rows.len()
    }

    /// The place on screen `(x, y)` points at, in the area last drawn.
    fn at(&self, x: u16, y: u16) -> Point {
        let row = self.scroll.offset + usize::from(y.saturating_sub(self.area.y));
        if row >= self.rows.len() {
            return self.buffer.end();
        }
        self.on_row(row, x.saturating_sub(self.area.x))
    }

    /// A press at `(x, y)`: the cursor goes there; with `extend`, the
    /// selection grows to it.
    pub fn press(&mut self, x: u16, y: u16, extend: bool) {
        let to = self.at(x, y);
        self.buffer.go(to, extend);
        self.goal = None;
    }

    /// Dragged to `(x, y)`: the selection grows to it.
    pub fn drag(&mut self, x: u16, y: u16) {
        // Above or below the area, it scrolls.
        if y < self.area.y {
            self.scroll.by(-1);
        } else if y >= self.area.bottom() {
            let last = self.rows.len().saturating_sub(self.scroll.page());
            self.scroll.offset = (self.scroll.offset + 1).min(last);
        }
        let y = y.clamp(self.area.y, self.area.bottom().saturating_sub(1).max(self.area.y));
        self.press(x, y, true);
    }

    /// Selects the word at `(x, y)`.
    pub fn select_word(&mut self, x: u16, y: u16) {
        let at = self.at(x, y);
        self.buffer.select_word(at);
    }

    /// The address of a link that was drawn.
    #[must_use]
    pub fn link(&self, line: usize, index: usize) -> Option<String> {
        let text = self.buffer.lines.get(line)?;
        let place = markdown::links(text).into_iter().nth(index)?;
        Some(text.chars().skip(place.start).take(place.len()).collect())
    }

    /// Draws the text in `area`, with its scrollbar to come in `track`,
    /// scrolled so that the cursor shows if it moved.
    pub fn render(
        &mut self,
        area: Rect,
        track: Rect,
        buf: &mut Buffer,
        style: &ProseStyle,
        look: &ProseLook<'_>,
    ) -> ProseDrawn {
        let mut drawn = ProseDrawn::default();
        self.area = area;
        if area.width < 4 || area.height == 0 {
            return drawn;
        }
        // The cursor behind a full row has a column of its own.
        self.lay_out(area.width - 1);
        let (row, x) = self.place(self.buffer.cursor);
        let first = self.scroll.layout(area.height, track, self.rows.len(), Some(row));
        if self.buffer.lines.iter().all(String::is_empty) {
            buf.set_stringn(area.x, area.y, look.hint, area.width.into(), style.quiet);
        }
        for (y, row) in (area.y..area.bottom()).zip(first..self.rows.len()) {
            self.draw_row(row, Rect { y, height: 1, ..area }, buf, style, look, &mut drawn);
        }
        let shown = row.checked_sub(first).filter(|row| *row < usize::from(area.height));
        drawn.cursor = shown.map(|row| {
            Position::new(area.x + x.min(area.width - 1), area.y + u16::try_from(row).unwrap_or(0))
        });
        drawn
    }

    fn draw_row(
        &self,
        index: usize,
        area: Rect,
        buf: &mut Buffer,
        style: &ProseStyle,
        look: &ProseLook<'_>,
        drawn: &mut ProseDrawn,
    ) {
        let Span { line, from, to, x } = self.rows[index];
        let text = &self.buffer.lines[line];
        let task = self.task(line);
        let is_first = from == task.map_or(0, |task| task.start);
        let is_title = self.markdown && (line == 0 && task.is_none() || markdown::is_title(text));
        let links = if self.markdown { markdown::links(text) } else { Vec::new() };
        let is_new = look.new.contains(&line);
        let mut base = if is_title { style.text.patch(style.title) } else { style.text };
        if task.is_some_and(|task| task.done) {
            base = base.patch(style.quiet);
        }
        if is_new {
            base = base.patch(style.new);
        }
        // Lines marked say it better.
        let selection = self.buffer.selected().filter(|_| look.marked.is_none());
        let marked = look.marked.as_ref().is_some_and(|lines| lines.contains(&line));
        if marked {
            buf.set_style(area, style.marked);
        }
        if let Some(task) = task.filter(|_| is_first) {
            let at = Rect { x: area.x + x.saturating_sub(BOX), width: 1, ..area };
            let sign = if task.done { style.ticked } else { style.quiet };
            let sign = if is_new { sign.patch(style.new) } else { sign };
            // Lines selected from before it have it with them.
            let within = selection
                .is_some_and(|(start, end)| start < self.start(line) && end > self.start(line));
            let sign = if within { sign.patch(style.selection) } else { sign };
            buf.set_string(at.x, at.y, style.boxes[usize::from(task.done)], sign);
            if within {
                buf.set_style(Rect { x: at.x + 1, width: BOX - 1, ..at }, style.selection);
            }
            drawn.boxes.push((Rect { width: BOX, ..at }.intersection(area), line));
        }
        let mut at = area.x + x;
        for (column, c) in text.chars().enumerate().skip(from).take(to - from) {
            let w = u16::try_from(width(c)).unwrap_or(0);
            // A space at the end of a full row has no room, and needs none.
            if w == 0 || at + w > area.right() {
                continue;
            }
            let mut cell = base;
            if let Some(link) = links.iter().position(|link| link.contains(&column)) {
                cell = cell.patch(style.link);
                match drawn.links.last_mut() {
                    Some((of, l, i)) if (*l, *i, of.y, of.right()) == (line, link, area.y, at) => {
                        of.width += w;
                    }
                    _ => drawn.links.push((Rect { x: at, width: w, ..area }, line, link)),
                }
            }
            let point = Point { line, column };
            if selection.is_some_and(|(start, end)| start <= point && point < end) {
                cell = cell.patch(style.selection);
            }
            for x in at..at + w {
                buf[(x, area.y)].set_char(' ').set_style(cell);
            }
            if c != '\t' {
                buf[(at, area.y)].set_char(c);
            }
            at += w;
        }
        // A selection through the line's end shows past it.
        let ends = self.rows.get(index + 1).is_none_or(|next| next.line != line);
        let through = selection.is_some_and(|(start, end)| start.line <= line && end.line > line);
        if ends && through && at < area.right() {
            buf[(at, area.y)].set_style(style.selection);
        }
    }
}

/// Breaks a line into rows at its spaces, a word without room for it where
/// that is full. The space it breaks at stays at the end of its row.
fn wrap(text: &str, line: usize, from: usize, x: [u16; 2], wide: u16, rows: &mut Vec<Span>) {
    let room = |x: u16| usize::from(wide.saturating_sub(x).max(1));
    let (mut start, mut x) = (from, x.into_iter());
    let mut left = x.next().unwrap_or(0);
    let hangs = x.next().unwrap_or(0);
    let (mut used, mut word, mut before_word) = (0, from, 0);
    let mut column = from;
    for c in text.chars().skip(from) {
        let w = width(c);
        if used + w > room(left) && !c.is_whitespace() && column > start {
            // Before the word, or within it if it is all there is.
            let (to, moved) = if word > start { (word, used - before_word) } else { (column, 0) };
            rows.push(Span { line, from: start, to, x: left });
            (start, left, used) = (to, hangs, moved);
            word = start;
        }
        used += w;
        column += 1;
        if c.is_whitespace() {
            (word, before_word) = (column, used);
        }
    }
    rows.push(Span { line, from: start, to: column, x: left });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(editor: &mut ProseEditor, code: KeyCode, modifiers: KeyModifiers) -> EditorOutcome {
        editor.key(KeyEvent::new(code, modifiers))
    }

    fn keys(editor: &mut ProseEditor, codes: &[KeyCode]) {
        for code in codes {
            press(editor, *code, KeyModifiers::NONE);
        }
    }

    fn typed(editor: &mut ProseEditor, text: &str) {
        for c in text.chars() {
            let code = if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) };
            keys(editor, &[code]);
        }
    }

    fn note(text: &str) -> ProseEditor {
        ProseEditor::new(text, true)
    }

    fn drawn(editor: &mut ProseEditor, width: u16, height: u16) -> (Vec<String>, ProseDrawn) {
        let area = Rect::new(0, 0, width, height);
        let mut buf = Buffer::empty(area);
        let style = ProseStyle { boxes: ["☐", "☑"], ..ProseStyle::default() };
        let look = ProseLook { hint: "Write", ..ProseLook::default() };
        let drawn = editor.render(area, Rect::default(), &mut buf, &style, &look);
        let row = |y| (0..width).map(|x| buf[(x, y)].symbol()).collect::<String>();
        ((0..height).map(|y| row(y).trim_end().to_owned()).collect(), drawn)
    }

    #[test]
    fn a_box_typed_becomes_a_task_and_enter_goes_on() {
        let mut editor = note("");
        typed(&mut editor, "List\n- [ ] one\ntwo\n\nend");
        assert_eq!(editor.text(), "List\n- [ ]  one\n- [ ]  two\nend");
        let mut editor = note("");
        typed(&mut editor, "[] a");
        assert_eq!(editor.text(), "- [ ]  a");
        let mut editor = note("");
        typed(&mut editor, "- a\nb\n\nc");
        assert_eq!(editor.text(), "- a\n- b\nc");
        // As far from its box as the one before; the list ends all the same.
        let mut editor = note("");
        typed(&mut editor, "[]   a\nb\n\nc");
        assert_eq!(editor.text(), "- [ ]    a\n- [ ]    b\nc");
        let mut editor = note("");
        typed(&mut editor, "[]      a b");
        keys(&mut editor, &[KeyCode::Left, KeyCode::Left, KeyCode::Enter]);
        assert_eq!(editor.text(), "- [ ]       a\n- [ ]       b");
        let mut editor = note("");
        typed(&mut editor, "-   a\nb");
        assert_eq!(editor.text(), "-   a\n-   b");
        // Without the space it is no list.
        let mut editor = note("");
        typed(&mut editor, "-a\nb");
        assert_eq!(editor.text(), "-a\nb");
        // Its next row stands below its text.
        let mut editor = note("- [ ]  one two\n-  one two");
        assert_eq!(drawn(&mut editor, 9, 4).0, ["☐  one", "   two", "-  one", "   two"]);
        // Not where it is no Markdown.
        let mut editor = ProseEditor::new("", false);
        typed(&mut editor, "[] a\nb");
        assert_eq!((editor.text().as_str(), editor.task_step()), ("[] a\nb", None));
    }

    #[test]
    fn the_box_is_one_thing_for_the_keys() {
        let mut editor = note("a\n- [ ] b");
        keys(&mut editor, &[KeyCode::Home, KeyCode::Left]);
        typed(&mut editor, "!");
        assert_eq!(editor.text(), "a!\n- [ ] b", "left goes to the line above");
        keys(&mut editor, &[KeyCode::Right]);
        typed(&mut editor, "x");
        assert_eq!(editor.text(), "a!\n- [ ] xb");
        keys(&mut editor, &[KeyCode::Backspace, KeyCode::Backspace]);
        assert_eq!(editor.text(), "a!\nb", "the box goes at once");
        press(&mut editor, KeyCode::Char('z'), KeyModifiers::CONTROL);
        assert_eq!(editor.text(), "a!\n- [ ] b");
        keys(&mut editor, &[KeyCode::Up, KeyCode::End, KeyCode::Delete]);
        assert_eq!(editor.text(), "a!b", "a line joined comes without it");
        let mut first = note("- [ ] a");
        keys(&mut first, &[KeyCode::Home, KeyCode::Left, KeyCode::Up]);
        typed(&mut first, "x");
        assert_eq!(first.text(), "- [ ] xa");
    }

    #[test]
    fn lines_become_tasks_and_are_ticked_off() {
        let mut editor = note("a\n\n- b");
        press(&mut editor, KeyCode::Char('a'), KeyModifiers::CONTROL);
        assert_eq!(editor.chosen_lines(), Lines::All);
        for (step, after) in [
            (TaskStep::Make, "- [ ]  a\n\n- [ ]  b"),
            (TaskStep::Tick, "- [x]  a\n\n- [x]  b"),
            (TaskStep::Untick, "- [ ]  a\n\n- [ ]  b"),
        ] {
            assert_eq!(editor.task_step(), Some(step));
            press(&mut editor, KeyCode::Char('t'), KeyModifiers::CONTROL);
            assert_eq!(editor.text(), after);
        }
        editor.tick(2);
        editor.tick(1);
        assert_eq!(editor.text(), "- [ ]  a\n\n- [x]  b");
        let mut empty = note("");
        press(&mut empty, KeyCode::Char('t'), KeyModifiers::CONTROL);
        typed(&mut empty, "a");
        assert_eq!(empty.text(), "- [ ]  a");
    }

    #[test]
    fn what_is_copied_has_its_boxes() {
        let mut editor = note("- [ ] a\n- [x] b\nc");
        keys(&mut editor, &[KeyCode::Up, KeyCode::Up, KeyCode::Home]);
        press(&mut editor, KeyCode::Down, KeyModifiers::SHIFT);
        press(&mut editor, KeyCode::End, KeyModifiers::SHIFT);
        let copied = press(&mut editor, KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(copied, EditorOutcome::Copy("- [ ] a\n- [x] b".into()));
        assert_eq!(editor.chosen(), 0..2);
        assert_eq!(editor.chosen_lines(), Lines::Some(2));
        assert_eq!(editor.lines_text(0..3).as_deref(), Some("- [ ] a\n- [x] b\nc"));
        let mut other = note("- [ ] ");
        other.insert("- [x] b\nc");
        assert_eq!(other.text(), "- [x] b\nc", "into the empty task");
    }

    #[test]
    fn lines_wrap_at_words_and_tasks_hang() {
        let mut editor = note("Title\n- [ ] one two three\nabcdefghijklmnop");
        let (rows, found) = drawn(&mut editor, 11, 8);
        assert_eq!(rows[..5], ["Title", "☐ one two", "  three", "abcdefghij", "klmnop"]);
        assert_eq!(found.boxes, [(Rect::new(0, 1, 2, 1), 1)]);
        assert_eq!(found.cursor, Some(Position::new(6, 4)));
        // Up and down go by rows, and back to the same column.
        keys(&mut editor, &[KeyCode::Up, KeyCode::Up, KeyCode::Up]);
        assert_eq!(drawn(&mut editor, 11, 8).1.cursor, Some(Position::new(6, 1)));
        keys(&mut editor, &[KeyCode::End]);
        assert_eq!(drawn(&mut editor, 11, 8).1.cursor, Some(Position::new(9, 1)));
        keys(&mut editor, &[KeyCode::Right]);
        assert_eq!(drawn(&mut editor, 11, 8).1.cursor, Some(Position::new(2, 2)));
        keys(&mut editor, &[KeyCode::Home]);
        typed(&mut editor, "x");
        assert_eq!(editor.text().lines().nth(1), Some("- [ ] one two xthree"));
        assert_eq!(drawn(&mut note(""), 11, 1).0, ["Write"]);
    }

    #[test]
    fn a_new_task_stands_apart_from_its_box_as_the_one_above() {
        let mut editor = note("");
        typed(&mut editor, "[] a\nb");
        assert_eq!(editor.text(), "- [ ]  a\n- [ ]  b");
        // The space goes before the box does, and stays gone below.
        keys(&mut editor, &[KeyCode::Home, KeyCode::Backspace]);
        assert_eq!(editor.text(), "- [ ]  a\n- [ ] b");
        keys(&mut editor, &[KeyCode::End]);
        typed(&mut editor, "\nc\n\n\n- [ ] d");
        assert_eq!(editor.text(), "- [ ]  a\n- [ ] b\n- [ ] c\n\n- [ ] d");
        let mut spaced = note("- [x]    a\n-  b");
        spaced.step_task();
        assert_eq!(spaced.text(), "- [x]    a\n- [ ]    b");
        keys(&mut spaced, &[KeyCode::Home, KeyCode::Home]);
        typed(&mut spaced, "x");
        assert_eq!(spaced.text(), "- [x]    a\n- [ ] x   b");
    }

    #[test]
    fn lines_come_into_view_and_say_where_they_are() {
        let mut editor = note("one two three\nb\nc\nd\ne");
        drawn(&mut editor, 11, 3);
        editor.buffer.go(Point { line: 0, column: 9 }, false);
        assert_eq!(editor.show_lines(&(0..1)), (Rect::new(0, 0, 11, 2), Position::new(1, 1)));
        // Scrolled away from, they come back; longer ones show their start.
        editor.scroll.by(9);
        assert_eq!(editor.show_lines(&(0..1)).0, Rect::new(0, 0, 11, 2));
        assert_eq!(editor.show_lines(&(1..5)).0, Rect::new(0, 0, 11, 3));
        assert_eq!(editor.show_lines(&(4..5)).0, Rect::new(0, 2, 11, 1));
    }

    #[test]
    fn the_mouse_places_selects_and_finds_links() {
        let mut editor = note("a\n- [ ] see https://a.b/c.");
        let (_, found) = drawn(&mut editor, 40, 4);
        assert_eq!(found.links, [(Rect::new(6, 1, 13, 1), 1, 0)]);
        assert_eq!(editor.link(1, 0).as_deref(), Some("https://a.b/c"));
        editor.press(0, 1, false);
        typed(&mut editor, "x");
        assert_eq!(editor.text(), "a\n- [ ] xsee https://a.b/c.");
        drawn(&mut editor, 40, 4);
        editor.press(2, 1, false);
        editor.drag(6, 1);
        assert_eq!(editor.buffer.selected_text().as_deref(), Some("xsee"));
        editor.press(30, 9, false);
        assert_eq!(editor.buffer.cursor, editor.buffer.end());
    }

    #[test]
    fn what_someone_else_adds_stays_when_the_user_undoes() {
        let base = "List\n- [ ] a";
        let mut editor = note(base);
        typed(&mut editor, "bc");
        editor.take(base, "New\nList\n- [x] a\n- [ ] z");
        assert_eq!(editor.text(), "New\nList\n- [x] abc\n- [ ] z");
        typed(&mut editor, "!");
        assert_eq!(editor.text(), "New\nList\n- [x] abc!\n- [ ] z", "the cursor stayed");
        for _ in 0..3 {
            press(&mut editor, KeyCode::Char('z'), KeyModifiers::CONTROL);
        }
        assert_eq!(editor.text(), "New\nList\n- [x] a\n- [ ] z");
    }

    #[test]
    fn a_long_text_stays_fast() {
        let mut editor = note(&"- [ ] some words to wrap in a note\n".repeat(5_000));
        drawn(&mut editor, 40, 30);
        let start = std::time::Instant::now();
        for _ in 0..20 {
            typed(&mut editor, "a");
            drawn(&mut editor, 40, 30);
        }
        // Many times what it takes, also where nothing is optimized.
        assert!(start.elapsed().as_millis() < 4_000, "{:?}", start.elapsed());
    }
}
