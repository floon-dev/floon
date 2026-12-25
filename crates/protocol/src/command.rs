//! What user interfaces ask the engine to do.

use std::path::PathBuf;

use model::{
    Axis, Branch, Origin, PaneId, PanelKind, PersonId, Preview, ProjectColor, ProjectId, Sheet,
    TabId, Target, Tool,
};
use screen::{GridSize, KeyInput, MouseInput, Scroll};
use serde::{Deserialize, Serialize};

use crate::{
    AskId, DatabaseRequest, DeviceRequest, DiskRequest, FileOp, GitRequest, InviteId, Launch,
    SyncMode, UpdateRequest, VisitRequest, WindowUse,
};

/// Names a request of one client: the answers to it repeat it. Clients
/// count their own; two clients may use the same.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
)]
#[serde(transparent)]
pub struct RequestId(pub u64);

/// A request to change the workspace or the view of it, or to interact
/// with a terminal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum Command {
    CreateProject {
        name: Option<String>,
        root: PathBuf,
    },
    RemoveProject {
        project: ProjectId,
    },
    SetProjectColor {
        project: ProjectId,
        color: ProjectColor,
    },
    /// Marks a project to be hidden, or not, while projects are hidden;
    /// see [`ViewCommand::SetHiding`].
    SetProjectHideable {
        project: ProjectId,
        hideable: bool,
    },
    /// Sets a project's web app, for devices to open, or turns it off;
    /// `None` forgets it. Connections open to it end at once. Added in
    /// revision 6.
    SetProjectPreview {
        project: ProjectId,
        preview: Option<Preview>,
    },
    /// Lets the pages of a project's web app reach `origin` too, as when
    /// one reached for it ([`crate::wire::ServerMessage::PreviewRefused`]).
    /// Refused for a project without a web app, and for a server that
    /// controls the computer or holds its data, such as Docker or a
    /// database, which only floon allows. Added in revision 6.
    AllowPreviewOrigin {
        project: ProjectId,
        #[schemars(with = "String")]
        origin: Origin,
    },
    /// Moves a project to another folder, e.g. after its folder was
    /// renamed: new tabs start there, the tools and saved sessions follow;
    /// open terminals stay where they are. Refused unless `root` is a
    /// folder.
    SetProjectRoot {
        project: ProjectId,
        root: PathBuf,
    },
    /// Opens a tab in the project: a shell, or one that starts an agent or
    /// continues an agent's session. A session open in a tab already is
    /// focused there instead.
    CreateTab {
        project: ProjectId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        launch: Option<Launch>,
        /// Where the tab starts; the project's folder if not given.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<PathBuf>,
    },
    /// Opens a tab that shows a database's table or console, or shows
    /// the one that does already. From floon's own interface only:
    /// databases are reached on this computer alone. Added in revision 15.
    OpenSheet {
        project: ProjectId,
        sheet: Sheet,
    },
    CloseTab {
        tab: TabId,
    },
    /// Moves a project to `index` among the projects, counted without it.
    MoveProject {
        project: ProjectId,
        index: usize,
    },
    /// Moves a tab to `index` among its project's tabs, counted without
    /// it: 0 makes it the first; past the end, the last.
    MoveTab {
        tab: TabId,
        index: usize,
    },
    /// Splits `pane`; the new pane runs `launch` if given.
    SplitPane {
        pane: PaneId,
        axis: Axis,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        launch: Option<Launch>,
    },
    ClosePane {
        pane: PaneId,
    },
    ResizeSplit {
        tab: TabId,
        path: Vec<Branch>,
        ratio: f32,
    },
    Rename {
        target: Target,
        name: String,
    },
    /// Changes only how the sender looks at the workspace.
    View(ViewCommand),
    /// The folders whose entries the sender shows: the engine lists them
    /// now and again whenever they change, in [`Event::Folder`](crate::Event),
    /// and stops watching those not named any more.
    WatchFolders {
        folders: Vec<PathBuf>,
    },
    /// The panes whose agents' conversations the sender shows: the
    /// engine sends each now and whenever it goes on, in
    /// [`Event::Conversation`](crate::Event), and stops for those not
    /// named any more.
    WatchConversations {
        panes: Vec<PaneId>,
    },
    /// Whether the sender is sent the saved agent sessions, in
    /// [`Event::Sessions`](crate::Event): now, and whenever they change
    /// while it watches. Only for a client that said in its
    /// [`Hello`](crate::Hello) it asks for them: the others are sent them
    /// always. Added in revision 2.
    WatchSessions {
        watch: bool,
    },
    /// Reads the entries of the conversation in `pane` that came before
    /// the entry `before`, as many as floon sends at once; answered with
    /// [`Event::Earlier`](crate::Event). Only for a pane the sender
    /// watches ([`Command::WatchConversations`]), while its agent works
    /// on `session`. Added in revision 3.
    ReadEarlier {
        pane: PaneId,
        session: String,
        before: String,
    },
    /// Reads image `index` of what the tool call `tool` returned, as the
    /// agent saw it (a screenshot it took, a picture it opened); answered
    /// with [`Event::Image`](crate::Event). Only for a pane the sender
    /// watches, while its agent works on `session`. Added in revision 4.
    ReadImage {
        pane: PaneId,
        session: String,
        tool: String,
        index: u32,
    },
    /// Creates, renames or trashes a file or folder.
    File(FileOp),
    /// Finds files and folders in `roots` (and below) whose path matches
    /// `query`; answered with [`Event::FilesFound`](crate::Event). Only
    /// the latest query is answered.
    FindFiles {
        roots: Vec<PathBuf>,
        query: String,
    },
    /// Asks git something, or to carry out a safe operation; answered
    /// with exactly one [`Event::Git`](crate::Event).
    Git(GitRequest),
    /// Asks about a project's databases, or saves one for it; answered
    /// with exactly one [`Event::Database`](crate::Event). From floon's
    /// own interface only. Added in revision 14.
    Database(DatabaseRequest),
    /// Asks about files and folders on floon's disk; answered with exactly
    /// one [`Event::Disk`](crate::Event). From floon's own interface only.
    /// Added in revision 19.
    Disk(DiskRequest),
    /// Nothing; answered with [`Event::Taken`](crate::Event) once every
    /// request before it was taken and its changes told. An interface that
    /// asked for another tab or pane waits for it before it sends what the
    /// user types next. Added in revision 21.
    Settle,
    /// Takes a screenshot off the list; the file stays.
    DismissScreenshot {
        path: PathBuf,
    },
    /// Empties the list of screenshots; the files stay.
    ClearScreenshots,
    /// Input for the terminal of a pane.
    Pane {
        pane: PaneId,
        input: PaneInput,
    },
    /// Writes a prompt to the agent in a pane and sends it off, as that
    /// agent takes one. An agent at work takes it after its turn.
    Prompt {
        pane: PaneId,
        text: String,
        /// Files that come with it, such as photos, from a client that has
        /// them where floon cannot read them: floon keeps them, and the
        /// prompt names them where the agent reads them. Added in revision 1.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<Attachment>,
    },
    /// Answers the question the agent in a pane asks, with the option at
    /// `option` of [`Question::options`](crate::Question). Refused when
    /// the agent no longer asks `question`, a [`Question::id`](crate::Question).
    Answer {
        pane: PaneId,
        question: String,
        option: usize,
        /// Where [`Question::several`](crate::Question) may be chosen:
        /// all the options chosen, `option` among them. Added in
        /// revision 9.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        chosen: Vec<usize>,
        /// Where [`Question::own_answer`](crate::Question) may be given:
        /// the answer the user wrote. Then `option` counts for nothing,
        /// and `chosen` holds the options ticked beside it, where several
        /// may be chosen. Added in revision 9.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        own_answer: Option<String>,
    },
    /// Reads a file that came with a prompt, a
    /// [`PromptFile::id`](crate::PromptFile); answered with
    /// [`Event::Attachment`](crate::Event). Only from paired devices, and
    /// only while floon keeps it. Added in revision 1.
    ReadAttachment {
        file: String,
    },
    /// Stops the turn of the agent in a pane, as the user would.
    Interrupt {
        pane: PaneId,
    },
    /// Opens an invite to join `pane`, for [`INVITE_FOR`](crate::INVITE_FOR),
    /// or keeps the open one that long again; see
    /// [`Event::Sharing`](crate::Event). Refused while
    /// [`MOST_INVITES`](crate::MOST_INVITES) are open. Added in revision 10.
    /// Since revision 13, only a pane running an agent is shared, else
    /// refused with [`ErrorCode::NoAgent`](crate::ErrorCode::NoAgent); its
    /// share ends when its agent ends, and a guest reaches it only while
    /// one runs there (see `SharedSession::waiting_for_agent`).
    Share {
        pane: PaneId,
    },
    /// Closes an invite before it expires. Added in revision 10.
    CancelInvite {
        invite: InviteId,
    },
    /// The link of an invite, from the part of floon that made it: refused
    /// from other processes. Added in revision 10.
    InviteLink {
        invite: InviteId,
        link: String,
    },
    /// Someone opened an invite and asks to join, as the part of floon
    /// that took their connection says; it waits for the owner. Refused
    /// from other processes. Added in revision 10.
    AskToJoin {
        invite: InviteId,
        name: String,
        device: String,
        platform: String,
        code: String,
        /// The person, when their device joined a session before.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        person: Option<PersonId>,
    },
    /// Answers what waits: lets them join, or write. Added in revision 10.
    Allow {
        ask: AskId,
    },
    /// Answers what waits with no. Added in revision 10.
    Deny {
        ask: AskId,
    },
    /// Lets a guest write to `pane`, instead of whoever did. Added in
    /// revision 10.
    GiveWriting {
        pane: PaneId,
        person: PersonId,
    },
    /// Lets no guest write to `pane`. Added in revision 10.
    TakeWriting {
        pane: PaneId,
    },
    /// Takes a guest out of `pane`. Added in revision 10.
    RemoveGuest {
        pane: PaneId,
        person: PersonId,
    },
    /// Takes every guest out of `pane` and closes its invites. Added in
    /// revision 10.
    StopSharing {
        pane: PaneId,
    },
    /// Lets the guests of `pane` open its project's web app, or not.
    /// Added in revision 10.
    ShareWebApp {
        pane: PaneId,
        shared: bool,
    },
    /// A guest asks the owner to let them write to `pane`. Added in
    /// revision 10.
    AskToWrite {
        pane: PaneId,
    },
    /// A guest stops writing to `pane`. Added in revision 10.
    GiveBackWriting {
        pane: PaneId,
    },
    /// A guest leaves `pane`. Added in revision 10.
    Leave {
        pane: PaneId,
    },
    /// Sets how the agent sessions of a project sync, unless one is set
    /// on its own ([`Command::SetSync`]). From floon's own interface
    /// only. Added in revision 11.
    SetProjectSync {
        project: ProjectId,
        mode: SyncMode,
    },
    /// Sets how the agent session in `pane` syncs after each turn; off,
    /// what was synced stays. Turned on, it syncs at once. From floon's
    /// own interface only, as are the other sync commands. Added in
    /// revision 11.
    SetSync {
        pane: PaneId,
        mode: SyncMode,
    },
    /// Syncs the agent session in `pane` now, and pushes it at once.
    /// Added in revision 11.
    SyncNow {
        pane: PaneId,
    },
    /// Lists the versions on the projects' remotes again, now. Added in
    /// revision 11.
    ListSynced,
    /// Continues `version` of the project's sessions here: brings it up to
    /// date and opens it in a new tab. Added in revision 11.
    ContinueSynced {
        project: ProjectId,
        version: String,
    },
    /// Pairs a device, or changes the paired ones; what came of it shows
    /// in [`Event::Devices`](crate::Event). From floon's own interface
    /// only. Added in revision 17.
    Device(DeviceRequest),
    /// Joins a session of another floon, works in it, or pairs with that
    /// floon; what came of it shows in [`Event::Visits`](crate::Event).
    /// From floon's own interface only. Added in revision 18.
    Visit(VisitRequest),
    /// Looks for a new version of floon; how that goes shows in
    /// [`Event::Updates`](crate::Event). From floon's own interface only.
    /// Added in revision 19.
    Update(UpdateRequest),
    /// How the user is at the sender's window. From floon's own interface
    /// only. Added in revision 17.
    WindowUse {
        change: WindowUse,
    },
    /// Save the workspace and stop all terminals.
    Shutdown,
}

/// A file that comes with a prompt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Attachment {
    /// The file's name, as the agent will see it: `photo.jpg`.
    pub name: String,
    /// Its content, in standard base64.
    pub data: String,
}

/// A change of the sender's [`View`](model::View): what it shows, not
/// what the workspace contains.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", tag = "action")]
pub enum ViewCommand {
    SelectProject {
        project: ProjectId,
    },
    SelectTab {
        tab: TabId,
    },
    /// Shows a tab while the user looks through the tabs, without counting
    /// it as shown; [`ViewCommand::SelectTab`] chooses one.
    PreviewTab {
        tab: TabId,
    },
    FocusPane {
        pane: PaneId,
    },
    /// Focuses a pane and unfolds its project, to jump there from
    /// elsewhere.
    RevealPane {
        pane: PaneId,
    },
    SetProjectExpanded {
        project: ProjectId,
        expanded: bool,
    },
    /// Expands or collapses every project.
    SetAllExpanded {
        expanded: bool,
    },
    UpdatePanel {
        kind: PanelKind,
        visible: Option<bool>,
        size: Option<u16>,
    },
    /// Chooses what the tools panel shows.
    SelectTool {
        tool: Tool,
    },
    /// Unfolds or folds a folder in the file browser.
    SetFolderExpanded {
        folder: PathBuf,
        expanded: bool,
    },
    /// Folds every folder of the file browser back to how it starts.
    ResetFolders,
    /// Hides the projects marked hideable, or shows them again. Hidden
    /// projects keep running; the agents waiting in them are not counted
    /// until they show.
    SetHiding {
        hiding: bool,
    },
    /// Lists the git panel's changed files in their folders, or plainly.
    /// Added in revision 11.
    GroupChangesByFolder {
        by_folder: bool,
    },
}

/// Folders, roots or panes a request names at most: more than any screen
/// shows, few enough that no request ties up the engine.
pub const MOST_NAMED: usize = 256;

impl Command {
    /// Whether it names more folders, roots or panes than
    /// [`MOST_NAMED`]; floon refuses it then.
    #[must_use]
    pub fn names_too_many(&self) -> bool {
        match self {
            Self::WatchFolders { folders } => folders.len() > MOST_NAMED,
            Self::FindFiles { roots, .. } => roots.len() > MOST_NAMED,
            Self::WatchConversations { panes } => panes.len() > MOST_NAMED,
            _ => false,
        }
    }

    /// Whether another pane may have the focus once floon took it: what
    /// the user types next is for that one ([`Command::Settle`]).
    #[must_use]
    pub fn moves_focus(&self) -> bool {
        match self {
            Self::CreateProject { .. }
            | Self::RemoveProject { .. }
            | Self::CreateTab { .. }
            | Self::OpenSheet { .. }
            | Self::CloseTab { .. }
            | Self::SplitPane { .. }
            | Self::ClosePane { .. } => true,
            Self::View(command) => matches!(
                command,
                ViewCommand::SelectProject { .. }
                    | ViewCommand::SelectTab { .. }
                    | ViewCommand::PreviewTab { .. }
                    | ViewCommand::FocusPane { .. }
                    | ViewCommand::RevealPane { .. }
                    | ViewCommand::SetHiding { .. }
            ),
            _ => false,
        }
    }

    /// Whether it is about syncing sessions.
    #[must_use]
    pub fn is_sync(&self) -> bool {
        matches!(
            self,
            Self::SetSync { .. }
                | Self::SyncNow { .. }
                | Self::ListSynced
                | Self::ContinueSynced { .. }
        )
    }

    /// Whether it is about sharing a session: its invites, asks, guests
    /// and writer.
    #[must_use]
    pub fn is_sharing(&self) -> bool {
        matches!(
            self,
            Self::Share { .. }
                | Self::CancelInvite { .. }
                | Self::InviteLink { .. }
                | Self::AskToJoin { .. }
                | Self::Allow { .. }
                | Self::Deny { .. }
                | Self::GiveWriting { .. }
                | Self::TakeWriting { .. }
                | Self::RemoveGuest { .. }
                | Self::StopSharing { .. }
                | Self::ShareWebApp { .. }
                | Self::AskToWrite { .. }
                | Self::GiveBackWriting { .. }
                | Self::Leave { .. }
        )
    }

    /// The folder a command makes a project's root, to check and to
    /// expand where floon runs.
    pub fn project_root_mut(&mut self) -> Option<&mut PathBuf> {
        match self {
            Self::CreateProject { root, .. } | Self::SetProjectRoot { root, .. } => Some(root),
            _ => None,
        }
    }

    /// The project, tab or pane the command is about, if one.
    #[must_use]
    pub fn target(&self) -> Option<Target> {
        match self {
            Self::RemoveProject { project }
            | Self::SetProjectColor { project, .. }
            | Self::SetProjectHideable { project, .. }
            | Self::SetProjectPreview { project, .. }
            | Self::AllowPreviewOrigin { project, .. }
            | Self::SetProjectRoot { project, .. }
            | Self::SetProjectSync { project, .. }
            | Self::ContinueSynced { project, .. }
            | Self::MoveProject { project, .. }
            | Self::CreateTab { project, .. }
            | Self::OpenSheet { project, .. } => Some(Target::Project(*project)),
            Self::CloseTab { tab } | Self::MoveTab { tab, .. } | Self::ResizeSplit { tab, .. } => {
                Some(Target::Tab(*tab))
            }
            Self::SplitPane { pane, .. }
            | Self::ClosePane { pane }
            | Self::Pane { pane, .. }
            | Self::Prompt { pane, .. }
            | Self::Answer { pane, .. }
            | Self::Interrupt { pane }
            | Self::SetSync { pane, .. }
            | Self::SyncNow { pane }
            | Self::Share { pane }
            | Self::GiveWriting { pane, .. }
            | Self::TakeWriting { pane }
            | Self::RemoveGuest { pane, .. }
            | Self::StopSharing { pane }
            | Self::ShareWebApp { pane, .. }
            | Self::AskToWrite { pane }
            | Self::GiveBackWriting { pane }
            | Self::Leave { pane } => Some(Target::Pane(*pane)),
            Self::Rename { target, .. } => Some(*target),
            Self::View(command) => command.target(),
            Self::CreateProject { .. }
            | Self::WatchFolders { .. }
            | Self::WatchConversations { .. }
            | Self::WatchSessions { .. }
            | Self::ReadEarlier { .. }
            | Self::ReadImage { .. }
            | Self::File(_)
            | Self::FindFiles { .. }
            | Self::ReadAttachment { .. }
            | Self::Git(_)
            | Self::Database(_)
            | Self::Disk(_)
            | Self::Update(_)
            | Self::Settle
            | Self::DismissScreenshot { .. }
            | Self::ClearScreenshots
            | Self::CancelInvite { .. }
            | Self::InviteLink { .. }
            | Self::AskToJoin { .. }
            | Self::Allow { .. }
            | Self::Deny { .. }
            | Self::ListSynced
            | Self::Device(_)
            | Self::Visit(_)
            | Self::WindowUse { .. }
            | Self::Shutdown => None,
        }
    }
}

impl ViewCommand {
    /// The project, tab or pane the command is about, if one.
    #[must_use]
    pub fn target(&self) -> Option<Target> {
        match self {
            Self::SelectProject { project } | Self::SetProjectExpanded { project, .. } => {
                Some(Target::Project(*project))
            }
            Self::SelectTab { tab } | Self::PreviewTab { tab } => Some(Target::Tab(*tab)),
            Self::FocusPane { pane } | Self::RevealPane { pane } => Some(Target::Pane(*pane)),
            Self::SetAllExpanded { .. }
            | Self::UpdatePanel { .. }
            | Self::SelectTool { .. }
            | Self::SetFolderExpanded { .. }
            | Self::ResetFolders
            | Self::SetHiding { .. }
            | Self::GroupChangesByFolder { .. } => None,
        }
    }
}

impl From<ViewCommand> for Command {
    fn from(command: ViewCommand) -> Self {
        Self::View(command)
    }
}

/// Input for a single terminal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PaneInput {
    Key(KeyInput),
    Mouse(MouseInput),
    Paste(String),
    Resize(GridSize),
    /// Moves the viewport through the history.
    Scroll(Scroll),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_name_their_target() {
        let pane = PaneId::new();
        let split = Command::SplitPane { pane, axis: Axis::Vertical, launch: None };
        assert_eq!(split.target(), Some(Target::Pane(pane)));
        let focus = Command::from(ViewCommand::FocusPane { pane });
        assert_eq!(focus.target(), Some(Target::Pane(pane)));
        assert_eq!(Command::Shutdown.target(), None);
    }

    #[test]
    fn commands_are_tagged_for_the_wire() {
        let json = serde_json::to_string(&Command::Shutdown).unwrap();
        assert_eq!(json, r#"{"type":"shutdown"}"#);
        let expand = Command::from(ViewCommand::SetAllExpanded { expanded: true });
        let json = serde_json::to_string(&expand).unwrap();
        assert_eq!(json, r#"{"type":"view","action":"set_all_expanded","expanded":true}"#);
        assert_eq!(serde_json::from_str::<Command>(&json).unwrap(), expand);
    }
}
