//! Rows in a grid, as an IDE shows them: a table's, or what a statement
//! gave. The table viewer and the query console each show one.
//!
//! ```text
//! │    │ ⚷ id ↓ │ name       │ email               │ bio              │
//! │  1 │      1 │ User 1     │ user1@example.com   │ Bio of user 1…   ┃
//! │  2 │      2 │ User 2     │ user2@example.com   │ Bio of user 2…   ┃
//! │                  ━━━━━━━━━━                                       │
//! │ Enter value  C copy          1–37 of ~190,480                      │
//! ```
//!
//! Rows are read in chunks around those shown, and chunks far from them
//! are let go: however many rows there are, the grid holds a few thousand
//! at most and asks for a chunk only when it comes into view. A
//! statement's rows are read on, a chunk after the other, from a cursor
//! the database keeps open.
//!
//! A table's rows can be edited in it, once its database allows changes:
//! see [`edit`].

mod edit;
mod laid;

pub use edit::CellChoices;

use std::collections::{BTreeMap, HashSet};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use model::ProjectId;
use protocol::{
    Cell, ColumnInfo, DatabaseReply, DatabaseRequest, Order, Page, RowsQuery, Statement,
    StatementResult, ValueOf,
};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Modifier, Style},
};
use screen::ScrollPosition;

use self::edit::{Editing, EditorKind, Mark, Shown};

use super::{
    ViewContext, file_size, fill_row, fit, grouped, list_scrollbar, put, text_width, truncate,
    value_view::{ValueOutcome, ValueView},
};
use crate::{
    hit::{Hit, HitMap, SheetHit},
    widgets::{ListScroll, scrollbar},
};

/// Rows read at a time.
pub const CHUNK: u64 = 200;

/// Chunks kept on either side of those shown.
const KEEP: u64 = 8;

/// Widest a column starts; its values are cut there.
const WIDEST: u16 = 40;

/// Narrowest a column is.
const NARROWEST: u16 = 3;

/// Where the rows come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A table, filtered and sorted; `estimate` is how many rows it has
    /// as its database guesses.
    Table { table: String, filter: String, order: Vec<Order>, estimate: Option<u64> },
    /// A statement, read on from `cursor` while the database keeps it.
    Statement {
        statement: Statement,
        cursor: Option<u64>,
        /// It changes something: its rows are never read by running it
        /// again.
        once: bool,
    },
}

/// Where counting the rows is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Counting {
    No,
    Wanted,
    Asked,
}

/// What a key or a click asks of whoever shows the grid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GridOutcome {
    None,
    Copy(String),
    /// The table is sorted another way.
    Sorted,
    /// The changes held are to be submitted.
    Submit,
    /// To say, as why a value can't be edited.
    Note(String),
    /// To open the row the selected value refers to: its table, its
    /// column and the value.
    Follow {
        table: String,
        column: String,
        value: String,
        /// The value is a number, else text.
        number: bool,
    },
}

/// What a request is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want {
    Chunk(u64),
    /// How many rows there are.
    Count,
    /// Nothing: a cursor no longer read is closed.
    Release,
    /// The value of a row at a column, whole.
    Value(usize, usize),
    /// An edit to the changes floon holds.
    Hold,
    /// Changes made to a table's rows, or only said how, previewed.
    Edit,
    Preview,
    /// A transaction begun, or ended.
    Begin,
    End,
}

/// A request of the grid's, and what for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GridRequest {
    pub generation: u64,
    pub want: Want,
    pub request: DatabaseRequest,
}

#[derive(Debug)]
pub struct Grid {
    project: ProjectId,
    connection: String,
    source: Source,
    /// Raised with every change of what is read: answers to earlier
    /// requests are dropped.
    generation: u64,
    columns: Vec<ColumnInfo>,
    chunks: BTreeMap<u64, Vec<Vec<Cell>>>,
    asked: HashSet<u64>,
    /// Rows there are, once the last was read.
    end: Option<u64>,
    /// Rows known to be there.
    known: u64,
    /// The statement gave more rows than were kept.
    cut: bool,
    error: Option<String>,
    widths: Vec<u16>,
    /// The cell selected.
    row: usize,
    column: usize,
    /// The first column shown.
    left: usize,
    rows: ListScroll,
    /// The selected cell's value, while it is shown whole.
    value: Option<ValueView>,
    counting: Counting,
    /// Whether to go to the last row once they are counted.
    to_last: bool,
    /// The selected column moved: the next frame scrolls to it.
    reveal_column: bool,
    /// The sideways scrollbar of the last frame, while the columns are
    /// wider than the grid.
    sideways: Option<Sideways>,
    /// Cursors no longer read, to close.
    released: Vec<u64>,
    /// While a table's rows can be edited: the changes held.
    editing: Option<Box<Editing>>,
}

/// The sideways scrollbar as last drawn.
#[derive(Debug, Clone, Copy)]
struct Sideways {
    track: Rect,
    /// Columns of text the grid shows of all there are.
    visible: u64,
    /// The first column it can scroll to: the last ones then fill it.
    last_left: usize,
}

impl Grid {
    #[must_use]
    pub fn new(project: ProjectId, connection: String, source: Source) -> Self {
        Self {
            project,
            connection,
            source,
            generation: 1,
            columns: Vec::new(),
            chunks: BTreeMap::new(),
            asked: HashSet::new(),
            end: None,
            known: 0,
            cut: false,
            error: None,
            widths: Vec::new(),
            row: 0,
            column: 0,
            left: 0,
            rows: ListScroll::default(),
            value: None,
            counting: Counting::No,
            to_last: false,
            reveal_column: true,
            sideways: None,
            released: Vec::new(),
            editing: None,
        }
    }

    #[must_use]
    pub fn source(&self) -> &Source {
        &self.source
    }

    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Reads from `source` instead, from the first row; the columns stay
    /// as wide while they are the same.
    pub fn set_source(&mut self, source: Source) {
        self.release();
        self.source = source;
        self.reload();
    }

    /// Reads the rows again: a statement runs again.
    pub fn reload(&mut self) {
        self.release();
        self.generation += 1;
        self.chunks.clear();
        self.asked.clear();
        self.end = None;
        self.known = 0;
        self.cut = false;
        self.error = None;
        self.row = 0;
        self.rows.reset();
        self.value = None;
        self.counting = Counting::No;
        self.to_last = false;
        if let Some(editing) = &mut self.editing {
            editing.editor = None;
        }
    }

    /// Reads the rows again, as asked by a key; not those of a statement
    /// that changed something, which would do so once more.
    fn read_again(&mut self) -> GridOutcome {
        if let Source::Statement { once: true, .. } = self.source {
            return GridOutcome::Note("This changes data: run it again from the text.".into());
        }
        self.reload();
        GridOutcome::None
    }

    /// Lets go of the statement's cursor, if it has one.
    pub fn release(&mut self) {
        if let Source::Statement { cursor, .. } = &mut self.source
            && let Some(cursor) = cursor.take()
        {
            self.released.push(cursor);
        }
    }

    /// Shows `message` in place of the rows.
    pub fn fail(&mut self, message: String) {
        self.error = Some(message);
    }

    /// The cell selected: its row as shown, and its column.
    #[cfg(test)]
    #[must_use]
    pub fn selected(&self) -> (usize, usize) {
        (self.row, self.column)
    }

    #[cfg(test)]
    #[must_use]
    pub fn columns(&self) -> &[ColumnInfo] {
        &self.columns
    }

    #[must_use]
    pub fn showing_value(&self) -> bool {
        self.value.is_some()
    }

    /// The order the table's rows are read in.
    #[must_use]
    pub fn order(&self) -> &[Order] {
        match &self.source {
            Source::Table { order, .. } => order,
            Source::Statement { .. } => &[],
        }
    }

    /// The table's estimate of its rows, while unfiltered.
    fn estimate(&self) -> Option<u64> {
        match &self.source {
            Source::Table { estimate, filter, .. } if filter.is_empty() => *estimate,
            _ => None,
        }
    }

    /// Rows to scroll through: all there are once known, else those known
    /// and as many as estimated.
    fn total(&self) -> u64 {
        match self.end {
            Some(end) => end,
            None => self.known.max(self.estimate().unwrap_or(0)).max(self.known + 1),
        }
    }

    /// Rows shown: those added first, then those read.
    fn total_rows(&self) -> usize {
        usize::try_from(self.total()).unwrap_or(usize::MAX).saturating_add(self.added())
    }

    /// The row read at `stored`, if it is there.
    fn stored_row(&self, stored: usize) -> Option<&Vec<Cell>> {
        let row = stored as u64;
        self.chunks.get(&(row / CHUNK))?.get(usize::try_from(row % CHUNK).ok()?)
    }

    fn stored_cell(&self, stored: usize, column: usize) -> Option<&Cell> {
        self.stored_row(stored)?.get(column)
    }

    /// The cell read at row `row` as shown, and `column`: none of a row
    /// added.
    fn cell(&self, row: usize, column: usize) -> Option<&Cell> {
        match self.shown_row(row) {
            Shown::Stored(stored) => self.stored_cell(stored, column),
            Shown::Added(_) => None,
        }
    }

    /// Lets go of its cursor: the requests that close what the database
    /// holds for it.
    pub fn close(&mut self) -> Vec<GridRequest> {
        self.release();
        self.releases()
    }

    /// The requests that close cursors no longer read; asked of a grid
    /// even while it is not shown.
    pub fn releases(&mut self) -> Vec<GridRequest> {
        let project = self.project;
        self.released
            .drain(..)
            .map(|cursor| GridRequest {
                generation: self.generation,
                want: Want::Release,
                request: DatabaseRequest::Release { project, cursor },
            })
            .collect()
    }

    /// What to ask for: the chunks shown and the next, not asked yet; a
    /// statement's one at a time, as its cursor reads on.
    pub fn requests(&mut self) -> Vec<GridRequest> {
        let mut wanted = self.releases();
        if self.error.is_some() {
            return wanted;
        }
        if let Some(at) = self.value.as_ref().filter(|view| view.wants_whole()).map(ValueView::at) {
            let asked = self.value_request(at);
            if let Some(view) = &mut self.value {
                view.asked(asked.map(|request| wanted.push(request)));
            }
        }
        if let Some(at) = self.editor_wants() {
            match self.value_request(at) {
                Ok(request) => wanted.push(request),
                Err(why) => self.editor_unread(why),
            }
        }
        let statement = matches!(self.source, Source::Statement { .. });
        if self.counting == Counting::Wanted {
            self.counting = Counting::Asked;
            wanted.push(self.request(Want::Count));
        }
        if statement && !self.asked.is_empty() {
            return wanted;
        }
        // The rows added show first.
        let top = self.rows.offset.saturating_sub(self.added()) as u64;
        let page = self.rows.page() as u64;
        let first = top / CHUNK;
        let last = (top + page + CHUNK / 2) / CHUNK;
        for chunk in first..=last {
            let start = chunk * CHUNK;
            let beyond = match self.end {
                Some(end) => start >= end && start > 0,
                None => start > self.total(),
            };
            if beyond || self.chunks.contains_key(&chunk) || self.asked.contains(&chunk) {
                continue;
            }
            self.asked.insert(chunk);
            wanted.push(self.request(Want::Chunk(chunk)));
            if statement {
                break;
            }
        }
        wanted
    }

    fn request(&self, want: Want) -> GridRequest {
        let (project, connection) = (self.project, self.connection.clone());
        let limit = u32::try_from(CHUNK).unwrap_or(u32::MAX);
        let request = match (&self.source, want) {
            (Source::Table { table, filter, .. }, Want::Count) => DatabaseRequest::Count {
                project,
                connection,
                table: table.clone(),
                filter: filter.clone(),
            },
            (Source::Table { table, filter, order, .. }, _) => DatabaseRequest::Rows {
                project,
                connection,
                table: table.clone(),
                query: RowsQuery {
                    offset: chunk_start(want),
                    limit,
                    order: order.clone(),
                    filter: filter.clone(),
                },
            },
            (Source::Statement { statement, cursor, .. }, Want::Count) => {
                DatabaseRequest::CountRun {
                    project,
                    connection,
                    statement: statement.clone(),
                    cursor: *cursor,
                }
            }
            (Source::Statement { statement, cursor, .. }, _) => DatabaseRequest::Run {
                project,
                connection,
                statement: statement.clone(),
                cursor: *cursor,
                offset: chunk_start(want),
                limit,
            },
        };
        GridRequest { generation: self.generation, want, request }
    }

    /// The answer to a request made for `want`.
    pub fn answer(&mut self, generation: u64, want: Want, reply: &DatabaseReply) {
        if generation != self.generation {
            // A cursor opened for rows no longer wanted is let go.
            if let DatabaseReply::Ran { cursor: Some(cursor), .. } = reply {
                self.released.push(*cursor);
            }
            return;
        }
        match want {
            Want::Release | Want::Hold | Want::Edit | Want::Preview | Want::Begin | Want::End => {}
            Want::Value(row, column) => {
                if let DatabaseReply::Value { cursor: Some(cursor), .. } = reply {
                    self.reading_from(*cursor);
                }
                match reply {
                    DatabaseReply::Value { cell, .. } => self.editor_loaded(row, column, cell),
                    DatabaseReply::Failed { message } => self.editor_unread(message.clone()),
                    _ => {}
                }
                if let Some(value) = self.value.as_mut().filter(|value| value.at() == (row, column))
                {
                    value.answered(reply);
                }
            }
            Want::Count => {
                if let DatabaseReply::Count { cursor: Some(cursor), .. } = reply {
                    self.reading_from(*cursor);
                }
                self.counted(match reply {
                    DatabaseReply::Count { rows, .. } => Some(*rows),
                    _ => None,
                });
            }
            Want::Chunk(chunk) => {
                self.asked.remove(&chunk);
                match reply {
                    DatabaseReply::Rows { page } => self.read(chunk, page),
                    DatabaseReply::Ran { cursor, result, .. } => {
                        if let Source::Statement { cursor: kept, .. } = &mut self.source {
                            *kept = *cursor;
                        }
                        match &**result {
                            StatementResult::Rows { page, cut } => {
                                self.cut = *cut;
                                self.read(chunk, page);
                            }
                            // No rows, nor any to ask for again: its
                            // holder says what it did.
                            StatementResult::Done { .. } => {
                                self.end = Some(0);
                                self.chunks.insert(chunk, Vec::new());
                            }
                        }
                    }
                    DatabaseReply::Failed { message } => self.error = Some(message.clone()),
                    _ => self.error = Some("The database answered something else.".into()),
                }
            }
        }
    }

    /// The statement's rows are read from `cursor` now: opened again to
    /// count them or to read a value, the one before having gone.
    fn reading_from(&mut self, cursor: u64) {
        if let Source::Statement { cursor: kept, .. } = &mut self.source {
            *kept = Some(cursor);
        }
    }

    fn read(&mut self, chunk: u64, page: &Page) {
        let start = chunk * CHUNK;
        let read = page.rows.len() as u64;
        if page.more {
            self.known = self.known.max(start + read + 1);
        } else {
            self.end = Some(start + read);
            self.known = start + read;
        }
        if self.columns != page.columns {
            self.columns.clone_from(&page.columns);
            self.column = self.column.min(self.columns.len().saturating_sub(1));
            self.widths.clear();
        }
        self.measure(&page.rows);
        self.chunks.insert(chunk, page.rows.clone());
        // Rows past the end, as when jumped beyond it, are not there.
        if let Some(end) = self.end {
            let shown = usize::try_from(end).unwrap_or(usize::MAX).saturating_add(self.added());
            let last = shown.saturating_sub(1);
            if self.row > last {
                self.row = last;
                self.rows.reveal();
            }
        }
        // Far ones are let go.
        let around = self.rows.offset as u64 / CHUNK;
        self.chunks.retain(|chunk, _| chunk.abs_diff(around) <= KEEP);
    }

    /// Whether how many rows there are is not known yet, but can be.
    #[must_use]
    pub fn can_count(&self) -> bool {
        self.end.is_none()
            && self.counting == Counting::No
            && !self.columns.is_empty()
            && self.error.is_none()
    }

    /// Counts the rows, unless their number is known or on its way.
    fn count(&mut self) {
        if self.can_count() {
            self.counting = Counting::Wanted;
        }
    }

    /// The rows counted, none if that failed: it goes to the last one, if
    /// still asked to.
    fn counted(&mut self, rows: Option<u64>) {
        if self.counting != Counting::Asked {
            return;
        }
        self.counting = Counting::No;
        let to_last = std::mem::take(&mut self.to_last);
        let Some(rows) = rows else { return };
        self.end = Some(rows);
        self.known = rows;
        if !to_last {
            return;
        }
        let shown = usize::try_from(rows).unwrap_or(usize::MAX).saturating_add(self.added());
        self.row = shown.saturating_sub(1);
        self.rows.reveal();
    }

    /// Sizes the columns by their headers and the values of `rows`: they
    /// widen for wider values as these come, and never narrow, so that
    /// the grid stays put while scrolled.
    fn measure(&mut self, rows: &[Vec<Cell>]) {
        self.widths.resize(self.columns.len(), 0);
        for (index, column) in self.columns.iter().enumerate() {
            let header = header_width(column);
            let values = rows
                .iter()
                .map(|row| row.get(index).map_or(0, |cell| text_width(&shown_text(cell))));
            let widest = values.max().unwrap_or(0).max(header).clamp(NARROWEST, WIDEST);
            self.widths[index] = self.widths[index].max(widest);
        }
    }

    /// Sorts a table by `column` alone: up, then down, then as stored.
    pub fn sort(&mut self, column: usize) -> GridOutcome {
        let Some(name) = self.columns.get(column).map(|column| column.name.clone()) else {
            return GridOutcome::None;
        };
        let Source::Table { order, .. } = &mut self.source else { return GridOutcome::None };
        *order = match order.as_slice() {
            [order] if order.column == name && !order.descending => {
                vec![Order { column: name, descending: true }]
            }
            [order] if order.column == name => Vec::new(),
            _ => vec![Order { column: name, descending: false }],
        };
        self.reload();
        GridOutcome::Sorted
    }

    /// The selected cell's value, as text to copy: as it shows, with a
    /// change held for it.
    fn value_text(&self) -> Option<String> {
        let cell = self.shown_cell(self.row, self.column)?;
        Some(match cell {
            Cell::Null => "NULL".to_owned(),
            Cell::Bytes(size) => format!("{size} bytes"),
            cell => cell.text().unwrap_or_default().to_owned(),
        })
    }

    /// The value shown whole, to copy as it is shown.
    fn copy_value(&self) -> GridOutcome {
        self.value.as_ref().map_or(GridOutcome::None, |value| GridOutcome::Copy(value.copy_text()))
    }

    fn copy(&self) -> GridOutcome {
        self.value_text().map_or(GridOutcome::None, GridOutcome::Copy)
    }

    fn move_to(&mut self, row: isize, column: isize) {
        let last_row = self.total_rows().saturating_sub(1);
        self.row = self.row.saturating_add_signed(row).min(last_row);
        let last_column = self.columns.len().saturating_sub(1);
        self.column = self.column.saturating_add_signed(column).min(last_column);
        self.reveal_column |= column != 0;
        self.rows.reveal();
    }

    pub fn key(&mut self, key: KeyEvent) -> GridOutcome {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if let Some(value) = &mut self.value {
            match value.key(key) {
                ValueOutcome::None => {}
                ValueOutcome::Close => self.value = None,
                ValueOutcome::Copy => return self.copy_value(),
            }
            return GridOutcome::None;
        }
        if let Some(outcome) = self.edit_key(key) {
            return outcome;
        }
        let page = isize::try_from(self.rows.page()).unwrap_or(1);
        self.to_last = false;
        match key.code {
            KeyCode::Up => self.move_to(-1, 0),
            KeyCode::Down => self.move_to(1, 0),
            KeyCode::Left => self.move_to(0, -1),
            KeyCode::Right => self.move_to(0, 1),
            KeyCode::PageUp => self.move_to(-page, 0),
            KeyCode::PageDown => self.move_to(page, 0),
            KeyCode::Home if ctrl => self.move_to(isize::MIN, 0),
            KeyCode::End if ctrl => {
                self.move_to(isize::MAX, 0);
                self.to_last = self.end.is_none();
                self.count();
            }
            KeyCode::Home => self.move_to(0, isize::MIN),
            KeyCode::End => self.move_to(0, isize::MAX),
            KeyCode::Enter => self.show_value(),
            KeyCode::Char('b') if ctrl => return self.follow(),
            KeyCode::Char('s') if !ctrl => return self.sort(self.column),
            KeyCode::Char('c') => return self.copy(),
            KeyCode::Char('r') if !ctrl => return self.read_again(),
            KeyCode::F(5) => return self.read_again(),
            _ => {}
        }
        GridOutcome::None
    }

    /// A press on a part of the grid; a press elsewhere closes the value.
    pub fn click(&mut self, hit: SheetHit, double: bool) -> GridOutcome {
        if let Some(value) = &mut self.value {
            match hit {
                SheetHit::ValueRaw(raw) => value.show_raw(raw),
                SheetHit::ValueCopy => return self.copy_value(),
                SheetHit::Value | SheetHit::ValueScrollbar => {}
                _ => self.value = None,
            }
            return GridOutcome::None;
        }
        if self.is_editing() {
            if hit.in_editor() {
                return self.editor_click(hit);
            }
            // Elsewhere: what was typed is held, as when leaving a cell;
            // while the value whole is read, the editor stays.
            if !self.commit_edit() {
                return GridOutcome::None;
            }
        }
        match hit {
            SheetHit::Count => self.count(),
            SheetHit::Header(column) => {
                self.column = column;
                return self.sort(column);
            }
            SheetHit::Cell(row, column) => {
                self.row = row;
                self.column = column;
                if double {
                    if self.can_edit() {
                        return self.begin_edit(None, false);
                    }
                    self.show_value();
                }
            }
            _ => {}
        }
        GridOutcome::None
    }

    /// The row the selected value refers to, to open; or why not.
    pub fn follow(&self) -> GridOutcome {
        if let Some(follow) = self.reference() {
            return follow;
        }
        match self.columns.get(self.column) {
            Some(column) if column.refers.is_some() => GridOutcome::None,
            Some(column) => GridOutcome::Note(format!("{} refers to no other table.", column.name)),
            None => GridOutcome::None,
        }
    }

    /// Shows the selected cell's value whole, if there is one.
    fn show_value(&mut self) {
        let (Some(cell), Some(column)) =
            (self.shown_cell(self.row, self.column), self.columns.get(self.column))
        else {
            return;
        };
        self.value = Some(ValueView::new((self.row, self.column), cell, column.clone()));
    }

    /// The request for the value shown, whole; `None` with why if it
    /// cannot be read so.
    fn value_request(&self, (row, column): (usize, usize)) -> Result<GridRequest, String> {
        let of = match &self.source {
            Source::Table { table, .. } => {
                let key = self
                    .columns
                    .iter()
                    .enumerate()
                    .filter(|(_, info)| info.key)
                    .map(|(index, info)| match self.cell(row, index) {
                        Some(Cell::Number(text) | Cell::Text(text)) => {
                            Ok((info.name.clone(), text.clone()))
                        }
                        _ => Err("The row's key does not find it again."),
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                if key.is_empty() {
                    return Err("No primary key to read the rest by.".into());
                }
                ValueOf::Row {
                    table: table.clone(),
                    key,
                    column: self.columns[column].name.clone(),
                }
            }
            Source::Statement { statement, cursor, .. } => ValueOf::Result {
                statement: statement.clone(),
                cursor: *cursor,
                row: row.saturating_sub(self.added()) as u64,
                column,
            },
        };
        let request = DatabaseRequest::Value {
            project: self.project,
            connection: self.connection.clone(),
            of,
        };
        Ok(GridRequest { generation: self.generation, want: Want::Value(row, column), request })
    }

    /// Closes the value shown whole.
    pub fn close_value(&mut self) {
        self.value = None;
    }

    /// The wheel turned by `delta`: the value shown whole scrolls, else
    /// the rows.
    pub fn wheel(&mut self, delta: isize) {
        if let Some(editor) = self.full_editor() {
            editor.scroll(delta);
            return;
        }
        match &mut self.value {
            Some(value) => value.wheel(delta),
            None => self.rows.by(delta),
        }
    }

    /// Scrolls the columns by one; the selection stays where it is.
    pub fn scroll_sideways(&mut self, delta: isize) {
        let last = self.sideways.map_or(0, |bar| bar.last_left);
        self.left = self.left.saturating_add_signed(delta.signum()).min(last);
        self.reveal_column = false;
    }

    /// Where the columns of text before column `index` end.
    fn start_of(&self, index: usize) -> u64 {
        self.widths[..index.min(self.widths.len())].iter().map(|width| u64::from(*width) + 3).sum()
    }

    fn sideways_position(&self, bar: Sideways) -> ScrollPosition {
        ScrollPosition {
            total: self.start_of(self.widths.len()),
            offset: self.start_of(self.left),
            visible: bar.visible,
        }
    }

    /// A press on the sideways scrollbar at `x`: returns how far into the
    /// thumb it holds it.
    pub fn grab_sideways(&mut self, x: u16) -> Option<u16> {
        let bar = self.sideways?;
        let thumb = scrollbar::thumb(bar.track.width, self.sideways_position(bar))?;
        let at = x.saturating_sub(bar.track.x);
        let grab = if thumb.contains(at) { at - thumb.start } else { thumb.len / 2 };
        self.drag_sideways(x, grab);
        Some(grab)
    }

    /// Drags the sideways thumb, held `grab` columns into it, to `x`: the
    /// grid starts at the column nearest to where that is.
    pub fn drag_sideways(&mut self, x: u16, grab: u16) {
        let Some(bar) = self.sideways else { return };
        let top = i32::from(x) - i32::from(bar.track.x) - i32::from(grab);
        let offset = scrollbar::offset_at(bar.track.width, self.sideways_position(bar), top);
        let nearest =
            (0..=bar.last_left).min_by_key(|index| self.start_of(*index).abs_diff(offset));
        self.left = nearest.unwrap_or(0);
        self.reveal_column = false;
    }

    /// A press on a scrollbar at screen row `row`: the value's while it
    /// is shown whole, else the rows'. Returns how far into the thumb it
    /// holds it.
    pub fn grab(&mut self, row: u16) -> Option<u16> {
        if let Some(value) = &mut self.value {
            return value.grab(row);
        }
        if let Some(editor) = self.full_editor() {
            return editor.grab(row);
        }
        let total = self.total_rows();
        self.rows.grab(row, total)
    }

    pub fn drag(&mut self, row: u16, grab: u16) {
        if let Some(value) = &mut self.value {
            value.drag(row, grab);
            return;
        }
        if let Some(editor) = self.full_editor() {
            editor.drag_bar(row, grab);
            return;
        }
        let total = self.total_rows();
        self.rows.drag(row, grab, total);
    }

    /// What the column at `index` refers to, as its header's hint.
    #[must_use]
    pub fn column_hint(&self, index: usize) -> Option<String> {
        let column = self.columns.get(index)?;
        let refers = column
            .refers
            .as_ref()
            .map(|to| format!("→ {}.{} · Ctrl+B goes there", to.table, to.column));
        let key = column.key.then_some("Primary key");
        match (key, refers) {
            (Some(key), Some(refers)) => Some(format!("{key} {refers}")),
            (Some(key), None) => Some(format!("{key} · {}", column.type_name)),
            (None, Some(refers)) => Some(refers),
            (None, None) => Some(column.type_name.clone()).filter(|name| !name.is_empty()),
        }
    }

    /// Which rows show, of how many: "1–37 of ~190,480".
    #[must_use]
    pub fn position(&self) -> String {
        if self.columns.is_empty() || self.error.is_some() {
            return String::new();
        }
        if self.end == Some(0) {
            return "No rows".to_owned();
        }
        let total = self.total();
        let first = self.rows.offset as u64 + 1;
        let last = (self.rows.offset + self.rows.page()) as u64;
        let of = match (self.end, self.estimate()) {
            (Some(end), _) if self.cut => format!("the first {}", grouped(end)),
            (Some(end), _) => grouped(end),
            (None, Some(estimate)) if estimate >= self.known => format!("~{}", grouped(estimate)),
            (None, _) => format!("{}+", grouped(self.known)),
        };
        let counting = if self.counting == Counting::No { "" } else { "Counting…  " };
        format!("{counting}{}–{} of {of}", grouped(first), grouped(last.min(total)))
    }
}

fn chunk_start(want: Want) -> u64 {
    match want {
        Want::Chunk(chunk) => chunk * CHUNK,
        _ => 0,
    }
}

/// Columns a column's header takes: the key's icon, the name and room for
/// the sort arrow.
fn header_width(column: &ColumnInfo) -> u16 {
    let key = if column.key || column.refers.is_some() { 2 } else { 0 };
    key + text_width(&column.name) + 2
}

/// A value as a cell shows it: on one line.
fn shown_text(cell: &Cell) -> String {
    match cell {
        Cell::Null => "<null>".to_owned(),
        Cell::Bytes(size) => format!("‹{}›", file_size(*size)),
        Cell::Cut { start, .. } => format!("{}…", one_line(start)),
        Cell::Number(text) | Cell::Text(text) => one_line(text),
    }
}

/// Text on one line: line breaks as ↵, tabs and other controls as spaces.
fn one_line(text: &str) -> String {
    text.chars()
        .filter(|c| *c != '\r')
        .map(|c| match c {
            '\n' => '↵',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect()
}

/// Draws the grid in `area`, and over it the selected value while it is
/// shown whole, or the value being edited; `focused` while it has the
/// keys. Returns where the cursor is while a value is edited.
pub fn render(
    grid: &mut Grid,
    area: Rect,
    focused: bool,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Position> {
    let mut cursor = render_rows(grid, area, focused, buf, ctx, hits);
    if let Some(value) = &mut grid.value {
        super::value_view::render(value, area, buf, ctx, hits);
    }
    let column = grid
        .editing
        .as_ref()
        .and_then(|editing| editing.editor.as_ref())
        .map(|editor| editor.column);
    let info = column.and_then(|column| grid.columns.get(column)).cloned();
    if let (Some(editor), Some(info)) =
        (grid.editing.as_mut().and_then(|editing| editing.editor.as_mut()), info)
        && matches!(editor.kind, EditorKind::Full { .. })
    {
        cursor = edit::render_full(editor, &info, area, buf, ctx, hits);
    }
    cursor.filter(|_| focused)
}

#[expect(clippy::too_many_lines, reason = "the header, then the rows, cell by cell")]
fn render_rows(
    grid: &mut Grid,
    area: Rect,
    focused: bool,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Position> {
    hits.add(area, Hit::Sheet(SheetHit::Grid));
    let message = |text: &str, style: Style, buf: &mut Buffer| {
        let text = truncate(text, usize::from(area.width.saturating_sub(2)));
        put(buf, area.x + 1, area.y + 1, &text, style, area.right());
    };
    if let Some(error) = &grid.error {
        grid.rows.layout(0, Rect::default(), 0, None);
        message(error, Style::new().fg(ctx.theme.danger), buf);
        return None;
    }
    if grid.columns.is_empty() {
        grid.rows.layout(area.height.saturating_sub(1), Rect::default(), 0, None);
        message("Loading…", ctx.theme.muted, buf);
        return None;
    }
    let total = grid.total_rows();
    // The row numbers in a column of their own, as wide as the last one;
    // the values from past its line.
    let digits = text_width(&total.to_string()).max(2);
    let gutter_end = area.x + digits + 2;
    let x0 = gutter_end + 2;
    let end = area.right();
    lay_out_columns(grid, x0, end);

    // The header, then the rows, then the sideways scrollbar where the
    // columns are wider than the grid; the scrollbar of the rows on the
    // right.
    let bar_rows = u16::from(grid.sideways.is_some());
    let rows_area =
        Rect { y: area.y + 1, height: area.height.saturating_sub(1 + bar_rows), ..area };
    let track = Rect { x: area.right(), width: 1, ..rows_area };
    let first = grid.rows.layout(rows_area.height, track, total, Some(grid.row));
    if let Some(bar) = &mut grid.sideways {
        bar.track = Rect::new(x0, rows_area.bottom(), end.saturating_sub(x0), 1);
    }
    let mut placed = Vec::new();
    let mut x = x0;
    for (index, width) in grid.widths.iter().enumerate().skip(grid.left) {
        if x >= end {
            break;
        }
        placed.push((x, index));
        x += width + 3;
    }
    // Past the last column, nothing.
    let grid_end = x.saturating_sub(1).min(end);

    // The header: on a band, each column's key icon, its name, and its
    // sort arrow at its end.
    let separator = ctx.theme.border;
    let header_y = area.y;
    let icons = ctx.theme.icons;
    fill_row(buf, Rect::new(area.x, header_y, area.width, 1), ctx.theme.group);
    put(buf, gutter_end, header_y, "│", separator, end);
    let name_style = Style::new().add_modifier(Modifier::BOLD).patch(ctx.theme.secondary);
    let sortable = matches!(grid.source, Source::Table { .. });
    for &(x, index) in &placed {
        let column = &grid.columns[index];
        let width = grid.widths[index];
        let cell_end = (x + width).min(end);
        let cell = Rect::new(x.saturating_sub(1), header_y, cell_end + 1 - x.saturating_sub(1), 1);
        if sortable {
            let hit = Hit::Sheet(SheetHit::Header(index));
            hits.add(cell, hit);
            if ctx.hovered(hit) {
                buf.set_style(cell, ctx.theme.hover);
            }
        }
        // A primary key's in gold, a foreign key's in the accent, as an
        // IDE marks them.
        let mut name_x = x;
        if column.key || column.refers.is_some() {
            let color = if column.key { ctx.theme.attention } else { ctx.theme.accent };
            name_x = put(buf, x, header_y, icons.key, Style::new().fg(color), cell_end).right() + 1;
        }
        let sorted = grid.order().iter().find(|order| order.column == column.name);
        let room = cell_end.saturating_sub(name_x + if sorted.is_some() { 2 } else { 0 });
        put(buf, name_x, header_y, &fit(&column.name, room), name_style, cell_end);
        if let Some(order) = sorted {
            let arrow = if order.descending { icons.sort_down } else { icons.sort_up };
            let arrow_x = cell_end.saturating_sub(1);
            put(buf, arrow_x, header_y, arrow, Style::new().fg(ctx.theme.accent), cell_end + 1);
        }
        put(buf, cell_end + 1, header_y, "│", separator, end);
    }

    // The rows: those added first, each with a + for its number, then
    // those read; changes held show on them.
    let selected_style = if focused { ctx.theme.highlight } else { ctx.theme.highlight_dim };
    let editor_at = grid
        .editing
        .as_ref()
        .and_then(|editing| editing.editor.as_ref())
        .map(|editor| (editor.row, editor.column));
    let mut editor_cell = None;
    for (y, row) in (rows_area.y..rows_area.bottom()).zip(first..total) {
        let selected_row = row == grid.row;
        let band = Rect::new(area.x, y, grid_end - area.x, 1);
        if let Some(stripe) = ctx.theme.row_stripe.filter(|_| row % 2 == 1) {
            fill_row(buf, band, stripe);
        }
        let (id, mark) = grid.row_state(row);
        if mark != Mark::None {
            buf.set_style(band, edit::marked(mark, Style::new(), ctx));
        }
        if selected_row {
            fill_row(buf, band, ctx.theme.hover);
        }
        let shown = grid.shown_row(row);
        let edits = grid.editing.as_ref().map(|editing| &editing.edits);
        // To delete, failed or not.
        let deleted = id.as_ref().zip(edits).is_some_and(|(id, edits)| edits.is_deleted(id));
        let (number, number_style) = match (shown, deleted) {
            (Shown::Added(_), _) => ("+".to_owned(), Style::new().fg(ctx.theme.busy)),
            (_, true) => ("−".to_owned(), Style::new().fg(ctx.theme.danger)),
            (Shown::Stored(stored), _) => {
                let style = if selected_row { ctx.theme.secondary } else { ctx.theme.muted };
                ((stored + 1).to_string(), style)
            }
        };
        let number_x = gutter_end.saturating_sub(1 + text_width(&number));
        put(buf, number_x, y, &number, number_style, gutter_end);
        put(buf, gutter_end, y, "│", separator, end);
        let loaded = match shown {
            Shown::Added(_) => true,
            Shown::Stored(stored) => grid.chunks.contains_key(&(stored as u64 / CHUNK)),
        };
        for (place, &(x, index)) in placed.iter().enumerate() {
            let width = grid.widths[index];
            let cell_end = (x + width).min(end);
            put(buf, cell_end + 1, y, "│", separator, end);
            let cell_area =
                Rect::new(x.saturating_sub(1), y, cell_end + 1 - x.saturating_sub(1), 1);
            hits.add(cell_area, Hit::Sheet(SheetHit::Cell(row, index)));
            if editor_at == Some((row, index)) {
                editor_cell = Some(cell_area);
            }
            let selected = selected_row && index == grid.column;
            let info = &grid.columns[index];
            let held = id.as_ref().zip(edits).and_then(|(id, edits)| edits.value(id, &info.name));
            if held.is_some() && mark == Mark::None {
                buf.set_style(cell_area, edit::marked(Mark::Changed, Style::new(), ctx));
            }
            if selected {
                buf.set_style(cell_area, selected_style);
            }
            if !loaded {
                if place == 0 {
                    put(buf, x, y, "…", ctx.theme.muted, cell_end);
                }
                continue;
            }
            let held = held.map(|value| value.cell(info));
            let cell = match (&held, shown) {
                (Some(cell), _) => cell,
                (None, Shown::Stored(stored)) => {
                    let Some(cell) = grid.stored_cell(stored, index) else { continue };
                    cell
                }
                // A value of a row added the database fills.
                (None, Shown::Added(_)) => {
                    let text = if info.auto || info.generated || info.default.is_some() {
                        "<default>"
                    } else {
                        "<null>"
                    };
                    put(buf, x, y, &fit(text, width), ctx.theme.muted, cell_end);
                    continue;
                }
            };
            let text = fit(&shown_text(cell), width);
            let mut style = match cell {
                Cell::Null | Cell::Bytes(_) => ctx.theme.muted,
                _ => Style::new(),
            };
            if deleted {
                style = style.add_modifier(Modifier::CROSSED_OUT);
            }
            if selected {
                style = style.patch(selected_style);
            }
            let right_aligned = matches!(cell, Cell::Number(_)) || info.numeric;
            let text_x =
                if right_aligned { x + width.saturating_sub(text_width(&text)) } else { x };
            put(buf, text_x, y, &text, style, cell_end);
        }
    }
    // The value being typed, over its cell.
    let mut cursor = None;
    if let (Some(cell), Some(editor)) =
        (editor_cell, grid.editing.as_ref().and_then(|editing| editing.editor.as_ref()))
        && let EditorKind::Line(input) = &editor.kind
    {
        let choices = grid.columns.get(editor.column).map(ColumnInfo::choices).unwrap_or_default();
        cursor = Some(edit::render_line(input, &choices, cell, end, buf, ctx, hits));
    }
    if total == 0 {
        put(buf, x0, rows_area.y, "No rows", ctx.theme.muted, end);
    }
    list_scrollbar(&grid.rows, total, Hit::Sheet(SheetHit::Scrollbar), buf, ctx, hits);
    render_sideways(grid, buf, ctx, hits);
    cursor
}

/// Decides the first column shown: the one scrolled to, or, when the
/// selection moved, one that shows the selected column; never further
/// than the last columns fill the grid. Notes the sideways scrollbar.
fn lay_out_columns(grid: &mut Grid, x0: u16, end: u16) {
    let room = u64::from(end.saturating_sub(x0)) + 1;
    let total = grid.start_of(grid.widths.len());
    // The first column from which the rest fit.
    let mut last_left = grid.widths.len().saturating_sub(1);
    while last_left > 0 && total - grid.start_of(last_left - 1) <= room {
        last_left -= 1;
    }
    if total <= room {
        last_left = 0;
    }
    if grid.reveal_column {
        grid.reveal_column = false;
        grid.left = grid.left.min(grid.column);
        // Further while the selected column ends past the grid.
        while grid.left < grid.column
            && grid.start_of(grid.column + 1) - grid.start_of(grid.left) > room
        {
            grid.left += 1;
        }
    }
    grid.left = grid.left.min(last_left);
    grid.sideways =
        (total > room).then_some(Sideways { track: Rect::default(), visible: room, last_left });
}

/// The sideways scrollbar: a thumb as wide as the share of the columns
/// shown.
fn render_sideways(grid: &Grid, buf: &mut Buffer, ctx: &ViewContext<'_>, hits: &mut HitMap) {
    let Some(bar) = grid.sideways else { return };
    let Some(thumb) = scrollbar::thumb(bar.track.width, grid.sideways_position(bar)) else {
        return;
    };
    let hit = Hit::Sheet(SheetHit::Sideways);
    let style = if ctx.hovered(hit) { ctx.theme.border_active } else { ctx.theme.border };
    for x in bar.track.x + thumb.start..bar.track.x + thumb.start + thumb.len {
        if let Some(cell) = buf.cell_mut((x, bar.track.y)) {
            cell.set_symbol("━").set_style(style);
        }
    }
    hits.add(bar.track, hit);
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    pub(crate) fn column(name: &str, numeric: bool) -> ColumnInfo {
        ColumnInfo {
            name: name.into(),
            type_name: "t".into(),
            nullable: true,
            key: name == "id",
            numeric,
            binary: false,
            default: None,
            ..ColumnInfo::default()
        }
    }

    pub(crate) fn page(offset: u64, rows: u64, more: bool) -> Page {
        Page {
            columns: vec![column("id", true), column("name", false)],
            key: vec![0],
            rows: (offset..offset + rows)
                .map(|n| vec![Cell::Number(n.to_string()), Cell::Text(format!("n{n}"))])
                .collect(),
            offset,
            more,
        }
    }

    fn table() -> Grid {
        let source = Source::Table {
            table: "users".into(),
            filter: String::new(),
            order: Vec::new(),
            estimate: Some(1000),
        };
        Grid::new(ProjectId::new(), "env".into(), source)
    }

    fn rows(page: Page) -> DatabaseReply {
        DatabaseReply::Rows { page: Arc::new(page) }
    }

    #[test]
    fn asks_for_the_chunks_shown_once_and_drops_old_answers() {
        let mut grid = table();
        let asked = grid.requests();
        assert_eq!(asked.len(), 1);
        assert_eq!(grid.requests(), Vec::new());
        grid.answer(asked[0].generation, Want::Chunk(0), &rows(page(0, CHUNK, true)));
        assert_eq!(grid.cell(5, 1), Some(&Cell::Text("n5".into())));
        // Sorting starts over: an answer from before is dropped.
        assert_eq!(grid.key(KeyEvent::from(KeyCode::Char('s'))), GridOutcome::Sorted);
        assert_eq!(grid.order(), [Order { column: "id".into(), descending: false }]);
        grid.answer(asked[0].generation, Want::Chunk(0), &rows(page(0, CHUNK, true)));
        assert_eq!(grid.cell(5, 1), None);
        let again = grid.requests();
        let DatabaseRequest::Rows { query, .. } = &again[0].request else { panic!() };
        assert_eq!(query.order.len(), 1);
    }

    #[test]
    fn learns_the_end_and_keeps_the_selection_before_it() {
        let mut grid = table();
        let asked = grid.requests();
        grid.answer(asked[0].generation, Want::Chunk(0), &rows(page(0, 30, false)));
        assert_eq!(grid.end, Some(30));
        grid.key(KeyEvent::new(KeyCode::End, KeyModifiers::CONTROL));
        assert_eq!(grid.row, 29);
        assert_eq!(grid.key(KeyEvent::from(KeyCode::Char('c'))), GridOutcome::Copy("29".into()));
    }

    #[test]
    fn counts_the_rows_when_asked_and_stays_where_it_is() {
        let mut grid = table();
        let asked = grid.requests();
        assert!(!grid.can_count(), "nothing is read yet");
        grid.answer(asked[0].generation, Want::Chunk(0), &rows(page(0, CHUNK, true)));
        assert!(grid.can_count());
        grid.click(SheetHit::Count, false);
        assert!(grid.position().starts_with("Counting…  1–"), "{}", grid.position());
        assert!(!grid.can_count(), "once at a time");
        let asked = grid.requests();
        let count = asked.iter().find(|asked| asked.want == Want::Count).expect("asked");
        // Keys on the way do not stop it.
        grid.key(KeyEvent::from(KeyCode::Down));
        let reply = DatabaseReply::Count { rows: 70_000, cursor: None };
        grid.answer(count.generation, Want::Count, &reply);
        assert_eq!((grid.row, grid.end), (1, Some(70_000)));
        assert!(grid.position().ends_with("of 70,000"), "{}", grid.position());
        assert!(!grid.can_count());
    }

    #[test]
    fn a_count_that_fails_can_be_asked_again() {
        let mut grid = table();
        let asked = grid.requests();
        grid.answer(asked[0].generation, Want::Chunk(0), &rows(page(0, CHUNK, true)));
        grid.key(KeyEvent::new(KeyCode::End, KeyModifiers::CONTROL));
        let asked = grid.requests();
        let count = asked.iter().find(|asked| asked.want == Want::Count).expect("asked");
        let reply = DatabaseReply::Failed { message: "too slow".into() };
        grid.answer(count.generation, Want::Count, &reply);
        assert!(grid.can_count());
    }

    #[test]
    fn reads_a_statement_on_through_its_cursor_and_lets_it_go() {
        let statement = Statement::read("select 1");
        let source = Source::Statement { statement, cursor: None, once: true };
        let mut grid = Grid::new(ProjectId::new(), "env".into(), source);
        grid.rows.layout(500, Rect::new(0, 0, 1, 500), 0, None);
        let asked = grid.requests();
        assert_eq!(asked.len(), 1, "one at a time");
        let DatabaseRequest::Run { cursor: None, offset: 0, .. } = asked[0].request else {
            panic!()
        };
        let ran = DatabaseReply::Ran {
            cursor: Some(7),
            result: Arc::new(StatementResult::Rows { page: page(0, CHUNK, true), cut: false }),
            millis: 3,
        };
        grid.answer(asked[0].generation, Want::Chunk(0), &ran);
        let next = grid.requests();
        let DatabaseRequest::Run { cursor: Some(7), offset: 200, .. } = next[0].request else {
            panic!("{next:?}")
        };
        // What changed something is not run again by a key.
        assert!(matches!(grid.key(KeyEvent::from(KeyCode::Char('r'))), GridOutcome::Note(_)));
        assert_eq!(grid.requests(), Vec::new());
        // Run again: the cursor is let go.
        grid.reload();
        let asked = grid.requests();
        assert_eq!(asked[0].want, Want::Release);
        let DatabaseRequest::Run { cursor: None, .. } = asked[1].request else { panic!() };
        // Not sortable.
        assert_eq!(grid.sort(0), GridOutcome::None);
    }

    #[test]
    fn says_when_not_all_rows_are_kept() {
        let mut grid = table();
        grid.rows.layout(10, Rect::new(0, 0, 1, 10), 5, None);
        let result = Arc::new(StatementResult::Rows { page: page(0, 5, false), cut: true });
        let ran = DatabaseReply::Ran { cursor: None, result, millis: 1 };
        grid.answer(grid.generation(), Want::Chunk(0), &ran);
        assert_eq!(grid.position(), "1–5 of the first 5");
    }

    #[test]
    fn scrolls_sideways_to_either_end_and_back_to_the_selection() {
        let mut grid = table();
        grid.columns = (0..10).map(|n| column(&format!("c{n}"), false)).collect();
        grid.widths = vec![17; 10];
        // Room for three columns of twenty.
        lay_out_columns(&mut grid, 0, 59);
        assert_eq!(grid.sideways.map(|bar| bar.last_left), Some(7));
        for _ in 0..20 {
            grid.scroll_sideways(1);
            lay_out_columns(&mut grid, 0, 59);
        }
        assert_eq!(grid.left, 7);
        for _ in 0..20 {
            grid.scroll_sideways(-1);
            lay_out_columns(&mut grid, 0, 59);
        }
        assert_eq!(grid.left, 0, "all the way back");
        // Moving the selection brings it into view.
        grid.column = 5;
        grid.key(KeyEvent::from(KeyCode::Right));
        lay_out_columns(&mut grid, 0, 59);
        assert_eq!(grid.left, 4);
    }

    #[test]
    fn values_show_on_one_line() {
        assert_eq!(shown_text(&Cell::Text("a\r\nb\tc".into())), "a↵b c");
        assert_eq!(shown_text(&Cell::Bytes(2048)), "‹2.0KB›");
        assert_eq!(header_width(&column("id", true)), 6);
    }
}
