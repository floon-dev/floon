//! What the engine tells user interfaces.

use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use model::{PaneId, PersonId, ProjectId, TabId, View, Workspace};
use serde::{Deserialize, Serialize};

use crate::{
    Activity, AgentSessions, Answer, Ask, AskId, ConversationUpdate, Devices, ErrorCode, Folder,
    Found, GitAction, GitStatus, Invite, Overview, PluginContent, PluginId, PluginTone,
    PluginViewIn, Plugins, Presence, RequestId, Screenshot, SharedSession, SyncState, Unshare,
    Updates, Visits, edits::Edits,
};

/// A notification from the engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "method", content = "params")]
pub enum Event {
    /// The workspace or the receiver's view of it changed; carries both,
    /// complete, so that they never disagree.
    #[serde(rename = "workspace.changed")]
    Model { workspace: Arc<Workspace>, view: Arc<View> },
    /// The screen of a pane changed, of this floon or of a session joined:
    /// for floon's own interface, which reads it from the engine. Not part of the protocol
    /// between processes, where `ServerMessage::Screen` carries the screen
    /// itself.
    #[serde(skip)]
    Screen { pane: PaneId },
    /// The answer to a request of the receiver's. In the protocol between
    /// processes, a response in place of an event.
    #[serde(skip)]
    Answer { request: RequestId, answer: Answer },
    /// Programs in panes started or stopped.
    #[serde(rename = "workspace.activity")]
    Activity { activity: Arc<Activity> },
    /// What the receiver shows, worked out: each pane's and tab's status
    /// and label, the agents waiting, the projects shown. Sent to clients
    /// in other processes whenever it changes, so that none works it out
    /// itself; floon's own interface asks a [`Snapshot`](crate::Snapshot).
    #[serde(rename = "workspace.overview")]
    Overview { overview: Arc<Overview> },
    /// The terminal the user looks at in each project, in floon's own
    /// interface: the one with the focus in the tab shown, or the last one
    /// that was, while that tab has none. None for a project without
    /// terminals. For what goes with a terminal, such as a plugin's panel.
    #[serde(rename = "workspace.focus")]
    Focus { panes: Arc<BTreeMap<ProjectId, PaneId>> },
    /// An agent in a project the receiver shows started to wait for the
    /// user, or finished a long turn: worth a notification.
    #[serde(rename = "agent.attention")]
    Attention { pane: PaneId, attention: Attention },
    /// What a watched folder contains, first and after every change.
    #[serde(rename = "files.folder")]
    Folder { path: PathBuf, folder: Arc<Folder> },
    /// What git says about the repository with the work tree `path`, one
    /// that watched folders are in; first and after every change.
    #[serde(rename = "git.status")]
    GitStatus { path: PathBuf, status: Arc<GitStatus> },
    /// What the client's latest `files.find` found so far, again as the
    /// folders were read further: until it is no longer `indexing`.
    #[serde(rename = "files.found")]
    FilesFound { roots: Vec<PathBuf>, query: String, found: Arc<Found> },
    /// The changes held for the table that `tab` shows, not submitted yet:
    /// first, and after another interface changed or submitted them; to
    /// clients that may use databases.
    #[serde(rename = "database.edits")]
    TableEdits { tab: TabId, edits: Arc<Edits> },
    /// The repositories where a git operation runs, and which; sent to all
    /// whenever it changes. Another one there waits until it ends.
    #[serde(rename = "git.busy")]
    GitBusy { busy: BTreeMap<PathBuf, GitAction> },
    /// The screenshots taken since floon started, the latest first; sent after every change.
    #[serde(rename = "screenshot.changed")]
    Screenshots { screenshots: Arc<Vec<Screenshot>> },
    /// The conversation of the agent in a pane the receiver watches
    /// (`agent.watch`): all of it first, then what changed. No `update` when
    /// there is none to show: no agent runs there, its session is not known
    /// yet, or floon cannot read its agent's conversations.
    #[serde(rename = "agent.conversation")]
    Conversation { pane: PaneId, update: Option<ConversationUpdate> },
    /// Saved agent sessions changed.
    #[serde(rename = "agent.sessions")]
    Sessions { sessions: Arc<AgentSessions> },
    /// Something floon did on its own failed, such as saving the
    /// workspace.
    #[serde(rename = "floon.failed")]
    Failed {
        code: ErrorCode,
        /// Says what went wrong, for people.
        message: String,
    },
    /// Something went wrong as floon started, e.g. the saved workspace was
    /// unusable; to its own interfaces, on connecting.
    #[serde(rename = "floon.problem")]
    Problem { message: String },
    /// The open invites, what waits for the owner, and who of the guests
    /// is connected; to the owner's clients, first and after every change.
    /// Who is in which session is in the workspace, with each pane.
    #[serde(rename = "sharing.changed")]
    Sharing { invites: Arc<Vec<Invite>>, asks: Arc<Vec<Ask>>, presence: Arc<Presence> },
    /// The owner answered a join: `person` joined, or none for no.
    #[serde(rename = "sharing.joined")]
    Joined {
        ask: AskId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        person: Option<PersonId>,
    },
    /// The sessions shared with the receiver, a guest; first and after
    /// every change. The only view of floon a guest has.
    #[serde(rename = "sharing.shared")]
    Shared { sessions: Arc<Vec<SharedSession>> },
    /// The receiver, a guest, is no longer in `pane`. Told without a
    /// subscription, as `sharing.shared` is.
    #[serde(rename = "sharing.unshared")]
    Unshared { pane: PaneId, why: Unshare },
    /// What syncs, and the versions to continue; to floon's own interface,
    /// first and after every change.
    #[serde(rename = "sync.changed")]
    Sync { sync: Arc<SyncState> },
    /// The user's own devices; to clients that may manage them, first and
    /// after every change.
    #[serde(rename = "device.changed")]
    Devices { devices: Arc<Devices> },
    /// Others' floons the user joined; to clients that may join them, first
    /// and after every change.
    #[serde(rename = "visit.changed")]
    Visits { visits: Arc<Visits> },
    /// How looking for a new version of floon goes; to floon's own
    /// interface, first and after every change.
    #[serde(rename = "update.changed")]
    Updates { updates: Arc<Updates> },
    /// The user's plugins, and how they are; to clients that may manage
    /// them, first and after every change.
    #[serde(rename = "plugin.changed")]
    Plugins { plugins: Arc<Plugins> },
    /// What a plugin's view shows; to clients that watch it, first and
    /// after every change.
    #[serde(rename = "plugin.view")]
    PluginView {
        #[serde(flatten)]
        at: PluginViewIn,
        content: Arc<PluginContent>,
    },
    /// A plugin tells the user something, in one line that goes away by
    /// itself.
    #[serde(rename = "plugin.notice")]
    PluginNotice { plugin: PluginId, message: String, tone: PluginTone },
    /// All terminals are stopped and the workspace and view are saved.
    #[serde(rename = "floon.stopped")]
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
