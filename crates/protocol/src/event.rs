//! What the engine tells user interfaces.

use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use model::{PaneId, PersonId, TabId, View, Workspace};
use serde::{Deserialize, Serialize};

use crate::{
    Activity, AgentSessions, Ask, AskId, ConversationUpdate, DatabaseReply, Devices, DiskReply,
    Entry, Folder, Found, GitAction, GitReply, GitStatus, Invite, Overview, Presence, RequestId,
    Screenshot, SharedSession, SyncState, Unshare, Updates, Visits, edits::Edits,
};

/// A notification from the engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum Event {
    /// The workspace or the receiver's view of it changed; carries both,
    /// complete, so that they never disagree.
    Model { workspace: Arc<Workspace>, view: Arc<View> },
    /// The screen of a pane changed, of this floon or of a session joined:
    /// for floon's own interface, which reads it from the engine. Not part of the protocol
    /// between processes, where `ServerMessage::Screen` carries the screen
    /// itself.
    #[serde(skip)]
    Screen { pane: PaneId },
    /// Programs in panes started or stopped.
    Activity { activity: Arc<Activity> },
    /// What the receiver shows, worked out: each pane's and tab's status
    /// and label, the agents waiting, the projects shown. Sent to clients
    /// in other processes whenever it changes, so that none works it out
    /// itself; floon's own interface asks a [`Snapshot`](crate::Snapshot).
    Overview { overview: Arc<Overview> },
    /// An agent in a project the receiver shows started to wait for the
    /// user, or finished a long turn: worth a notification.
    Attention { pane: PaneId, attention: Attention },
    /// What a watched folder contains, first and after every change.
    Folder { path: PathBuf, folder: Arc<Folder> },
    /// What git says about the repository with the work tree `path`, one
    /// that watched folders are in; first and after every change.
    GitStatus { path: PathBuf, status: Arc<GitStatus> },
    /// The answer to [`Command::FindFiles`](crate::Command): what matches
    /// `query` in `roots`. Sent again when reading the folders finished.
    FilesFound { request: RequestId, roots: Vec<PathBuf>, query: String, found: Arc<Found> },
    /// The answer to a [`Command::Git`](crate::Command), to the client that
    /// asked.
    Git { request: RequestId, reply: GitReply },
    /// The answer to a [`Command::Database`](crate::Command), to the
    /// client that asked. Added in revision 14.
    Database { request: RequestId, reply: DatabaseReply },
    /// The changes held for the table that `tab` shows, not submitted yet:
    /// first, and after another interface changed or submitted them; to
    /// clients that may use databases. Added in revision 20.
    TableEdits { tab: TabId, edits: Arc<Edits> },
    /// The repositories where a git operation runs, and which; sent to all
    /// whenever it changes. Another one there waits until it ends.
    GitBusy { busy: BTreeMap<PathBuf, GitAction> },
    /// The answer to a [`Command::Disk`](crate::Command), to the client
    /// that asked. Added in revision 19.
    Disk { request: RequestId, reply: DiskReply },
    /// The screenshots taken since floon started, the latest first; sent after every change.
    Screenshots { screenshots: Arc<Vec<Screenshot>> },
    /// The conversation of the agent in a pane the receiver watches
    /// ([`Command::WatchConversations`](crate::Command)): all of it first,
    /// then what changed. `None` when there is none to show: no agent
    /// runs there, its session is not known yet, or floon cannot read its
    /// agent's conversations.
    Conversation { pane: PaneId, update: Option<ConversationUpdate> },
    /// The answer to [`Command::ReadEarlier`](crate::Command): the entries
    /// before the one asked for, in order, and whether more came before
    /// them. Added in revision 3.
    Earlier {
        request: RequestId,
        pane: PaneId,
        session: String,
        entries: Vec<Entry>,
        earlier: bool,
    },
    /// The answer to [`Command::ReadImage`](crate::Command): the image, in
    /// base64, and its type, e.g. `image/png`. Added in revision 4.
    Image { request: RequestId, media_type: String, data: String },
    /// The answer to [`Command::ReadAttachment`](crate::Command): the
    /// file, in base64.
    Attachment { request: RequestId, file: String, data: String },
    /// Saved agent sessions changed.
    Sessions { sessions: Arc<AgentSessions> },
    /// Something could not be done: a request of the receiver's, named by
    /// `request`, or without one something floon did on its own, which all
    /// are told.
    Error {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request: Option<RequestId>,
        code: ErrorCode,
        /// Says what went wrong, for people.
        message: String,
    },
    /// floon took the receiver's `request`, a prompt, an answer or a
    /// stop: it went to the agent. What a client waits for before it
    /// counts one as sent, also as its connection drops right after. Also
    /// the answer to [`Command::Settle`](crate::Command). Added in
    /// revision 8.
    Taken { request: RequestId },
    /// Something went wrong as floon started, e.g. the saved workspace was
    /// unusable; to its own interfaces, on connecting. Added in revision 21.
    Problem { message: String },
    /// The open invites, what waits for the owner, and who of the guests
    /// is connected; to the owner's clients, first and after every change.
    /// Who is in which session is in the workspace, with each pane. Added
    /// in revision 10.
    Sharing { invites: Arc<Vec<Invite>>, asks: Arc<Vec<Ask>>, presence: Arc<Presence> },
    /// The answer to [`Command::AskToJoin`](crate::Command): what waits
    /// for the owner now. Added in revision 10.
    Asked { request: RequestId, ask: AskId },
    /// The owner answered a join: `person` joined, or none for no. Added
    /// in revision 10.
    Joined {
        ask: AskId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        person: Option<PersonId>,
    },
    /// The sessions shared with the receiver, a guest; first and after
    /// every change. The only view of floon a guest has. Added in
    /// revision 10.
    Shared { sessions: Arc<Vec<SharedSession>> },
    /// The receiver, a guest, is no longer in `pane`. Added in revision 10.
    Unshared { pane: PaneId, why: Unshare },
    /// What syncs, and the versions to continue; to floon's own
    /// interface, first and after every change. Added in revision 11.
    Sync { sync: Arc<SyncState> },
    /// The user's own devices; to clients that may manage them, first and
    /// after every change. Added in revision 17.
    Devices { devices: Arc<Devices> },
    /// Others' floons the user joined; to clients that may join them,
    /// first and after every change. Added in revision 18.
    Visits { visits: Arc<Visits> },
    /// How looking for a new version of floon goes; to floon's own
    /// interface, first and after every change. Added in revision 19.
    Updates { updates: Arc<Updates> },
    /// All terminals are stopped and the workspace and view are saved.
    ShutdownComplete,
}

/// Why an agent asks for attention.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Attention {
    /// It asks the user something and waits.
    NeedsYou,
    /// It finished a turn that took a while.
    Done,
}

/// What kind of thing went wrong, for a client to react to; the message
/// says it for people.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// The project, tab, pane or split named does not exist (any more).
    NotFound,
    /// A folder named is not one.
    NotAFolder,
    /// The request is not allowed from this client.
    NotAllowed,
    /// A terminal, an agent or a session could not be started.
    CannotStart,
    /// A file or folder could not be made, renamed, moved or deleted.
    CannotChangeFile,
    /// The workspace could not be saved.
    CannotSave,
    /// No agent runs in the pane named.
    NoAgent,
    /// The agent no longer asks the question answered.
    QuestionGone,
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
