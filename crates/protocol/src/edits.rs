//! Changes to a table's rows, held until the user submits them, as an IDE
//! holds them: values set, rows added, rows marked to delete. Nothing
//! here reaches a database: [`Edits::changes`] says what to send, as
//! [`RowChange`]s, which are all made in one transaction, or none.
//!
//! floon holds them, for each table's tab. An interface makes a
//! [`RowEdit`] to its own copy, to show it at once, and asks floon for the
//! same ([`DatabaseRequest::Hold`](crate::DatabaseRequest)): both come to
//! the same, and what floon holds counts.
//!
//! A row is found by its primary key, never by where it shows: the rows
//! shown come and go as they are scrolled and read again, the changes
//! stay with their rows.

use serde::{Deserialize, Serialize};

use crate::{Cell, ColumnChange, ColumnInfo, KeyValues, RowChange, TableKind, Value};

/// A row changes are held for: one read, by its key, or one added.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RowId {
    Stored(KeyValues),
    /// Added, by the number it was given.
    New(u64),
}

/// A change to those held.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RowEdit {
    /// Sets `column` of `row` to `value`; `was` is its value as read, if
    /// known whole. Set back to it, the change is no longer held.
    Set {
        row: RowId,
        column: String,
        value: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        was: Option<Value>,
    },
    /// Adds a row, its columns at their defaults.
    Add,
    /// Marks `row` to delete, or no longer; a row added goes. `was` is
    /// what its columns held as read: it is deleted only while they still
    /// do.
    ToggleDelete { row: RowId, was: Vec<(String, Value)> },
    /// Undoes the last change, if any.
    Undo,
    /// Lets go of all that is held.
    Clear,
}

/// A value set, and the value it replaces as it was read, if known whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
struct Set {
    column: String,
    value: Value,
    was: Option<Value>,
}

/// One change made, to undo it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Step {
    /// A value set, and what was held for it before, if anything: with
    /// the value as read, or undone, the change would be made blindly.
    Set {
        row: RowId,
        column: String,
        before: Option<Set>,
    },
    Added(u64),
    /// An added row taken away, from where it was, with its values.
    Removed(usize, Added),
    /// A row marked to delete, or no longer.
    Deleted(KeyValues, Vec<(String, Value)>),
}

/// A row added: its number, and the values set in it.
type Added = (u64, Vec<Set>);

/// The changes held for a table.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Edits {
    /// Values set in rows read, by their keys, in the order first set.
    updates: Vec<(KeyValues, Vec<Set>)>,
    /// Rows added, each with the values set in it.
    added: Vec<Added>,
    /// Rows read marked to delete, each with its values as read.
    deleted: Vec<(KeyValues, Vec<(String, Value)>)>,
    next: u64,
    /// What was done, to undo it, the last last.
    steps: Vec<Step>,
}

/// Why a table's rows can't be edited, if they can't.
#[must_use]
pub fn not_editable(
    kind: TableKind,
    columns: &[ColumnInfo],
    writable: bool,
) -> Option<&'static str> {
    if !writable {
        Some("Read only: allow changes to edit.")
    } else if kind == TableKind::View {
        Some("A view: its rows can't be edited.")
    } else if !columns.iter().any(|column| column.key) {
        Some("No primary key: rows can't be edited.")
    } else {
        None
    }
}

/// The key of a row of `cells`, of a table of `columns`: each key
/// column's name and value. None where a key value is not known whole.
#[must_use]
pub fn key_of(columns: &[ColumnInfo], cells: &[Cell]) -> Option<KeyValues> {
    let key: Option<KeyValues> = columns
        .iter()
        .zip(cells)
        .filter(|(column, _)| column.key)
        .map(|(column, cell)| match cell {
            Cell::Number(text) | Cell::Text(text) => Some((column.name.clone(), text.clone())),
            Cell::Null | Cell::Cut { .. } | Cell::Bytes(_) => None,
        })
        .collect();
    key.filter(|key| !key.is_empty())
}

impl Edits {
    /// Whether nothing is held.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.updates.is_empty() && self.added.is_empty() && self.deleted.is_empty()
    }

    /// How many rows are changed, added or to delete.
    #[must_use]
    pub fn rows(&self) -> usize {
        self.updates.len() + self.added.len() + self.deleted.len()
    }

    /// Makes `edit`: the same edits, in the same order, come to the same
    /// changes.
    pub fn apply(&mut self, edit: RowEdit) {
        match edit {
            RowEdit::Set { row, column, value, was } => self.set(&row, &column, value, was),
            RowEdit::Add => {
                self.add_row();
            }
            RowEdit::ToggleDelete { row, was } => self.toggle_delete(&row, was),
            RowEdit::Undo => self.undo(),
            RowEdit::Clear => self.clear(),
        }
    }

    fn set(&mut self, row: &RowId, column: &str, value: Value, was: Option<Value>) {
        let before = self.held(row, column).cloned();
        if before.as_ref().is_some_and(|before| before.value == value) {
            return;
        }
        // What it was when first changed: read again since, it may be
        // another.
        let was = before.as_ref().map_or(was, |before| before.was.clone());
        let set =
            (was.as_ref() != Some(&value)).then(|| Set { column: column.to_owned(), value, was });
        if set.is_none() && before.is_none() {
            return;
        }
        self.put(row, column, set);
        self.steps.push(Step::Set { row: row.clone(), column: column.to_owned(), before });
    }

    /// Holds `set` for `column` of `row` in place of what is, or nothing.
    fn put(&mut self, row: &RowId, column: &str, set: Option<Set>) {
        let sets = match row {
            RowId::Stored(key) => {
                let at = self.updates.iter().position(|(held, _)| held == key);
                let at = at.unwrap_or_else(|| {
                    self.updates.push((key.clone(), Vec::new()));
                    self.updates.len() - 1
                });
                &mut self.updates[at].1
            }
            RowId::New(number) => match self.added.iter_mut().find(|(added, _)| added == number) {
                Some((_, sets)) => sets,
                None => return,
            },
        };
        match (sets.iter().position(|held| held.column == column), set) {
            (Some(at), Some(set)) => sets[at] = set,
            (Some(at), None) => {
                sets.remove(at);
            }
            (None, set) => sets.extend(set),
        }
        self.updates.retain(|(_, sets)| !sets.is_empty());
    }

    /// The value held for `column` of `row`, if one is.
    #[must_use]
    pub fn value(&self, row: &RowId, column: &str) -> Option<&Value> {
        self.held(row, column).map(|set| &set.value)
    }

    fn held(&self, row: &RowId, column: &str) -> Option<&Set> {
        let sets = match row {
            RowId::Stored(key) => &self.updates.iter().find(|(held, _)| held == key)?.1,
            RowId::New(number) => &self.added.iter().find(|(added, _)| added == number)?.1,
        };
        sets.iter().find(|set| set.column == column)
    }

    /// Adds a row, its columns at their defaults: its number.
    fn add_row(&mut self) -> u64 {
        self.next += 1;
        self.added.push((self.next, Vec::new()));
        self.steps.push(Step::Added(self.next));
        self.next
    }

    /// How many rows are added.
    #[must_use]
    pub fn added(&self) -> usize {
        self.added.len()
    }

    /// The number of the row added at `index`, the first first.
    #[must_use]
    pub fn added_at(&self, index: usize) -> Option<u64> {
        self.added.get(index).map(|(number, _)| *number)
    }

    fn toggle_delete(&mut self, row: &RowId, was: Vec<(String, Value)>) {
        match row {
            RowId::New(number) => {
                if let Some(at) = self.added.iter().position(|(added, _)| added == number) {
                    let row = self.added.remove(at);
                    self.steps.push(Step::Removed(at, row));
                }
            }
            RowId::Stored(key) => {
                self.mark_deleted(key, was.clone());
                self.steps.push(Step::Deleted(key.clone(), was));
            }
        }
    }

    /// Marks the row of `key` to delete, or no longer.
    fn mark_deleted(&mut self, key: &KeyValues, was: Vec<(String, Value)>) {
        if let Some(at) = self.deleted.iter().position(|(held, _)| held == key) {
            self.deleted.remove(at);
        } else {
            self.deleted.push((key.clone(), was));
        }
    }

    /// Whether `row` is marked to delete.
    #[must_use]
    pub fn is_deleted(&self, row: &RowId) -> bool {
        matches!(row, RowId::Stored(key) if self.deleted.iter().any(|(held, _)| held == key))
    }

    fn undo(&mut self) {
        let Some(step) = self.steps.pop() else { return };
        match step {
            Step::Set { row, column, before } => self.put(&row, &column, before),
            Step::Added(number) => self.added.retain(|(added, _)| *added != number),
            Step::Removed(at, row) => self.added.insert(at.min(self.added.len()), row),
            Step::Deleted(key, was) => self.mark_deleted(&key, was),
        }
    }

    fn clear(&mut self) {
        *self = Self { next: self.next, ..Self::default() };
    }

    /// The changes to send, and the row each is of, in the same order:
    /// values set, then rows deleted, then rows added, which may take the
    /// key or a unique value of one deleted. A row to delete is only
    /// deleted.
    #[must_use]
    pub fn changes(&self) -> Vec<(RowId, RowChange)> {
        let deleted = |key: &KeyValues| self.deleted.iter().any(|(held, _)| held == key);
        let updates = self.updates.iter().filter(|(key, _)| !deleted(key)).map(|(key, sets)| {
            let set = sets
                .iter()
                .map(|set| ColumnChange {
                    column: set.column.clone(),
                    value: set.value.clone(),
                    was: set.was.clone(),
                })
                .collect();
            (RowId::Stored(key.clone()), RowChange::Update { key: key.clone(), set })
        });
        let added = self.added.iter().map(|(number, sets)| {
            let values = sets.iter().map(|set| (set.column.clone(), set.value.clone())).collect();
            (RowId::New(*number), RowChange::Insert { values })
        });
        let deleted = self.deleted.iter().map(|(key, was)| {
            let change = RowChange::Delete { key: key.clone(), was: was.clone() };
            (RowId::Stored(key.clone()), change)
        });
        updates.chain(deleted).chain(added).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(id: &str) -> RowId {
        RowId::Stored(vec![("id".into(), id.into())])
    }

    fn text(text: &str) -> Value {
        Value::Text(text.into())
    }

    #[test]
    fn values_set_are_held_by_row_and_set_back_go() {
        let mut edits = Edits::default();
        edits.set(&key("1"), "name", text("B"), Some(text("A")));
        edits.set(&key("1"), "name", text("C"), Some(text("A")));
        assert_eq!(edits.value(&key("1"), "name"), Some(&text("C")));
        assert_eq!(edits.rows(), 1);
        let changes = edits.changes();
        let [(row, RowChange::Update { set, .. })] = changes.as_slice() else { panic!() };
        assert_eq!(*row, key("1"));
        assert_eq!(
            *set,
            [ColumnChange { column: "name".into(), value: text("C"), was: Some(text("A")) }]
        );
        // Back to as it was read: nothing held.
        edits.set(&key("1"), "name", text("A"), Some(text("A")));
        assert!(edits.is_empty());
        // A value set as it already is holds nothing.
        edits.set(&key("2"), "name", text("A"), Some(text("A")));
        assert!(edits.is_empty());
    }

    #[test]
    fn rows_are_added_and_deleted_and_undone() {
        let mut edits = Edits::default();
        let added = edits.add_row();
        edits.set(&RowId::New(added), "name", text("New"), None);
        edits.set(&key("1"), "bio", Value::Null, Some(text("x")));
        let read = vec![("name".to_owned(), text("B"))];
        edits.toggle_delete(&key("2"), read.clone());
        edits.toggle_delete(&key("1"), vec![]);
        assert!(edits.is_deleted(&key("1")) && edits.is_deleted(&key("2")));
        let changes = edits.changes();
        // Deleted only, not changed first; only while as read.
        assert_eq!(changes.len(), 3);
        assert_eq!(
            changes[0].1,
            RowChange::Delete { key: vec![("id".into(), "2".into())], was: read }
        );
        assert!(matches!(changes[1].1, RowChange::Delete { .. }));
        // Last: it may take a value of one deleted.
        assert!(
            matches!(&changes[2].1, RowChange::Insert { values } if values == &[("name".into(), text("New"))])
        );
        edits.undo();
        assert!(!edits.is_deleted(&key("1")));
        edits.undo();
        edits.undo();
        assert_eq!(edits.value(&key("1"), "bio"), None);
        edits.undo();
        edits.undo();
        assert!(edits.is_empty(), "{edits:?}");
        // An added row deleted goes; undone, it is back with its values.
        let added = RowId::New(edits.add_row());
        edits.set(&added, "name", text("New"), None);
        edits.toggle_delete(&added, vec![]);
        assert!(edits.is_empty());
        edits.undo();
        assert_eq!(edits.value(&added, "name"), Some(&text("New")));
    }

    #[test]
    fn a_change_undone_is_still_made_only_while_the_value_is_as_read() {
        let mut edits = Edits::default();
        edits.set(&key("1"), "name", text("B"), Some(text("A")));
        // Set back, so nothing is held; and that undone.
        edits.set(&key("1"), "name", text("A"), Some(text("A")));
        assert!(edits.is_empty());
        edits.undo();
        let changes = edits.changes();
        let [(_, RowChange::Update { set, .. })] = changes.as_slice() else { panic!() };
        assert_eq!((&set[0].value, &set[0].was), (&text("B"), &Some(text("A"))));
        edits.undo();
        assert!(edits.is_empty());
    }

    #[test]
    fn says_what_can_be_edited() {
        let id = ColumnInfo { name: "id".into(), key: true, ..ColumnInfo::default() };
        let name = ColumnInfo { name: "name".into(), ..ColumnInfo::default() };
        let columns = [id, name];
        assert_eq!(not_editable(TableKind::Table, &columns, true), None);
        assert!(not_editable(TableKind::Table, &columns, false).is_some());
        assert!(not_editable(TableKind::View, &columns, true).is_some());
        assert!(not_editable(TableKind::Table, &columns[1..], true).is_some());
        let cells = [Cell::Number("7".into()), Cell::Text("x".into())];
        assert_eq!(key_of(&columns, &cells), Some(vec![("id".into(), "7".into())]));
        assert_eq!(key_of(&columns, &[Cell::Null, Cell::Null]), None);
    }
}
