//! What user interfaces ask the engine to do.

use std::path::PathBuf;

use model::{
    AreaHeight, Axis, Branch, Origin, PaneId, Panel, PanelPlace, PersonId, PluginUse, PluginView,
    Preview, ProjectColor, ProjectId, Sheet, SidebarSide, TabId, Target,
};
use screen::{GridSize, KeyInput, MouseInput, Scroll};
use serde::{Deserialize, Serialize};

use crate::{
    AccountRequest, AgentKind, AskId, DatabaseRequest, DeviceRequest, DiskRequest, ErrorCode,
    Failure, FileOp, GitRequest, InviteId, Launch, PluginRequest, PluginViewIn, SyncMode, Topic,
    UiRequest, UpdateRequest, VisitRequest, WindowUse, WorkTokens, wire::PushAddress,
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
#[serde(tag = "method", content = "params")]
pub enum Command {
    /// Chooses the events floon tells the client, in place of those
    /// chosen before; none until then. Of each one new to it, it is told
    /// at once how things are, before the answer, which names those it has
    /// the right to.
    #[serde(rename = "events.subscribe")]
    Subscribe { events: Vec<Topic> },
    /// Creates a project for the folder `root`, with a tab, and shows it.
    /// Named after its folder unless `name` says otherwise.
    #[serde(rename = "project.create")]
    CreateProject { name: Option<String>, root: PathBuf },
    /// Closes a project with all that runs in it. Its folder stays.
    #[serde(rename = "project.remove")]
    RemoveProject { project: ProjectId },
    /// Gives a project another color.
    #[serde(rename = "project.set_color")]
    SetProjectColor { project: ProjectId, color: ProjectColor },
    /// Marks a project to be hidden, or not, while projects are hidden; see
    /// `view.set_hiding`.
    #[serde(rename = "project.set_hideable")]
    SetProjectHideable { project: ProjectId, hideable: bool },
    /// Sets a project's web app, for devices to open, or turns it off;
    /// without `preview`, it is forgotten. Connections open to it end at once.
    #[serde(rename = "project.set_preview")]
    SetProjectPreview { project: ProjectId, preview: Option<Preview> },
    /// Lets the pages of a project's web app reach `origin` too, as when
    /// one reached for it (`project.preview_refused`). Refused for a
    /// project without a web app, and for a server that controls the
    /// computer or holds its data, such as Docker or a database, which only
    /// floon allows.
    #[serde(rename = "project.allow_preview_origin")]
    AllowPreviewOrigin {
        project: ProjectId,
        #[schemars(with = "String")]
        origin: Origin,
    },
    /// Moves a project to another folder, e.g. after its folder was
    /// renamed: new tabs start there, the tools and saved sessions follow;
    /// open terminals stay where they are. Refused unless `root` is a
    /// folder.
    #[serde(rename = "project.set_root")]
    SetProjectRoot { project: ProjectId, root: PathBuf },
    /// Opens a tab in the project: a shell, or one that starts an agent or
    /// continues an agent's session. A session open in a tab already is
    /// focused there instead.
    #[serde(rename = "tab.create")]
    CreateTab {
        project: ProjectId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        launch: Option<Launch>,
        /// Where the tab starts; the project's folder if not given.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<PathBuf>,
    },
    /// Opens a tab that shows a database's table or console, or shows the
    /// one that does already.
    #[serde(rename = "database.open_sheet")]
    OpenSheet { project: ProjectId, sheet: Sheet },
    /// Opens a tab that shows a plugin's page, or shows the one that does
    /// already.
    #[serde(rename = "plugin.open_tab")]
    OpenPage {
        project: ProjectId,
        #[serde(flatten)]
        view: PluginView,
    },
    /// Sets the plugins' views the client shows, in place of those before:
    /// it is told what they show (`plugin.view`), now and after every
    /// change.
    #[serde(rename = "plugin.watch_views")]
    WatchPlugins { views: Vec<PluginViewIn> },
    /// Closes a tab with all that runs in it.
    #[serde(rename = "tab.close")]
    CloseTab { tab: TabId },
    /// Moves a project to `index` among the projects, counted without it.
    #[serde(rename = "project.move")]
    MoveProject { project: ProjectId, index: usize },
    /// Moves a tab to `index` among its project's tabs, counted without
    /// it: 0 makes it the first; past the end, the last.
    #[serde(rename = "tab.move")]
    MoveTab { tab: TabId, index: usize },
    /// Splits `pane`; the new pane runs `launch` if given.
    #[serde(rename = "pane.split")]
    SplitPane {
        pane: PaneId,
        axis: Axis,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        launch: Option<Launch>,
    },
    /// Closes a pane with what runs in it.
    #[serde(rename = "pane.close")]
    ClosePane { pane: PaneId },
    /// Moves the divider of a split.
    #[serde(rename = "tab.resize_split")]
    ResizeSplit { tab: TabId, path: Vec<Branch>, ratio: f32 },
    /// Names a project, a tab or a pane.
    #[serde(rename = "workspace.rename")]
    Rename { target: Target, name: String },
    /// The folders whose entries the sender shows: the engine lists them
    /// now and again whenever they change, in `files.folder`, and stops
    /// watching those not named any more.
    #[serde(rename = "files.watch")]
    WatchFolders { folders: Vec<PathBuf> },
    /// The panes whose agents' conversations the sender shows: the engine
    /// sends each now and whenever it goes on, in `agent.conversation`, and
    /// stops for those not named any more.
    #[serde(rename = "agent.watch")]
    WatchConversations { panes: Vec<PaneId> },
    /// Reads the entries of the conversation in `pane` that came before the
    /// entry `before`, as many as floon sends at once. Only for a pane the
    /// sender watches (`agent.watch`), while its agent works on `session`.
    #[serde(rename = "agent.read_earlier")]
    ReadEarlier { pane: PaneId, session: String, before: String },
    /// Reads image `index` of what the tool call `tool` returned, as the
    /// agent saw it (a screenshot it took, a picture it opened). Only for a
    /// pane the sender watches, while its agent works on `session`.
    #[serde(rename = "agent.read_image")]
    ReadImage { pane: PaneId, session: String, tool: String, index: u32 },
    /// Reads what the agent did in a saved session of `project`, one of
    /// `agent.sessions`: when it worked, with which tokens, and what was
    /// committed meanwhile. Asked again, it reads only what came since;
    /// ask again once the session's `updated` changed.
    #[serde(rename = "agent.read_work")]
    ReadWork { project: ProjectId, agent: AgentKind, session: String },
    /// What `tokens` of `agent` cost at list prices, as `agent.read_work`
    /// prices them now: for tokens read before, or before floon knew the
    /// prices.
    #[serde(rename = "agent.price_tokens")]
    PriceTokens { agent: AgentKind, tokens: Vec<WorkTokens> },
    /// Finds files and folders in `roots` (and below) whose path matches
    /// `query`. Only the latest query is answered.
    #[serde(rename = "files.find")]
    FindFiles { roots: Vec<PathBuf>, query: String },
    /// Takes a screenshot off the list; the file stays.
    #[serde(rename = "screenshot.dismiss")]
    DismissScreenshot { path: PathBuf },
    /// Empties the list of screenshots; the files stay.
    #[serde(rename = "screenshot.clear")]
    ClearScreenshots,
    /// The panes whose screens the client shows: floon tells each now and
    /// whenever it changes, in `terminal.screen`, and stops for those not
    /// named any more.
    #[serde(rename = "terminal.watch")]
    WatchScreens { panes: Vec<PaneId> },
    /// How floon reaches a paired device while its app is not open: said
    /// on connecting and whenever the app goes to the background or comes
    /// back. While it is away or not connected, `agent.attention` becomes a
    /// push notification to `push`, sealed to the device's key.
    #[serde(rename = "notifications.set")]
    SetNotifications {
        /// Where the device's push service reaches it; none to have no
        /// notifications, e.g. as the user did not allow them.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        push: Option<PushAddress>,
        /// The app is in the background: what it would show, it would
        /// show as a notification.
        away: bool,
    },
    /// Input for the terminal of a pane.
    #[serde(rename = "terminal.input")]
    Pane { pane: PaneId, input: PaneInput },
    /// Writes a prompt to the agent in a pane and sends it off, as that
    /// agent takes one. An agent at work takes it after its turn.
    #[serde(rename = "agent.prompt")]
    Prompt {
        pane: PaneId,
        text: String,
        /// Files that come with it, such as photos, from a client that has
        /// them where floon cannot read them: floon keeps them, and the
        /// prompt names them where the agent reads them.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<Attachment>,
    },
    /// Answers the question the agent in a pane asks. Refused when the
    /// agent no longer asks `question`, a [`Question::id`](crate::Question).
    #[serde(rename = "agent.answer")]
    Answer {
        pane: PaneId,
        question: String,
        /// The options chosen, by their place in
        /// [`Question::options`](crate::Question): one, or more where
        /// [`Question::several`](crate::Question) may be.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        chosen: Vec<usize>,
        /// The answer the user wrote, where
        /// [`Question::own_answer`](crate::Question) may be given.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        own_answer: Option<String>,
    },
    /// Reads a file that came with a prompt, a
    /// [`PromptFile::id`](crate::PromptFile). Only from paired devices, and
    /// only while floon keeps it.
    #[serde(rename = "agent.read_attachment")]
    ReadAttachment { file: String },
    /// Scrolls the terminal of the agent in a pane so that one of the
    /// user's prompts is at its top, or as far up as it goes, and answers
    /// once it shows. Not found when the terminal has no such prompt (any
    /// more).
    #[serde(rename = "agent.show_prompt")]
    ShowPrompt { pane: PaneId, prompt: PromptSought },
    /// Ends what `agent.show_prompt` began in a pane while it takes long, as
    /// `seeking` on its screen says: the terminal goes to its end. Does
    /// nothing once the prompt shows.
    #[serde(rename = "agent.stop_seeking")]
    StopSeeking { pane: PaneId },
    /// Stops the turn of the agent in a pane, as the user would.
    #[serde(rename = "agent.interrupt")]
    Interrupt { pane: PaneId },
    /// The models the agent in a pane offers, with their efforts, and the
    /// one its session uses. The agent may take a few seconds to tell.
    #[serde(rename = "agent.models")]
    Models { pane: PaneId },
    /// Has the agent in a pane go on with `model` and `effort`, ones of
    /// `agent.models`, as the user would choose them there. Where the agent
    /// would read the whole conversation again for it, slower and with more
    /// tokens, it is refused with `needs_confirmation` until sent again
    /// with `confirmed`. Some agents keep the choice for their new sessions
    /// too.
    #[serde(rename = "agent.set_model")]
    SetModel {
        pane: PaneId,
        model: String,
        /// The effort; without it, the agent's own for the model.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
        /// The user knows that the conversation is read again.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        confirmed: bool,
    },
    /// Opens an invite to join `pane`, for
    /// [`INVITE_FOR`](crate::INVITE_FOR), or keeps the open one that long
    /// again. Its link comes with `sharing.changed`. Only a pane
    /// running an agent is shared; its share ends when its agent ends, and a guest reaches it only while one runs
    /// there (see `SharedSession::waiting_for_agent`).
    #[serde(rename = "sharing.invite")]
    Share { pane: PaneId },
    /// Closes an invite before it expires.
    #[serde(rename = "sharing.cancel_invite")]
    CancelInvite { invite: InviteId },
    /// The link of an invite, from the part of floon that made it: refused
    /// from other processes.
    #[serde(skip)]
    InviteLink { invite: InviteId, link: String },
    /// Someone opened an invite and asks to join, as the part of floon that
    /// took their connection says; it waits for the owner. Refused from
    /// other processes.
    #[serde(skip)]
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
    /// Answers what waits: lets them join, or write.
    #[serde(rename = "sharing.allow")]
    Allow { ask: AskId },
    /// Answers what waits with no.
    #[serde(rename = "sharing.deny")]
    Deny { ask: AskId },
    /// Lets a guest write to `pane`, instead of whoever did.
    #[serde(rename = "sharing.give_writing")]
    GiveWriting { pane: PaneId, person: PersonId },
    /// Lets no guest write to `pane`.
    #[serde(rename = "sharing.take_writing")]
    TakeWriting { pane: PaneId },
    /// Takes a guest out of `pane`.
    #[serde(rename = "sharing.remove_guest")]
    RemoveGuest { pane: PaneId, person: PersonId },
    /// Takes every guest out of `pane` and closes its invites.
    #[serde(rename = "sharing.stop")]
    StopSharing { pane: PaneId },
    /// Lets the guests of `pane` open its project's web app, or not.
    #[serde(rename = "sharing.share_web_app")]
    ShareWebApp { pane: PaneId, shared: bool },
    /// A guest asks the owner to let them write to `pane`.
    #[serde(rename = "sharing.ask_to_write")]
    AskToWrite { pane: PaneId },
    /// A guest stops writing to `pane`.
    #[serde(rename = "sharing.give_back_writing")]
    GiveBackWriting { pane: PaneId },
    /// A guest leaves `pane`.
    #[serde(rename = "sharing.leave")]
    Leave { pane: PaneId },
    /// Sets how the agent sessions of a project sync, unless one is set on
    /// its own (`sync.set`).
    #[serde(rename = "sync.set_project")]
    SetProjectSync { project: ProjectId, mode: SyncMode },
    /// Sets how the agent session in `pane` syncs after each turn; off,
    /// what was synced stays. Turned on, it syncs at once. From floon's own
    /// interface only, as are the other sync commands.
    #[serde(rename = "sync.set")]
    SetSync { pane: PaneId, mode: SyncMode },
    /// Syncs the agent session in `pane` now, and pushes it at once.
    #[serde(rename = "sync.now")]
    SyncNow { pane: PaneId },
    /// Lists the versions on the projects' remotes again, now.
    #[serde(rename = "sync.list")]
    ListSynced,
    /// Continues `version` of the project's sessions here: brings it up to
    /// date and opens it in a new tab.
    #[serde(rename = "sync.continue")]
    ContinueSynced { project: ProjectId, version: String },
    /// How the user is at the sender's window.
    #[serde(rename = "window.use")]
    WindowUse { change: WindowUse },
    /// Save the workspace and stop all terminals.
    #[serde(rename = "floon.stop")]
    Shutdown,
    // Requests about one thing, whose methods are named there.
    /// Changes only how the sender looks at the workspace.
    #[serde(untagged)]
    View(ViewCommand),
    /// Creates, renames or trashes a file or folder.
    #[serde(untagged)]
    File(FileOp),
    /// Asks git something, or to carry out a safe operation.
    #[serde(untagged)]
    Git(GitRequest),
    /// Asks about a project's databases, or saves one for it.
    #[serde(untagged)]
    Database(DatabaseRequest),
    /// Asks about files and folders on floon's disk.
    #[serde(untagged)]
    Disk(DiskRequest),
    /// Pairs a device, or changes the paired ones; what came of it shows in
    /// `device.changed`.
    #[serde(untagged)]
    Device(DeviceRequest),
    /// Joins a session of another floon, works in it, or pairs with that
    /// floon; what came of it shows in `visit.changed`.
    #[serde(untagged)]
    Visit(VisitRequest),
    /// Looks for a new version of floon; how that goes shows in
    /// `update.changed`.
    #[serde(untagged)]
    Update(UpdateRequest),
    /// Adds a plugin, allows it what it asks for, or changes one; what came
    /// of it shows in `plugin.changed`.
    #[serde(untagged)]
    Plugin(PluginRequest),
    /// For a plugin: shows something of its own, or asks the user.
    #[serde(untagged)]
    Ui(UiRequest),
    /// For a plugin: does something on the web as the user.
    #[serde(untagged)]
    Account(AccountRequest),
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
#[serde(tag = "method", content = "params")]
pub enum ViewCommand {
    /// Shows a project.
    #[serde(rename = "view.select_project")]
    SelectProject { project: ProjectId },
    /// Shows a tab.
    #[serde(rename = "view.select_tab")]
    SelectTab { tab: TabId },
    /// Shows a tab while the user looks through the tabs, without counting
    /// it as shown; `view.select_tab` chooses one.
    #[serde(rename = "view.preview_tab")]
    PreviewTab { tab: TabId },
    /// Gives a pane of the tab shown the focus.
    #[serde(rename = "view.focus_pane")]
    FocusPane { pane: PaneId },
    /// Focuses a pane and unfolds its project, to jump there from
    /// elsewhere.
    #[serde(rename = "view.reveal_pane")]
    RevealPane { pane: PaneId },
    /// Unfolds or folds a project in the sidebar.
    #[serde(rename = "view.set_project_expanded")]
    SetProjectExpanded { project: ProjectId, expanded: bool },
    /// Expands or collapses every project.
    #[serde(rename = "view.set_all_expanded")]
    SetAllExpanded { expanded: bool },
    /// Opens a panel in the sidebars, or moves it there, and shows it: among
    /// the tabs of its area, and its sidebar. Without a place it stays where
    /// it is, or comes below the others on the right.
    #[serde(rename = "view.open_panel")]
    OpenPanel { panel: Panel, place: Option<PanelPlace> },
    /// Closes a panel, and its area if it was the only one there.
    #[serde(rename = "view.close_panel")]
    ClosePanel { panel: Panel },
    /// Makes areas of the sidebars as high as these.
    #[serde(rename = "view.resize_panels")]
    ResizePanels { areas: Vec<AreaHeight> },
    /// Gives every project the panels that show now, where they are and as
    /// they are. From then on each project changes on its own again.
    #[serde(rename = "view.use_panels_everywhere")]
    UsePanelsEverywhere,
    /// Gives the other projects back the panels they had before that.
    #[serde(rename = "view.bring_back_panels")]
    BringBackPanels,
    /// Shows a sidebar or folds it, and makes it wider or narrower.
    #[serde(rename = "view.set_sidebar")]
    SetSidebar { side: SidebarSide, open: Option<bool>, width: Option<u16> },
    /// Remembers what the user opened or ran of a plugin, to offer it first.
    #[serde(rename = "view.use_plugin")]
    UsePlugin { used: PluginUse },
    /// Unfolds or folds a folder in the file browser.
    #[serde(rename = "view.set_folder_expanded")]
    SetFolderExpanded { folder: PathBuf, expanded: bool },
    /// Folds every folder of the file browser back to how it starts.
    #[serde(rename = "view.reset_folders")]
    ResetFolders,
    /// Hides the projects marked hideable, or shows them again. Hidden
    /// projects keep running; the agents waiting in them are not counted
    /// until they show.
    #[serde(rename = "view.set_hiding")]
    SetHiding { hiding: bool },
    /// Lists the git panel's changed files in their folders, or plainly.
    #[serde(rename = "view.group_changes_by_folder")]
    GroupChangesByFolder { by_folder: bool },
}

/// Folders, roots, panes, views or areas a request names at most: more than any screen
/// shows, few enough that no request ties up the engine.
pub const MOST_NAMED: usize = 256;

impl Command {
    /// Refuses one that names more folders, roots, panes, views or areas than
    /// [`MOST_NAMED`].
    pub fn check_named(&self) -> Result<(), Failure> {
        let named = match self {
            Self::WatchFolders { folders } => folders.len(),
            Self::FindFiles { roots, .. } => roots.len(),
            Self::WatchConversations { panes } | Self::WatchScreens { panes } => panes.len(),
            Self::WatchPlugins { views } => views.len(),
            Self::View(ViewCommand::ResizePanels { areas }) => areas.len(),
            _ => 0,
        };
        if named > MOST_NAMED {
            let why = format!("At most {MOST_NAMED} at once");
            return Err(Failure::new(ErrorCode::NotAllowed, why));
        }
        Ok(())
    }

    /// Whether another pane may have the focus once floon took it: what
    /// the user types next is for that one.
    #[must_use]
    pub fn moves_focus(&self) -> bool {
        match self {
            Self::CreateProject { .. }
            | Self::RemoveProject { .. }
            | Self::CreateTab { .. }
            | Self::OpenSheet { .. }
            | Self::OpenPage { .. }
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

    /// The files and folders it names that are in a project as a rule: all
    /// but a project's own folder, repositories, and what `disk` is asked,
    /// which is about the whole computer.
    #[must_use]
    pub fn paths(&self) -> Vec<PathBuf> {
        match self {
            Self::WatchFolders { folders } => folders.clone(),
            Self::FindFiles { roots, .. } => roots.clone(),
            Self::File(
                FileOp::CreateFile { path }
                | FileOp::CreateFolder { path }
                | FileOp::Trash { path },
            ) => vec![path.clone()],
            Self::File(FileOp::Rename { from, to }) => vec![from.clone(), to.clone()],
            Self::Git(GitRequest::Commit { files, .. }) => files.clone(),
            Self::Git(GitRequest::Diff {
                source: crate::DiffSource::WorkTree { repository, path },
            }) => {
                vec![repository.join(path)]
            }
            _ => Vec::new(),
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
            | Self::OpenSheet { project, .. }
            | Self::OpenPage { project, .. } => Some(Target::Project(*project)),
            Self::CloseTab { tab } | Self::MoveTab { tab, .. } | Self::ResizeSplit { tab, .. } => {
                Some(Target::Tab(*tab))
            }
            Self::SplitPane { pane, .. }
            | Self::ClosePane { pane }
            | Self::Pane { pane, .. }
            | Self::Prompt { pane, .. }
            | Self::Answer { pane, .. }
            | Self::Interrupt { pane }
            | Self::Models { pane }
            | Self::SetModel { pane, .. }
            | Self::ShowPrompt { pane, .. }
            | Self::StopSeeking { pane }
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
            | Self::Subscribe { .. }
            | Self::WatchScreens { .. }
            | Self::SetNotifications { .. }
            | Self::ReadEarlier { .. }
            | Self::ReadImage { .. }
            | Self::ReadWork { .. }
            | Self::PriceTokens { .. }
            | Self::File(_)
            | Self::FindFiles { .. }
            | Self::ReadAttachment { .. }
            | Self::Git(_)
            | Self::Database(_)
            | Self::Disk(_)
            | Self::Update(_)
            | Self::Plugin(_)
            | Self::WatchPlugins { .. }
            | Self::Ui(_)
            | Self::Account(_)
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
    /// Goes to `target`, wherever it is.
    #[must_use]
    pub fn to(target: Target) -> Self {
        match target {
            Target::Project(project) => Self::SelectProject { project },
            Target::Tab(tab) => Self::SelectTab { tab },
            Target::Pane(pane) => Self::RevealPane { pane },
        }
    }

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
            | Self::OpenPanel { .. }
            | Self::ClosePanel { .. }
            | Self::ResizePanels { .. }
            | Self::UsePanelsEverywhere
            | Self::BringBackPanels
            | Self::SetSidebar { .. }
            | Self::UsePlugin { .. }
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

/// One of the user's prompts in the terminal of an agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PromptSought {
    /// The one before the prompt shown last; the last one there is, when
    /// the user did something else in the terminal since.
    Previous,
    /// The one after it; after the last, the end of the terminal.
    Next,
    /// The one that says `text`. Only its first few lines are compared, by
    /// their letters and digits: agents show long prompts cut.
    Said {
        text: String,
        /// How many later prompts say the same: the last one is meant when
        /// it is 0.
        #[serde(default)]
        later: u32,
        /// A heading in the answer to it, to go on to that.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        heading: Option<String>,
    },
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
        assert_eq!(json, r#"{"method":"floon.stop"}"#);
        let expand = Command::from(ViewCommand::SetAllExpanded { expanded: true });
        let json = serde_json::to_string(&expand).unwrap();
        assert_eq!(json, r#"{"method":"view.set_all_expanded","params":{"expanded":true}}"#);
        assert_eq!(serde_json::from_str::<Command>(&json).unwrap(), expand);
    }
}
