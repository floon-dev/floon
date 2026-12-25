//! The protocol as it travels between floon and a user interface in
//! another process: the mobile and desktop apps, which live in repositories
//! of their own.
//!
//! A connection carries one JSON message per line, UTF-8, in both
//! directions. The client speaks first, with [`ClientMessage::Hello`]; floon
//! answers with [`ServerMessage::Welcome`] or [`ServerMessage::Refused`],
//! then sends the [`Event`]s, and the screens of the panes the client asked
//! for, as [`ServerMessage::Screen`].
//!
//! [`PROTOCOL_VERSION`] says which messages both sides understand. Clients
//! are built against the JSON schema of these messages (`schema/` in this
//! crate), which floon publishes with every release.

use model::{Origin, PaneId, ProjectId};
use serde::{Deserialize, Serialize};

use crate::{Command, Event, RequestId, ScreenUpdate};

/// The version of the protocol, raised with every change a client built
/// for the previous one would not understand: a message or field removed
/// or renamed, a meaning changed.
pub const PROTOCOL_VERSION: u32 = 2;

/// Raised with every addition to the protocol that keeps its version: a
/// message, a command, an event, an optional field, a value of an enum.
/// Reset to 0 when the version is raised. A client learns it from
/// [`ServerMessage::Welcome`]: what it sends must be known at that
/// revision, as an older floon cannot read what came later.
pub const PROTOCOL_REVISION: u32 = 22;

/// The oldest version floon still speaks with: clients get time to update
/// once the protocol changes. Version 1 never had a client.
pub const OLDEST_PROTOCOL_VERSION: u32 = 2;

/// A message from a client to floon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClientMessage {
    /// The first message: who is connecting, and which protocol it speaks.
    Hello(Hello),
    /// A request, as the terminal interface sends them. The answers to it
    /// carry its `id`; some commands are refused here
    /// ([`Permit::device`](crate::Permit::device)).
    Request { id: RequestId, command: Command },
    /// The panes whose screens the client shows: floon sends each now and
    /// whenever it changes, in [`ServerMessage::Screen`], a few times a
    /// second at most, and stops for those not named any more.
    WatchScreens { panes: Vec<PaneId> },
    /// How floon reaches the device while its app is not open: sent when
    /// the app connects and whenever it goes to the background or comes
    /// back. While the app is away or not connected, an agent that needs
    /// the user or finished a long turn becomes a push notification to
    /// `push`, encrypted to the device's key. Added in revision 7.
    Notifications {
        /// Where the device's push service reaches it; none to have no
        /// notifications, e.g. as the user did not allow them.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        push: Option<PushAddress>,
        /// The app is in the background: what it would show, it would
        /// show as a notification.
        away: bool,
    },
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

/// Who connects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Hello {
    /// The [`PROTOCOL_VERSION`] the client was built for.
    pub protocol: u32,
    /// The client's name, e.g. `floon-mobile`.
    pub client: String,
    /// The client's own version, for floon's log.
    pub version: String,
    /// The client asks for the saved agent sessions while it shows them
    /// ([`Command::WatchSessions`](crate::Command)), rather than being sent
    /// them always: a phone, which needs them only to start an agent.
    /// Added in revision 2; a floon before it sends them always.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sessions_on_request: bool,
    /// The client is sent the screens of the panes its view shows, without
    /// asking ([`ClientMessage::WatchScreens`]): those of a tab it chose
    /// come before the event that shows it. It is the workspace's window
    /// on this computer: its view is saved, and there is one at a time.
    /// Added in revision 21.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub follow_view: bool,
}

/// A message from floon to a client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ServerMessage {
    /// The answer to a [`Hello`] floon can speak with.
    Welcome {
        /// The protocol both use: the client's own.
        protocol: u32,
        /// floon's [`PROTOCOL_REVISION`]: the additions to its newest
        /// protocol it knows.
        revision: u32,
        /// floon's version.
        floon: String,
        /// What may come with a prompt, where this connection takes files:
        /// the client offers no more. Added in revision 1.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        attachments: Option<AttachmentLimits>,
    },
    /// The answer to a [`Hello`] floon cannot speak with; the connection
    /// ends after it.
    Refused {
        /// What to update: floon, or the client.
        reason: Refusal,
        /// The protocol versions floon speaks.
        oldest: u32,
        newest: u32,
    },
    /// Something changed; see [`Event`]. [`Event::Screen`], which is not
    /// part of the protocol, is not sent: [`ServerMessage::Screen`]
    /// carries the screen itself.
    Event(Event),
    /// The screen of a pane the client watches: all of it first, then
    /// what changed.
    Screen { pane: PaneId, update: ScreenUpdate },
    /// The screen of a session of another floon the user joined, while an
    /// interface watches it; none once it is no longer watched. Only to
    /// clients that may join them. Added in revision 21.
    VisitedScreen {
        pane: PaneId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        update: Option<ScreenUpdate>,
    },
    /// A page of the project's web app, opened on this device, reached
    /// for a server on this computer that the project does not allow: a
    /// Vite dev server or a WebSocket server not named in its settings.
    /// Told once per origin and connection, again if it was allowed and
    /// is taken back; not for servers that control the computer or hold
    /// its data, such as Docker or a database, which are allowed in floon
    /// only. Added in revision 6.
    PreviewRefused {
        project: ProjectId,
        #[schemars(with = "String")]
        origin: Origin,
    },
}

/// The files a connection takes with a prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AttachmentLimits {
    /// The most files one prompt brings.
    pub files: u32,
    /// The largest file, in bytes, decoded.
    pub bytes: u32,
    /// The most all of one prompt's files take together, in bytes,
    /// decoded: what still fits in one message once encoded. Since
    /// floon 0.2 (no revision: a client that knows it keeps to it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u32>,
}

/// Why floon refused a client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// The client speaks a protocol newer than floon's: floon needs an
    /// update.
    FloonTooOld,
    /// The client speaks a protocol floon no longer speaks: the client
    /// needs an update.
    ClientTooOld,
    /// Another window shows the workspace already: one does at a time
    /// ([`Hello::follow_view`]). Added in revision 22.
    WindowOpen,
}

/// floon's answer to a client's [`Hello`], on a connection that takes
/// `attachments` with prompts, if any.
#[must_use]
pub fn greet(hello: &Hello, floon: &str, attachments: Option<AttachmentLimits>) -> ServerMessage {
    let reason = if hello.protocol > PROTOCOL_VERSION {
        Some(Refusal::FloonTooOld)
    } else if hello.protocol < OLDEST_PROTOCOL_VERSION {
        Some(Refusal::ClientTooOld)
    } else {
        None
    };
    match reason {
        Some(reason) => refused(reason),
        None => ServerMessage::Welcome {
            protocol: hello.protocol,
            revision: PROTOCOL_REVISION,
            floon: floon.to_owned(),
            attachments,
        },
    }
}

/// The answer to a client refused for `reason`.
#[must_use]
pub fn refused(reason: Refusal) -> ServerMessage {
    ServerMessage::Refused { reason, oldest: OLDEST_PROTOCOL_VERSION, newest: PROTOCOL_VERSION }
}

/// The JSON schemas of both directions, by file name: what client
/// repositories generate their types from. Checked in under `schema/` and
/// published with every release.
#[must_use]
pub fn json_schemas() -> [(&'static str, String); 2] {
    let pretty = |schema: schemars::Schema| {
        let mut text = serde_json::to_string_pretty(&schema).unwrap_or_default();
        text.push('\n');
        text
    };
    [
        ("client-message.json", pretty(schemars::schema_for!(ClientMessage))),
        ("server-message.json", pretty(schemars::schema_for!(ServerMessage))),
    ]
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn hello(protocol: u32) -> Hello {
        Hello {
            protocol,
            client: "floon-mobile".into(),
            version: "1.0.0".into(),
            sessions_on_request: false,
            follow_view: false,
        }
    }

    #[test]
    fn clients_of_known_versions_are_welcome() {
        let limits = AttachmentLimits { files: 10, bytes: 1024, total: Some(4096) };
        let answer = greet(&hello(PROTOCOL_VERSION), "0.2.0", Some(limits));
        let welcome = ServerMessage::Welcome {
            protocol: PROTOCOL_VERSION,
            revision: PROTOCOL_REVISION,
            floon: "0.2.0".into(),
            attachments: Some(limits),
        };
        assert_eq!(answer, welcome);
    }

    #[test]
    fn clients_of_unknown_versions_learn_what_to_update() {
        let refused = |protocol| match greet(&hello(protocol), "0.2.0", None) {
            ServerMessage::Refused { reason, .. } => Some(reason),
            _ => None,
        };
        assert_eq!(refused(PROTOCOL_VERSION + 1), Some(Refusal::FloonTooOld));
        assert_eq!(refused(OLDEST_PROTOCOL_VERSION - 1), Some(Refusal::ClientTooOld));
    }

    #[test]
    fn messages_are_one_line_of_json() {
        let message = ClientMessage::Hello(hello(2));
        let line = serde_json::to_string(&message).unwrap();
        assert_eq!(line, r#"{"hello":{"protocol":2,"client":"floon-mobile","version":"1.0.0"}}"#);
        let command = ClientMessage::Request { id: RequestId(7), command: Command::Shutdown };
        let line = serde_json::to_string(&command).unwrap();
        assert_eq!(line, r#"{"request":{"id":7,"command":{"type":"shutdown"}}}"#);
        assert_eq!(serde_json::from_str::<ClientMessage>(&line).unwrap(), command);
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

    /// The checked-in schemas match the messages. After a change of the
    /// protocol: `FLOON_WRITE_SCHEMA=1 cargo test -p protocol`, and raise
    /// [`PROTOCOL_REVISION`], or [`PROTOCOL_VERSION`] if the change breaks
    /// clients; a release checks it (`scripts/check-protocol.sh`).
    #[test]
    fn schemas_are_up_to_date() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("schema");
        let write = std::env::var_os("FLOON_WRITE_SCHEMA").is_some();
        for (name, schema) in json_schemas() {
            let path = folder.join(name);
            if write {
                std::fs::create_dir_all(&folder).unwrap();
                std::fs::write(&path, &schema).unwrap();
            }
            let saved = std::fs::read_to_string(&path).unwrap_or_default();
            assert!(
                saved == schema,
                "{} is out of date: run FLOON_WRITE_SCHEMA=1 cargo test -p protocol",
                path.display()
            );
        }
    }
}
