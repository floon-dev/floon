//! The protocol as it travels between floon and a client in another
//! process: [JSON-RPC 2.0](https://www.jsonrpc.org/specification), one
//! message per line of UTF-8, or per message of what carries them.
//!
//! The client calls first, `initialize` ([`Initialize`]), and may go on at
//! once. Each request gets one response: once all it changed was told, in
//! the notifications the client subscribed to ([`Command::Subscribe`]).
//! What a client sends without an `id` is done and not answered.
//!
//! floon calls nothing of the client. Batches are not taken: requests need
//! not wait for each other anyway.

use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap},
};

use model::{Origin, PaneId, ProjectId};
use serde::{Deserialize, Serialize, Serializer, de::Error as _};
use serde_json::{Map, Value, value::RawValue};

use crate::{
    AccountRequest, Answer, Command, DatabaseRequest, DeviceRequest, DiskRequest, ErrorCode, Event,
    Failure, FileOp, GitRequest, PluginCall, PluginRequest, PluginValue, RequestId, Right,
    ScreenUpdate, ShownView, UiRequest, UpdateRequest, ViewCommand, VisitRequest, results::Asked,
};

/// The version of the protocol, raised with every change a client built
/// for the previous one would not understand: something removed or
/// renamed, a meaning changed.
pub const PROTOCOL_VERSION: u32 = 3;

/// Raised with every addition to the protocol that keeps its version: a
/// method, an event, an optional field, a value of an enum. Reset to 0
/// when the version is raised. A client learns it from [`Initialized`].
pub const PROTOCOL_REVISION: u32 = 10;

/// The method a client calls first.
pub const INITIALIZE: &str = "initialize";

/// Names a request, as the client chose.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
pub enum Id {
    Number(i64),
    Text(String),
}

impl From<RequestId> for Id {
    fn from(request: RequestId) -> Self {
        Self::Number(request.0.cast_signed())
    }
}

/// A program, and its version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Program {
    /// E.g. `floon-mobile`.
    pub name: String,
    pub version: String,
}

/// Who connects: the parameters of `initialize`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Initialize {
    /// The version of the protocol the client speaks.
    pub protocol: u32,
    pub client: Program,
    /// The client is the window that shows the workspace on this computer:
    /// its view is saved, and it is told the screens its view shows without
    /// asking, those of a tab it chose before the event that shows it.
    /// There is one at a time.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub window: bool,
}

/// To whom: the result of `initialize`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Initialized {
    /// The version of the protocol both speak.
    pub protocol: u32,
    /// Raised with every addition to that version.
    pub revision: u32,
    /// floon, and its version.
    pub server: Program,
    /// What the client may do and be told of.
    pub rights: Vec<Right>,
    /// The files `agent.prompt` takes; none where it takes none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachments: Option<AttachmentLimits>,
}

/// The files a connection takes with a prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AttachmentLimits {
    /// The most files one prompt brings.
    pub files: u32,
    /// The largest file, in bytes, decoded.
    pub bytes: u32,
    /// The most all of one prompt's files take together, in bytes,
    /// decoded: what still fits in one message once encoded.
    pub total: u32,
}

/// Where a device's push service reaches it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PushAddress {
    pub service: PushService,
    /// The device's token at that service.
    pub token: String,
}

/// A push service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PushService {
    /// Firebase Cloud Messaging, Android's.
    Fcm,
}

/// What floon tells a client without being asked just now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "method", content = "params")]
pub enum Notification {
    /// The screen of a pane watched (`terminal.watch`): all of it first,
    /// then what changed. For devices a few times a second at most.
    #[serde(rename = "terminal.screen")]
    Screen { pane: PaneId, update: ScreenUpdate },
    /// The screen of a session of another floon the user joined, while an
    /// interface watches it; none once it is no longer watched.
    #[serde(rename = "visit.screen")]
    VisitedScreen {
        pane: PaneId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        update: Option<ScreenUpdate>,
    },
    /// A page of the project's web app, opened on this device, reached
    /// for a server on floon's computer that the project does not allow: a
    /// Vite dev server or a WebSocket server not named in its settings.
    /// Told once per origin and connection, again if it was allowed and
    /// is taken back; not for servers that control the computer or hold
    /// its data, such as Docker or a database, which are allowed in floon
    /// only.
    #[serde(rename = "project.preview_refused")]
    PreviewRefused {
        project: ProjectId,
        #[schemars(with = "String")]
        origin: Origin,
    },
    /// For a plugin: what its settings are, by id; those with neither a
    /// value nor a default are left out. Told once it is connected, and
    /// whenever the user changes one.
    #[serde(rename = "plugin.settings")]
    PluginSettings { settings: BTreeMap<String, PluginValue> },
    /// For a plugin: which of its views show now, in any interface; it
    /// says with `ui.show` what they show. Told whenever that changes, and
    /// once it is connected if any does.
    #[serde(rename = "ui.shown")]
    UiShown { views: Vec<ShownView> },
    #[serde(untagged)]
    Event(Event),
}

impl Notification {
    /// Reads the one named `method` from its whole message: named, so that
    /// it is read once and an error says what is wrong with it.
    fn read(method: &str, message: &str) -> serde_json::Result<Self> {
        match method {
            "terminal.screen"
            | "visit.screen"
            | "project.preview_refused"
            | "plugin.settings"
            | "ui.shown" => serde_json::from_str(message),
            _ => serde_json::from_str(message).map(Self::Event),
        }
    }
}

/// `"jsonrpc": "2.0"`.
const JSONRPC: &str = "2.0";

/// An error as it travels.
#[derive(Debug, Serialize, Deserialize)]
struct RpcError<'a> {
    code: i32,
    #[serde(borrow)]
    message: Cow<'a, str>,
    data: Option<ErrorData>,
}

/// More of an error.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ErrorData {
    /// What kind of error it is, by name.
    pub kind: ErrorCode,
    #[serde(flatten)]
    pub detail: Map<String, Value>,
}

impl From<Failure> for RpcError<'static> {
    fn from(Failure { code, message, detail }: Failure) -> Self {
        let data = Some(ErrorData { kind: code, detail });
        Self { code: code.number(), message: message.into(), data }
    }
}

impl From<RpcError<'_>> for Failure {
    fn from(error: RpcError<'_>) -> Self {
        let RpcError { code, message, data } = error;
        let known = || ErrorCode::ALL.iter().copied().find(|known| known.number() == code);
        let (kind, detail) = match data {
            Some(ErrorData { kind, detail }) => (kind, detail),
            None => (known().unwrap_or(ErrorCode::Internal), Map::new()),
        };
        Self { code: kind, message: message.into_owned(), detail }
    }
}

/// More of [`ErrorCode::UnsupportedProtocol`].
#[derive(Debug, Clone, Copy, Serialize, Deserialize, schemars::JsonSchema)]
pub struct UnsupportedProtocolData {
    /// The version floon speaks: if it is lower than the client's, floon
    /// needs an update, else the client.
    pub protocol: u32,
}

/// A message from a client to floon.
#[derive(Debug, Clone, PartialEq)]
pub enum ClientMessage {
    Initialize {
        id: Id,
        who: Initialize,
    },
    Request {
        id: Option<Id>,
        command: Command,
    },
    /// What came of what floon asked ([`ServerMessage::Call`]).
    Answer {
        id: Id,
        outcome: Result<Value, String>,
    },
}

/// A message not understood, to be answered so.
#[derive(Debug, Clone, PartialEq)]
pub struct NotUnderstood {
    /// The request, where it could be told; a notification has none.
    pub id: Option<Id>,
    /// Whether it is answered: a notification never is.
    pub answered: bool,
    pub failure: Failure,
}

impl ClientMessage {
    /// Reads a message.
    pub fn read(message: &[u8]) -> Result<Self, NotUnderstood> {
        #[derive(Deserialize)]
        struct Envelope {
            jsonrpc: Option<Value>,
            #[serde(default, deserialize_with = "given")]
            id: Option<Value>,
            method: Option<String>,
            #[serde(default)]
            params: Value,
            #[serde(default, deserialize_with = "given")]
            result: Option<Value>,
            error: Option<Said>,
        }
        #[derive(Deserialize)]
        struct Said {
            message: String,
        }
        // An `id` of null is given, and none no one should send.
        fn given<'de, D: serde::Deserializer<'de>>(id: D) -> Result<Option<Value>, D::Error> {
            Value::deserialize(id).map(Some)
        }
        let not = |id, answered, code, message: String| NotUnderstood {
            id,
            answered,
            failure: Failure::new(code, message),
        };
        let envelope: Envelope = serde_json::from_slice(message).map_err(|err| {
            if err.is_data() {
                let why = "A request is one JSON object; batches are not taken".to_owned();
                not(None, true, ErrorCode::InvalidRequest, why)
            } else {
                not(None, true, ErrorCode::ParseError, err.to_string())
            }
        })?;
        let answered = envelope.id.is_some();
        let Ok(id) = envelope.id.map(serde_json::from_value::<Id>).transpose() else {
            let why = "An id is a string or a whole number".to_owned();
            return Err(not(None, true, ErrorCode::InvalidRequest, why));
        };
        let is_ours = envelope.jsonrpc == Some(JSONRPC.into());
        let outcome = match (envelope.result, envelope.error) {
            (_, Some(error)) => Some(Err(error.message)),
            (result, None) => result.map(Ok),
        };
        if let (true, None, Some(id), Some(outcome)) = (is_ours, &envelope.method, &id, outcome) {
            return Ok(Self::Answer { id: id.clone(), outcome });
        }
        let method = envelope.method.filter(|_| is_ours);
        let Some(method) = method else {
            let why = "Not a JSON-RPC 2.0 request".to_owned();
            return Err(not(id, true, ErrorCode::InvalidRequest, why));
        };
        if method == INITIALIZE {
            let Some(id) = id else {
                let why = "`initialize` needs an id".to_owned();
                return Err(not(None, true, ErrorCode::InvalidRequest, why));
            };
            return match serde_json::from_value(envelope.params) {
                Ok(who) => Ok(Self::Initialize { id, who }),
                Err(err) => Err(not(Some(id), true, ErrorCode::InvalidParams, err.to_string())),
            };
        }
        if crate::method(&method).is_none() {
            let why = format!("There is no method `{method}`");
            return Err(not(id, answered, ErrorCode::MethodNotFound, why));
        }
        match Command::read(&method, envelope.params) {
            Ok(command) => Ok(Self::Request { id, command }),
            Err(err) => {
                let mut why = err.to_string();
                // Said where the method is one of several forms: of no help.
                if why.contains("untagged enum") {
                    why = format!("The parameters do not fit `{method}`");
                }
                Err(not(id, answered, ErrorCode::InvalidParams, why))
            }
        }
    }
}

impl Command {
    /// The request that calls `method` with `params`.
    fn read(method: &str, params: Value) -> serde_json::Result<Self> {
        // Without parameters a method may be called with none, or with an
        // empty object; read as it is written, with none.
        let empty = match &params {
            Value::Null => true,
            Value::Object(params) => params.is_empty(),
            _ => false,
        };
        if empty && let Ok(command) = Self::named(method, None) {
            return Ok(command);
        }
        Self::named(method, Some(if params.is_null() { Map::new().into() } else { params }))
    }

    /// Read as what `method` belongs to, so that an error says what is
    /// wrong with it.
    fn named(method: &str, params: Option<Value>) -> serde_json::Result<Self> {
        let mut call = Map::from_iter([("method".to_owned(), Value::from(method))]);
        if let Some(params) = params {
            call.insert("params".to_owned(), params);
        }
        let call = Value::Object(call);
        let (about, name) = method.split_once('.').unwrap_or_default();
        Ok(match about {
            "view" => Self::View(ViewCommand::deserialize(call)?),
            "files" if !matches!(name, "watch" | "find") => Self::File(FileOp::deserialize(call)?),
            "git" => Self::Git(GitRequest::deserialize(call)?),
            "database" if name != "open_sheet" => {
                Self::Database(DatabaseRequest::deserialize(call)?)
            }
            "disk" => Self::Disk(DiskRequest::deserialize(call)?),
            "device" => Self::Device(DeviceRequest::deserialize(call)?),
            "visit" => Self::Visit(VisitRequest::deserialize(call)?),
            "update" => Self::Update(UpdateRequest::deserialize(call)?),
            "plugin" if !matches!(name, "open_tab" | "watch_views") => {
                Self::Plugin(PluginRequest::deserialize(call)?)
            }
            "ui" => Self::Ui(UiRequest::deserialize(call)?),
            "account" => Self::Account(AccountRequest::deserialize(call)?),
            _ => return Self::deserialize(call),
        })
    }
}

/// A message as it is sent.
#[derive(Serialize)]
struct Message<T> {
    jsonrpc: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<Id>,
    #[serde(flatten)]
    body: T,
}

impl<T> Message<T> {
    fn new(id: Option<Id>, body: T) -> Self {
        Self { jsonrpc: JSONRPC, id, body }
    }
}

impl Serialize for ClientMessage {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Call<'a> {
            method: &'static str,
            params: &'a Initialize,
        }
        match self {
            Self::Initialize { id, who } => {
                let call = Call { method: INITIALIZE, params: who };
                Message::new(Some(id.clone()), call).serialize(serializer)
            }
            Self::Request { id, command } => {
                Message::new(id.clone(), command).serialize(serializer)
            }
            Self::Answer { id, outcome } => {
                let outcome = match outcome {
                    Ok(result) => serde_json::json!({ "result": result }),
                    Err(message) => {
                        let code = ErrorCode::PluginFailed.number();
                        serde_json::json!({ "error": { "code": code, "message": message } })
                    }
                };
                Message::new(Some(id.clone()), outcome).serialize(serializer)
            }
        }
    }
}

/// A message from floon to a client.
#[derive(Debug, Clone, PartialEq)]
pub enum ServerMessage {
    Initialized {
        id: Id,
        server: Initialized,
    },
    /// The answer to a request, well or not.
    Answer {
        id: Id,
        answer: Answer,
    },
    /// A request that did not reach floon's core; without its id where
    /// that could not be told.
    Failed {
        id: Option<Id>,
        failure: Failure,
    },
    Notification(Notification),
    /// Something floon asks of a plugin. Its ids are floon's own: the
    /// plugin's requests may have the same.
    Call {
        id: Id,
        call: PluginCall,
    },
}

impl ServerMessage {
    /// Writes its JSON into `into`, which is empty; leaves that empty where
    /// it cannot be told, e.g. a path that is not UTF-8. An answer says so
    /// instead: the client waits for it.
    pub fn write(&self, into: &mut Vec<u8>) -> serde_json::Result<()> {
        let Err(err) = serde_json::to_writer(&mut *into, self) else { return Ok(()) };
        into.clear();
        if let Self::Answer { id, .. } = self {
            let failure = Failure::new(ErrorCode::Internal, format!("Cannot be told: {err}"));
            let failed = Self::Failed { id: Some(id.clone()), failure };
            serde_json::to_writer(into, &failed)?;
        }
        Err(err)
    }
}

impl Serialize for ServerMessage {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Response<'a, T> {
            jsonrpc: &'static str,
            id: Option<&'a Id>,
            #[serde(flatten)]
            outcome: T,
        }
        #[derive(Serialize)]
        struct Done<'a, T> {
            result: &'a T,
        }
        #[derive(Serialize)]
        struct Failed {
            error: RpcError<'static>,
        }
        let jsonrpc = JSONRPC;
        let failed = |id, failure: Failure, serializer| {
            Response { jsonrpc, id, outcome: Failed { error: failure.into() } }
                .serialize(serializer)
        };
        match self {
            Self::Initialized { id, server } => {
                Response { jsonrpc, id: Some(id), outcome: Done { result: server } }
                    .serialize(serializer)
            }
            Self::Answer { id, answer } => match answer.failure() {
                Some(failure) => failed(Some(id), failure, serializer),
                None => Response { jsonrpc, id: Some(id), outcome: Done { result: answer } }
                    .serialize(serializer),
            },
            Self::Failed { id, failure } => failed(id.as_ref(), failure.clone(), serializer),
            Self::Notification(told) => Message::new(None, told).serialize(serializer),
            Self::Call { id, call } => Message::new(Some(id.clone()), call).serialize(serializer),
        }
    }
}

/// What floon says, as a client reads it.
#[derive(Debug, Clone, PartialEq)]
pub enum Told {
    Initialized(Initialized),
    /// The answer to a request; to `initialize`, only that it failed.
    Answer {
        request: RequestId,
        answer: Answer,
    },
    Notification(Notification),
}

/// A client's side of a connection: writes its requests, and reads the
/// answers by what was asked.
#[derive(Debug, Default)]
pub struct Calls(HashMap<RequestId, Option<Asked>>);

/// The request of `initialize`: a client's own begin at 1.
pub const INITIALIZING: RequestId = RequestId(0);

impl Calls {
    /// The first message.
    pub fn initialize(&mut self, who: Initialize) -> serde_json::Result<Vec<u8>> {
        self.0.insert(INITIALIZING, None);
        serde_json::to_vec(&ClientMessage::Initialize { id: INITIALIZING.into(), who })
    }

    /// The message that asks for `command`; without a `request`, it is not
    /// answered.
    pub fn write(
        &mut self,
        request: Option<RequestId>,
        command: &Command,
    ) -> serde_json::Result<Vec<u8>> {
        #[derive(Deserialize)]
        struct Named<'a> {
            #[serde(borrow)]
            method: Cow<'a, str>,
        }
        let message = serde_json::to_vec(&Message::new(request.map(Id::from), command))?;
        if let Some(request) = request {
            let Named { method } = serde_json::from_slice(&message)?;
            let method = crate::method(&method)
                .ok_or_else(|| serde_json::Error::custom(format!("no method {method}")))?;
            self.0.insert(request, Some(Asked::of(command, method.name)));
        }
        Ok(message)
    }

    /// Reads what floon says; `None` for an answer to nothing asked.
    pub fn read(&mut self, message: &str) -> serde_json::Result<Option<Told>> {
        #[derive(Deserialize)]
        struct Envelope<'a> {
            id: Option<Id>,
            #[serde(borrow)]
            method: Option<Cow<'a, str>>,
            #[serde(borrow)]
            result: Option<&'a RawValue>,
            #[serde(borrow)]
            error: Option<RpcError<'a>>,
        }
        let envelope: Envelope<'_> = serde_json::from_str(message)?;
        if let Some(method) = envelope.method {
            return Notification::read(&method, message).map(Told::Notification).map(Some);
        }
        let Some(Id::Number(id)) = envelope.id else { return Ok(None) };
        let request = RequestId(id.cast_unsigned());
        let Some(asked) = self.0.remove(&request) else { return Ok(None) };
        let answer = match (asked, envelope.error, envelope.result) {
            (Some(asked), Some(error), _) => asked.failed(error.into()),
            (None, Some(error), _) => Answer::Failed(error.into()),
            (Some(asked), None, Some(result)) => asked.done(result.get())?,
            (None, None, Some(result)) => {
                return serde_json::from_str(result.get()).map(Told::Initialized).map(Some);
            }
            (_, None, None) => return Err(serde_json::Error::missing_field("result")),
        };
        Ok(Some(Told::Answer { request, answer }))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{Subscribed, Topic};

    fn read(message: &Value) -> Result<ClientMessage, NotUnderstood> {
        ClientMessage::read(message.to_string().as_bytes())
    }

    fn refused(message: &Value) -> (Option<Id>, bool, ErrorCode) {
        let NotUnderstood { id, answered, failure, .. } = read(message).unwrap_err();
        (id, answered, failure.code)
    }

    #[test]
    fn requests_are_json_rpc() {
        let request = json!({"jsonrpc": "2.0", "id": 7, "method": "floon.stop"});
        let stop = |id| ClientMessage::Request { id, command: Command::Shutdown };
        assert_eq!(read(&request), Ok(stop(Some(Id::Number(7)))));
        assert_eq!(serde_json::to_value(stop(Some(Id::Number(7)))).unwrap(), request);
        // Without parameters, with none or an empty object of them.
        let request = json!({"jsonrpc": "2.0", "id": "a", "method": "floon.stop", "params": {}});
        assert_eq!(read(&request), Ok(stop(Some(Id::Text("a".into())))));
        assert_eq!(read(&json!({"jsonrpc": "2.0", "method": "floon.stop"})), Ok(stop(None)));
        // Where all may be left out, too.
        let request = json!({"jsonrpc": "2.0", "id": 1, "method": "terminal.watch"});
        assert_eq!(refused(&request).2, ErrorCode::InvalidParams);
    }

    #[test]
    fn what_is_no_request_is_answered_so() {
        let refuse = |text: &str| ClientMessage::read(text.as_bytes()).unwrap_err();
        assert_eq!(refuse("{").failure.code, ErrorCode::ParseError);
        assert_eq!(refuse("[]").failure.code, ErrorCode::InvalidRequest);
        assert_eq!(refuse("7").failure.code, ErrorCode::InvalidRequest);
        let id = Some(Id::Number(1));
        let unknown = json!({"jsonrpc": "2.0", "id": 1, "method": "project.paint"});
        assert_eq!(refused(&unknown), (id.clone(), true, ErrorCode::MethodNotFound));
        let unasked = json!({"jsonrpc": "2.0", "method": "project.paint"});
        assert_eq!(refused(&unasked), (None, false, ErrorCode::MethodNotFound));
        let bare = json!({"id": 1, "method": "floon.stop"});
        assert_eq!(refused(&bare), (id.clone(), true, ErrorCode::InvalidRequest));
        for odd in [json!(null), json!(1.5), json!([1])] {
            let odd = json!({"jsonrpc": "2.0", "id": odd, "method": "floon.stop"});
            assert_eq!(refused(&odd), (None, true, ErrorCode::InvalidRequest));
        }
        // The error says what is wrong.
        let params = json!({"jsonrpc": "2.0", "id": 1, "method": "git.diff", "params": {"x": 1}});
        let refused = read(&params).unwrap_err();
        assert_eq!((refused.id, refused.failure.code), (id, ErrorCode::InvalidParams));
        assert_eq!(refused.failure.message, "missing field `source`");
    }

    #[test]
    fn answers_are_read_by_what_was_asked() {
        let mut calls = Calls::default();
        let ask = Command::Subscribe { events: vec![Topic::Workspace] };
        calls.write(Some(RequestId(4)), &ask).unwrap();
        let answer = Answer::Subscribed(Subscribed { events: vec![Topic::Workspace] });
        let told = ServerMessage::Answer { id: Id::Number(4), answer: answer.clone() };
        let line = serde_json::to_string(&told).unwrap();
        assert_eq!(line, r#"{"jsonrpc":"2.0","id":4,"result":{"events":["workspace.changed"]}}"#);
        let request = RequestId(4);
        assert_eq!(calls.read(&line).unwrap(), Some(Told::Answer { request, answer }));
        // One request, one answer.
        assert_eq!(calls.read(&line).unwrap(), None);
    }

    #[test]
    fn errors_have_a_number_and_a_name() {
        let answer = Answer::failed(ErrorCode::NoAgent, "No agent runs there");
        let told = ServerMessage::Answer { id: Id::Text("x".into()), answer };
        let error = json!({
            "code": -32020, "message": "No agent runs there", "data": {"kind": "no_agent"},
        });
        let whole = json!({"jsonrpc": "2.0", "id": "x", "error": error});
        assert_eq!(serde_json::to_value(told).unwrap(), whole);
    }

    #[test]
    fn screens_that_do_not_add_up_are_not_read() {
        let screen = screen::Screen::blank(screen::GridSize::new(3, 2));
        let mut json = serde_json::to_value(&screen).unwrap();
        assert_eq!(serde_json::from_value::<screen::Screen>(json.clone()).unwrap(), screen);
        json["size"]["cols"] = 4.into();
        assert!(serde_json::from_value::<screen::Screen>(json.clone()).is_err());
        json["size"]["cols"] = 0.into();
        json["cells"] = serde_json::json!([]);
        assert!(serde_json::from_value::<screen::Screen>(json).is_err());
    }

    #[test]
    fn flags_are_written_as_their_schema_says() {
        use screen::{KeyCode, KeyInput, Modifiers};
        let key = KeyInput::new(KeyCode::Enter, Modifiers::SHIFT | Modifiers::CTRL);
        let json = serde_json::to_value(key).unwrap();
        assert_eq!(json["modifiers"], serde_json::json!(["shift", "ctrl"]));
    }
}
