//! floon's side of working from a phone, end to end: a relay, an engine
//! and the remote service, with a phone written here as the app works.

use std::{sync::Arc, time::Duration};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use engine::testing::DeviceManager;
use futures::{SinkExt, StreamExt};
use protocol::wire::PROTOCOL_VERSION;
use protocol::{Devices, RelayState};
use relay::wire::{self, FromRelay, Key, ToRelay};
use snow::{HandshakeState, TransportState};
use store::Saved;
use tokio::{net::TcpListener, sync::watch, time::timeout};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, tungstenite::Message};

type Socket = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

const WAIT: Duration = Duration::from_secs(10);

/// A phone as the app is one: its key, its connection to the relay, and its
/// session with floon.
struct Phone {
    secret: [u8; 32],
    socket: Socket,
    floon: Key,
    channel: Option<TransportState>,
}

/// Something from the relay.
enum Got {
    Relay(FromRelay),
    Frame(Vec<u8>),
}

impl Phone {
    async fn connect(relay: &str, secret: [u8; 32], floon: Key) -> Self {
        let host = wire::host::of_url(relay);
        let (socket, _) =
            tokio_tungstenite::connect_async(format!("{relay}{}", wire::PATH)).await.unwrap();
        let mut phone = Self { secret, socket, floon, channel: None };
        let Got::Relay(FromRelay::Challenge { relay }) = phone.next().await else {
            panic!("no challenge")
        };
        let static_secret = x25519_dalek::StaticSecret::from(secret);
        let hello = ToRelay::Hello {
            key: Key::of(&static_secret),
            proof: wire::prove(&static_secret, &relay, &host),
        };
        phone.tell(&hello).await;
        assert!(matches!(phone.next().await, Got::Relay(FromRelay::Ready)));
        phone
    }

    async fn tell(&mut self, message: &ToRelay) {
        self.socket.send(Message::text(serde_json::to_string(message).unwrap())).await.unwrap();
    }

    async fn next(&mut self) -> Got {
        loop {
            match timeout(WAIT, self.socket.next()).await.expect("something from the relay") {
                Some(Ok(Message::Text(text))) => {
                    return Got::Relay(serde_json::from_str(&text).unwrap());
                }
                Some(Ok(Message::Binary(frame))) => {
                    let (from, body) = wire::split(&frame).unwrap();
                    assert_eq!(from, self.floon);
                    return Got::Frame(body.to_vec());
                }
                Some(Ok(_)) => {}
                other => panic!("connection ended: {other:?}"),
            }
        }
    }

    /// Waits until the relay says the floon is online.
    async fn until_online(&mut self) {
        loop {
            if let Got::Relay(FromRelay::Online { key }) = self.next().await
                && key == self.floon
            {
                return;
            }
        }
    }

    /// Runs the handshake; the code to compare.
    async fn handshake(&mut self, psk: Option<&[u8; 32]>) -> String {
        self.handshake_saying(psk, r#"{"name":"Test phone","platform":"test"}"#).await
    }

    /// Runs the handshake, the phone saying `hello`; the code to compare.
    async fn handshake_saying(&mut self, psk: Option<&[u8; 32]>, hello: &str) -> String {
        let mut state = self.knock(psk, hello).await;
        let answer = loop {
            if let Got::Frame(body) = self.next().await {
                break body;
            }
        };
        assert_eq!(answer[0], 3);
        let mut payload = vec![0; 1024];
        let len = state.read_message(&answer[1..], &mut payload).unwrap();
        let hello: serde_json::Value = serde_json::from_slice(&payload[..len]).unwrap();
        assert_eq!(hello["name"], "test floon");
        let hash = state.get_handshake_hash();
        let number = u32::from_be_bytes([hash[0], hash[1], hash[2], hash[3]]) % 1_000_000;
        self.channel = Some(state.into_transport_mode().unwrap());
        format!("{:03} {:03}", number / 1000, number % 1000)
    }

    /// Sends the handshake's first message, the phone saying `hello`;
    /// the handshake, to go on with floon's answer.
    async fn knock(&mut self, psk: Option<&[u8; 32]>, hello: &str) -> HandshakeState {
        let pattern = if psk.is_some() {
            "Noise_IKpsk1_25519_ChaChaPoly_BLAKE2s"
        } else {
            "Noise_IK_25519_ChaChaPoly_BLAKE2s"
        };
        let builder = snow::Builder::new(pattern.parse().unwrap())
            .local_private_key(&self.secret)
            .unwrap()
            .remote_public_key(&self.floon.0)
            .unwrap()
            .prologue(b"floon remote v1")
            .unwrap();
        let builder = match psk {
            Some(psk) => builder.psk(1, psk).unwrap(),
            None => builder,
        };
        let mut state: HandshakeState = builder.build_initiator().unwrap();
        let mut first = vec![if psk.is_some() { 2 } else { 1 }; 1024];
        let len = state.write_message(hello.as_bytes(), &mut first[1..]).unwrap();
        first.truncate(len + 1);
        self.send_frame(&first).await;
        state
    }

    async fn send_frame(&mut self, body: &[u8]) {
        let frame = wire::frame(&self.floon, body);
        self.socket.send(Message::Binary(frame.into())).await.unwrap();
    }

    /// Sends a message, in one part.
    async fn say(&mut self, message: &serde_json::Value) {
        let mut plain = vec![0];
        plain.extend(serde_json::to_vec(message).unwrap());
        let mut frame = vec![4; plain.len() + 17];
        let len = self.channel.as_mut().unwrap().write_message(&plain, &mut frame[1..]).unwrap();
        frame.truncate(len + 1);
        self.send_frame(&frame).await;
    }

    /// The next message from floon, its parts joined.
    async fn hear(&mut self) -> serde_json::Value {
        serde_json::from_slice(&self.hear_bytes().await).unwrap()
    }

    /// The next message from floon as it came: JSON, or the tunnel's.
    async fn hear_bytes(&mut self) -> Vec<u8> {
        let mut message = Vec::new();
        loop {
            let Got::Frame(body) = self.next().await else { continue };
            assert_eq!(body[0], 4);
            let mut plain = vec![0; body.len()];
            let len = self.channel.as_mut().unwrap().read_message(&body[1..], &mut plain).unwrap();
            message.extend_from_slice(&plain[1..len]);
            if plain[0] == 0 {
                return message;
            }
        }
    }

    /// Sends a message of the tunnel: what it does, on which stream.
    async fn tunnel(&mut self, op: u8, stream: u32, payload: &[u8]) {
        let mut plain = vec![0, 0, op];
        plain.extend_from_slice(&stream.to_be_bytes());
        plain.extend_from_slice(payload);
        let mut frame = vec![4; plain.len() + 17];
        let len = self.channel.as_mut().unwrap().write_message(&plain, &mut frame[1..]).unwrap();
        frame.truncate(len + 1);
        self.send_frame(&frame).await;
    }

    /// Calls `method`; floon's answer, what it tells before passed over.
    async fn call(&mut self, method: &str, params: serde_json::Value) -> serde_json::Value {
        let call = serde_json::json!({
            "jsonrpc": "2.0", "id": method, "method": method, "params": params,
        });
        self.say(&call).await;
        loop {
            let answer = self.hear().await;
            if answer["id"] == method {
                return answer;
            }
        }
    }

    /// Says who it is in the protocol, which floon takes.
    async fn initialize(&mut self) {
        let client = serde_json::json!({ "name": "test", "version": "1" });
        let who = serde_json::json!({ "protocol": PROTOCOL_VERSION, "client": client });
        let answer = self.call("initialize", who).await;
        assert_eq!(answer["result"]["protocol"], PROTOCOL_VERSION, "{answer}");
    }

    /// Subscribes to the workspace; how it is, which comes first.
    async fn workspace(&mut self) -> serde_json::Value {
        self.say(&serde_json::json!({
            "jsonrpc": "2.0", "id": "told", "method": "events.subscribe",
            "params": { "events": ["workspace.changed"] },
        }))
        .await;
        let mut told = self.hear().await;
        assert_eq!(told["method"], "workspace.changed");
        told["params"]["workspace"].take()
    }
}

/// Waits until the remote state holds what `done` looks for.
async fn state_until<T>(
    state: &mut watch::Receiver<Arc<Devices>>,
    done: impl Fn(&Devices) -> Option<T>,
) -> T {
    timeout(WAIT, async {
        loop {
            if let Some(found) = done(&state.borrow_and_update()) {
                return found;
            }
            state.changed().await.unwrap();
        }
    })
    .await
    .expect("the expected state")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_pairs_works_comes_back_is_disconnected_and_removed() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = format!("ws://{}", listener.local_addr().unwrap());
    tokio::spawn(relay::serve(listener, relay::Config::default()));
    let dir = tempfile::tempdir().unwrap();
    let started = engine::start(Saved::default(), None, dir.path());
    let options = remote::Options {
        relay: relay.clone(),
        folder: dir.path().join("remote"),
        sync_identity: dir.path().join("sync-identity"),
        name: "test floon".into(),
    };
    let _remote = remote::start(options, started.handle.clone(), started.screens.clone()).unwrap();
    let devices = DeviceManager::connect(&started.handle);
    let mut state = devices.devices();
    assert_eq!(state.borrow().relay, RelayState::Off);

    // floon shows a code; the phone reads what it holds.
    devices.pair();
    let link = state_until(&mut state, |s| {
        (s.relay == RelayState::Connected)
            .then(|| s.invite.as_ref().map(|i| i.link.clone()))
            .flatten()
    })
    .await;
    let fragment = link.split_once('#').unwrap().1;
    let parts: Vec<&str> = fragment.split('.').collect();
    assert_eq!(String::from_utf8(URL_SAFE_NO_PAD.decode(parts[1]).unwrap()).unwrap(), relay);
    let floon = Key::from_text(parts[2]).unwrap();
    let psk: [u8; 32] = URL_SAFE_NO_PAD.decode(parts[3]).unwrap().try_into().unwrap();

    // The phone pairs; floon asks, showing the same code.
    let secret = wire::random();
    let mut phone = Phone::connect(&relay, secret, floon).await;
    phone.tell(&ToRelay::Pair { floon, token: wire::pairing_token(&psk) }).await;
    phone.until_online().await;
    let code = phone.handshake(Some(&psk)).await;
    let asking = state_until(&mut state, |s| s.asking.clone()).await;
    assert_eq!((asking.name.as_str(), asking.code.as_str()), ("Test phone", code.as_str()));
    assert!(!asking.syncs);
    devices.answer(true);
    assert_eq!(phone.hear().await, serde_json::json!({ "pairing": "allowed" }));
    // A phone is given no sync key, and none is made for it.
    phone.initialize().await;
    assert!(!dir.path().join("sync-identity").exists());
    assert!(phone.workspace().await["projects"].is_array());
    state_until(&mut state, |s| (s.devices.len() == 1 && s.devices[0].connected).then_some(()))
        .await;

    // Back later, it connects without the code.
    drop(phone);
    state_until(&mut state, |s| (!s.devices[0].connected).then_some(())).await;
    let mut phone = Phone::connect(&relay, secret, floon).await;
    // It can ask whether the connection still carries.
    phone.tell(&ToRelay::Ping).await;
    assert!(matches!(phone.next().await, Got::Relay(FromRelay::Pong)));
    phone.tell(&ToRelay::Watch { keys: vec![floon] }).await;
    phone.until_online().await;
    phone.handshake(None).await;
    phone.initialize().await;

    // Disconnected, it stays paired but cannot reach floon, which leaves
    // the relay: no phone it lets in remains.
    let device = state.borrow().devices[0].id.clone();
    devices.pause(device.clone(), true);
    state_until(&mut state, |s| (s.devices[0].paused && s.relay == RelayState::Off).then_some(()))
        .await;
    loop {
        if let Got::Relay(FromRelay::Offline { key }) = phone.next().await
            && key == floon
        {
            break;
        }
    }

    // Connected again, it reaches floon as before.
    devices.pause(device, false);
    phone.until_online().await;
    phone.handshake(None).await;
    phone.initialize().await;

    // Removed, it can no longer reach floon.
    devices.remove(state.borrow().devices[0].id.clone());
    state_until(&mut state, |s| s.devices.is_empty().then_some(())).await;
    loop {
        if let Got::Relay(FromRelay::Offline { key }) = phone.next().await
            && key == floon
        {
            break;
        }
    }
    phone.send_frame(&[4, 0]).await;
    assert!(matches!(phone.next().await, Got::Relay(FromRelay::Offline { .. })));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_without_the_code_cannot_pair() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = format!("ws://{}", listener.local_addr().unwrap());
    tokio::spawn(relay::serve(listener, relay::Config::default()));
    let dir = tempfile::tempdir().unwrap();
    let started = engine::start(Saved::default(), None, dir.path());
    let options = remote::Options {
        relay: relay.clone(),
        folder: dir.path().join("remote"),
        sync_identity: dir.path().join("sync-identity"),
        name: "test floon".into(),
    };
    let _remote = remote::start(options, started.handle.clone(), started.screens.clone()).unwrap();
    let devices = DeviceManager::connect(&started.handle);
    let mut state = devices.devices();
    devices.pair();
    let link = state_until(&mut state, |s| {
        (s.relay == RelayState::Connected)
            .then(|| s.invite.as_ref().map(|i| i.link.clone()))
            .flatten()
    })
    .await;
    let floon = Key::from_text(link.split('.').nth(3).unwrap()).unwrap();

    // Without the token, the relay does not let it through.
    let mut phone = Phone::connect(&relay, wire::random(), floon).await;
    phone.tell(&ToRelay::Pair { floon, token: wire::pairing_token(&[0; 32]) }).await;
    assert!(matches!(phone.next().await, Got::Relay(FromRelay::Error { .. })));
    phone.send_frame(&[2, 0]).await;
    assert!(matches!(phone.next().await, Got::Relay(FromRelay::Offline { .. })));
    assert!(state.borrow().asking.is_none());
}

/// A phone paired with a floon that runs, its workspace heard.
struct Paired {
    phone: Phone,
    workspace: serde_json::Value,
    _floon: (engine::Started, remote::Remote, DeviceManager, tempfile::TempDir),
}

async fn paired() -> Paired {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = format!("ws://{}", listener.local_addr().unwrap());
    tokio::spawn(relay::serve(listener, relay::Config::default()));
    let dir = tempfile::tempdir().unwrap();
    let started = engine::start(Saved::default(), None, dir.path());
    let options = remote::Options {
        relay: relay.clone(),
        folder: dir.path().join("remote"),
        sync_identity: dir.path().join("sync-identity"),
        name: "test floon".into(),
    };
    let remote = remote::start(options, started.handle.clone(), started.screens.clone()).unwrap();
    let devices = DeviceManager::connect(&started.handle);
    let mut state = devices.devices();
    devices.pair();
    let link = state_until(&mut state, |s| {
        (s.relay == RelayState::Connected)
            .then(|| s.invite.as_ref().map(|i| i.link.clone()))
            .flatten()
    })
    .await;
    let parts: Vec<&str> = link.split_once('#').unwrap().1.split('.').collect();
    let floon = Key::from_text(parts[2]).unwrap();
    let psk: [u8; 32] = URL_SAFE_NO_PAD.decode(parts[3]).unwrap().try_into().unwrap();
    let mut phone = Phone::connect(&relay, wire::random(), floon).await;
    phone.tell(&ToRelay::Pair { floon, token: wire::pairing_token(&psk) }).await;
    phone.until_online().await;
    phone.handshake(Some(&psk)).await;
    state_until(&mut state, |s| s.asking.clone()).await;
    devices.answer(true);
    phone.hear().await;
    phone.initialize().await;
    let workspace = phone.workspace().await;
    Paired { phone, workspace, _floon: (started, remote, devices, dir) }
}

/// A web app that answers every request with `hello`.
async fn web_app() -> u16 {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0; 1024];
            let _ = stream.read(&mut request).await;
            let answer = "HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello";
            let _ = stream.write_all(answer.as_bytes()).await;
        }
    });
    port
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_opens_a_projects_web_app_through_floon() {
    let Paired { mut phone, workspace, _floon } = paired().await;
    let project = workspace["projects"][0]["id"].as_str().unwrap().to_owned();
    let port = web_app().await;

    // The owner sets the project's web app, from the phone.
    let preview = serde_json::json!({ "address": format!("localhost:{port}"), "enabled": true });
    let set = serde_json::json!({ "project": project, "preview": preview });
    assert!(phone.call("project.set_preview", set).await["result"].is_object());

    // A connection without the browser's key is not opened.
    phone.tunnel(1, 6, project.as_bytes()).await;
    loop {
        let message = phone.hear_bytes().await;
        if message.first() == Some(&0) {
            assert_eq!((message[1], &message[2..6]), (5, &6u32.to_be_bytes()[..]));
            break;
        }
    }

    // The browser's connection, with its key, asks for the page, and gets it.
    let opened = format!("{project} q7Hx2mVt9LpB4nRk8sWc3e");
    let proven = "Proxy-Authorization: Basic Zmxvb246cTdIeDJtVnQ5THBCNG5SazhzV2MzZQ==\r\n";
    phone.tunnel(1, 7, opened.as_bytes()).await;
    let request =
        format!("GET http://localhost:{port}/ HTTP/1.1\r\nHost: localhost:{port}\r\n{proven}\r\n");
    phone.tunnel(2, 7, request.as_bytes()).await;
    let mut answer = Vec::new();
    loop {
        let message = phone.hear_bytes().await;
        if message.first() != Some(&0) {
            continue;
        }
        let (op, stream, payload) = (message[1], &message[2..6], &message[6..]);
        assert_eq!(stream, 7u32.to_be_bytes());
        match op {
            2 => answer.extend_from_slice(payload),
            3 => assert_eq!(payload, u32::try_from(request.len()).unwrap().to_be_bytes()),
            other => panic!("tunnel op {other}"),
        }
        // The browser's connection stays open for its next request: the
        // web app's own `Connection: close` is not the browser's.
        if answer.ends_with(b"hello") {
            break;
        }
    }
    let answer = String::from_utf8(answer).unwrap();
    assert!(answer.starts_with("HTTP/1.1 200") && answer.ends_with("hello"), "{answer}");

    // A server the project does not allow is refused, and the phone told.
    phone.tunnel(1, 8, opened.as_bytes()).await;
    let request = format!("GET http://localhost:1/ HTTP/1.1\r\nHost: localhost:1\r\n{proven}\r\n");
    phone.tunnel(2, 8, request.as_bytes()).await;
    loop {
        let message = phone.hear_bytes().await;
        if message.first() == Some(&b'{') {
            let message: serde_json::Value = serde_json::from_slice(&message).unwrap();
            if message["method"] == "project.preview_refused"
                && message["params"]["origin"] == "http://localhost:1"
            {
                break;
            }
        }
    }
}

/// What a join link holds: floon's key and the secret.
fn read_link(link: &str) -> (Key, [u8; 32]) {
    let parts: Vec<&str> = link.split_once('#').unwrap().1.split('.').collect();
    let psk = URL_SAFE_NO_PAD.decode(parts[3]).unwrap().try_into().unwrap();
    (Key::from_text(parts[2]).unwrap(), psk)
}

/// The next event of the owner's client that `pick` takes.
async fn owner_hears<T>(
    events: &mut tokio::sync::mpsc::UnboundedReceiver<protocol::Event>,
    pick: impl Fn(protocol::Event) -> Option<T>,
) -> T {
    timeout(WAIT, async {
        loop {
            if let Some(found) = pick(events.recv().await.unwrap()) {
                return found;
            }
        }
    })
    .await
    .expect("the expected event")
}

/// A phone's next message from floon that `pick` takes.
async fn phone_hears<T>(phone: &mut Phone, pick: impl Fn(&serde_json::Value) -> Option<T>) -> T {
    loop {
        let message = phone.hear().await;
        assert_ne!(message["method"], "workspace.changed", "a guest told the workspace");
        if let Some(found) = pick(&message) {
            return found;
        }
    }
}

/// Connects the phone with `secret` again until the relay keeps it from
/// `floon`, which forgets it soon.
async fn kept_out(relay: &str, secret: [u8; 32], floon: Key) {
    timeout(WAIT, async {
        loop {
            let mut phone = Phone::connect(relay, secret, floon).await;
            phone.tell(&ToRelay::Watch { keys: vec![floon] }).await;
            if matches!(phone.next().await, Got::Relay(FromRelay::Offline { .. })) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("kept out");
}

/// A guest's phone joins through `link`, saying it is `person`; the owner
/// lets it in. Returns the phone, welcomed.
async fn join(
    relay: &str,
    link: &str,
    person: &str,
    owner: &mut engine::Client,
) -> (Phone, [u8; 32]) {
    let (floon, psk) = read_link(link);
    let secret = wire::random();
    let mut phone = Phone::connect(relay, secret, floon).await;
    phone.tell(&ToRelay::Pair { floon, token: wire::pairing_token(&psk) }).await;
    phone.until_online().await;
    let hello = format!(r#"{{"name":"Pixel","platform":"android","person":"{person}"}}"#);
    let code = phone.handshake_saying(Some(&psk), &hello).await;
    let ask = owner_hears(&mut owner.events, |event| match event {
        protocol::Event::Sharing { asks, .. } => asks.iter().find_map(|ask| match &ask.kind {
            protocol::AskKind::Join { name, code: shown, .. } if name == person => {
                assert_eq!(shown, &code);
                Some(ask.id)
            }
            _ => None,
        }),
        _ => None,
    })
    .await;
    owner.connection.send(protocol::Command::Allow { ask });
    assert_eq!(phone.hear().await, serde_json::json!({ "pairing": "allowed" }));
    phone.initialize().await;
    // The sessions shared are told unasked, first now: the test reads them.
    phone
        .say(&serde_json::json!({
            "jsonrpc": "2.0", "id": 1, "method": "events.subscribe",
            "params": { "events": ["sharing.unshared"] },
        }))
        .await;
    (phone, secret)
}

#[tokio::test(flavor = "multi_thread")]
async fn guests_join_a_session_through_its_link_and_leave_when_removed() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = format!("ws://{}", listener.local_addr().unwrap());
    tokio::spawn(relay::serve(listener, relay::Config::default()));
    let dir = tempfile::tempdir().unwrap();
    let mut started = engine::start(Saved::default(), None, dir.path());
    let options = remote::Options {
        relay: relay.clone(),
        folder: dir.path().join("remote"),
        sync_identity: dir.path().join("sync-identity"),
        name: "test floon".into(),
    };
    let _remote = remote::start(options, started.handle.clone(), started.screens.clone()).unwrap();
    let devices = DeviceManager::connect(&started.handle);
    let pane = owner_hears(&mut started.client.events, |event| match event {
        protocol::Event::Model { workspace, view } => view.focused_pane(&workspace),
        _ => None,
    })
    .await;

    // The owner shares the session; floon makes its link and goes to the
    // relay for it.
    engine::testing::start_agent(&mut started.client, dir.path(), pane).await;
    let owner = &mut started.client;
    owner.connection.send(protocol::Command::Share { pane });
    let link = owner_hears(&mut owner.events, |event| match event {
        protocol::Event::Sharing { invites, .. } => invites.first()?.link.clone(),
        _ => None,
    })
    .await;
    assert!(link.starts_with("https://floon.dev/join#1."), "{link}");
    let mut state = devices.devices();
    state_until(&mut state, |s| (s.relay == RelayState::Connected).then_some(())).await;

    // Ana joins, and sees that session alone, without the workspace.
    let (mut ana, ana_secret) = join(&relay, &link, "Ana", owner).await;
    let sessions = phone_hears(&mut ana, |message| {
        (message["method"] == "sharing.shared").then(|| message["params"]["sessions"].clone())
    })
    .await;
    assert_eq!(sessions[0]["pane"], pane.to_string());
    assert_eq!(sessions[0]["guests"][0]["name"], "Ana");

    // The same link lets Ben in too.
    let (mut ben, _) = join(&relay, &link, "Ben", owner).await;
    phone_hears(&mut ben, |message| (message["method"] == "sharing.shared").then_some(())).await;
    // Paired phones of the owner's list are the owner's alone.
    assert_eq!(state.borrow().devices.len(), 0);

    // Removed, Ana is told why, and her phone can no longer reach floon.
    let ana_person = sessions[0]["guests"][0]["person"].as_str().unwrap().parse().unwrap();
    owner.connection.send(protocol::Command::RemoveGuest { pane, person: ana_person });
    let why = phone_hears(&mut ana, |message| {
        (message["method"] == "sharing.unshared").then(|| message["params"]["why"].clone())
    })
    .await;
    assert_eq!(why, "removed");
    // In no session, she is told so; floon ends her session and forgets
    // her phone: back later, the relay does not let her reach floon.
    let sessions = phone_hears(&mut ana, |message| {
        (message["method"] == "sharing.shared").then(|| message["params"]["sessions"].clone())
    })
    .await;
    assert_eq!(sessions, serde_json::json!([]));
    let floon = ana.floon;
    drop(ana);
    kept_out(&relay, ana_secret, floon).await;

    // Ben stays in.
    let prompt = serde_json::json!({ "pane": pane, "text": "hi" });
    let refused = ben.call("agent.prompt", prompt).await["error"]["data"]["kind"].take();
    assert_eq!(refused, "not_allowed");
}

/// A floon that runs, with a relay of its own.
struct Floon {
    relay: String,
    started: engine::Started,
    remote: remote::Remote,
    devices: DeviceManager,
    /// The pane of the project floon starts with.
    pane: model::PaneId,
    dir: tempfile::TempDir,
}

async fn floon() -> Floon {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = format!("ws://{}", listener.local_addr().unwrap());
    tokio::spawn(relay::serve(listener, relay::Config::default()));
    let dir = tempfile::tempdir().unwrap();
    let mut started = engine::start(Saved::default(), None, dir.path());
    let options = remote::Options {
        relay: relay.clone(),
        folder: dir.path().join("remote"),
        sync_identity: dir.path().join("sync-identity"),
        name: "test floon".into(),
    };
    let remote = remote::start(options, started.handle.clone(), started.screens.clone()).unwrap();
    let devices = DeviceManager::connect(&started.handle);
    let pane = owner_hears(&mut started.client.events, |event| match event {
        protocol::Event::Model { workspace, view } => view.focused_pane(&workspace),
        _ => None,
    })
    .await;
    Floon { relay, started, remote, devices, pane, dir }
}

/// Shares `pane`, which runs an agent, from floon's own interface; the
/// link, once floon made it.
async fn share(owner: &mut engine::Client, pane: model::PaneId) -> String {
    owner.connection.send(protocol::Command::Share { pane });
    owner_hears(&mut owner.events, |event| match event {
        protocol::Event::Sharing { invites, .. } => {
            invites.iter().find(|invite| invite.pane == pane)?.link.clone()
        }
        _ => None,
    })
    .await
}

/// The owner's `phone` asks to stop the agent of a pane that isn't, and
/// hears that there is none: floon took what came before.
async fn answered(phone: &mut Phone) {
    let pane = serde_json::json!({ "pane": model::PaneId::new() });
    let answer = phone.call("agent.interrupt", pane).await;
    assert_eq!(answer["error"]["data"]["kind"], "no_agent", "{answer}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_join_link_stays_good_after_the_owners_phone_opened_it() {
    let Floon { relay, mut started, remote: _remote, devices, pane, dir } = floon().await;
    let mut state = devices.devices();
    devices.pair();
    let link = state_until(&mut state, |s| {
        (s.relay == RelayState::Connected)
            .then(|| s.invite.as_ref().map(|i| i.link.clone()))
            .flatten()
    })
    .await;
    let (floon, psk) = read_link(&link);
    let mut phone = Phone::connect(&relay, wire::random(), floon).await;
    phone.tell(&ToRelay::Pair { floon, token: wire::pairing_token(&psk) }).await;
    phone.until_online().await;
    phone.handshake(Some(&psk)).await;
    state_until(&mut state, |s| s.asking.clone()).await;
    devices.answer(true);
    phone.hear().await;
    phone.initialize().await;

    // The owner's phone opens the session's join link, once floon is done
    // registering it: it does not join its owner's session.
    engine::testing::start_agent(&mut started.client, dir.path(), pane).await;
    let link = share(&mut started.client, pane).await;
    answered(&mut phone).await;
    let (_, join_psk) = read_link(&link);
    phone.tell(&ToRelay::Pair { floon, token: wire::pairing_token(&join_psk) }).await;
    phone.knock(Some(&join_psk), r#"{"name":"Test phone","platform":"test"}"#).await;
    // floon answers what the phone asks next only after it took that.
    answered(&mut phone).await;

    // The link lets a guest in still.
    let (mut ana, _) = join(&relay, &link, "Ana", &mut started.client).await;
    phone_hears(&mut ana, |message| (message["method"] == "sharing.shared").then_some(())).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_guest_removed_while_away_is_told_on_coming_back_and_forgotten() {
    let Floon { relay, mut started, remote: _remote, pane, dir, .. } = floon().await;
    engine::testing::start_agent(&mut started.client, dir.path(), pane).await;
    let link = share(&mut started.client, pane).await;
    let (mut ana, secret) = join(&relay, &link, "Ana", &mut started.client).await;
    let person: model::PersonId = phone_hears(&mut ana, |message| {
        let guest = &message["params"]["sessions"][0]["guests"][0]["person"];
        guest.as_str().map(|person| person.parse().unwrap())
    })
    .await;
    let floon = ana.floon;
    let online = |online: bool| {
        move |event| match event {
            protocol::Event::Sharing { presence, .. } => {
                (presence.online.contains(&person) == online).then_some(())
            }
            _ => None,
        }
    };
    owner_hears(&mut started.client.events, online(true)).await;
    drop(ana);
    owner_hears(&mut started.client.events, online(false)).await;
    started.client.connection.send(protocol::Command::RemoveGuest { pane, person });

    // Back, her phone is let in to be told she is in no session.
    let mut ana = Phone::connect(&relay, secret, floon).await;
    ana.tell(&ToRelay::Watch { keys: vec![floon] }).await;
    ana.until_online().await;
    ana.handshake(None).await;
    ana.initialize().await;
    let sessions = phone_hears(&mut ana, |message| {
        (message["method"] == "sharing.shared").then(|| message["params"]["sessions"].clone())
    })
    .await;
    assert_eq!(sessions, serde_json::json!([]));

    // Then floon forgets her phone, which reaches it no more.
    loop {
        if let Got::Relay(FromRelay::Offline { key }) = ana.next().await
            && key == floon
        {
            break;
        }
    }
    drop(ana);
    let mut ana = Phone::connect(&relay, secret, floon).await;
    ana.tell(&ToRelay::Watch { keys: vec![floon] }).await;
    assert!(matches!(ana.next().await, Got::Relay(FromRelay::Offline { .. })));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_owner_learns_when_the_relay_keeps_no_more_invites() {
    let Floon { mut started, remote: _remote, devices, pane, dir, .. } = floon().await;
    let owner = &mut started.client;
    for _ in 1..protocol::MOST_INVITES {
        owner.connection.send(protocol::Command::SplitPane {
            pane,
            axis: model::Axis::Vertical,
            launch: None,
        });
    }
    let panes = owner_hears(&mut owner.events, |event| match event {
        protocol::Event::Model { workspace, .. } => {
            let panes: Vec<_> = workspace.panes().map(|pane| pane.id).collect();
            (panes.len() == protocol::MOST_INVITES).then_some(panes)
        }
        _ => None,
    })
    .await;
    for pane in &panes {
        engine::testing::start_agent(owner, dir.path(), *pane).await;
    }
    // Invites closed stay at the relay until they expire there.
    for pane in &panes {
        share(owner, *pane).await;
    }
    for pane in &panes {
        owner.connection.send(protocol::Command::StopSharing { pane: *pane });
    }
    for pane in &panes {
        share(owner, *pane).await;
    }
    let problem = state_until(&mut devices.devices(), |s| s.problem.clone()).await;
    assert!(problem.contains("relay keeps at most"), "{problem}");
}
