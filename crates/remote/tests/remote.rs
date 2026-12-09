//! floon's side of working from a phone, end to end: a relay, an engine
//! and the remote service, with a phone written here as the app works.

use std::{sync::Arc, time::Duration};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use futures::{SinkExt, StreamExt};
use protocol::wire::{ClientMessage, Hello, PROTOCOL_VERSION, ServerMessage};
use relay::wire::{self, FromRelay, Key, ToRelay};
use remote::RemoteState;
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
        let len = state
            .write_message(br#"{"name":"Test phone","platform":"test"}"#, &mut first[1..])
            .unwrap();
        first.truncate(len + 1);
        self.send_frame(&first).await;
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

    async fn send_frame(&mut self, body: &[u8]) {
        let frame = wire::frame(&self.floon, body);
        self.socket.send(Message::Binary(frame.into())).await.unwrap();
    }

    /// Sends a message, in one part.
    async fn say(&mut self, message: &ClientMessage) {
        let mut plain = vec![0];
        plain.extend(serde_json::to_vec(message).unwrap());
        let mut frame = vec![4; plain.len() + 17];
        let len = self.channel.as_mut().unwrap().write_message(&plain, &mut frame[1..]).unwrap();
        frame.truncate(len + 1);
        self.send_frame(&frame).await;
    }

    /// The next message from floon, its parts joined.
    async fn hear(&mut self) -> serde_json::Value {
        let mut message = Vec::new();
        loop {
            let Got::Frame(body) = self.next().await else { continue };
            assert_eq!(body[0], 4);
            let mut plain = vec![0; body.len()];
            let len = self.channel.as_mut().unwrap().read_message(&body[1..], &mut plain).unwrap();
            message.extend_from_slice(&plain[1..len]);
            if plain[0] == 0 {
                return serde_json::from_slice(&message).unwrap();
            }
        }
    }

    /// Says hello in the protocol; floon's welcome.
    async fn hello(&mut self) -> ServerMessage {
        let hello = Hello {
            protocol: PROTOCOL_VERSION,
            client: "test".into(),
            version: "1".into(),
            sessions_on_request: false,
        };
        self.say(&ClientMessage::Hello(hello)).await;
        serde_json::from_value(self.hear().await).unwrap()
    }
}

/// Waits until the remote state holds what `done` looks for.
async fn state_until<T>(
    state: &mut watch::Receiver<Arc<RemoteState>>,
    done: impl Fn(&RemoteState) -> Option<T>,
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
        name: "test floon".into(),
    };
    let handle = remote::start(options, started.handle.clone(), started.screens.clone()).unwrap();
    let mut state = handle.state();
    assert_eq!(state.borrow().relay, remote::RelayState::Off);

    // floon shows a code; the phone reads what it holds.
    handle.pair();
    let link = state_until(&mut state, |s| {
        (s.relay == remote::RelayState::Connected)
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
    handle.decide(true);
    assert_eq!(phone.hear().await, serde_json::json!({ "pairing": "allowed" }));
    assert!(matches!(phone.hello().await, ServerMessage::Welcome { .. }));
    let model = phone.hear().await;
    assert_eq!(model["event"]["type"], "model");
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
    assert!(matches!(phone.hello().await, ServerMessage::Welcome { .. }));

    // Disconnected, it stays paired but cannot reach floon, which leaves
    // the relay: no phone it lets in remains.
    let key = state.borrow().devices[0].key;
    handle.pause(key, true);
    state_until(&mut state, |s| {
        (s.devices[0].paused && s.relay == remote::RelayState::Off).then_some(())
    })
    .await;
    loop {
        if let Got::Relay(FromRelay::Offline { key }) = phone.next().await
            && key == floon
        {
            break;
        }
    }

    // Connected again, it reaches floon as before.
    handle.pause(key, false);
    phone.until_online().await;
    phone.handshake(None).await;
    assert!(matches!(phone.hello().await, ServerMessage::Welcome { .. }));

    // Removed, it can no longer reach floon.
    handle.remove(state.borrow().devices[0].key);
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
        name: "test floon".into(),
    };
    let handle = remote::start(options, started.handle.clone(), started.screens.clone()).unwrap();
    let mut state = handle.state();
    handle.pair();
    let link = state_until(&mut state, |s| {
        (s.relay == remote::RelayState::Connected)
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
