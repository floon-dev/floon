/// Errors of terminal sessions.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("pseudo-terminal error: {0}")]
    Pty(String),

    #[error("terminal emulator error: {0}")]
    Emulator(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("terminal session has terminated")]
    Terminated,
}

pub type Result<T> = std::result::Result<T, Error>;

impl From<libghostty_vt::Error> for Error {
    fn from(err: libghostty_vt::Error) -> Self {
        Self::Emulator(err.to_string())
    }
}
