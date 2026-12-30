//! The methods of the protocol: what each gives, and what can go wrong
//! with it. Clients read their answers by it, and the reference is made of
//! it.

use schemars::{JsonSchema, Schema, SchemaGenerator};

use crate::{
    AgentModels, Answer, Branches, Described, Earlier, ErrorCode, Fetched, FileData, FileDiff,
    Found, History, ImageData, Invited, Opened, PluginAdded, PluginAnswered, PluginLog, PluginRan,
    PluginsFound, SessionWork, Subscribed, TokenCosts,
    database::{
        DatabaseColumns, DatabaseConnections, DatabaseConsole, DatabaseCount, DatabaseEdited,
        DatabaseEdits, DatabaseRan, DatabaseRows, DatabaseSaved, DatabaseSettings,
        DatabaseTableDetails, DatabaseTables, DatabaseTested, DatabaseTransaction, DatabaseValue,
    },
    disk::{CheckedFolder, FoundFolders, InspectedFile, Picture},
    results::{CommitFiles, DeleteCheck, Done, GitDone, PushCheck, SwitchCheck, UpdateCheck},
};

/// A method a client calls.
#[derive(Debug, Clone, Copy)]
pub struct Method {
    /// Its name, e.g. `project.create`.
    pub name: &'static str,
    /// The schema of its result.
    pub result: fn(&mut SchemaGenerator) -> Schema,
    /// Reads its result.
    pub(crate) read: fn(&str) -> serde_json::Result<Answer>,
    /// What can go wrong with it, beside what can with every method: the
    /// request is not understood, or not allowed.
    pub errors: &'static [ErrorCode],
}

fn schema<T: JsonSchema>(generator: &mut SchemaGenerator) -> Schema {
    generator.subschema_for::<T>()
}

/// The methods that give one result: how it is read, and their names, each
/// with what can go wrong.
macro_rules! methods {
    ($($result:ident => $answer:expr; $($name:literal $([$($code:ident),*])?,)*)*) => {
        const METHODS: &[Method] = &[$($(Method {
            name: $name,
            result: schema::<$result>,
            read: |json| serde_json::from_str::<$result>(json).map($answer),
            errors: &[$($(ErrorCode::$code),*)?],
        },)*)*];
    };
}

/// Read with what was asked ([`Asked`](crate::results::Asked)).
fn of_git<T>(_: T) -> Answer {
    Answer::Done
}

fn of_database<T: Into<crate::DatabaseReply>>(result: T) -> Answer {
    Answer::Database(result.into())
}

fn of_disk<T: Into<crate::DiskReply>>(result: T) -> Answer {
    Answer::Disk(result.into())
}

methods! {
    Subscribed => Answer::Subscribed;
    "events.subscribe",

    Opened => Answer::Opened;
    "project.create" [NotAFolder, CannotStart],
    "tab.create" [NotFound, CannotStart],
    "pane.split" [NotFound, CannotStart],
    "database.open_sheet" [NotFound],
    "plugin.open_tab" [NotFound],
    "sync.continue" [NotFound, CannotStart],

    Done => |_| Answer::Done;
    "workspace.rename" [NotFound],
    "project.remove" [NotFound],
    "project.move" [NotFound],
    "project.set_color" [NotFound],
    "project.set_hideable" [NotFound],
    "project.set_preview" [NotFound],
    "project.set_root" [NotFound, NotAFolder],
    "project.allow_preview_origin" [NotFound],
    "tab.close" [NotFound],
    "tab.move" [NotFound],
    "tab.resize_split" [NotFound],
    "pane.close" [NotFound],
    "view.select_project" [NotFound],
    "view.select_tab" [NotFound],
    "view.preview_tab" [NotFound],
    "view.focus_pane" [NotFound],
    "view.reveal_pane" [NotFound],
    "view.set_project_expanded" [NotFound],
    "view.set_all_expanded",
    "view.set_folder_expanded" [NotFound],
    "view.reset_folders",
    "view.group_changes_by_folder",
    "view.set_hiding",
    "view.open_panel",
    "view.close_panel",
    "view.resize_panels",
    "view.use_panels_everywhere",
    "view.bring_back_panels",
    "view.set_sidebar",
    "view.use_plugin",
    "terminal.input" [NotFound],
    "terminal.watch",
    "agent.prompt" [NoAgent, CannotChangeFile],
    "agent.answer" [NoAgent, QuestionGone, NotFound],
    "agent.interrupt" [NoAgent],
    "agent.set_model" [NoAgent, NotFound, NeedsConfirmation, CannotStart],
    "agent.show_prompt" [NotFound, NoAgent],
    "agent.stop_seeking" [NoAgent],
    "agent.watch",
    "notifications.set",
    "files.watch",
    "files.create_file" [CannotChangeFile],
    "files.create_folder" [CannotChangeFile],
    "files.rename" [CannotChangeFile],
    "files.trash" [CannotChangeFile],
    "screenshot.dismiss",
    "screenshot.clear",
    "sharing.cancel_invite",
    "sharing.allow" [NotFound],
    "sharing.deny" [NotFound],
    "sharing.give_writing" [NotFound],
    "sharing.take_writing" [NotFound],
    "sharing.remove_guest" [NotFound],
    "sharing.stop" [NotFound],
    "sharing.share_web_app" [NotFound],
    "sharing.ask_to_write",
    "sharing.give_back_writing" [NotFound],
    "sharing.leave" [NotFound],
    "sync.set_project" [NotFound],
    "sync.set" [NoAgent],
    "sync.now" [NoAgent],
    "sync.list",
    "device.pair",
    "device.stop_pairing",
    "device.answer",
    "device.remove",
    "device.pause",
    "visit.join",
    "visit.cancel_join",
    "visit.pair",
    "visit.close_pairing",
    "visit.send",
    "visit.watch_screens",
    "update.check",
    "plugin.allow" [NotFound, PluginRefused],
    "plugin.enable" [NotFound],
    "plugin.restart" [NotFound],
    "plugin.update" [NotFound, PluginRefused],
    "plugin.look_for_updates" [PluginRefused],
    "plugin.remove" [NotFound],
    "plugin.set" [NotFound, PluginRefused],
    "plugin.watch_views",
    "plugin.answer" [NotFound, PluginRefused],
    "plugin.tell_agents" [PluginRefused],
    "ui.show" [NotFound, PluginRefused],
    "ui.set_marks" [PluginRefused],
    "ui.notify",
    "window.use",
    "floon.stop",

    Found => |found| Answer::Found(found.into());
    "files.find" [Cancelled],

    Earlier => Answer::Earlier;
    "agent.read_earlier" [NotFound],

    ImageData => Answer::Image;
    "agent.read_image" [NotFound],

    SessionWork => |work| Answer::Work(work.into());
    "agent.read_work" [NotFound],

    TokenCosts => Answer::Costs;
    "agent.price_tokens",

    AgentModels => Answer::Models;
    "agent.models" [NoAgent, CannotStart],

    FileData => Answer::File;
    "agent.read_attachment" [NotFound],

    Invited => Answer::Invited;
    "sharing.invite" [NotFound, NoAgent],

    PluginAdded => Answer::PluginAdded;
    "plugin.add" [NotAFolder, PluginRefused],

    PluginsFound => Answer::PluginsFound;
    "plugin.search" [PluginRefused],

    PluginLog => Answer::PluginLog;
    "plugin.read_log" [NotFound],

    PluginRan => Answer::PluginRan;
    "plugin.run" [NotFound, PluginRefused, PluginFailed],
    "plugin.act" [NotFound, PluginRefused, PluginFailed],

    PluginAnswered => Answer::PluginAnswered;
    "ui.ask" [PluginRefused],

    Fetched => Answer::Fetched;
    "account.fetch" [PluginRefused, Unreachable, Declined],

    CheckedFolder => of_disk;
    "disk.check_folder" [NotAFolder],
    "disk.create_folder" [CannotChangeFile],
    FoundFolders => of_disk;
    "disk.find_folders",
    InspectedFile => of_disk;
    "disk.inspect_file",
    Picture => of_disk;
    "disk.read_screenshot" [CannotReadFile],

    UpdateCheck => of_git;
    "git.check_update" [GitRefused, GitFailed],
    PushCheck => of_git;
    "git.check_push" [GitRefused, GitFailed],
    SwitchCheck => of_git;
    "git.check_switch" [GitRefused, GitFailed],
    DeleteCheck => of_git;
    "git.check_delete_branch" [GitRefused, GitFailed],
    GitDone => of_git;
    "git.update" [GitRefused, GitFailed],
    "git.commit" [GitRefused, GitFailed],
    "git.push" [GitRefused, GitFailed],
    "git.switch" [GitRefused, GitFailed],
    "git.create_branch" [GitRefused, GitFailed],
    "git.delete_branch" [GitRefused, GitFailed],
    Branches => of_git;
    "git.branches" [GitFailed],
    History => of_git;
    "git.history" [GitFailed],
    "git.incoming" [GitFailed],
    "git.outgoing" [GitFailed],
    Described => of_git;
    "git.describe" [GitFailed],
    FileDiff => of_git;
    "git.diff" [GitFailed],
    CommitFiles => of_git;
    "git.commit_files" [GitFailed],

    DatabaseConnections => of_database;
    "database.connections" [DatabaseFailed],
    DatabaseTables => of_database;
    "database.tables" [DatabaseFailed, UnknownHost],
    DatabaseColumns => of_database;
    "database.columns" [DatabaseFailed, UnknownHost],
    DatabaseTableDetails => of_database;
    "database.table_details" [DatabaseFailed, UnknownHost],
    DatabaseRows => of_database;
    "database.rows" [DatabaseFailed, UnknownHost],
    DatabaseCount => of_database;
    "database.count" [DatabaseFailed, UnknownHost],
    "database.count_run" [DatabaseFailed, UnknownHost, TransactionOver],
    DatabaseTested => of_database;
    "database.test_connection" [DatabaseFailed, UnknownHost],
    DatabaseSaved => of_database;
    "database.save_connection" [DatabaseFailed],
    DatabaseSettings => of_database;
    "database.connection_settings" [DatabaseFailed],
    DatabaseRan => of_database;
    "database.run" [DatabaseFailed, UnknownHost, NeedsConfirmation, TransactionOver],
    DatabaseValue => of_database;
    "database.value" [DatabaseFailed, UnknownHost, TransactionOver],
    DatabaseConsole => of_database;
    "database.console" [DatabaseFailed],
    DatabaseTransaction => of_database;
    "database.begin" [DatabaseFailed, UnknownHost],
    DatabaseEdited => of_database;
    "database.change_rows" [DatabaseFailed, UnknownHost, NeedsConfirmation, ChangeFailed],
    "database.submit_edits" [DatabaseFailed, UnknownHost, NeedsConfirmation, ChangeFailed],
    DatabaseEdits => of_database;
    "database.hold_edit" [DatabaseFailed],
    Done => |_| Answer::Database(crate::DatabaseReply::Removed);
    "database.remove_connection" [DatabaseFailed],
    Done => |_| Answer::Database(crate::DatabaseReply::Done);
    "database.release" [DatabaseFailed],
    "database.save_console" [DatabaseFailed],
    "database.trust_host" [DatabaseFailed],
    "database.set_writable" [DatabaseFailed],
    "database.commit" [DatabaseFailed, TransactionOver],
    "database.rollback" [DatabaseFailed, TransactionOver],
}

/// The method called `name`, if there is one.
#[must_use]
pub fn method(name: &str) -> Option<&'static Method> {
    METHODS.iter().find(|method| method.name == name)
}

impl Method {
    /// All of them.
    pub const ALL: &'static [Self] = METHODS;
}
