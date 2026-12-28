//! Editing a table's rows in its grid, as an IDE has it: a value typed
//! over its cell, or in an editor of its own when long; NULL set; rows
//! added and marked to delete. floon holds the changes until submitted;
//! the grid makes each to its own copy at once ([`Edits`]), and shows them: a changed value tinted, a row added
//! with a `+`, one to delete struck out. Where the rows can't be edited,
//! a key that would edit says why.
//!
//! ```text
//! │    │ ⚷ id │ name         │ ⚷ group_id │
//! │  + │      │ Ann          │     <null> │   added, at the top
//! │  1 │    1 │ ▏Omar A▕ …   │          4 │   typed over its cell
//! │  − │    2 │ Wali         │          7 │   to delete
//! ```

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use protocol::{
    Cell, ColumnInfo, TableKind, Value,
    edits::{self, Edits, RowEdit, RowId},
};
use ratatui::{
    buffer::Buffer,
    layout::{Margin, Position, Rect},
    style::{Modifier, Style},
};

use super::{CHUNK, Grid, GridOutcome, laid::Laid};
use crate::{
    hit::{Hit, HitMap, SheetHit},
    views::{ViewContext, centered, floating_card, list_scrollbar, put, text_width, truncate},
    widgets::{CodeEditor, Decoration, EditorOutcome, EditorStyle, TextInput},
};

/// What a grid of a table holds to edit its rows.
#[derive(Debug, Default)]
pub(super) struct Editing {
    pub view: bool,
    pub writable: bool,
    pub edits: Edits,
    /// The edits made to them that floon was not asked for yet.
    pub unsent: Vec<RowEdit>,
    pub editor: Option<CellEditor>,
    /// The changes were sent: until answered, they stay as they are.
    pub sent: bool,
    /// The change that failed: its row, and why.
    pub failed: Option<(RowId, String)>,
}

impl Editing {
    /// Makes `edit` at once; floon is asked for it next.
    fn make(&mut self, edit: RowEdit) {
        self.edits.apply(edit.clone());
        self.unsent.push(edit);
    }
}

/// A value being edited.
#[derive(Debug)]
pub(super) struct CellEditor {
    /// Where it shows: its row and column.
    pub row: usize,
    pub column: usize,
    pub id: RowId,
    /// The value as read, if known whole: the change is made only while
    /// it is still so.
    pub was: Option<Value>,
    /// Something was typed: only then is there a change to hold. NULL
    /// looked at is not made an empty text.
    pub touched: bool,
    pub kind: EditorKind,
}

#[derive(Debug)]
pub(super) enum EditorKind {
    /// Over its cell, on one line.
    Line(TextInput),
    /// In an editor of its own, over the rows.
    Full {
        editor: Box<CodeEditor>,
        /// JSON shown laid out, not as stored.
        laid: Option<Box<Laid>>,
        /// Why the value can't be edited, once it was read whole.
        error: Option<String>,
        /// The value whole, where the cell holds only its start.
        load: Load,
    },
}

/// The value whole, for the editor of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Load {
    /// In the editor.
    Done,
    Wanted,
    Asked,
    /// Not to be had: only its start is known, which is never set.
    Failed,
}

/// What a cell's menu offers.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CellChoices {
    /// The table its value refers to, to go to.
    pub follows: Option<String>,
    pub edit: bool,
    pub null: bool,
}

impl Load {
    /// Whether the text can be edited: once read whole, or while it is
    /// read for a value `typed` over, which it does not replace.
    fn typable(self, typed: bool) -> bool {
        self == Self::Done || (typed && self != Self::Failed)
    }
}

impl EditorKind {
    /// The editor of its own, with `text`; JSON on one line laid out.
    fn full(text: &str, load: Load) -> Self {
        let laid = Laid::new(text).map(Box::new);
        let editor = laid.as_ref().map_or_else(|| CodeEditor::exact(text), |laid| laid.editor());
        Self::Full { editor: Box::new(editor), laid, error: None, load }
    }
}

/// How a cell shows a change held for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mark {
    None,
    /// A value set.
    Changed,
    /// Of a row added.
    Added,
    /// Of a row to delete.
    Deleted,
    /// Of the row whose change failed.
    Failed,
}

/// A row as it shows: one added, at the top, or one read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shown {
    Added(u64),
    Stored(usize),
}

impl Grid {
    /// Lets its rows be edited, as a table of `kind` that is `writable`
    /// or not; the changes held stay.
    pub fn set_editable(&mut self, kind: TableKind, writable: bool) {
        let editing = self.editing.get_or_insert_with(Box::default);
        editing.view = kind == TableKind::View;
        editing.writable = writable;
        if !writable {
            editing.editor = None;
        }
    }

    /// Why its rows can't be edited, if they can't.
    pub(super) fn not_editable(&self) -> Option<&'static str> {
        let editing = self.editing.as_ref()?;
        let kind = if editing.view { TableKind::View } else { TableKind::Table };
        edits::not_editable(kind, &self.columns, editing.writable)
    }

    /// Why nothing can be changed just now, if so: its rows can't be
    /// edited, or their changes are being made.
    fn refused(&self) -> Option<&'static str> {
        let sent = self.editing.as_ref().is_some_and(|editing| editing.sent);
        self.not_editable().or(sent.then_some("Wait: the changes are being submitted."))
    }

    /// The selected value to change: its row and its column; or why it
    /// can't be.
    fn to_change(&self) -> Result<(RowId, ColumnInfo), GridOutcome> {
        let note = |text: String| Err(GridOutcome::Note(text));
        if let Some(why) = self.refused() {
            return note(why.into());
        }
        let Some(info) = self.columns.get(self.column) else { return Err(GridOutcome::None) };
        if let Some(why) = info.not_editable() {
            return note(format!("{} {why}", info.name));
        }
        // SQLite keeps bytes in a column of any type.
        if let Some(Cell::Bytes(_)) = self.cell(self.row, self.column) {
            return note("The value is binary: it can't be edited here.".into());
        }
        match self.row_id(self.row) {
            Some(id) => Ok((id, info.clone())),
            None => note("The row's key is not known whole: it can't be edited.".into()),
        }
    }

    /// Selects the cell at `row` and `column`, and says what its menu
    /// offers: the table its value refers to, if it does; whether it can
    /// be edited, and set to NULL.
    pub fn cell_choices(&mut self, row: usize, column: usize) -> CellChoices {
        self.row = row;
        self.column = column;
        let follows = match self.reference() {
            Some(GridOutcome::Follow { table, .. }) => Some(table),
            _ => None,
        };
        let edit = self.editing.is_some() && self.to_change().is_ok();
        let null = edit && self.columns.get(column).is_some_and(|column| column.nullable);
        CellChoices { follows, edit, null }
    }

    /// Edits the selected value in the larger editor.
    pub fn edit_selected(&mut self) -> GridOutcome {
        self.begin_edit(None, true)
    }

    /// Sets the selected value to NULL.
    pub fn null_selected(&mut self) -> GridOutcome {
        self.set_null()
    }

    /// Holds `value` for `info` of the row `id`, the selected one.
    fn hold(&mut self, id: &RowId, info: &ColumnInfo, value: Value) {
        let was = self.was(self.row, self.column);
        if let Some(editing) = &mut self.editing {
            let (row, column) = (id.clone(), info.name.clone());
            editing.make(RowEdit::Set { row, column, value, was });
            editing.failed = None;
        }
    }

    /// Whether the selected column takes NULL, and can be set.
    #[must_use]
    pub fn selected_nullable(&self) -> bool {
        self.columns
            .get(self.column)
            .is_some_and(|column| column.nullable && column.not_editable().is_none())
    }

    /// Whether its rows can be edited now.
    #[must_use]
    pub fn can_edit(&self) -> bool {
        self.editing.is_some() && self.not_editable().is_none()
    }

    /// The changes held, if its rows can be edited.
    #[must_use]
    pub fn edits(&self) -> Option<&Edits> {
        self.editing.as_ref().map(|editing| &editing.edits)
    }

    /// Rows added, shown at the top.
    pub(super) fn added(&self) -> usize {
        self.editing.as_ref().map_or(0, |editing| editing.edits.added())
    }

    /// What row `row` shows.
    pub(super) fn shown_row(&self, row: usize) -> Shown {
        let added = self.editing.as_ref().and_then(|editing| editing.edits.added_at(row));
        added.map_or_else(|| Shown::Stored(row - self.added()), Shown::Added)
    }

    /// The row row `row` shows, to hold changes for: none where its key
    /// is not known whole.
    pub(super) fn row_id(&self, row: usize) -> Option<RowId> {
        match self.shown_row(row) {
            Shown::Added(number) => Some(RowId::New(number)),
            Shown::Stored(stored) => {
                let cells = self.stored_row(stored)?;
                edits::key_of(&self.columns, cells).map(RowId::Stored)
            }
        }
    }

    /// The cell at `row` and `column` as it shows: the value held for it,
    /// else as read.
    #[must_use]
    pub fn shown_cell(&self, row: usize, column: usize) -> Option<Cell> {
        let info = self.columns.get(column)?;
        if let Some(editing) = &self.editing
            && let Some(id) = self.row_id(row)
            && let Some(value) = editing.edits.value(&id, &info.name)
        {
            return Some(value.cell(info));
        }
        match self.shown_row(row) {
            Shown::Added(_) => None,
            Shown::Stored(stored) => self.stored_cell(stored, column).cloned(),
        }
    }

    /// The row at `row`, if changes can be held for it, and how it shows
    /// those held: added, to delete, failed. Its values set show each.
    pub(super) fn row_state(&self, row: usize) -> (Option<RowId>, Mark) {
        let Some(editing) = &self.editing else { return (None, Mark::None) };
        let Some(id) = self.row_id(row) else { return (None, Mark::None) };
        let mark = if editing.failed.as_ref().is_some_and(|(failed, _)| *failed == id) {
            Mark::Failed
        } else if editing.edits.is_deleted(&id) {
            Mark::Deleted
        } else if matches!(id, RowId::New(_)) {
            Mark::Added
        } else {
            Mark::None
        };
        (Some(id), mark)
    }

    /// Whether a value is being edited.
    #[must_use]
    pub fn is_editing(&self) -> bool {
        self.editing.as_ref().is_some_and(|editing| editing.editor.is_some())
    }

    /// Whether the value is edited in an editor of its own.
    #[must_use]
    pub fn editing_full(&self) -> bool {
        let editor = self.editing.as_ref().and_then(|editing| editing.editor.as_ref());
        matches!(editor, Some(CellEditor { kind: EditorKind::Full { .. }, .. }))
    }

    /// A key, while the rows can be edited or a value is: `None` if it is
    /// not one that edits. Where the rows can't be edited, Enter shows
    /// the value and the letters are the grid's keys; the keys that only
    /// edit say why not.
    pub(super) fn edit_key(&mut self, key: KeyEvent) -> Option<GridOutcome> {
        self.editing.as_ref()?;
        if self.is_editing() {
            return Some(self.editor_key(key));
        }
        let editable = self.not_editable().is_none();
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        // Most terminals send Ctrl+Enter and Shift+Enter as Enter: Alt+Enter
        // and Shift+F2 are the keys that reach it everywhere.
        Some(match key.code {
            KeyCode::Enter if alt || ctrl => GridOutcome::Submit,
            KeyCode::Char('s') if ctrl => GridOutcome::Submit,
            KeyCode::Enter if !editable => return None,
            KeyCode::Enter | KeyCode::F(2) if shift => self.begin_edit(None, true),
            KeyCode::Enter | KeyCode::F(2) => self.begin_edit(None, false),
            KeyCode::Char('n' | 'N') if ctrl && alt => self.set_null(),
            KeyCode::Char('z') if ctrl => {
                self.undo();
                GridOutcome::None
            }
            KeyCode::Insert => self.add_row(),
            KeyCode::Char('n') if ctrl => self.add_row(),
            KeyCode::Delete => self.toggle_delete(),
            KeyCode::Char(' ') if editable && self.selected_is_boolean() => self.toggle_boolean(),
            KeyCode::Char(c) if editable && !ctrl && !alt => self.begin_edit(Some(c), false),
            _ => return None,
        })
    }

    fn selected_is_boolean(&self) -> bool {
        self.columns.get(self.column).is_some_and(ColumnInfo::is_boolean)
    }

    /// Sets the selected yes-or-no value to the other.
    fn toggle_boolean(&mut self) -> GridOutcome {
        let (id, info) = match self.to_change() {
            Ok(found) => found,
            Err(why) => return why,
        };
        let now = match self.shown_cell(self.row, self.column) {
            Some(Cell::Number(text) | Cell::Text(text)) => text,
            _ => String::new(),
        };
        let yes = matches!(now.to_ascii_lowercase().as_str(), "1" | "t" | "true");
        // MySQL and SQLite keep it as a number: `true` would be text.
        let value = match (info.numeric, yes) {
            (false, true) => "false",
            (false, false) => "true",
            (true, true) => "0",
            (true, false) => "1",
        };
        self.hold(&id, &info, Value::Text(value.into()));
        GridOutcome::None
    }

    /// The value at `row` and `column` as read, if known whole.
    /// What the columns of row `row` held as read, each one read whole:
    /// a row is deleted only while they still do.
    fn read_row(&self, row: usize) -> Vec<(String, Value)> {
        let Shown::Stored(stored) = self.shown_row(row) else { return Vec::new() };
        self.columns
            .iter()
            .enumerate()
            .filter_map(|(index, column)| {
                let was = self.stored_cell(stored, index).and_then(Value::of)?;
                Some((column.name.clone(), was))
            })
            .collect()
    }

    fn was(&self, row: usize, column: usize) -> Option<Value> {
        match self.shown_row(row) {
            Shown::Stored(stored) => self.stored_cell(stored, column).and_then(Value::of),
            Shown::Added(_) => None,
        }
    }

    /// Starts editing the selected value: over its cell, from `typed` if
    /// typed, else as it is; in an editor of its own with `full`, or when
    /// it takes more than a line.
    pub(super) fn begin_edit(&mut self, typed: Option<char>, full: bool) -> GridOutcome {
        let (id, info) = match self.to_change() {
            Ok(found) => found,
            Err(why) => return why,
        };
        let (row, column) = (self.row, self.column);
        if typed.is_none() && !full && info.is_boolean() {
            return self.toggle_boolean();
        }
        let cell = self.shown_cell(row, column);
        let was = self.was(row, column);
        let cut = matches!(cell, Some(Cell::Cut { .. }));
        let text = match &cell {
            Some(Cell::Number(text) | Cell::Text(text) | Cell::Cut { start: text, .. }) => {
                text.clone()
            }
            _ => String::new(),
        };
        // On one line, a line break or a tab would be lost, and JSON is
        // hard to read. A value cut
        // is read whole first, typed over or not: only then is it known
        // what it was, and set only while it still is.
        let long = full || cut || text.contains(char::is_control);
        let text = typed.map_or(text, String::from);
        let kind = if long || Laid::new(&text).is_some() {
            EditorKind::full(&text, if cut { Load::Wanted } else { Load::Done })
        } else {
            EditorKind::Line(TextInput::new(&text))
        };
        let editing = self.editing.as_mut().expect("editable");
        editing.editor = Some(CellEditor { row, column, id, was, touched: typed.is_some(), kind });
        GridOutcome::None
    }

    /// The value of the cell being edited arrived whole: the editor
    /// takes it.
    pub(super) fn editor_loaded(&mut self, row: usize, column: usize, cell: &Cell) {
        let Some(editor) = self.editing.as_mut().and_then(|editing| editing.editor.as_mut()) else {
            return;
        };
        if (editor.row, editor.column) != (row, column) {
            return;
        }
        let EditorKind::Full { load: load @ Load::Asked, error, .. } = &mut editor.kind else {
            return;
        };
        // Cut still, it is too long; its start alone is never set.
        let (Some(was), Some(whole)) = (Value::of(cell), cell.text()) else {
            *load = Load::Failed;
            *error = Some("Too long to edit here.".into());
            return;
        };
        *load = Load::Done;
        // Typed over, what was typed stays.
        if !editor.touched {
            editor.kind = EditorKind::full(whole, Load::Done);
        }
        editor.was = Some(was);
    }

    /// Whether the editor wants the value whole, not asked for yet:
    /// where it is. Asked for once.
    pub(super) fn editor_wants(&mut self) -> Option<(usize, usize)> {
        let editor = self.editing.as_mut()?.editor.as_mut()?;
        match &mut editor.kind {
            EditorKind::Full { load: load @ Load::Wanted, .. } => {
                *load = Load::Asked;
                Some((editor.row, editor.column))
            }
            _ => None,
        }
    }

    /// The value whole could not be read: the editor says why.
    pub(super) fn editor_unread(&mut self, why: String) {
        if let Some(CellEditor { kind: EditorKind::Full { load, error, .. }, .. }) =
            self.editing.as_mut().and_then(|editing| editing.editor.as_mut())
        {
            *load = Load::Failed;
            *error = Some(why);
        }
    }

    fn editor_key(&mut self, key: KeyEvent) -> GridOutcome {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        if key.code == KeyCode::Esc {
            self.close_editor();
            return GridOutcome::None;
        }
        if ctrl && alt && matches!(key.code, KeyCode::Char('n' | 'N')) {
            self.close_editor();
            return self.set_null();
        }
        let Some(editor) = self.editing.as_mut().and_then(|editing| editing.editor.as_mut()) else {
            return GridOutcome::None;
        };
        let choices = self.columns.get(editor.column).map(ColumnInfo::choices).unwrap_or_default();
        match &mut editor.kind {
            EditorKind::Full { editor: text, load, .. } => {
                if !load.typable(editor.touched) {
                    return GridOutcome::None;
                }
                match key.code {
                    KeyCode::Enter if alt || ctrl => {
                        self.commit_edit();
                    }
                    KeyCode::Char('s') if ctrl => {
                        self.commit_edit();
                    }
                    _ => {
                        let before = text.version();
                        let outcome = text.key(key);
                        editor.touched |= text.version() != before;
                        if let EditorOutcome::Copy(copied) = outcome {
                            return GridOutcome::Copy(copied);
                        }
                    }
                }
            }
            EditorKind::Line(input) => match key.code {
                // Set, and all submitted.
                KeyCode::Enter if alt || ctrl => {
                    if self.commit_edit() {
                        return GridOutcome::Submit;
                    }
                }
                KeyCode::Enter | KeyCode::F(2) if shift => {
                    editor.kind = EditorKind::full(input.value(), Load::Done);
                }
                KeyCode::Enter => {
                    self.commit_edit();
                }
                KeyCode::Tab | KeyCode::BackTab => {
                    let way = if key.code == KeyCode::BackTab { -1 } else { 1 };
                    if self.commit_edit() {
                        self.move_to(0, way);
                    }
                }
                KeyCode::Up | KeyCode::Down if !choices.is_empty() => {
                    let at = choices.iter().position(|choice| choice == input.value());
                    let next = match (at, key.code == KeyCode::Up) {
                        (None, _) => 0,
                        (Some(at), true) => (at + choices.len() - 1) % choices.len(),
                        (Some(at), false) => (at + 1) % choices.len(),
                    };
                    *input = TextInput::new(&choices[next]);
                    editor.touched = true;
                }
                KeyCode::Up | KeyCode::Down => {
                    let way = if key.code == KeyCode::Up { -1 } else { 1 };
                    if self.commit_edit() {
                        self.move_to(way, 0);
                    }
                }
                _ => {
                    let before = input.value().to_owned();
                    input.handle_key(key);
                    editor.touched |= input.value() != before;
                }
            },
        }
        GridOutcome::None
    }

    /// Holds the value typed for its cell, if something was, and closes
    /// the editor; while the value whole is read, it stays. Returns
    /// whether it closed.
    pub(super) fn commit_edit(&mut self) -> bool {
        let Some(editing) = self.editing.as_mut() else { return false };
        let Some(editor) = editing.editor.as_mut() else { return false };
        let Some(column) = self.columns.get(editor.column) else { return false };
        let text = match &mut editor.kind {
            EditorKind::Full { load: Load::Wanted | Load::Asked, .. } => return false,
            EditorKind::Line(input) => input.value().to_owned(),
            // Whether it fits its column, the database says on submit.
            EditorKind::Full { editor: text, laid: Some(laid), .. } => laid.stored(text.text()),
            EditorKind::Full { editor: text, .. } => text.text(),
        };
        let editor = editing.editor.take().expect("editing");
        if editor.touched {
            let (value, was) = (Value::Text(text), editor.was);
            editing.make(RowEdit::Set { row: editor.id, column: column.name.clone(), value, was });
            editing.failed = None;
        }
        true
    }

    fn close_editor(&mut self) {
        if let Some(editing) = &mut self.editing {
            editing.editor = None;
        }
    }

    /// Sets the selected value to NULL, if its column takes it.
    pub(super) fn set_null(&mut self) -> GridOutcome {
        let (id, info) = match self.to_change() {
            Ok(found) => found,
            Err(why) => return why,
        };
        if !info.nullable {
            return GridOutcome::Note(format!("{} is NOT NULL.", info.name));
        }
        self.hold(&id, &info, Value::Null);
        GridOutcome::None
    }

    /// Adds a row at the top, and selects its first column to type in.
    pub(super) fn add_row(&mut self) -> GridOutcome {
        if let Some(why) = self.refused() {
            return GridOutcome::Note(why.into());
        }
        let Some(editing) = &mut self.editing else { return GridOutcome::None };
        editing.make(RowEdit::Add);
        self.row = editing.edits.added() - 1;
        // The first column the database does not fill.
        self.column = self
            .columns
            .iter()
            .position(|column| !column.auto && column.not_editable().is_none())
            .unwrap_or(0);
        self.reveal_column = true;
        self.rows.reveal();
        GridOutcome::None
    }

    /// Marks the selected row to delete, or no longer; one added goes.
    pub(super) fn toggle_delete(&mut self) -> GridOutcome {
        if let Some(why) = self.refused() {
            return GridOutcome::Note(why.into());
        }
        let Some(id) = self.row_id(self.row) else { return GridOutcome::None };
        let was = self.read_row(self.row);
        let Some(editing) = &mut self.editing else { return GridOutcome::None };
        editing.make(RowEdit::ToggleDelete { row: id, was });
        self.keep_row();
        GridOutcome::None
    }

    /// Undoes the last change held.
    pub fn undo(&mut self) {
        if let Some(editing) = self.editing.as_mut().filter(|editing| !editing.sent) {
            editing.make(RowEdit::Undo);
            editing.failed = None;
            self.keep_row();
        }
    }

    /// Lets go of every change held.
    pub fn revert(&mut self) {
        if let Some(editing) = self.editing.as_mut().filter(|editing| !editing.sent) {
            editing.make(RowEdit::Clear);
            editing.editor = None;
            editing.failed = None;
            self.keep_row();
        }
    }

    /// Holds a value being typed, to submit it with the others; returns
    /// whether there are changes to submit now.
    pub fn ready_to_submit(&mut self) -> bool {
        let settled = !self.is_editing() || self.commit_edit();
        settled && self.edits().is_some_and(|edits| !edits.is_empty())
    }

    /// The edits made that floon is to be asked for, in order.
    pub fn take_unsent(&mut self) -> Vec<RowEdit> {
        self.editing.as_mut().map(|editing| std::mem::take(&mut editing.unsent)).unwrap_or_default()
    }

    /// Shows the changes `held` by floon, which count.
    pub fn show_held(&mut self, held: &Edits) {
        let Some(editing) = &mut self.editing else { return };
        if editing.edits != *held {
            editing.edits.clone_from(held);
            self.keep_row();
        }
    }

    /// Keeps the selection on a row there is.
    fn keep_row(&mut self) {
        self.row = self.row.min(self.total_rows().saturating_sub(1));
    }

    /// The changes were sent, or answered: until then nothing is changed,
    /// as what is not sent would be let go with them.
    pub fn set_sent(&mut self, sent: bool) {
        if let Some(editing) = &mut self.editing {
            editing.sent = sent;
        }
    }

    /// The changes were made, and floon let go of them: they are read
    /// again.
    pub fn submitted(&mut self) {
        // Read again where it was: the rows added are no longer above.
        let added = self.added();
        let (row, offset) =
            (self.row.saturating_sub(added), self.rows.offset.saturating_sub(added));
        if let Some(editing) = &mut self.editing {
            editing.edits.apply(RowEdit::Clear);
            editing.failed = None;
        }
        self.reload();
        self.row = row;
        self.rows.offset = offset;
    }

    /// The change to `row` failed, for `message`: its row is marked, and
    /// selected where it shows.
    pub fn failed_at(&mut self, row: &RowId, message: String) {
        let Some(editing) = &mut self.editing else { return };
        editing.failed = Some((row.clone(), message));
        self.focus_failed();
    }

    /// Selects the row whose change failed, if it shows.
    pub fn focus_failed(&mut self) {
        let failed = self.editing.as_ref().and_then(|editing| editing.failed.as_ref());
        let Some((row, _)) = failed else { return };
        // Only the rows added and those read have a key to tell by.
        let read = self.chunks.iter().flat_map(|(chunk, rows)| {
            let start = usize::try_from(chunk * CHUNK).unwrap_or(usize::MAX);
            start..start.saturating_add(rows.len())
        });
        let added = self.added();
        let found = (0..added)
            .chain(read.map(|stored| stored.saturating_add(added)))
            .find(|at| self.row_id(*at).as_ref() == Some(row));
        if let Some(found) = found {
            self.row = found;
            self.rows.reveal();
        }
    }

    /// Forgets the failure shown.
    pub fn dismiss_failure(&mut self) {
        if let Some(editing) = &mut self.editing {
            editing.failed = None;
        }
    }

    /// The row the selected value refers to, to open.
    pub(super) fn reference(&self) -> Option<GridOutcome> {
        let column = self.columns.get(self.column)?;
        let refers = column.refers.as_ref()?;
        let cell = self.shown_cell(self.row, self.column)?;
        // Of a column of text, `007` and `1e5` are text.
        let number = column.numeric || matches!(cell, Cell::Number(_));
        let (Cell::Number(value) | Cell::Text(value)) = cell else { return None };
        let number = number && value.parse::<f64>().is_ok_and(f64::is_finite);
        let (table, column) = (refers.table.clone(), refers.column.clone());
        Some(GridOutcome::Follow { table, column, value, number })
    }

    /// A press on the editor's parts.
    pub(super) fn editor_click(&mut self, hit: SheetHit) -> GridOutcome {
        match hit {
            SheetHit::EditorApply => {
                self.commit_edit();
            }
            SheetHit::EditorNull => {
                self.close_editor();
                return self.set_null();
            }
            SheetHit::EditorCancel => self.close_editor(),
            SheetHit::EditorFull => {
                let Some(editor) =
                    self.editing.as_mut().and_then(|editing| editing.editor.as_mut())
                else {
                    return GridOutcome::None;
                };
                if let EditorKind::Line(input) = &editor.kind {
                    editor.kind = EditorKind::full(input.value(), Load::Done);
                }
            }
            SheetHit::EditorChoice(index) => {
                let choice =
                    self.columns.get(self.column).map(ColumnInfo::choices).unwrap_or_default();
                if let (Some(choice), Some(editor)) = (
                    choice.get(index),
                    self.editing.as_mut().and_then(|editing| editing.editor.as_mut()),
                ) {
                    editor.kind = EditorKind::Line(TextInput::new(choice));
                    editor.touched = true;
                    self.commit_edit();
                }
            }
            SheetHit::EditorText => {}
            _ => {
                // Elsewhere: what was typed is held, as when leaving a cell.
                self.commit_edit();
            }
        }
        GridOutcome::None
    }

    /// The text of the editor of its own, while a value is edited there:
    /// the wheel and the scrollbar are its.
    pub(super) fn full_editor(&mut self) -> Option<&mut CodeEditor> {
        match &mut self.editing.as_mut()?.editor.as_mut()?.kind {
            EditorKind::Full { editor, .. } => Some(editor),
            EditorKind::Line(_) => None,
        }
    }

    /// A press in the editor of its own at `at`.
    pub fn press_editor(&mut self, at: Position, extend: bool) {
        if let Some(editor) = self.full_editor() {
            editor.press(at.x, at.y, extend);
        }
    }

    /// Pastes `text` into the value being edited.
    pub fn paste(&mut self, text: &str) -> bool {
        let Some(editor) = self.editing.as_mut().and_then(|editing| editing.editor.as_mut()) else {
            return false;
        };
        match &mut editor.kind {
            EditorKind::Line(input) if text.contains('\n') => {
                editor.kind = EditorKind::full(&format!("{}{text}", input.value()), Load::Done);
            }
            EditorKind::Line(input) => input.insert(text),
            EditorKind::Full { editor: field, load, .. } if load.typable(editor.touched) => {
                field.insert(text);
            }
            EditorKind::Full { .. } => return true,
        }
        editor.touched = true;
        true
    }
}

/// The style of a cell marked `mark`, over `style`.
pub(super) fn marked(mark: Mark, style: Style, ctx: &ViewContext<'_>) -> Style {
    let theme = ctx.theme;
    match mark {
        Mark::None => style,
        Mark::Changed => style.patch(theme.wash(theme.accent, 0.22)),
        Mark::Added => style.patch(theme.wash(theme.busy, 0.16)),
        Mark::Deleted => {
            style.patch(theme.wash(theme.danger, 0.14)).add_modifier(Modifier::CROSSED_OUT)
        }
        Mark::Failed => style.patch(theme.wash(theme.danger, 0.32)),
    }
}

/// Draws the editor over the cell it edits, at `cell`, as wide as what is
/// typed needs, up to `end`, and the button for the editor of its own; an
/// enum's choices below it, the one typed marked. Returns where the
/// cursor is.
pub(super) fn render_line(
    input: &TextInput,
    choices: &[String],
    cell: Rect,
    end: u16,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Position {
    // Room for what is typed and the cursor, and the button.
    let wanted = text_width(input.value()) + 3;
    let width = cell.width.max(wanted).min(end.saturating_sub(cell.x + 3)).max(3);
    let area = Rect { width, ..cell };
    buf.set_style(area, ctx.theme.field_focus);
    let text = Rect { x: area.x + 1, width: area.width.saturating_sub(2), ..area };
    let cursor = input.render(text, buf, ctx.theme.field_focus);
    hits.add(area, Hit::Sheet(SheetHit::EditorText));
    let hit = Hit::Sheet(SheetHit::EditorFull);
    let style = if ctx.hovered(hit) { ctx.theme.hover } else { ctx.theme.button };
    let more = put(buf, area.right(), area.y, " … ", style, end + 1);
    hits.add(more, hit);
    if !choices.is_empty() {
        let widest = choices.iter().map(|choice| text_width(choice)).max().unwrap_or(0);
        let list = Rect::new(area.x, area.y + 1, (widest + 2).max(area.width), 1);
        for (offset, choice) in choices.iter().enumerate() {
            let y = list.y + u16::try_from(offset).unwrap_or(u16::MAX);
            if y >= buf.area.bottom() {
                break;
            }
            let row = Rect { y, ..list };
            let style =
                if choice == input.value() { ctx.theme.highlight } else { ctx.theme.surface };
            buf.set_style(row, style);
            put(buf, row.x + 1, y, choice, style, row.right());
            hits.add(row, Hit::Sheet(SheetHit::EditorChoice(offset)));
        }
    }
    cursor
}

/// Draws the editor of its own over the rows in `area`, titled by its
/// column and its type; returns where the cursor is.
/// Around the text of the larger editor: the frame, what the column is
/// and a line apart; then what to say, a line apart and the buttons.
const CHROME: u16 = 7;

pub(super) fn render_full(
    editor: &mut CellEditor,
    column: &ColumnInfo,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Position> {
    let typed = editor.touched;
    let EditorKind::Full { editor: text, laid, error, load } = &mut editor.kind else {
        return None;
    };
    let value = text.text();
    if let Some(laid) = laid {
        laid.read(text.version(), &value);
    }
    let lines = value.lines().count().max(1);
    let longest = value.lines().map(text_width).max().unwrap_or(0);
    let max_rows = (area.height * 3 / 4).saturating_sub(CHROME).max(3);
    let rows = u16::try_from(lines + 1).unwrap_or(u16::MAX).clamp(3, max_rows);
    let gutter = u16::try_from(lines.to_string().len() + 3).unwrap_or(6);
    // With the cursor past the longest line, and the scrollbar.
    let fits = longest.saturating_add(gutter + 8);
    let width = fits.clamp(60, 100).min(area.width.saturating_sub(4));
    let card = centered(area, width, (rows + CHROME).min(area.height));
    let inner = card.inner(Margin::new(2, 1));
    let bold = Style::new().add_modifier(Modifier::BOLD);
    let name = truncate(&column.name, usize::from(inner.width / 2));
    floating_card(buf, card, (&name, inner.x, bold), ctx.theme.float_border, ctx.theme.surface);
    hits.add(card, Hit::Sheet(SheetHit::EditorText));
    put(buf, inner.x, inner.y, &about(column), ctx.theme.muted, inner.right());
    // The text on an inset.
    let inset = Rect { y: inner.y + 2, height: rows, ..inner };
    buf.set_style(inset, ctx.theme.group);
    let cursor = if load.typable(typed) {
        let style = EditorStyle {
            text: Style::new(),
            gutter: ctx.theme.muted,
            current_number: ctx.theme.secondary,
            selection: ctx.theme.selection,
            current_line: Style::new(),
        };
        let styles = laid.as_ref().map(|laid| laid.styles(ctx)).unwrap_or_default();
        let decoration = Decoration { styles: &styles, marked: None, note: None };
        let room = Rect { width: inset.width.saturating_sub(2), ..inset };
        let cursor = text.render(room, buf, &style, &decoration);
        let track = Rect { x: inset.right().saturating_sub(1), width: 1, ..inset };
        let (bar, lines) = text.scrollbar(track);
        list_scrollbar(bar, lines, Hit::Sheet(SheetHit::ValueScrollbar), buf, ctx, hits);
        if value.is_empty() {
            let x = inset.x + gutter;
            put(buf, x, inset.y, "Empty text", ctx.theme.muted, inset.right());
        }
        cursor
    } else {
        if *load != Load::Failed {
            put(buf, inset.x + 1, inset.y, "Reading the rest…", ctx.theme.muted, inset.right());
        }
        None
    };
    // What to say: why not, or whether it changed; and how long it is
    // as stored.
    let say_y = inset.bottom();
    let length = laid.as_ref().map_or_else(|| value.chars().count(), |laid| laid.length());
    let broken = laid.as_ref().is_some_and(|laid| !laid.valid());
    let (count, over) = match limit(&column.type_name) {
        Some(limit) => (format!("{length} / {limit}"), length > limit),
        None if column.numeric || column.binary => (String::new(), false),
        None => (format!("{length} characters"), false),
    };
    let danger = Style::new().fg(ctx.theme.danger);
    let count_style = if over { danger } else { ctx.theme.muted };
    let count_x = inner.right().saturating_sub(text_width(&count));
    put(buf, count_x, say_y, &count, count_style, inner.right());
    let room = count_x.saturating_sub(2);
    match error {
        Some(error) => put(buf, inner.x, say_y, error, danger, room),
        None if over => put(buf, inner.x, say_y, "Longer than the column holds", count_style, room),
        None if broken => put(buf, inner.x, say_y, "Not valid JSON", danger, room),
        None if typed => put(buf, inner.x, say_y, "Edited", ctx.theme.secondary, room),
        None => put(buf, inner.x, say_y, "Unchanged", ctx.theme.muted, room),
    };
    let row = inner.bottom().saturating_sub(1);
    if column.nullable {
        let hit = Hit::Sheet(SheetHit::EditorNull);
        button((hit, "Set NULL", None, false), (inner.x, row), buf, ctx, hits);
    }
    let set = (Hit::Sheet(SheetHit::EditorApply), "Set", Some("Alt+Enter"), true);
    let set_x = inner.right().saturating_sub(button_width(set.1, set.2));
    button(set, (set_x, row), buf, ctx, hits);
    let cancel = (Hit::Sheet(SheetHit::EditorCancel), "Cancel", Some("Esc"), false);
    let cancel_x = set_x.saturating_sub(button_width(cancel.1, cancel.2) + 2);
    button(cancel, (cancel_x, row), buf, ctx, hits);
    cursor
}

/// What `column` is, on one line: its type, whether it may be NULL, what
/// it refers to and its default.
fn about(column: &ColumnInfo) -> String {
    let mut parts = vec![column.type_name.clone()];
    if column.key {
        parts.push("primary key".into());
    }
    parts.push(if column.nullable { "NULL allowed" } else { "NOT NULL" }.into());
    if let Some(refers) = &column.refers {
        parts.push(format!("→ {}.{}", refers.table, refers.column));
    }
    if let Some(default) = &column.default {
        parts.push(format!("default {default}"));
    }
    parts.join(" · ")
}

/// How many characters a column of `type_name` holds, where its type says,
/// as `varchar(255)` or `character varying(40)`.
fn limit(type_name: &str) -> Option<usize> {
    let lower = type_name.to_ascii_lowercase();
    let texts = ["varchar", "char", "character varying", "character", "nvarchar", "nchar"];
    let (kind, rest) = lower.split_once('(')?;
    if !texts.contains(&kind.trim()) {
        return None;
    }
    rest.split_once(')')?.0.trim().parse().ok()
}

fn button_width(label: &str, key: Option<&str>) -> u16 {
    text_width(label) + 2 + key.map_or(0, |key| text_width(key) + 2)
}

/// A button: what it does, its label, the key that does the same, and
/// whether it is the one to press; at `x` of `row`.
fn button(
    (hit, label, key, primary): (Hit, &str, Option<&str>, bool),
    (x, row): (u16, u16),
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let style = match (primary, ctx.hovered(hit)) {
        (true, true) => ctx.theme.filled_hover(ctx.theme.accent),
        (true, false) => ctx.theme.selected,
        (false, true) => ctx.theme.hover,
        (false, false) => ctx.theme.button,
    };
    let end = x + button_width(label, key);
    let label_area = put(buf, x, row, &format!(" {label} "), style, end);
    let mut area = label_area;
    if let Some(key) = key {
        let dim = style.add_modifier(Modifier::DIM);
        let key_area = put(buf, label_area.right(), row, &format!("{key}  "), dim, end);
        area.width += key_area.width;
    }
    hits.add(area, hit);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_columns_length_is_read_from_its_type() {
        assert_eq!(limit("varchar(255)"), Some(255));
        assert_eq!(limit("character varying(40)"), Some(40));
        assert_eq!(limit("CHAR( 2 )"), Some(2));
        assert_eq!(limit("text"), None);
        assert_eq!(limit("decimal(10,2)"), None);
    }

    #[test]
    fn a_column_is_said_on_one_line() {
        let column = ColumnInfo {
            name: "group_id".into(),
            type_name: "bigint".into(),
            nullable: true,
            refers: Some(protocol::ForeignKey { table: "groups".into(), column: "id".into() }),
            default: Some("0".into()),
            ..ColumnInfo::default()
        };
        assert_eq!(about(&column), "bigint · NULL allowed · → groups.id · default 0");
    }
}
