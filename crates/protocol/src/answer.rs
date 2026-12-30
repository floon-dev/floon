//! What floon answers a client's request with: exactly one [`Answer`]
//! each, once what it changed was told.

use std::sync::Arc;

use model::{PaneId, ProjectId, TabId};
use serde::{Deserialize, Serialize};

use crate::{
    AgentModels, AskId, DatabaseReply, DiskReply, Entry, Fetched, Found, GitReply, InviteId,
    PluginAdded, PluginAnswered, PluginLog, PluginRan, PluginsFound, SessionWork, TokenCosts,
    Topic,
};

/// The answer to a request.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    /// It is done; there is nothing more to say.
    Done,
    /// What was opened, or was open already.
    Opened(Opened),
    Subscribed(Subscribed),
    /// What matches a search, as far as the folders are read.
    Found(Arc<Found>),
    Git(GitReply),
    Database(DatabaseReply),
    Disk(DiskReply),
    Earlier(Earlier),
    Image(ImageData),
    Work(Arc<SessionWork>),
    Costs(TokenCosts),
    Models(AgentModels),
    File(FileData),
    Invited(Invited),
    PluginAdded(PluginAdded),
    /// What a search of the public list of plugins found.
    PluginsFound(PluginsFound),
    /// The end of a plugin's log.
    PluginLog(PluginLog),
    /// What came of a plugin's command.
    PluginRan(PluginRan),
    /// What the user answered a plugin.
    PluginAnswered(PluginAnswered),
    /// What came back from the web.
    Fetched(Fetched),
    /// Someone asks to join: what waits for the owner now. Within floon.
    Asked(AskId),
    Failed(Failure),
}

/// Why a request was not done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub code: ErrorCode,
    /// Says what went wrong, for people.
    pub message: String,
    /// More of it, where its code has more to say.
    pub detail: serde_json::Map<String, serde_json::Value>,
}

impl Failure {
    #[must_use]
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), detail: serde_json::Map::new() }
    }

    /// With more to say of it: `detail`, an object.
    #[must_use]
    pub fn with(mut self, detail: &impl Serialize) -> Self {
        if let Ok(serde_json::Value::Object(detail)) = serde_json::to_value(detail) {
            self.detail = detail;
        }
        self
    }
}

impl From<&model::Error> for Failure {
    fn from(err: &model::Error) -> Self {
        Self::new(err.into(), err.to_string())
    }
}

impl From<Failure> for Answer {
    fn from(failure: Failure) -> Self {
        Self::Failed(failure)
    }
}

impl Answer {
    /// It could not be done.
    #[must_use]
    pub fn failed(code: ErrorCode, message: impl Into<String>) -> Self {
        Self::Failed(Failure::new(code, message))
    }
}

/// What a request opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Opened {
    pub project: ProjectId,
    /// Its tab; none for a project without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab: Option<TabId>,
    /// The pane made; none for a tab that shows a table or a console.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pane: Option<PaneId>,
}

/// What a client is told from now on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Subscribed {
    /// Of the events asked for, those the client has the right to.
    pub events: Vec<Topic>,
}

/// Entries of a conversation that came before one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Earlier {
    /// In order, the oldest first.
    pub entries: Vec<Entry>,
    /// Whether more came before them.
    pub earlier: bool,
}

/// An image.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ImageData {
    /// Its type, e.g. `image/png`.
    pub media_type: String,
    /// Its content, in standard base64.
    pub data: String,
}

/// A file's content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct FileData {
    /// In standard base64.
    pub data: String,
}

/// An invite opened, or kept open. Its link comes with `sharing.changed`,
/// once the relay knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Invited {
    pub invite: InviteId,
}

macro_rules! codes {
    ($($(#[doc = $doc:literal])* $code:ident = $number:literal,)*) => {
        /// What kind of thing went wrong, for a client to react to; the
        /// message says it for people. By name in an error's `data.kind`.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
        #[serde(rename_all = "snake_case")]
        pub enum ErrorCode {
            $($(#[doc = $doc])* $code,)*
        }

        impl ErrorCode {
            pub const ALL: &'static [Self] = &[$(Self::$code,)*];

            /// Its number in JSON-RPC.
            #[must_use]
            pub const fn number(self) -> i32 {
                match self { $(Self::$code => $number,)* }
            }

            /// What it says, for the reference.
            #[must_use]
            pub fn about(self) -> String {
                let lines: &[&str] = match self { $(Self::$code => &[$($doc),*],)* };
                lines.iter().map(|line| line.trim()).collect::<Vec<_>>().join(" ")
            }
        }
    };
}

codes! {
    /// The message is not JSON.
    ParseError = -32700,
    /// The message is JSON, but no request.
    InvalidRequest = -32600,
    /// There is no such method.
    MethodNotFound = -32601,
    /// The parameters are not the method's.
    InvalidParams = -32602,
    /// floon ran into a bug.
    Internal = -32603,
    /// The first request must be `initialize`, and only the first.
    NotInitialized = -32000,
    /// floon speaks another version of the protocol: `data` says which.
    UnsupportedProtocol = -32001,
    /// Another window shows the workspace already.
    WindowOpen = -32002,
    /// The client may not do this.
    NotAllowed = -32003,
    /// The project, tab, pane or whatever else is named is not there (any more).
    NotFound = -32004,
    /// A newer request of the client's took its place.
    Cancelled = -32005,
    /// A folder named is not one.
    NotAFolder = -32010,
    /// A terminal, an agent or a session could not be started.
    CannotStart = -32011,
    /// A file or folder could not be made, renamed, moved or deleted.
    CannotChangeFile = -32012,
    /// A file could not be read as what was asked for.
    CannotReadFile = -32013,
    /// The workspace could not be saved.
    CannotSave = -32014,
    /// No agent runs in the pane.
    NoAgent = -32020,
    /// The agent no longer asks the question answered.
    QuestionGone = -32021,
    /// The git operation was not carried out: `data.refusal` says why.
    GitRefused = -32030,
    /// Git failed; the message is what it said.
    GitFailed = -32031,
    /// The database failed; the message is what it said.
    DatabaseFailed = -32040,
    /// The SSH server is not known yet: `data` has its key, to trust it.
    UnknownHost = -32041,
    /// It destroys data, runs in production or costs more: to be sent again
    /// with `confirmed`.
    NeedsConfirmation = -32042,
    /// The transaction ended before.
    TransactionOver = -32043,
    /// A change to a row failed, and none was made: `data` says which.
    ChangeFailed = -32044,
    /// The plugin cannot be used as it is, or asks for something else by now.
    PluginRefused = -32050,
    /// The plugin did not do it; the message is what it said.
    PluginFailed = -32051,
    /// A host on the web could not be reached.
    Unreachable = -32052,
    /// The user was asked, and said no.
    Declined = -32053,
}

impl From<&model::Error> for ErrorCode {
    fn from(err: &model::Error) -> Self {
        match err {
            model::Error::ProjectNotFound(_)
            | model::Error::TabNotFound(_)
            | model::Error::PaneNotFound(_)
            | model::Error::SplitNotFound
            | model::Error::NoPreview(_)
            | model::Error::PersonNotFound(_)
            | model::Error::NotAGuest(_) => Self::NotFound,
            model::Error::AllowedInFloonOnly(_) => Self::NotAllowed,
        }
    }
}
