//! The contract between user interfaces and the engine.
//!
//! Every user action becomes a [`Command`]; the engine gives each one
//! [`Answer`], and tells what changes in [`Event`]s. Between processes they
//! travel as JSON-RPC 2.0 ([`wire`]).
//!
//! A [`Snapshot`] of what the engine published answers the questions every
//! user interface asks, so that they all show the same.

mod account;
mod activity;
mod agent;
mod answer;
mod branches;
mod changes;
mod command;
mod conversation;
mod database;
mod devices;
mod disk;
pub mod edits;
mod event;
mod file_op;
mod files;
mod git;
mod grant;
mod methods;
mod overview;
mod plugin_ui;
mod plugins;
pub mod reference;
mod results;
mod rights;
mod screen_update;
mod screenshot;
mod search;
mod sharing;
pub mod shell;
mod snapshot;
mod syncing;
mod topic;
mod updates;
mod visits;
pub mod wire;
mod work;

pub use account::{AccountFetch, AccountRequest, Fetched};
pub use activity::{Activity, AgentActivity, AgentState, PaneActivity, Question, QuestionPart};
pub use agent::{
    AgentKind, AgentModels, AgentSession, AgentSessions, EffortChoice, Launch, ModelChoice,
    ModelInUse,
};
pub use answer::{
    Answer, Earlier, ErrorCode, Failure, FileData, ImageData, Invited, Opened, Subscribed,
};
pub use branches::{
    Branch, BranchPlace, Branches, DeletePlan, Direction, History, SwitchPlan, branch_name_problem,
};
pub use changes::{
    ChangeGroup, ChangeList, ChangeRow, ChangeRowKind, Check, Folds, Inclusion, RowKey,
    change_place,
};
pub use command::{
    Attachment, Command, MOST_NAMED, PaneInput, PromptSought, RequestId, ViewCommand,
};
pub use conversation::{
    Content, Conversation, ConversationUpdate, Entry, FileChange, Note, PromptFile, ToolState,
};
pub use database::{
    Access, CELL_CHARS, Cell, ColumnChange, ColumnInfo, ConnectionSettings, ConnectionSource,
    DatabaseConnection, DatabaseKind, DatabaseReply, DatabaseRequest, ForeignKey, KeyValues, Order,
    Page, RowChange, RowsQuery, SshAuth, SshSettings, Statement, StatementResult, TableDetails,
    TableInfo, TableKind, VALUE_CHARS, Value, ValueOf,
};
pub use devices::{
    DeviceId, DeviceRequest, Devices, PairedDevice, PairingAsk, PairingInvite, RelayState,
    WindowUse,
};
pub use disk::{DiskReply, DiskRequest, FoundFolder, FoundFolders};
pub use event::{Attention, Event};
pub use file_op::{FileOp, NameError, entry_path};
pub use files::{
    Changes, EntryKind, FileStatus, Folder, FolderEntry, GitStatus, Listings, RowKind, Tree,
    TreeRow, natural_order,
};
pub use git::{
    CommitInfo, Described, DiffLine, DiffSource, FileDiff, GitAction, GitReply, GitRequest, Hunk,
    LineKind, Operation, PushPlan, Refusal, Remote, Unpublished, UpdatePlan, Upstream, count,
};
pub use grant::Grant;
pub use methods::{Method, method};
pub use model::{PluginId, PluginPage, PluginView, SyncMode};
pub use overview::{Overview, Summary};
pub use plugin_ui::{
    PluginAction, PluginAmount, PluginAnswered, PluginAsks, PluginBlock, PluginCells, PluginChoice,
    PluginColumn, PluginContent, PluginEditor, PluginField, PluginFigure, PluginIcon, PluginKey,
    PluginKeyChoice, PluginMark, PluginMarkAt, PluginPoint, PluginQuestion, PluginRow,
    PluginSearch, PluginTone, PluginViewIn, ShownView, UiRequest,
};
pub use plugins::{
    ListedPlugin, Plugin, PluginAbout, PluginAccess, PluginAdded, PluginCall, PluginCategory,
    PluginCommand, PluginFound, PluginLog, PluginMenu, PluginPlace, PluginRan, PluginRepository,
    PluginRequest, PluginSetting, PluginSettingKind, PluginSource, PluginState, PluginTarget,
    PluginText, PluginValue, PluginViewInfo, Plugins, PluginsFound,
};
pub use results::NotAllowedData;
pub use rights::{Permit, Right, Rights};
pub use screen_update::{Line, Run, ScreenUpdate};
pub use screenshot::{MAX_SCREENSHOTS, Screenshot};
pub use search::{FileMatch, Found};
pub use sharing::{
    Ask, AskId, AskKind, INVITE_FOR, Invite, InviteId, MOST_INVITES, Presence, SharedGuest,
    SharedSession, SharedWebApp, Unshare,
};
pub use snapshot::{Snapshot, Status};
pub use syncing::{Newer, SessionSync, SyncProgress, SyncState, SyncedVersion};
pub use topic::{Topic, Topics};
pub use updates::{Managed, UpdateProgress, UpdateRequest, Updates};
pub use visits::{
    FloonId, Joining, Notice, Pairing, VisitRequest, VisitedFloon, Visits, WebAppHere,
};
pub use work::{SessionWork, TokenCosts, WorkBegun, WorkCommit, WorkStretch, WorkTokens};
