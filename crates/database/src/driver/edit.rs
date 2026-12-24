//! The statements that change a table's rows, as [`RowChange`]s ask: the
//! same for every database but for how each writes a placeholder. Values
//! are bound, never written into a statement; each change finds its row
//! by the table's whole primary key, and an update only while the values
//! it changes are still as they were read.

use protocol::{ColumnChange, ColumnInfo, RowChange, Value};

use super::{Error, Result};

/// How a database writes what the statements need.
#[derive(Debug, Clone, Copy)]
pub struct Writer {
    pub dialect: sql::Dialect,
    /// The placeholder of the `index`th value, from 1, as a value of
    /// `column`, given as text.
    pub parameter: fn(usize, &ColumnInfo) -> String,
    /// The condition that a key's column is the `index`th value.
    pub is: fn(usize, &ColumnInfo) -> String,
    /// The condition that a column still holds the `index`th value, the
    /// text it was read as: exactly, to the case and the last space.
    pub still: fn(usize, &ColumnInfo) -> String,
}

/// A statement, its values to bind in order, and the statement as a
/// person would write it, values in it, to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bound {
    pub sql: String,
    pub values: Vec<Value>,
    pub shown: String,
    /// It is to change exactly one row: an update or a delete.
    pub one_row: bool,
}

/// The statement that makes `change` to `table`, of `columns`.
pub fn statement(
    writer: Writer,
    table: &str,
    columns: &[ColumnInfo],
    change: &RowChange,
) -> Result<Bound> {
    let mut built =
        Builder { writer, columns, sql: String::new(), shown: String::new(), values: Vec::new() };
    let table = writer.dialect.quote(table);
    match change {
        RowChange::Update { key, set } => {
            if set.is_empty() {
                return Err("Nothing to change.".into());
            }
            built.text(&format!("UPDATE {table} SET "));
            for (index, ColumnChange { column, value, .. }) in set.iter().enumerate() {
                let column = built.writable(column)?;
                if index > 0 {
                    built.text(", ");
                }
                built.text(&format!("{} = ", writer.dialect.quote(&column.name)));
                built.value(column, value)?;
            }
            built.find(key)?;
            // Only while what it changes is as it was read: else someone
            // changed it since, and it is left as they made it.
            for ColumnChange { column, was, .. } in set {
                let Some(was) = was else { continue };
                let column = built.column(column)?;
                built.unchanged(column, was);
            }
        }
        RowChange::Insert { values } => {
            built.text(&format!("INSERT INTO {table} "));
            if values.is_empty() {
                built.text(match writer.dialect {
                    sql::Dialect::MySql => "() VALUES ()",
                    sql::Dialect::Postgres | sql::Dialect::Sqlite => "DEFAULT VALUES",
                });
            } else {
                let names = values
                    .iter()
                    .map(|(name, _)| Ok(writer.dialect.quote(&built.writable(name)?.name)))
                    .collect::<Result<Vec<_>>>()?;
                built.text(&format!("({}) VALUES (", names.join(", ")));
                for (index, (name, value)) in values.iter().enumerate() {
                    if index > 0 {
                        built.text(", ");
                    }
                    let column = built.column(name)?;
                    built.value(column, value)?;
                }
                built.text(")");
            }
        }
        RowChange::Delete { key, was } => {
            built.text(&format!("DELETE FROM {table}"));
            built.find(key)?;
            // Only while it is as it was read, as of a change.
            for (column, was) in was {
                let column = built.column(column)?;
                built.unchanged(column, was);
            }
        }
    }
    let one_row = !matches!(change, RowChange::Insert { .. });
    Ok(Bound { sql: built.sql, values: built.values, shown: built.shown, one_row })
}

/// A statement as it is written: the one to run, with placeholders, and
/// the one to show, with values.
struct Builder<'a> {
    writer: Writer,
    columns: &'a [ColumnInfo],
    sql: String,
    shown: String,
    values: Vec<Value>,
}

impl<'a> Builder<'a> {
    fn text(&mut self, text: &str) {
        self.sql.push_str(text);
        self.shown.push_str(text);
    }

    fn column(&self, name: &str) -> Result<&'a ColumnInfo> {
        let columns = self.columns;
        columns
            .iter()
            .find(|column| column.name == name)
            .ok_or_else(|| Error::NoColumn(name.to_owned()))
    }

    /// The column `name`, if its values can be written.
    fn writable(&self, name: &str) -> Result<&'a ColumnInfo> {
        let column = self.column(name)?;
        match column.not_editable() {
            Some(why) => Err(format!("{} {why}", column.name).into()),
            None => Ok(column),
        }
    }

    /// `value`, as a value of `column`: bound, and shown as written.
    /// NULL only where the column takes it.
    fn value(&mut self, column: &ColumnInfo, value: &Value) -> Result<()> {
        match value {
            Value::Null if !column.nullable => {
                return Err(format!("{} is NOT NULL.", column.name).into());
            }
            Value::Null => self.text("NULL"),
            Value::Text(text) => {
                self.values.push(value.clone());
                self.sql.push_str(&(self.writer.parameter)(self.values.len(), column));
                self.shown.push_str(&self.literal(column, text));
            }
        }
        Ok(())
    }

    /// `text`, a value of `column`, as a person writes it.
    fn literal(&self, column: &ColumnInfo, text: &str) -> String {
        let number = column.numeric && text.parse::<f64>().is_ok_and(f64::is_finite);
        if number { text.to_owned() } else { self.writer.dialect.literal(text) }
    }

    /// ` WHERE` the table's primary key is `key`: all of it, or the row
    /// is not found for sure.
    fn find(&mut self, key: &[(String, String)]) -> Result<()> {
        let primary: Vec<&ColumnInfo> = self.columns.iter().filter(|column| column.key).collect();
        if primary.is_empty() {
            return Err("No primary key: rows can't be edited.".into());
        }
        let whole = primary.len() == key.len()
            && primary.iter().all(|column| key.iter().any(|(name, _)| *name == column.name));
        if !whole {
            return Err("The row's key does not find it again.".into());
        }
        for (index, (name, value)) in key.iter().enumerate() {
            let column = self.column(name)?;
            self.text(if index == 0 { " WHERE " } else { " AND " });
            self.shown.push_str(&self.writer.dialect.quote(&column.name));
            self.shown.push_str(" = ");
            self.shown.push_str(&self.literal(column, value));
            self.values.push(Value::Text(value.clone()));
            self.sql.push_str(&(self.writer.is)(self.values.len(), column));
        }
        Ok(())
    }

    /// ` AND` `column` still holds `was`; not shown.
    fn unchanged(&mut self, column: &ColumnInfo, was: &Value) {
        let still = match was {
            Value::Null => format!("{} IS NULL", self.writer.dialect.quote(&column.name)),
            Value::Text(_) => {
                self.values.push(was.clone());
                (self.writer.still)(self.values.len(), column)
            }
        };
        self.sql.push_str(" AND ");
        self.sql.push_str(&still);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn columns() -> Vec<ColumnInfo> {
        let column = |name: &str, numeric, key| ColumnInfo {
            name: name.into(),
            type_name: if numeric { "bigint".into() } else { "text".into() },
            numeric,
            key,
            nullable: true,
            ..ColumnInfo::default()
        };
        let mut total = column("total", true, false);
        total.generated = true;
        vec![column("id", true, true), column("name", false, false), total]
    }

    fn mysql() -> Writer {
        Writer {
            dialect: sql::Dialect::MySql,
            parameter: |_, _| "?".into(),
            is: |_, column| format!("`{}` = ?", column.name),
            still: |_, column| format!("`{}` <=> ?", column.name),
        }
    }

    fn postgres() -> Writer {
        Writer {
            dialect: sql::Dialect::Postgres,
            parameter: |index, column| format!("${index}::text::{}", column.type_name),
            is: |index, column| format!("\"{}\" = ${index}", column.name),
            still: |index, column| format!("\"{}\"::text = ${index}", column.name),
        }
    }

    fn key(id: &str) -> Vec<(String, String)> {
        vec![("id".into(), id.into())]
    }

    #[test]
    fn an_update_finds_its_row_by_key_and_as_it_was() {
        let change = RowChange::Update {
            key: key("7"),
            set: vec![ColumnChange {
                column: "name".into(),
                value: Value::Text("O'Neil".into()),
                was: Some(Value::Text("Neil".into())),
            }],
        };
        let bound = statement(mysql(), "users", &columns(), &change).unwrap();
        assert_eq!(bound.sql, "UPDATE `users` SET `name` = ? WHERE `id` = ? AND `name` <=> ?");
        assert_eq!(bound.shown, "UPDATE `users` SET `name` = 'O''Neil' WHERE `id` = 7");
        let texts = ["O'Neil", "7", "Neil"].map(|text| Value::Text(text.into()));
        assert_eq!(bound.values, texts);
        assert!(bound.one_row);
    }

    #[test]
    fn null_is_written_and_never_bound() {
        let change = RowChange::Update {
            key: key("7"),
            set: vec![ColumnChange {
                column: "name".into(),
                value: Value::Null,
                was: Some(Value::Null),
            }],
        };
        let bound = statement(postgres(), "users", &columns(), &change).unwrap();
        assert_eq!(
            bound.sql,
            "UPDATE \"users\" SET \"name\" = NULL WHERE \"id\" = $1 AND \"name\" IS NULL"
        );
        assert_eq!(bound.values, [Value::Text("7".into())]);
    }

    #[test]
    fn inserts_and_deletes() {
        let insert = RowChange::Insert { values: vec![("name".into(), Value::Text("Ann".into()))] };
        let bound = statement(postgres(), "users", &columns(), &insert).unwrap();
        assert_eq!(bound.sql, "INSERT INTO \"users\" (\"name\") VALUES ($1::text::text)");
        assert_eq!(bound.shown, "INSERT INTO \"users\" (\"name\") VALUES ('Ann')");
        assert!(!bound.one_row);
        let empty = RowChange::Insert { values: Vec::new() };
        assert_eq!(
            statement(mysql(), "t", &columns(), &empty).unwrap().sql,
            "INSERT INTO `t` () VALUES ()"
        );
        let delete = RowChange::Delete { key: key("3"), was: vec![] };
        let bound = statement(mysql(), "users", &columns(), &delete).unwrap();
        assert_eq!(bound.shown, "DELETE FROM `users` WHERE `id` = 3");
        // Only while as read; not shown.
        let was = vec![("name".into(), Value::Text("Ann".into())), ("total".into(), Value::Null)];
        let delete = RowChange::Delete { key: key("3"), was };
        let bound = statement(mysql(), "users", &columns(), &delete).unwrap();
        assert_eq!(bound.shown, "DELETE FROM `users` WHERE `id` = 3");
        assert_eq!(
            bound.sql,
            "DELETE FROM `users` WHERE `id` = ? AND `name` <=> ? AND `total` IS NULL"
        );
        assert!(bound.one_row);
    }

    #[test]
    fn refuses_what_it_can_not_do_for_sure() {
        let set = |column: &str| RowChange::Update {
            key: key("1"),
            set: vec![ColumnChange { column: column.into(), value: Value::Null, was: None }],
        };
        let refused =
            |change| statement(mysql(), "users", &columns(), &change).unwrap_err().to_string();
        assert_eq!(refused(set("total")), "total is generated: the database computes it.");
        assert_eq!(refused(set("nope")), "There is no column nope.");
        let not_null: Vec<ColumnInfo> =
            columns().into_iter().map(|c| ColumnInfo { nullable: false, ..c }).collect();
        let null = statement(mysql(), "users", &not_null, &set("name")).unwrap_err();
        assert_eq!(null.to_string(), "name is NOT NULL.");
        let no_key = RowChange::Delete { key: vec![("name".into(), "a".into())], was: vec![] };
        assert_eq!(refused(no_key), "The row's key does not find it again.");
        let keyless: Vec<ColumnInfo> =
            columns().into_iter().map(|c| ColumnInfo { key: false, ..c }).collect();
        let delete = RowChange::Delete { key: key("1"), was: vec![] };
        let err = statement(mysql(), "t", &keyless, &delete).unwrap_err().to_string();
        assert_eq!(err, "No primary key: rows can't be edited.");
    }
}
