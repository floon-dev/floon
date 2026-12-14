//! A guest's floon joins a session shared by another floon, end to end:
//! a relay, the owner's engine and remote service, and the guest.

use std::time::Duration;

use e2e::{hello::DeviceHello, link::Link};
use guest::{Connection, End, GuestKey, Incoming, To};
use protocol::{
    AskKind, Command, Event,
    wire::{ClientMessage, ServerMessage},
};
use store::Saved;
use tokio::{net::TcpListener, time::timeout};

const WAIT: Duration = Duration::from_secs(10);

/// The next event of the owner's client that `pick` takes.
async fn owner_hears<T>(client: &mut engine::Client, pick: impl Fn(Event) -> Option<T>) -> T {
    timeout(WAIT, async {
        loop {
            if let Some(found) = pick(client.events.recv().await.unwrap()) {
                return found;
            }
        }
    })
    .await
    .expect("the expected event")
}

/// What the guest is told next that `pick` takes.
async fn guest_hears<T>(guest: &mut Connection, pick: impl Fn(Incoming) -> Option<T>) -> T {
    timeout(WAIT, async {
        loop {
            if let Some(found) = pick(guest.incoming.recv().await.unwrap()) {
                return found;
            }
        }
    })
    .await
    .expect("the expected message")
}

fn hello() -> DeviceHello {
    DeviceHello { name: "laptop".into(), platform: "linux".into(), person: Some("Ana".into()) }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_guest_joins_with_the_link_is_let_in_and_comes_back_without_it() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = format!("ws://{}", listener.local_addr().unwrap());
    tokio::spawn(relay::serve(listener, relay::Config::default()));
    let dir = tempfile::tempdir().unwrap();
    let mut started = engine::start(Saved::default(), None, dir.path());
    let options = remote::Options {
        relay: relay.clone(),
        folder: dir.path().join("remote"),
        name: "Jo's floon".into(),
    };
    let _remote = remote::start(options, started.handle.clone(), started.screens.clone()).unwrap();
    let owner = &mut started.client;
    let pane = owner_hears(owner, |event| match event {
        Event::Model { workspace, view } => view.focused_pane(&workspace),
        _ => None,
    })
    .await;

    owner.connection.send(Command::Share { pane });
    let link = owner_hears(owner, |event| match event {
        Event::Sharing { invites, .. } => invites.first()?.link.clone(),
        _ => None,
    })
    .await;
    let link = Link::read(&link).expect("a join link");

    // The guest asks; the owner sees the same code, and lets them in.
    let key = GuestKey::new(relay::wire::new_secret());
    let mut guest = Connection::start(To::Join(link), key.clone(), hello());
    let code = guest_hears(&mut guest, |incoming| match incoming {
        Incoming::Asking { code } => Some(code),
        other => panic!("{other:?}"),
    })
    .await;
    let ask = owner_hears(owner, |event| match event {
        Event::Sharing { asks, .. } => asks.iter().find_map(|ask| match &ask.kind {
            AskKind::Join { name, code: shown, .. } if name == "Ana" => {
                assert_eq!(shown, &code);
                Some(ask.id)
            }
            _ => None,
        }),
        _ => None,
    })
    .await;
    owner.connection.send(Command::Allow { ask });
    let floon = guest_hears(&mut guest, |incoming| match incoming {
        Incoming::Welcome { floon } => Some(floon),
        _ => None,
    })
    .await;
    assert_eq!(floon, "Jo's floon");
    let shared = guest_hears(&mut guest, |incoming| match incoming {
        Incoming::Message(message) => match *message {
            ServerMessage::Event(Event::Shared { sessions }) => Some(sessions),
            _ => None,
        },
        Incoming::Ended(end) => panic!("{end:?}"),
        _ => None,
    })
    .await;
    assert_eq!(shared.len(), 1);
    assert_eq!(shared[0].pane, pane);

    // Gone and back, without the link: floon knows the guest.
    drop(guest);
    let floon_key = Link::read(
        &owner_hears(owner, |event| match event {
            Event::Sharing { invites, .. } => invites.first()?.link.clone(),
            _ => None,
        })
        .await,
    )
    .unwrap()
    .floon;
    let mut guest =
        Connection::start(To::Back { relay: relay.clone(), floon: floon_key }, key, hello());
    guest_hears(&mut guest, |incoming| match incoming {
        Incoming::Welcome { .. } => Some(()),
        Incoming::Ended(end) => panic!("{end:?}"),
        _ => None,
    })
    .await;

    // Leaving, the guest's session ends.
    guest.send(ClientMessage::Request {
        id: protocol::RequestId(1),
        command: Command::Leave { pane },
    });
    let end = guest_hears(&mut guest, |incoming| match incoming {
        Incoming::Ended(end) => Some(end),
        _ => None,
    })
    .await;
    assert_eq!(end, End::Out);
}

/// Waits until the guest's state holds what `done` looks for.
async fn state_until<T>(
    state: &mut tokio::sync::watch::Receiver<std::sync::Arc<guest::GuestState>>,
    done: impl Fn(&guest::GuestState) -> Option<T>,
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
async fn the_guests_floon_joins_shows_the_screen_and_comes_back_after_a_restart() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = format!("ws://{}", listener.local_addr().unwrap());
    tokio::spawn(relay::serve(listener, relay::Config::default()));
    let dir = tempfile::tempdir().unwrap();
    let mut started = engine::start(Saved::default(), None, dir.path());
    let options = remote::Options {
        relay: relay.clone(),
        folder: dir.path().join("remote"),
        name: "jo-laptop".into(),
    };
    let _remote = remote::start(options, started.handle.clone(), started.screens.clone()).unwrap();
    let owner = &mut started.client;
    let (pane, project) = owner_hears(owner, |event| match event {
        Event::Model { workspace, view } => {
            let pane = view.focused_pane(&workspace)?;
            Some((pane, workspace.find_pane(pane)?.0.id))
        }
        _ => None,
    })
    .await;
    owner.connection.send(Command::Share { pane });
    let link = owner_hears(owner, |event| match event {
        Event::Sharing { invites, .. } => invites.first()?.link.clone(),
        _ => None,
    })
    .await;

    let folder = dir.path().join("guest");
    let options = guest::Options { folder: folder.clone(), device: "ana-laptop".into() };
    let handle = guest::start(options.clone()).unwrap();
    let mut state = handle.state();
    handle.join(link, " Ana ".into());
    let code = state_until(&mut state, |s| match &s.joining {
        Some(guest::Joining::Asking { code }) => Some(code.clone()),
        _ => None,
    })
    .await;
    let ask = owner_hears(owner, |event| match event {
        Event::Sharing { asks, .. } => asks.iter().find_map(|ask| match &ask.kind {
            AskKind::Join { name, code: shown, device, .. } if name == "Ana" => {
                assert_eq!((shown, device.as_str()), (&code, "ana-laptop"));
                Some(ask.id)
            }
            _ => None,
        }),
        _ => None,
    })
    .await;
    owner.connection.send(Command::Allow { ask });
    let floon = state_until(&mut state, |s| {
        let floon = s.floons.first()?;
        (s.joining.is_none() && floon.online && !floon.sessions.is_empty()).then(|| floon.key)
    })
    .await;
    assert_eq!(state.borrow().me.as_deref(), Some("Ana"));
    assert_eq!(state.borrow().floons[0].name, "jo-laptop");

    // Watched, the session's screen comes.
    let mut changes = handle.screens().changes();
    handle.watch_screens(floon, vec![pane]);
    timeout(WAIT, async {
        while handle.screens().screen(pane).is_none() {
            changes.changed().await.unwrap();
        }
    })
    .await
    .expect("the screen");

    // The project's web app, shared: it opens on this computer, through
    // the owner's floon.
    let (web_app, asked) = web_app().await;
    let preview = model::Preview {
        address: format!("localhost:{}/admin", web_app.port()).parse().unwrap(),
        also: vec![],
        enabled: true,
    };
    owner.connection.send(Command::SetProjectPreview { project, preview: Some(preview) });
    owner.connection.send(Command::ShareWebApp { pane, shared: true });
    let address = state_until(&mut state, |s| {
        let floon = s.floons.first()?;
        floon.web_app(floon.sessions.first()?).map(str::to_owned)
    })
    .await;
    assert!(address.starts_with("http://127.0.0.1:") && address.ends_with("/admin"));
    let answer = get(&address).await;
    assert!(answer.starts_with("HTTP/1.1 200") && answer.ends_with("hello"), "{answer}");
    let request = timeout(WAIT, asked).await.unwrap().unwrap();
    assert!(request.starts_with("get /admin http/1.1"), "{request}");
    assert!(request.contains(&format!("host: localhost:{}", web_app.port())), "{request}");
    // Not shared any more, it closes.
    owner.connection.send(Command::ShareWebApp { pane, shared: false });
    state_until(&mut state, |s| s.floons.first()?.web_apps.is_empty().then_some(())).await;
    assert!(tokio::net::TcpStream::connect(address_of(&address)).await.is_err());

    // A guest's floon started again connects by itself.
    drop(handle);
    let handle = guest::start(options).unwrap();
    let mut state = handle.state();
    state_until(&mut state, |s| {
        let floon = s.floons.first()?;
        (floon.online && floon.sessions.len() == 1).then_some(())
    })
    .await;

    // Removed, the guest is told, and forgets the floon.
    let person = state.borrow().floons[0].sessions[0].guests[0].person;
    owner.connection.send(Command::RemoveGuest { pane, person });
    let told = state_until(&mut state, |s| {
        (s.floons.is_empty()).then(|| s.notices.last().map(|n| n.text.clone()))
    })
    .await;
    assert!(told.is_some_and(|text| text.starts_with("Removed from")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_left_while_its_floon_is_away_is_left_once_it_is_back() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = format!("ws://{}", listener.local_addr().unwrap());
    tokio::spawn(relay::serve(listener, relay::Config::default()));
    let dir = tempfile::tempdir().unwrap();
    let mut started = engine::start(Saved::default(), None, dir.path());
    let options = remote::Options {
        relay: relay.clone(),
        folder: dir.path().join("remote"),
        name: "jo-laptop".into(),
    };
    let remote =
        remote::start(options.clone(), started.handle.clone(), started.screens.clone()).unwrap();
    let owner = &mut started.client;
    let pane = owner_hears(owner, |event| match event {
        Event::Model { workspace, view } => view.focused_pane(&workspace),
        _ => None,
    })
    .await;
    owner.connection.send(Command::Share { pane });
    let link = owner_hears(owner, |event| match event {
        Event::Sharing { invites, .. } => invites.first()?.link.clone(),
        _ => None,
    })
    .await;

    let folder = dir.path().join("guest");
    let guest_options = guest::Options { folder, device: "ana-laptop".into() };
    let handle = guest::start(guest_options.clone()).unwrap();
    let mut state = handle.state();
    handle.join(link, "Ana".into());
    let ask = owner_hears(owner, |event| match event {
        Event::Sharing { asks, .. } => asks.first().map(|ask| ask.id),
        _ => None,
    })
    .await;
    owner.connection.send(Command::Allow { ask });
    let floon = state_until(&mut state, |s| {
        let floon = s.floons.first()?;
        (floon.online && !floon.sessions.is_empty()).then_some(floon.key)
    })
    .await;

    // The owner's floon goes away; the guest leaves meanwhile, and so,
    // as far as it sees, even started again.
    drop(remote);
    state_until(&mut state, |s| (!s.floons.first()?.online).then_some(())).await;
    handle.send(floon, Command::Leave { pane });
    let told = state_until(&mut state, |s| {
        s.floons.is_empty().then(|| s.notices.last().map(|n| n.text.clone()))
    })
    .await;
    assert!(told.is_some_and(|text| text.starts_with("You left")), "the guest is told");
    drop(handle);
    let handle = guest::start(guest_options).unwrap();
    let mut state = handle.state();
    assert!(state.borrow_and_update().floons.is_empty());

    // Back, the owner's floon hears of it, and the guest forgets it.
    let _remote = remote::start(options, started.handle.clone(), started.screens.clone()).unwrap();
    let owner = &mut started.client;
    owner_hears(owner, |event| match event {
        Event::Model { workspace, .. } => {
            let share = workspace.find_pane(pane)?.2.share.as_ref();
            share.is_none_or(|share| share.guests.is_empty()).then_some(())
        }
        _ => None,
    })
    .await;
    let path = dir.path().join("guest").join("joined.json");
    timeout(WAIT, async {
        while std::fs::read_to_string(&path).unwrap().contains("jo-laptop") {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the guest forgets the floon");
    assert!(state.borrow().floons.is_empty());
}

/// A web app on this computer that answers `hello` once, and tells the
/// request it got, in lower case.
async fn web_app() -> (std::net::SocketAddr, tokio::sync::oneshot::Receiver<String>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (tell, asked) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = vec![0; 4096];
        let read = socket.read(&mut request).await.unwrap();
        let _ = tell.send(String::from_utf8_lossy(&request[..read]).to_lowercase());
        let answer = "HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: close\r\n\r\nhello";
        socket.write_all(answer.as_bytes()).await.unwrap();
    });
    (address, asked)
}

/// `http://host:port/...`'s `host:port`.
fn address_of(url: &str) -> &str {
    url.trim_start_matches("http://").split('/').next().unwrap()
}

/// What a browser gets at `url`, whole.
async fn get(url: &str) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let host = address_of(url);
    let path = &url["http://".len() + host.len()..];
    let mut socket = tokio::net::TcpStream::connect(host).await.unwrap();
    let request = format!("GET {path} HTTP/1.1\r\nhost: {host}\r\nconnection: close\r\n\r\n");
    socket.write_all(request.as_bytes()).await.unwrap();
    let mut answer = String::new();
    timeout(WAIT, socket.read_to_string(&mut answer)).await.unwrap().unwrap();
    answer
}
