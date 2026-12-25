//! Push notifications: what floon tells a device whose app is not open,
//! sealed to the device's key, so that neither the relay nor the push
//! service reads it.
//!
//! A sealed notification is floon's key, a key made for it alone, and the
//! notification encrypted with ChaCha20-Poly1305, as URL-safe Base64
//! without padding. Its key is derived with HKDF-SHA256 from two X25519
//! secrets: the one-time key's with the device's, and floon's own with
//! the device's. The second shows the device that floon sent it, as only
//! floon and the device can make it: not the relay, which knows the
//! device's key.
//!
//! The app opens it as [`open`] does here (`floon-mobile`,
//! `src/link/push.ts`); both test the same example.

use std::sync::Arc;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chacha20poly1305::{ChaCha20Poly1305, KeyInit, aead::Aead};
use engine::{Client, ClientOptions, EngineHandle};
use hkdf::Hkdf;
use model::{PaneId, Workspace};
use protocol::{Activity, Attention, Event, Overview, Topic, Topics};
use relay::wire::Key;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use x25519_dalek::{PublicKey, StaticSecret};

/// What the key is derived for, so that it means nothing elsewhere.
const CONTEXT: &[u8] = b"floon push v1";

/// Every key encrypts one notification: the nonce can be fixed.
const NONCE: [u8; 12] = [0; 12];

/// What a device shows: worked out by floon, as for its own interface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Notification {
    /// The agent's pane, which a tap opens.
    pub(crate) pane: PaneId,
    pub(crate) attention: Attention,
    /// E.g. `building-floon needs you`.
    pub(crate) title: String,
    /// Where it is, and what it asks: `floon · Do you want to proceed?`.
    pub(crate) body: String,
}

/// The longest a notification's title and body are, in characters: what
/// a phone shows of them, and what still fits in a push once sealed.
const TITLE_CHARS: usize = 80;
const BODY_CHARS: usize = 240;

impl Notification {
    /// What a device is told of `attention` of the agent in `pane`: as
    /// floon's own interface says it.
    fn of(
        pane: PaneId,
        attention: Attention,
        workspace: &Workspace,
        overview: &Overview,
        activity: &Activity,
    ) -> Self {
        let label = overview.panes.get(&pane).map_or("An agent", |summary| summary.label.as_str());
        let title = match attention {
            Attention::NeedsYou => format!("{label} needs you"),
            Attention::Done => format!("{label} is done"),
        };
        let project = workspace.find_pane(pane).map(|(project, _, _)| project.name.clone());
        let question = (attention == Attention::NeedsYou)
            .then(|| activity.pane(pane)?.agent.as_ref()?.question.as_ref())
            .flatten()
            .map(|question| question.text.clone());
        let body = [project, question].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        Self {
            pane,
            attention,
            title: shortened(&title, TITLE_CHARS),
            body: shortened(&body, BODY_CHARS),
        }
    }
}

/// `text`, at most `chars` characters long: cut with an ellipsis.
fn shortened(text: &str, chars: usize) -> String {
    match text.char_indices().nth(chars.saturating_sub(1)) {
        Some((at, _)) if text[at..].chars().nth(1).is_some() => {
            format!("{}…", text[..at].trim_end())
        }
        _ => text.to_owned(),
    }
}

/// floon's own client of the engine for notifications: what agents ask
/// for attention, and what to call them, as a device would be told.
pub(crate) struct Watcher {
    client: Client,
    workspace: Arc<Workspace>,
    overview: Arc<Overview>,
    activity: Arc<Activity>,
}

impl Watcher {
    pub(crate) fn start(engine: &EngineHandle) -> Self {
        let topics = [Topic::Workspace, Topic::Activity, Topic::Overview, Topic::Attention];
        let client = engine.connect(ClientOptions::service(Topics::of(&topics)));
        Self {
            client,
            workspace: Arc::default(),
            overview: Arc::default(),
            activity: Arc::default(),
        }
    }

    /// The next notification; none once the engine stopped.
    pub(crate) async fn next(&mut self) -> Option<Notification> {
        loop {
            match self.client.events.recv().await? {
                Event::Model { workspace, .. } => self.workspace = workspace,
                Event::Overview { overview } => self.overview = overview,
                Event::Activity { activity } => self.activity = activity,
                Event::Attention { pane, attention } => {
                    return Some(Notification::of(
                        pane,
                        attention,
                        &self.workspace,
                        &self.overview,
                        &self.activity,
                    ));
                }
                _ => {}
            }
        }
    }
}

/// `notification`, sealed by `floon` to `device` with the one-time key
/// `once`: text for the relay to pass on.
pub(crate) fn seal(
    floon: &StaticSecret,
    device: &Key,
    once: &StaticSecret,
    notification: &Notification,
) -> Option<String> {
    let plain = serde_json::to_vec(notification).ok()?;
    let (floon_key, once_key) = (Key::of(floon), Key::of(once));
    let key = derive(
        &once.diffie_hellman(&PublicKey::from(device.0)),
        &floon.diffie_hellman(&PublicKey::from(device.0)),
        &floon_key,
        &once_key,
        device,
    )?;
    let sealed =
        ChaCha20Poly1305::new(&key.into()).encrypt(&NONCE.into(), plain.as_slice()).ok()?;
    let mut bytes = Vec::with_capacity(64 + sealed.len());
    bytes.extend_from_slice(&floon_key.0);
    bytes.extend_from_slice(&once_key.0);
    bytes.extend_from_slice(&sealed);
    Some(URL_SAFE_NO_PAD.encode(bytes))
}

/// The key of one notification, from the two secrets, or none where a
/// key of low order makes a secret anyone knows.
fn derive(
    once: &x25519_dalek::SharedSecret,
    floon: &x25519_dalek::SharedSecret,
    floon_key: &Key,
    once_key: &Key,
    device: &Key,
) -> Option<[u8; 32]> {
    if !once.was_contributory() || !floon.was_contributory() {
        return None;
    }
    let salt = [floon_key.0, once_key.0, device.0].concat();
    let secrets = [*once.as_bytes(), *floon.as_bytes()].concat();
    let mut key = [0; 32];
    Hkdf::<Sha256>::new(Some(&salt), &secrets).expand(CONTEXT, &mut key).ok()?;
    Some(key)
}

/// What a device does with a sealed notification: the floon that sent
/// it, and the notification. Here for the tests, as the app's reference.
#[cfg(test)]
fn open(device: &StaticSecret, sealed: &str) -> Option<(Key, Notification)> {
    let bytes = URL_SAFE_NO_PAD.decode(sealed).ok()?;
    let floon_key = Key(bytes.get(..32)?.try_into().ok()?);
    let once_key = Key(bytes.get(32..64)?.try_into().ok()?);
    let key = derive(
        &device.diffie_hellman(&PublicKey::from(once_key.0)),
        &device.diffie_hellman(&PublicKey::from(floon_key.0)),
        &floon_key,
        &once_key,
        &Key::of(device),
    )?;
    let plain = ChaCha20Poly1305::new(&key.into()).decrypt(&NONCE.into(), &bytes[64..]).ok()?;
    Some((floon_key, serde_json::from_slice(&plain).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret(byte: u8) -> StaticSecret {
        StaticSecret::from([byte; 32])
    }

    fn notification() -> Notification {
        Notification {
            pane: "01JFFQ8V6Z2N0Y3C4D5E6F7G8H".parse().unwrap(),
            attention: Attention::NeedsYou,
            title: "building-floon needs you".into(),
            body: "floon · Do you want to proceed?".into(),
        }
    }

    #[test]
    fn long_titles_and_bodies_are_cut() {
        assert_eq!(shortened("floon", 5), "floon");
        assert_eq!(shortened("floon is done", 6), "floon…");
        assert_eq!(shortened("ab cd", 4), "ab…");
        assert_eq!(shortened("äöüß", 3), "äö…");
    }

    #[test]
    fn a_notification_says_who_needs_you_where_and_what_it_asks() {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(Some("floon".into()), "/a".into());
        let pane = workspace.project(project).unwrap().tabs[0].first_pane().unwrap();
        let mut overview = Overview::default();
        overview.panes.insert(
            pane,
            protocol::Summary::new(protocol::Status::NeedsInput, "building-floon".into()),
        );
        let question = protocol::Question {
            id: "1".into(),
            text: "Do you want to proceed?".into(),
            detail: None,
            options: vec!["Yes".into()],
            header: None,
            descriptions: Vec::new(),
            several: false,
            own_answer: false,
            part: None,
        };
        let agent = protocol::AgentActivity {
            kind: protocol::AgentKind::ClaudeCode,
            state: protocol::AgentState::NeedsInput,
            session: None,
            question: Some(question),
        };
        let mut activity = Activity::default();
        activity
            .panes
            .insert(pane, protocol::PaneActivity { agent: Some(agent), ..Default::default() });
        let asking = Notification::of(pane, Attention::NeedsYou, &workspace, &overview, &activity);
        assert_eq!(asking.title, "building-floon needs you");
        assert_eq!(asking.body, "floon · Do you want to proceed?");
        let done = Notification::of(pane, Attention::Done, &workspace, &overview, &activity);
        assert_eq!((done.title.as_str(), done.body.as_str()), ("building-floon is done", "floon"));
    }

    #[test]
    fn the_device_opens_what_floon_sealed_and_knows_who_sent_it() {
        let (floon, device) = (secret(1), secret(2));
        let sealed = seal(&floon, &Key::of(&device), &secret(3), &notification()).unwrap();
        assert_eq!(open(&device, &sealed), Some((Key::of(&floon), notification())));
        // Another device opens nothing.
        assert_eq!(open(&secret(4), &sealed), None);
    }

    #[test]
    fn a_notification_made_without_floons_key_does_not_open() {
        let (floon, device) = (secret(1), secret(2));
        let sealed = seal(&floon, &Key::of(&device), &secret(3), &notification()).unwrap();
        // The relay knows floon's key and the device's, not floon's secret:
        // it puts floon's key in front of what it sealed with a key of its own.
        let forged = seal(&secret(5), &Key::of(&device), &secret(3), &notification()).unwrap();
        let mut bytes = URL_SAFE_NO_PAD.decode(&forged).unwrap();
        bytes[..32].copy_from_slice(&Key::of(&floon).0);
        assert_eq!(open(&device, &URL_SAFE_NO_PAD.encode(&bytes)), None);
        assert!(open(&device, &sealed).is_some());
    }

    /// The example the app's tests open too (`src/link/push.test.ts`).
    #[test]
    fn the_example_the_app_checks() {
        let sealed = seal(&secret(1), &Key::of(&secret(2)), &secret(3), &notification()).unwrap();
        assert_eq!(sealed, EXAMPLE, "the sealed example changed: the app's test checks it too");
    }

    const EXAMPLE: &str = "pOCSkrZRwni5dyxWn1-puxPZBrRqtoyd-dwrRAn4ogld_t07a9R_b6KO4V2WnVuw6lN3TUiL2vnfHG4BJLPvIh_S6RED1LfpaBla4k5EPQkwrLHVIZqd0vVAj2KjzPafhjA5nhteRHC-plhDUi8IqqAr7Hgbb57FUNxXKsKkG2drl5jfo6LW26f6BlV1AtPWMKujMBcbfRf6qPtYzlIecKHzB1cB5ZeQ-z0bW1X-DW8eV3VCgAriTJ2P5DxwQhH2RdkRjcBBWPeZ2_j5hK2GjyvJvkOm3hJZZss";
}
