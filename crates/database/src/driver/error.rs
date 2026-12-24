//! What can go wrong reading a database: the cases floon acts on, and
//! the rest as said, plainly, to the user.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A cursor's rows are no longer open: its statement is to be run
    /// again.
    Gone,
    /// The row asked for is not there, or no longer.
    NoRow,
    NoTable(String),
    NoColumn(String),
    /// It needs the user's word first: what it does, to ask.
    Confirm(String),
    /// The transaction ended, though nobody asked: how, to say.
    Over(String),
    /// Anything else, as said to the user.
    Message(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Gone => f.write_str("The rows are no longer open."),
            Self::NoRow => f.write_str("That row is no longer there."),
            Self::NoTable(table) => write!(f, "There is no table {table}."),
            Self::NoColumn(column) => write!(f, "There is no column {column}."),
            Self::Confirm(message) | Self::Over(message) | Self::Message(message) => {
                f.write_str(message)
            }
        }
    }
}

impl From<String> for Error {
    fn from(message: String) -> Self {
        Self::Message(message)
    }
}

impl From<&str> for Error {
    fn from(message: &str) -> Self {
        Self::Message(message.to_owned())
    }
}
