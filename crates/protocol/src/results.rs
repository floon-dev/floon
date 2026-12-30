//! How answers travel: what a request was for as the `result` of a
//! response, why it was not done as its `error`. A result says nothing the
//! client does not know from what it asked; [`Asked`] keeps that, to read
//! the result by.

use std::path::PathBuf;

use serde::{
    Deserialize, Serialize, Serializer,
    ser::{Error as _, SerializeMap},
};

use crate::{
    Answer, Branches, Command, DatabaseReply, DeletePlan, Described, ErrorCode, Failure, FileDiff,
    FileStatus, GitReply, GitRequest, History, PushPlan, Refusal, Right, SwitchPlan, UpdatePlan,
    edits::RowId,
};

/// Defines a reply, and for each of its forms that is a result a type to
/// travel as; then the forms that travel otherwise.
macro_rules! replies {
    (
        $(#[$about:meta])*
        pub enum $reply:ident {
            $(
                $(#[$doc:meta])*
                $form:ident as $name:ident {
                    $($(#[$of:meta])* $field:ident: $type:ty,)*
                },
            )*
        } or { $($others:tt)* }
    ) => {
        $(#[$about])*
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub enum $reply {
            $($(#[$doc])* $form { $($(#[$of])* $field: $type,)* },)*
            $($others)*
        }

        $(
            $(#[$doc])*
            #[derive(
                Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize,
                schemars::JsonSchema,
            )]
            pub struct $name { $($(#[$of])* pub $field: $type,)* }

            impl From<$name> for $reply {
                fn from($name { $($field),* }: $name) -> Self {
                    Self::$form { $($field),* }
                }
            }
        )*

        impl $reply {
            /// Writes the result it is; none for its other forms.
            #[allow(unreachable_patterns, reason = "not every reply has other forms")]
            pub(crate) fn result<S: serde::Serializer>(
                &self,
                serializer: S,
            ) -> Option<Result<S::Ok, S::Error>> {
                use serde::ser::SerializeStruct as _;
                Some(match self {
                    $(Self::$form { $($field),* } => (|| {
                        let fields = [$(stringify!($field)),*].len();
                        let mut result = serializer.serialize_struct(stringify!($name), fields)?;
                        $(result.serialize_field(stringify!($field), $field)?;)*
                        result.end()
                    })(),)*
                    _ => return None,
                })
            }
        }
    };
}
pub(crate) use replies;

/// The result of a request there is nothing to say of: an empty object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Done {}

/// What bringing in the commits that came in does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct UpdateCheck {
    /// To carry out with `git.update`; none when the branch is up to date.
    pub plan: Option<UpdatePlan>,
}

/// What pushing sends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PushCheck {
    /// To carry out with `git.push`.
    pub plan: PushPlan,
}

/// What switching to a branch does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SwitchCheck {
    /// To carry out with `git.switch`.
    pub plan: SwitchPlan,
}

/// What deleting a branch does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct DeleteCheck {
    /// To carry out with `git.delete_branch`.
    pub plan: DeletePlan,
}

/// A git operation was carried out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct GitDone {
    /// Says what it did, e.g. "Pushed 2 commits to origin/main".
    pub summary: String,
}

/// The files commits changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct CommitFiles {
    pub files: Vec<ChangedFile>,
    /// The commit's whole message, for one commit alone.
    pub message: Option<String>,
}

/// A file a commit changed, and how.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ChangedFile {
    pub path: PathBuf,
    pub status: FileStatus,
}

/// More of [`ErrorCode::NotAllowed`].
#[derive(Debug, Clone, Copy, Serialize, Deserialize, schemars::JsonSchema)]
pub struct NotAllowedData {
    /// The right the client lacks, if it is that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right: Option<Right>,
}

/// More of [`ErrorCode::GitRefused`].
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct GitRefusedData {
    pub refusal: Refusal,
}

/// More of [`ErrorCode::UnknownHost`].
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct UnknownHostData {
    pub host: String,
    pub port: u16,
    /// The key, as `known_hosts` has keys: for `database.trust_host`.
    pub key: String,
    /// Its type and fingerprint, to show the user.
    pub fingerprint: String,
}

/// More of [`ErrorCode::ChangeFailed`].
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ChangeFailedData {
    /// The change that failed, by its index.
    pub change: usize,
    /// The statement that failed, as a person would write it.
    pub statement: String,
    /// The row it was of, where changes held were submitted.
    pub row: Option<RowId>,
}

impl Answer {
    /// Why it is an error, if it is one.
    #[must_use]
    pub fn failure(&self) -> Option<Failure> {
        let failed = |code, message: &String| Some(Failure::new(code, message.clone()));
        match self {
            Self::Failed(failure) => Some(failure.clone()),
            Self::Git(reply) => match reply {
                GitReply::UpdateChecked { result: Err(refusal), .. }
                | GitReply::PushChecked { result: Err(refusal), .. }
                | GitReply::SwitchChecked { result: Err(refusal), .. }
                | GitReply::DeleteChecked { result: Err(refusal), .. }
                | GitReply::Refused { refusal, .. } => {
                    let action = reply.finishes().map(|(_, action)| action);
                    let title = action.map(|action| refusal.title(action)).unwrap_or_default();
                    let detail = GitRefusedData { refusal: refusal.clone() };
                    Some(Failure::new(ErrorCode::GitRefused, title).with(&detail))
                }
                GitReply::Branches { result: Err(message), .. }
                | GitReply::History { result: Err(message), .. }
                | GitReply::Described { result: Err(message), .. }
                | GitReply::Diff { diff: Err(message), .. }
                | GitReply::CommitFiles { files: Err(message), .. }
                | GitReply::Failed { message, .. } => failed(ErrorCode::GitFailed, message),
                _ => None,
            },
            Self::Database(reply) => match reply {
                DatabaseReply::Failed { message } => failed(ErrorCode::DatabaseFailed, message),
                DatabaseReply::Confirm { message } => failed(ErrorCode::NeedsConfirmation, message),
                DatabaseReply::TransactionOver { message } => {
                    failed(ErrorCode::TransactionOver, message)
                }
                DatabaseReply::UnknownHost { host, port, key, fingerprint } => {
                    let message = format!("{host} is not known yet");
                    let detail = UnknownHostData {
                        host: host.clone(),
                        port: *port,
                        key: key.clone(),
                        fingerprint: fingerprint.clone(),
                    };
                    Some(Failure::new(ErrorCode::UnknownHost, message).with(&detail))
                }
                DatabaseReply::EditFailed { change, message, statement, row } => {
                    let detail = ChangeFailedData {
                        change: *change,
                        statement: statement.clone(),
                        row: row.clone(),
                    };
                    let failure = Failure::new(ErrorCode::ChangeFailed, message.clone());
                    Some(failure.with(&detail))
                }
                _ => None,
            },
            _ => None,
        }
    }
}

/// The result it is; an answer that is a failure has none.
impl Serialize for Answer {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let not_a_result = || S::Error::custom("a failure is no result");
        match self {
            Self::Done | Self::Asked(_) => serializer.serialize_map(Some(0))?.end(),
            Self::Opened(opened) => opened.serialize(serializer),
            Self::Subscribed(subscribed) => subscribed.serialize(serializer),
            Self::Found(found) => found.serialize(serializer),
            Self::Earlier(earlier) => earlier.serialize(serializer),
            Self::Image(image) => image.serialize(serializer),
            Self::Work(work) => work.serialize(serializer),
            Self::Costs(costs) => costs.serialize(serializer),
            Self::Models(models) => models.serialize(serializer),
            Self::File(file) => file.serialize(serializer),
            Self::Invited(invited) => invited.serialize(serializer),
            Self::PluginAdded(added) => added.serialize(serializer),
            Self::PluginsFound(found) => found.serialize(serializer),
            Self::PluginLog(log) => log.serialize(serializer),
            Self::PluginRan(ran) => ran.serialize(serializer),
            Self::PluginAnswered(answered) => answered.serialize(serializer),
            Self::Fetched(fetched) => fetched.serialize(serializer),
            Self::Disk(reply) => reply.result(serializer).unwrap_or_else(|| Err(not_a_result())),
            Self::Database(DatabaseReply::Done | DatabaseReply::Removed) => {
                serializer.serialize_map(Some(0))?.end()
            }
            Self::Database(reply) => {
                reply.result(serializer).unwrap_or_else(|| Err(not_a_result()))
            }
            Self::Git(reply) => match reply {
                GitReply::UpdateChecked { result: Ok(plan), .. } => plan_in(plan, serializer),
                GitReply::PushChecked { result: Ok(plan), .. } => plan_in(plan, serializer),
                GitReply::SwitchChecked { result: Ok(plan), .. } => plan_in(plan, serializer),
                GitReply::DeleteChecked { result: Ok(plan), .. } => plan_in(plan, serializer),
                GitReply::Branches { result: Ok(branches), .. } => branches.serialize(serializer),
                GitReply::History { result: Ok(history), .. } => history.serialize(serializer),
                GitReply::Described { result: Ok(described), .. } => {
                    described.serialize(serializer)
                }
                GitReply::Diff { diff: Ok(diff), .. } => diff.serialize(serializer),
                GitReply::Done { summary, .. } => {
                    GitDone { summary: summary.clone() }.serialize(serializer)
                }
                GitReply::CommitFiles { files: Ok(files), message, .. } => {
                    let changed = |(path, status): &(PathBuf, FileStatus)| ChangedFile {
                        path: path.clone(),
                        status: *status,
                    };
                    let files = files.iter().map(changed).collect();
                    CommitFiles { files, message: message.clone() }.serialize(serializer)
                }
                _ => Err(not_a_result()),
            },
            Self::Failed(_) => Err(not_a_result()),
        }
    }
}

/// `{"plan": …}`: what a check found, to carry out as it is.
fn plan_in<S: Serializer>(plan: &impl Serialize, serializer: S) -> Result<S::Ok, S::Error> {
    let mut result = serializer.serialize_map(Some(1))?;
    result.serialize_entry("plan", plan)?;
    result.end()
}

/// What a client asked, to read the answer by.
#[derive(Debug, Clone)]
pub struct Asked {
    method: &'static str,
    /// Git's answers go with what was asked of it.
    git: Option<GitRequest>,
}

impl Asked {
    /// What is kept of `command`, sent by the name `method`.
    pub(crate) fn of(command: &Command, method: &'static str) -> Self {
        let git = if let Command::Git(request) = command { Some(request.clone()) } else { None };
        Self { method, git }
    }

    /// The answer that `result`, JSON, is.
    pub(crate) fn done(self, result: &str) -> serde_json::Result<Answer> {
        if let Some(request) = &self.git {
            return git_done(request, result).map(Answer::Git);
        }
        let method = crate::method(self.method).expect("sent by its name");
        (method.read)(result)
    }

    /// The answer that `failure` is.
    pub(crate) fn failed(self, failure: Failure) -> Answer {
        let Failure { code, message, detail } = &failure;
        let detail = serde_json::Value::Object(detail.clone());
        if let Some(request) = &self.git {
            let reply = match code {
                ErrorCode::GitFailed => git_failed(request, message.clone()),
                ErrorCode::GitRefused => serde_json::from_value::<GitRefusedData>(detail)
                    .ok()
                    .and_then(|data| git_refused(request, data.refusal)),
                _ => None,
            };
            return reply.map_or(Answer::Failed(failure), Answer::Git);
        }
        let message = message.clone();
        let reply = match code {
            ErrorCode::DatabaseFailed => Some(DatabaseReply::Failed { message }),
            ErrorCode::NeedsConfirmation => Some(DatabaseReply::Confirm { message }),
            ErrorCode::TransactionOver => Some(DatabaseReply::TransactionOver { message }),
            ErrorCode::UnknownHost => serde_json::from_value(detail).ok().map(
                |UnknownHostData { host, port, key, fingerprint }| DatabaseReply::UnknownHost {
                    host,
                    port,
                    key,
                    fingerprint,
                },
            ),
            ErrorCode::ChangeFailed => serde_json::from_value(detail).ok().map(
                |ChangeFailedData { change, statement, row }| DatabaseReply::EditFailed {
                    change,
                    message,
                    statement,
                    row,
                },
            ),
            _ => None,
        };
        reply.map_or(Answer::Failed(failure), Answer::Database)
    }
}

/// What git did or found, `result`, asked for `request`.
fn git_done(request: &GitRequest, result: &str) -> serde_json::Result<GitReply> {
    use serde_json::from_str as read;
    let repository = request.repository().to_owned();
    Ok(match request {
        GitRequest::CheckUpdate { .. } => {
            GitReply::UpdateChecked { repository, result: Ok(read::<UpdateCheck>(result)?.plan) }
        }
        GitRequest::CheckPush { .. } => {
            GitReply::PushChecked { repository, result: Ok(read::<PushCheck>(result)?.plan) }
        }
        GitRequest::CheckSwitch { .. } => {
            GitReply::SwitchChecked { repository, result: Ok(read::<SwitchCheck>(result)?.plan) }
        }
        GitRequest::CheckDelete { .. } => {
            GitReply::DeleteChecked { repository, result: Ok(read::<DeleteCheck>(result)?.plan) }
        }
        GitRequest::Branches { fetch, .. } => {
            let result = Ok(read::<Branches>(result)?);
            GitReply::Branches { repository, fetched: *fetch, result }
        }
        GitRequest::History { .. } | GitRequest::Incoming { .. } | GitRequest::Outgoing { .. } => {
            GitReply::History { repository, result: Ok(read::<History>(result)?) }
        }
        GitRequest::Describe { .. } => {
            GitReply::Described { repository, result: Ok(read::<Described>(result)?) }
        }
        GitRequest::Diff { source } => {
            GitReply::Diff { source: source.clone(), diff: Ok(read::<FileDiff>(result)?) }
        }
        GitRequest::CommitFiles { commit, since, .. } => {
            let CommitFiles { files, message } = read(result)?;
            let files = files.into_iter().map(|file| (file.path, file.status)).collect();
            let (commit, since) = (commit.clone(), since.clone());
            GitReply::CommitFiles { repository, commit, since, files: Ok(files), message }
        }
        GitRequest::Update { .. }
        | GitRequest::Commit { .. }
        | GitRequest::Push { .. }
        | GitRequest::Switch { .. }
        | GitRequest::CreateBranch { .. }
        | GitRequest::Delete { .. } => {
            let action = request.action().expect("operations have an action");
            GitReply::Done { repository, action, summary: read::<GitDone>(result)?.summary }
        }
    })
}

fn git_failed(request: &GitRequest, message: String) -> Option<GitReply> {
    let repository = request.repository().to_owned();
    if let Some(action) = request.action() {
        return Some(GitReply::Failed { repository, action, message });
    }
    Some(match request {
        GitRequest::Branches { fetch, .. } => {
            GitReply::Branches { repository, fetched: *fetch, result: Err(message) }
        }
        GitRequest::Describe { .. } => GitReply::Described { repository, result: Err(message) },
        GitRequest::Diff { source } => {
            GitReply::Diff { source: source.clone(), diff: Err(message) }
        }
        GitRequest::CommitFiles { commit, since, .. } => GitReply::CommitFiles {
            repository,
            commit: commit.clone(),
            since: since.clone(),
            files: Err(message),
            message: None,
        },
        GitRequest::History { .. } | GitRequest::Incoming { .. } | GitRequest::Outgoing { .. } => {
            GitReply::History { repository, result: Err(message) }
        }
        _ => return None,
    })
}

fn git_refused(request: &GitRequest, refusal: Refusal) -> Option<GitReply> {
    let repository = request.repository().to_owned();
    Some(match request {
        GitRequest::CheckUpdate { .. } => {
            GitReply::UpdateChecked { repository, result: Err(refusal) }
        }
        GitRequest::CheckPush { .. } => GitReply::PushChecked { repository, result: Err(refusal) },
        GitRequest::CheckSwitch { .. } => {
            GitReply::SwitchChecked { repository, result: Err(refusal) }
        }
        GitRequest::CheckDelete { .. } => {
            GitReply::DeleteChecked { repository, result: Err(refusal) }
        }
        request => GitReply::Refused { repository, action: request.action()?, refusal },
    })
}
