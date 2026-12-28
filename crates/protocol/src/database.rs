//! Browsing a project's databases: the ones its `.env` names and the ones
//! the user saved for it, their tables and columns, and pages of rows.
//!
//! Reading is safe: rows are read in a read-only transaction, so that
//! nothing, not even a filter typed by hand, changes a database. A
//! database is changed only once the user allowed it, with
//! [`DatabaseRequest::SetWritable`]: then statements that write run, each
//! once, and a table's rows are edited with [`DatabaseRequest::Edit`].
//! floon decides what needs the user's word first, as dropping a table,
//! and answers [`DatabaseReply::Confirm`] until it has it.
//!
//! Passwords travel only towards floon, in [`ConnectionSettings`] to save;
//! what floon tells of a connection never holds one.

use std::{path::PathBuf, sync::Arc};

use model::{ProjectId, TabId};
use serde::{Deserialize, Serialize};

use crate::edits::{Edits, RowEdit, RowId};

/// The kind of database, which is the driver that reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DatabaseKind {
    MySql,
    MariaDb,
    Postgres,
    Sqlite,
}

impl DatabaseKind {
    pub const ALL: [Self; 4] = [Self::MySql, Self::MariaDb, Self::Postgres, Self::Sqlite];

    /// How it writes SQL.
    #[must_use]
    pub fn dialect(self) -> sql::Dialect {
        match self {
            Self::MySql | Self::MariaDb => sql::Dialect::MySql,
            Self::Postgres => sql::Dialect::Postgres,
            Self::Sqlite => sql::Dialect::Sqlite,
        }
    }

    /// Its name, as people write it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::MySql => "MySQL",
            Self::MariaDb => "MariaDB",
            Self::Postgres => "PostgreSQL",
            Self::Sqlite => "SQLite",
        }
    }

    /// The port its server listens on unless told otherwise; none for a
    /// file.
    #[must_use]
    pub fn default_port(self) -> Option<u16> {
        match self {
            Self::MySql | Self::MariaDb => Some(3306),
            Self::Postgres => Some(5432),
            Self::Sqlite => None,
        }
    }

    /// Whether it is a file rather than a server.
    #[must_use]
    pub fn is_file(self) -> bool {
        self == Self::Sqlite
    }
}

/// Where a connection comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum ConnectionSource {
    /// The project's environment file, read again whenever the connection
    /// is used: `DB_*` as Laravel has them, or `DATABASE_URL`.
    Env { file: PathBuf },
    /// Saved by the user for the project.
    Saved,
}

/// A database of a project, as floon tells of it: never with its password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct DatabaseConnection {
    /// Names it in requests, within its project.
    pub id: String,
    /// What it is called: the database's name, or the one the user gave.
    pub name: String,
    pub kind: DatabaseKind,
    pub source: ConnectionSource,
    /// Where it is, e.g. `root@127.0.0.1:3306/shop`, or a file's path.
    pub target: String,
    /// Where it is, in short, to tell it apart from others of its name:
    /// `.env`, `127.0.0.1`, `db.example.com:3307`, `via deploy-box` or
    /// `database/app.sqlite`.
    #[serde(default)]
    pub detail: String,
    /// The user allowed changing it: statements that write run, and its
    /// tables' rows can be edited. Read only until then.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub writable: bool,
    /// Its project runs in production, as its `.env` says: every change
    /// asks first.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub production: bool,
}

/// A connection the user saves for a project: all of it, password too.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ConnectionSettings {
    /// The saved connection it replaces; none for a new one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    pub kind: Option<DatabaseKind>,
    #[serde(default)]
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// The database on the server, or the file's path, relative to the
    /// project's folder or absolute.
    #[serde(default)]
    pub database: String,
    #[serde(default)]
    pub user: String,
    /// Kept as it was when not given again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    /// The SSH server the database is reached through; none to connect
    /// directly. The host and port above are then as that server sees them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh: Option<Box<SshSettings>>,
}

/// An SSH server a database is reached through.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SshSettings {
    /// Its name or address, or a `Host` of `~/.ssh/config`.
    pub host: String,
    /// 22, or as `~/.ssh/config` says, when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// The user here, or as `~/.ssh/config` says, when empty.
    #[serde(default)]
    pub user: String,
    #[serde(default)]
    pub auth: SshAuth,
    /// The private key, for [`SshAuth::Key`]: `~` is the home folder.
    /// When empty, those `~/.ssh/config` names for the host, then
    /// `~/.ssh/id_ed25519`, `id_ecdsa` and `id_rsa`, as `ssh` tries them.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key_file: String,
    /// The password, or the key's passphrase. Kept as it was when not
    /// given again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<String>,
}

/// How to sign in to an SSH server.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum SshAuth {
    /// A private key, with its passphrase if it has one.
    #[default]
    #[serde(alias = "agent")]
    Key,
    Password,
}

impl SshAuth {
    pub const ALL: [Self; 2] = [Self::Key, Self::Password];

    /// Its name, as shown.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Key => "Key file",
            Self::Password => "Password",
        }
    }
}

/// Whether a table is a table or a view of others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TableKind {
    Table,
    View,
}

/// A table of a database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TableInfo {
    pub name: String,
    pub kind: TableKind,
    /// About how many rows it has, as the database estimates without
    /// counting; none where it does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<u64>,
}

/// What a database knows of a table without reading its rows; what it
/// does not say is left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TableDetails {
    /// About how many rows it has, as the database estimates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<u64>,
    /// Bytes its rows take.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<u64>,
    /// Bytes its indexes take, besides the one its rows are in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indexes: Option<u64>,
    /// What stores it, where a database has several, e.g. `InnoDB`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
    /// When it was made, or last rebuilt: in seconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<u64>,
    /// When its rows last changed, in seconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<u64>,
}

/// The column of another table a column refers to, by a foreign key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ForeignKey {
    pub table: String,
    pub column: String,
}

/// A column of a table.
#[allow(clippy::struct_excessive_bools, reason = "independent facts of a column")]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ColumnInfo {
    pub name: String,
    /// Its type as the database writes it, e.g. `varchar(255)`.
    pub type_name: String,
    /// The type its type is made over, of a type of the user's own, as a
    /// PostgreSQL domain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over: Option<String>,
    pub nullable: bool,
    /// Part of the primary key.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub key: bool,
    /// Holds numbers: shown right-aligned.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub numeric: bool,
    /// Holds binary data: shown as its size.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub binary: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// Refers to a row of another table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refers: Option<ForeignKey>,
    /// Computed by the database from other columns: never written.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub generated: bool,
    /// Filled by the database when a new row leaves it out, as an
    /// auto-increment or an identity.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto: bool,
}

impl ColumnInfo {
    /// The values it takes, if it takes only some: MySQL's
    /// `enum('open','paid')`.
    #[must_use]
    pub fn choices(&self) -> Vec<String> {
        let lower = self.type_name.to_ascii_lowercase();
        let Some(list) = lower
            .strip_prefix("enum(")
            .and_then(|_| self.type_name.get(5..self.type_name.len().checked_sub(1)?))
        else {
            return Vec::new();
        };
        let mut choices = Vec::new();
        let mut chars = list.chars().peekable();
        while let Some(c) = chars.next() {
            if c != '\'' {
                continue;
            }
            let mut choice = String::new();
            while let Some(c) = chars.next() {
                match c {
                    '\'' if chars.peek() == Some(&'\'') => {
                        chars.next();
                        choice.push('\'');
                    }
                    '\'' => break,
                    '\\' => choice.extend(chars.next()),
                    c => choice.push(c),
                }
            }
            choices.push(choice);
        }
        choices
    }

    /// Whether it holds true or false: shown and edited as such.
    #[must_use]
    pub fn is_boolean(&self) -> bool {
        matches!(self.type_name.to_ascii_lowercase().as_str(), "boolean" | "bool" | "tinyint(1)")
    }

    /// Why its values can't be edited, if they can't: said after its
    /// name.
    #[must_use]
    pub fn not_editable(&self) -> Option<&'static str> {
        if self.generated {
            Some("is generated: the database computes it.")
        } else if self.binary {
            Some("is binary: it can't be edited here.")
        } else {
            None
        }
    }
}

/// A column to sort rows by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Order {
    pub column: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub descending: bool,
}

/// Which rows of a table to read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct RowsQuery {
    /// Rows to skip.
    #[serde(default)]
    pub offset: u64,
    /// Rows to read at most.
    pub limit: u32,
    /// Sorted by these columns, the first first; as the database keeps
    /// them when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<Order>,
    /// A condition the rows meet, in the database's own SQL, as after
    /// `WHERE`; all rows when empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filter: String,
}

/// Characters of text a cell holds at most; longer text is cut, and says
/// how long it is.
pub const CELL_CHARS: usize = 400;

/// Characters of text a value read whole holds at most, as `database.value`
/// reads it; longer text is cut there.
pub const VALUE_CHARS: usize = 1_000_000;

/// Which value to read whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum ValueOf {
    /// Of a table's row, found by its primary key: each key column's name
    /// and value, as text.
    Row { table: String, key: Vec<(String, String)>, column: String },
    /// Of a row a statement gave, by its index, read on from `cursor`
    /// while it is open.
    Result {
        statement: Statement,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cursor: Option<u64>,
        row: u64,
        column: usize,
    },
}

/// A value of a row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", tag = "type", content = "value")]
pub enum Cell {
    Null,
    /// A number, written as the database writes it.
    Number(String),
    Text(String),
    /// Text longer than [`CELL_CHARS`]: its start, and how many characters
    /// it has.
    Cut {
        start: String,
        chars: u64,
    },
    /// Binary data: how many bytes.
    Bytes(u64),
}

impl Cell {
    /// The text of a value: what [`Self::Number`], [`Self::Text`] and
    /// [`Self::Cut`] hold.
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Number(text) | Self::Text(text) | Self::Cut { start: text, .. } => Some(text),
            Self::Null | Self::Bytes(_) => None,
        }
    }
}

/// Rows of a table, as asked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Page {
    pub columns: Vec<ColumnInfo>,
    /// The columns of its primary key, by index; empty if it has none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub key: Vec<usize>,
    /// Each row's values, a value per column.
    pub rows: Vec<Vec<Cell>>,
    /// Rows skipped before these.
    pub offset: u64,
    /// More rows follow.
    pub more: bool,
}

/// Whether a statement may change the database.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    /// Runs in a read-only transaction, and only statements that read.
    #[default]
    ReadOnly,
    /// May change the database, where the user allowed it: a statement
    /// that writes runs once, and is never run again to read its rows.
    ReadWrite,
}

/// A statement the user wrote, to run as written.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Statement {
    /// One statement: more are refused.
    pub sql: String,
    #[serde(default)]
    pub access: Access,
    /// The user agreed to what `needs_confirmation` asked of it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub confirmed: bool,
    /// Runs in this transaction, begun with `database.begin`: its changes
    /// wait there for a commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transaction: Option<u64>,
}

impl Statement {
    /// `sql`, to only read.
    #[must_use]
    pub fn read(sql: impl Into<String>) -> Self {
        Self { sql: sql.into(), ..Self::default() }
    }
}

/// A value to write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", tag = "type", content = "value")]
pub enum Value {
    Null,
    /// As text: the database reads it as the column's type.
    Text(String),
}

impl Value {
    /// The cell that shows it.
    #[must_use]
    pub fn cell(&self, column: &ColumnInfo) -> Cell {
        match self {
            Self::Null => Cell::Null,
            Self::Text(text) if column.numeric => Cell::Number(text.clone()),
            Self::Text(text) => Cell::Text(text.clone()),
        }
    }

    /// The value a cell holds whole: none for one cut or binary.
    #[must_use]
    pub fn of(cell: &Cell) -> Option<Self> {
        match cell {
            Cell::Null => Some(Self::Null),
            Cell::Number(text) | Cell::Text(text) => Some(Self::Text(text.clone())),
            Cell::Cut { .. } | Cell::Bytes(_) => None,
        }
    }
}

/// A row found by its primary key: each key column's name and value, as
/// text.
pub type KeyValues = Vec<(String, String)>;

/// A column's new value, and the value it had when read, if known
/// whole: the change is made only while it still has that value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ColumnChange {
    pub column: String,
    pub value: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<Value>,
}

/// A change to a table's rows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum RowChange {
    /// Sets columns of the row found by `key`.
    Update { key: KeyValues, set: Vec<ColumnChange> },
    /// Adds a row of these values; the columns left out take their
    /// defaults.
    Insert { values: Vec<(String, Value)> },
    /// Deletes the row found by `key`, only while its columns in `was`
    /// still hold the values read.
    Delete {
        key: KeyValues,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        was: Vec<(String, Value)>,
    },
}

/// What running a statement gave.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum StatementResult {
    /// Rows, a page of them. `cut` when the statement gave more rows than
    /// were kept, as of one that ran once: there are none to read after
    /// the last.
    Rows {
        page: Page,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        cut: bool,
    },
    /// No rows: done, having changed as many.
    Done { changed: u64 },
}

/// What a client asks of a project's databases.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "method", content = "params")]
pub enum DatabaseRequest {
    /// The databases of the project: the one its `.env` names, if any,
    /// and those saved for it.
    #[serde(rename = "database.connections")]
    Connections { project: ProjectId },
    /// The tables of a database.
    #[serde(rename = "database.tables")]
    Tables { project: ProjectId, connection: String },
    /// The columns of a table.
    #[serde(rename = "database.columns")]
    Columns { project: ProjectId, connection: String, table: String },
    /// The size of a table, and what else its database knows of it.
    #[serde(rename = "database.table_details")]
    Details { project: ProjectId, connection: String, table: String },
    /// Rows of a table.
    #[serde(rename = "database.rows")]
    Rows { project: ProjectId, connection: String, table: String, query: RowsQuery },
    /// How many rows of a table meet `filter`, as after `WHERE`; all when
    /// empty. Counting reads them all: asked for only when needed.
    #[serde(rename = "database.count")]
    Count {
        project: ProjectId,
        connection: String,
        table: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        filter: String,
    },
    /// Connects with `settings`, without saving them, to see that they
    /// work. A saved connection's password is used unless one is given.
    #[serde(rename = "database.test_connection")]
    Test { project: ProjectId, settings: ConnectionSettings },
    /// Saves a connection for the project, or changes a saved one.
    #[serde(rename = "database.save_connection")]
    Save { project: ProjectId, settings: ConnectionSettings },
    /// Forgets a saved connection of the project.
    #[serde(rename = "database.remove_connection")]
    Remove { project: ProjectId, connection: String },
    /// The settings of a saved connection, to change them; its password
    /// is left out.
    #[serde(rename = "database.connection_settings")]
    Settings { project: ProjectId, connection: String },
    /// Runs a statement and reads a page of what it gives. The rows are
    /// read on from where `cursor` left them, while it is open: a page
    /// further on costs only its rows.
    #[serde(rename = "database.run")]
    Run {
        project: ProjectId,
        connection: String,
        statement: Statement,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cursor: Option<u64>,
        #[serde(default)]
        offset: u64,
        limit: u32,
    },
    /// How many rows a statement gives, read on from `cursor`.
    #[serde(rename = "database.count_run")]
    CountRun {
        project: ProjectId,
        connection: String,
        statement: Statement,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cursor: Option<u64>,
    },
    /// Closes a cursor no longer read, letting go of its connection.
    #[serde(rename = "database.release")]
    Release { project: ProjectId, cursor: u64 },
    /// A value whole, up to a million characters, where a page cut it.
    #[serde(rename = "database.value")]
    Value { project: ProjectId, connection: String, of: ValueOf },
    /// The text of a database's console, as last saved.
    #[serde(rename = "database.console")]
    Console { project: ProjectId, connection: String },
    /// Keeps the text of a database's console, on this computer only.
    #[serde(rename = "database.save_console")]
    SaveConsole { project: ProjectId, connection: String, text: String },
    /// Trusts an SSH server's key, as `unknown_host` told
    /// it: kept in `~/.ssh/known_hosts`, as `ssh` keeps it.
    #[serde(rename = "database.trust_host")]
    TrustHost { project: ProjectId, host: String, port: u16, key: String },
    /// Allows changing a database, or makes it read only again. Kept on
    /// this computer, for where the database is now: once its settings
    /// point elsewhere, it is read only again.
    #[serde(rename = "database.set_writable")]
    SetWritable { project: ProjectId, connection: String, writable: bool },
    /// Begins a transaction that statements run in, kept open until
    /// committed or rolled back, or left unused for half an hour.
    #[serde(rename = "database.begin")]
    Begin { project: ProjectId, connection: String },
    /// Commits a transaction begun, ending it.
    #[serde(rename = "database.commit")]
    Commit { project: ProjectId, transaction: u64 },
    /// Rolls a transaction back, ending it.
    #[serde(rename = "database.rollback")]
    Rollback { project: ProjectId, transaction: u64 },
    /// Changes a table's rows, all in one transaction: all are made, or
    /// none. Each update or delete is to find its one row.
    #[serde(rename = "database.change_rows")]
    Edit {
        project: ProjectId,
        connection: String,
        table: String,
        changes: Vec<RowChange>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        confirmed: bool,
        /// Only says the statements it would run, as
        /// the result, running none.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        preview: bool,
    },
    /// Makes `edit` to the changes held for the table that `tab` shows,
    /// until submitted; the other interfaces are told with
    /// `database.edits`.
    #[serde(rename = "database.hold_edit")]
    Hold { project: ProjectId, tab: TabId, edit: RowEdit },
    /// Makes the changes held for `tab`, as `database.change_rows` does,
    /// and is answered as it is: made, they are no longer held.
    #[serde(rename = "database.submit_edits")]
    Submit {
        project: ProjectId,
        tab: TabId,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        confirmed: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        preview: bool,
    },
}

impl DatabaseRequest {
    #[must_use]
    pub fn project(&self) -> ProjectId {
        match self {
            Self::Connections { project }
            | Self::Tables { project, .. }
            | Self::Columns { project, .. }
            | Self::Details { project, .. }
            | Self::Rows { project, .. }
            | Self::Count { project, .. }
            | Self::Test { project, .. }
            | Self::Save { project, .. }
            | Self::Remove { project, .. }
            | Self::Settings { project, .. }
            | Self::Run { project, .. }
            | Self::CountRun { project, .. }
            | Self::Release { project, .. }
            | Self::Value { project, .. }
            | Self::Console { project, .. }
            | Self::SaveConsole { project, .. }
            | Self::TrustHost { project, .. }
            | Self::SetWritable { project, .. }
            | Self::Begin { project, .. }
            | Self::Commit { project, .. }
            | Self::Rollback { project, .. }
            | Self::Edit { project, .. }
            | Self::Hold { project, .. }
            | Self::Submit { project, .. } => *project,
        }
    }

    /// Whether it only looks through tables.
    #[must_use]
    pub fn only_reads(&self) -> bool {
        matches!(
            self,
            Self::Connections { .. }
                | Self::Tables { .. }
                | Self::Columns { .. }
                | Self::Details { .. }
                | Self::Rows { .. }
                | Self::Count { .. }
        )
    }

    /// The database it reads, if it reads one.
    #[must_use]
    pub fn connection(&self) -> Option<&str> {
        match self {
            Self::Tables { connection, .. }
            | Self::Columns { connection, .. }
            | Self::Details { connection, .. }
            | Self::Rows { connection, .. }
            | Self::Count { connection, .. }
            | Self::Run { connection, .. }
            | Self::CountRun { connection, .. }
            | Self::Value { connection, .. }
            | Self::Begin { connection, .. }
            | Self::Edit { connection, .. } => Some(connection),
            _ => None,
        }
    }
}

crate::results::replies! {
    /// floon's answer to a [`DatabaseRequest`].
    pub enum DatabaseReply {
        /// A project's databases.
        Connections as DatabaseConnections { connections: Vec<DatabaseConnection>, },
        /// The tables and views of a database.
        Tables as DatabaseTables { tables: Vec<TableInfo>, },
        /// The columns of a table.
        Columns as DatabaseColumns { columns: Vec<ColumnInfo>, },
        /// What a database knows of a table.
        Details as DatabaseTableDetails { details: TableDetails, },
        /// Rows of a table.
        Rows as DatabaseRows { page: Arc<Page>, },
        /// How many rows there are.
        Count as DatabaseCount {
            rows: u64,
            /// Of a statement: the cursor its rows are now read from.
            cursor: Option<u64>,
        },
        /// Connected.
        Tested as DatabaseTested {
            /// The server and its version, e.g. "MariaDB 11.4.2".
            server: String,
            /// How long it took.
            millis: u64,
        },
        /// The connection is saved.
        Saved as DatabaseSaved {
            /// Its id.
            connection: String,
        },
        /// How a connection is set up.
        Settings as DatabaseSettings { settings: ConnectionSettings, },
        /// A statement ran.
        Ran as DatabaseRan {
            /// Its rows are read on from this cursor.
            cursor: Option<u64>,
            result: Arc<StatementResult>,
            /// How long it took.
            millis: u64,
        },
        /// A value whole.
        Value as DatabaseValue {
            cell: Cell,
            /// Of a statement: the cursor its rows are now read from.
            cursor: Option<u64>,
        },
        /// The text of a console.
        Console as DatabaseConsole { text: String, },
        /// A transaction begun, to run statements in.
        Began as DatabaseTransaction { transaction: u64, },
        /// The rows changed; or, previewed, what would run.
        Edited as DatabaseEdited {
            /// As a person would write them.
            statements: Vec<String>,
            /// How long it took.
            millis: u64,
        },
        /// The changes now held for a tab. An edit asked for while they
        /// were being submitted is not among them.
        Held as DatabaseEdits { edits: Arc<Edits>, },
    } or {
        /// The connection is no longer saved.
        Removed,
        /// Closed, or done without an answer.
        Done,
        /// The SSH server's key is not known yet: trusted with
        /// `database.trust_host`, once the user has seen it.
        UnknownHost {
            host: String,
            port: u16,
            /// The key, as `known_hosts` has keys.
            key: String,
            /// Its type and fingerprint, e.g. "ED25519 SHA256:…".
            fingerprint: String,
        },
        /// It needs the user's word first: `message` says what it does, to
        /// ask; asked again with `confirmed`, it is done.
        Confirm { message: String },
        /// The transaction is no longer open, and why: rolled back, as after
        /// half an hour unused, or ended by a statement run in it.
        TransactionOver { message: String },
        /// The changes failed at `change`, by its index, and none was made.
        EditFailed {
            change: usize,
            message: String,
            /// The statement that failed, as a person would write it.
            statement: String,
            /// The row it was of, of changes held
            /// (`database.submit_edits`).
            row: Option<RowId>,
        },
        /// It could not be done: what went wrong, to show as it is.
        Failed { message: String },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_enum_names_its_choices() {
        let column =
            |type_name: &str| ColumnInfo { type_name: type_name.into(), ..ColumnInfo::default() };
        assert_eq!(column("enum('open','paid','it''s')").choices(), ["open", "paid", "it's"]);
        assert_eq!(column("ENUM('a')").choices(), ["a"]);
        assert_eq!(column("varchar(255)").choices(), Vec::<String>::new());
        assert!(column("tinyint(1)").is_boolean());
        assert!(!column("tinyint(4)").is_boolean());
    }
}
