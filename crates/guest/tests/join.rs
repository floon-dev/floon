//! A guest's floon joins a session shared by another floon, end to end:
//! a relay, the owners' engines and remote services, and the guest.

use std::{sync::Arc, time::Duration};

use e2e::{hello::DeviceHello, link::Link};
use engine::testing::Visitor;
use guest::{Connection, End, GuestKey, Incoming, RelayLink, To};
use model::{Axis, PaneId, ProjectId};
use protocol::{
    AskId, AskKind, Command, Event, FloonId, Joining, PaneInput, VisitRequest, Visits,
    wire::{ClientMessage, ServerMessage},
};
use store::Saved;
use tokio::{net::TcpListener, sync::watch, time::timeout};

const WAIT: Duration = Duration::from_secs(10);

/// A relay on this computer; its address.
async fn relay() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = format!("ws://{}", listener.local_addr().unwrap());
    tokio::spawn(relay::serve(listener, relay::Config::default()));
    relay
}

/// An owner's floon: its engine, and its remote service at the relay.
struct Owner {
    started: engine::Started,
    options: remote::Options,
    remote: Option<remote::Remote>,
    /// Panes running a stand-in agent.
    agents: Vec<PaneId>,
    dir: tempfile::TempDir,
}

impl Owner {
    fn start(relay: &str, name: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let started = engine::start(Saved::default(), None, dir.path());
        let options = remote::Options {
            relay: relay.to_owned(),
            folder: dir.path().join("remote"),
            sync_identity: dir.path().join("sync-identity"),
            name: name.into(),
        };
        let mut owner = Self { started, options, remote: None, agents: Vec::new(), dir };
        owner.come_back();
        owner
    }

    /// Its remote service stops: the floon is offline for its guests.
    fn go_away(&mut self) {
        self.remote = None;
    }

    fn come_back(&mut self) {
        let (handle, screens) = (self.started.handle.clone(), self.started.screens.clone());
        self.remote = Some(remote::start(self.options.clone(), handle, screens).unwrap());
    }

    fn send(&self, command: Command) {
        self.started.client.connection.send(command);
    }

    /// The next event that `pick` takes.
    async fn hears<T>(&mut self, pick: impl Fn(Event) -> Option<T>) -> T {
        let events = &mut self.started.client.events;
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

    /// The pane focused, and its project.
    async fn pane(&mut self) -> (PaneId, ProjectId) {
        self.hears(|event| match event {
            Event::Model { workspace, view } => {
                let pane = view.focused_pane(&workspace)?;
                Some((pane, workspace.find_pane(pane)?.0.id))
            }
            _ => None,
        })
        .await
    }

    /// Shares `pane`, with an agent run there first, if none is; the
    /// link to join it.
    async fn share(&mut self, pane: PaneId) -> String {
        if !self.agents.contains(&pane) {
            engine::testing::start_agent(&mut self.started.client, self.dir.path(), pane).await;
            self.agents.push(pane);
        }
        self.send(Command::Share { pane });
        self.hears(|event| match event {
            Event::Sharing { invites, .. } => {
                invites.iter().find(|invite| invite.pane == pane)?.link.clone()
            }
            _ => None,
        })
        .await
    }

    /// The ask of `name` to join, once it comes, with the code it shows.
    async fn asked_to_join(&mut self, name: &str) -> (AskId, String) {
        self.hears(|event| match event {
            Event::Sharing { asks, .. } => asks.iter().find_map(|ask| match &ask.kind {
                AskKind::Join { name: asking, code, .. } if asking == name => {
                    Some((ask.id, code.clone()))
                }
                _ => None,
            }),
            _ => None,
        })
        .await
    }

    /// Waits until `pane` has no guests.
    async fn until_no_guests(&mut self, pane: PaneId) {
        self.hears(|event| match event {
            Event::Model { workspace, .. } => {
                let share = workspace.find_pane(pane)?.2.share.as_ref();
                share.is_none_or(|share| share.guests.is_empty()).then_some(())
            }
            _ => None,
        })
        .await;
    }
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

/// Waits until the guest's state holds what `done` looks for.
async fn state_until<T>(
    state: &mut watch::Receiver<Arc<Visits>>,
    done: impl Fn(&Visits) -> Option<T>,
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

/// A guest's floon: its engine, its guest's side, and an interface.
struct GuestFloon {
    visitor: Visitor,
    started: engine::Started,
    _guest: guest::Guest,
}

impl GuestFloon {
    fn start(options: guest::Options) -> Self {
        let started = engine::start(Saved::default(), None, &options.folder);
        let guest = guest::start(options, &started.handle).unwrap();
        Self { visitor: Visitor::connect(&started.handle), started, _guest: guest }
    }
}

/// The guest's floon, started in `folder`, and how.
fn guest_in(folder: &std::path::Path) -> (GuestFloon, guest::Options) {
    let options = guest::Options {
        folder: folder.join("guest"),
        device: "ana-laptop".into(),
        keep_sync_key: guest::KeepSyncKey::new(|_| Ok(())),
    };
    (GuestFloon::start(options.clone()), options)
}

/// The guest joins through `link` and `owner` lets them in; the floon's
/// key, once its session shows.
async fn join(guest: &GuestFloon, owner: &mut Owner, link: String) -> FloonId {
    let mut state = guest.visitor.visits();
    guest.visitor.join(link, "Ana");
    let (ask, _) = owner.asked_to_join("Ana").await;
    owner.send(Command::Allow { ask });
    let name = owner.options.name.clone();
    state_until(&mut state, |s| {
        let floon = s.floons.iter().find(|floon| floon.name == name)?;
        (s.joining.is_none() && floon.online && !floon.sessions.is_empty())
            .then(|| floon.id.clone())
    })
    .await
}

/// Watches `pane`'s screen, and waits until it comes.
async fn screen_comes(guest: &GuestFloon, floon: &FloonId, pane: PaneId) {
    guest.visitor.ask(VisitRequest::WatchScreens { floon: floon.clone(), panes: vec![pane] });
    timeout(WAIT, async {
        while guest.started.visited.screen(pane).is_none() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the screen");
    assert!(guest.started.screens.screen(pane).is_none(), "apart from its own terminals'");
}

fn hello() -> DeviceHello {
    DeviceHello {
        name: "laptop".into(),
        platform: "linux".into(),
        person: Some("Ana".into()),
        syncs: false,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_guest_joins_with_the_link_is_let_in_and_comes_back_without_it() {
    let relay = relay().await;
    let mut owner = Owner::start(&relay, "Jo's floon");
    let (pane, _) = owner.pane().await;
    let link = Link::read(&owner.share(pane).await).expect("a join link");
    let floon = link.floon;

    // The guest asks; the owner sees the same code, and lets them in.
    let through = RelayLink::start(relay.clone(), GuestKey::new(relay::wire::new_secret()));
    let mut guest = Connection::start(&through, To::Join(link), hello());
    let code = guest_hears(&mut guest, |incoming| match incoming {
        Incoming::Asking { code } => Some(code),
        other => panic!("{other:?}"),
    })
    .await;
    let (ask, shown) = owner.asked_to_join("Ana").await;
    assert_eq!(shown, code);
    owner.send(Command::Allow { ask });
    let name = guest_hears(&mut guest, |incoming| match incoming {
        Incoming::Welcome { floon } => Some(floon),
        _ => None,
    })
    .await;
    assert_eq!(name, "Jo's floon");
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
    let mut guest = Connection::start(&through, To::Back { floon }, hello());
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

#[tokio::test(flavor = "multi_thread")]
async fn the_guests_floon_joins_shows_the_screen_and_comes_back_after_a_restart() {
    let relay = relay().await;
    let mut owner = Owner::start(&relay, "jo-laptop");
    let (pane, _) = owner.pane().await;
    let link = owner.share(pane).await;

    let dir = tempfile::tempdir().unwrap();
    let (handle, options) = guest_in(dir.path());
    let mut state = handle.visitor.visits();
    handle.visitor.join(link, " Ana ");
    let code = state_until(&mut state, |s| match &s.joining {
        Some(Joining::Asking { code }) => Some(code.clone()),
        _ => None,
    })
    .await;
    let (ask, shown) = owner.asked_to_join("Ana").await;
    assert_eq!(shown, code);
    owner.send(Command::Allow { ask });
    let floon = state_until(&mut state, |s| {
        let floon = s.floons.first()?;
        (s.joining.is_none() && floon.online && !floon.sessions.is_empty())
            .then(|| floon.id.clone())
    })
    .await;
    assert_eq!(state.borrow().me.as_deref(), Some("Ana"));
    assert_eq!(state.borrow().floons[0].name, "jo-laptop");
    screen_comes(&handle, &floon, pane).await;

    // A guest's floon started again connects by itself.
    drop(handle);
    let handle = GuestFloon::start(options);
    let mut state = handle.visitor.visits();
    state_until(&mut state, |s| {
        let floon = s.floons.first()?;
        (floon.online && floon.sessions.len() == 1).then_some(())
    })
    .await;

    // Removed, the guest is told, and forgets the floon.
    let person = state.borrow().floons[0].sessions[0].guests[0].person;
    owner.send(Command::RemoveGuest { pane, person });
    let told = state_until(&mut state, |s| {
        (s.floons.is_empty()).then(|| s.notices.last().map(|n| n.text.clone()))
    })
    .await;
    assert!(told.is_some_and(|text| text.starts_with("Removed from")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_web_app_shared_opens_on_the_guests_computer_until_it_is_not() {
    let relay = relay().await;
    let mut owner = Owner::start(&relay, "jo-laptop");
    let (pane, project) = owner.pane().await;
    let link = owner.share(pane).await;
    let dir = tempfile::tempdir().unwrap();
    let (handle, _) = guest_in(dir.path());
    let mut state = handle.visitor.visits();
    join(&handle, &mut owner, link).await;

    // Shared with the session, it opens on this computer, through the
    // owner's floon.
    let (web_app, asked) = web_app().await;
    let preview = model::Preview {
        address: format!("localhost:{}/admin", web_app.port()).parse().unwrap(),
        also: vec![],
        enabled: true,
    };
    owner.send(Command::SetProjectPreview { project, preview: Some(preview) });
    owner.send(Command::ShareWebApp { pane, shared: true });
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
    owner.send(Command::ShareWebApp { pane, shared: false });
    state_until(&mut state, |s| s.floons.first()?.web_apps.is_empty().then_some(())).await;
    // Its port closes as its server stops, a moment after.
    timeout(WAIT, async {
        while tokio::net::TcpStream::connect(address_of(&address)).await.is_ok() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the web app's port closed");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_guest_of_two_floons_stays_connected_to_both_through_one_relay() {
    let relay = relay().await;
    let mut jo = Owner::start(&relay, "jo-laptop");
    let mut ben = Owner::start(&relay, "ben-laptop");
    let (jo_pane, _) = jo.pane().await;
    let (ben_pane, _) = ben.pane().await;
    let dir = tempfile::tempdir().unwrap();
    let (handle, options) = guest_in(dir.path());
    let link = jo.share(jo_pane).await;
    let jo_key = join(&handle, &mut jo, link).await;

    // Joining a second floon while a guest of the first keeps the first.
    let link = ben.share(ben_pane).await;
    let ben_key = join(&handle, &mut ben, link).await;
    screen_comes(&handle, &jo_key, jo_pane).await;
    screen_comes(&handle, &ben_key, ben_pane).await;
    let both_online = |s: &Visits| {
        (s.floons.len() == 2 && s.floons.iter().all(|floon| floon.online)).then_some(())
    };
    state_until(&mut handle.visitor.visits(), both_online).await;

    // Started again, the guest comes back to both.
    drop(handle);
    let handle = GuestFloon::start(options);
    state_until(&mut handle.visitor.visits(), both_online).await;
    screen_comes(&handle, &jo_key, jo_pane).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn joining_another_session_of_a_floon_joined_before_keeps_both() {
    let relay = relay().await;
    let mut owner = Owner::start(&relay, "jo-laptop");
    let (first, _) = owner.pane().await;
    let dir = tempfile::tempdir().unwrap();
    let (handle, _) = guest_in(dir.path());
    let link = owner.share(first).await;
    let floon = join(&handle, &mut owner, link).await;

    owner.send(Command::SplitPane { pane: first, axis: Axis::Horizontal, launch: None });
    let second = owner
        .hears(|event| match event {
            Event::Model { workspace, .. } => {
                let tab = workspace.find_pane(first)?.1;
                tab.panes().iter().map(|pane| pane.id).find(|pane| *pane != first)
            }
            _ => None,
        })
        .await;
    let link = owner.share(second).await;
    join(&handle, &mut owner, link).await;
    state_until(&mut handle.visitor.visits(), |s| {
        let known = s.floons.iter().find(|known| known.id == floon)?;
        (s.floons.len() == 1 && known.online && known.sessions.len() == 2).then_some(())
    })
    .await;
    screen_comes(&handle, &floon, first).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_join_the_owner_denies_says_so() {
    let relay = relay().await;
    let mut owner = Owner::start(&relay, "jo-laptop");
    let (pane, _) = owner.pane().await;
    let link = owner.share(pane).await;
    let dir = tempfile::tempdir().unwrap();
    let (handle, _) = guest_in(dir.path());
    let mut state = handle.visitor.visits();
    handle.visitor.join(link, "Ana");
    let (ask, _) = owner.asked_to_join("Ana").await;
    owner.send(Command::Deny { ask });
    let why = state_until(&mut state, |s| match &s.joining {
        Some(Joining::Failed { why }) => Some(why.clone()),
        _ => None,
    })
    .await;
    assert_eq!(why, "Not let in");
    assert_eq!(state.borrow().floons, []);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_join_cancelled_is_withdrawn_from_the_owner() {
    let relay = relay().await;
    let mut owner = Owner::start(&relay, "jo-laptop");
    let (pane, _) = owner.pane().await;
    let link = owner.share(pane).await;
    let dir = tempfile::tempdir().unwrap();
    let (handle, _) = guest_in(dir.path());
    let mut state = handle.visitor.visits();
    handle.visitor.join(link, "Ana");
    owner.asked_to_join("Ana").await;
    handle.visitor.ask(VisitRequest::CancelJoin);
    owner
        .hears(|event| match event {
            Event::Sharing { asks, .. } => asks.is_empty().then_some(()),
            _ => None,
        })
        .await;
    state_until(&mut state, |s| s.joining.is_none().then_some(())).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_typed_while_the_owners_floon_is_away_does_not_reach_it_later() {
    let relay = relay().await;
    let mut owner = Owner::start(&relay, "jo-laptop");
    let (pane, _) = owner.pane().await;
    let link = owner.share(pane).await;
    let dir = tempfile::tempdir().unwrap();
    let (handle, _) = guest_in(dir.path());
    let mut state = handle.visitor.visits();
    let floon = join(&handle, &mut owner, link).await;

    owner.go_away();
    state_until(&mut state, |s| (!s.floons.first()?.online).then_some(())).await;
    handle.visitor.send(&floon, Command::AskToWrite { pane });
    let input = PaneInput::Paste("rm -rf build\n".into());
    handle.visitor.send(&floon, Command::Pane { pane, input });
    owner.come_back();
    state_until(&mut state, |s| s.floons.first()?.online.then_some(())).await;

    // Leaving, asked once back, reaches the owner's floon after what was
    // asked away would have: nothing was.
    handle.visitor.send(&floon, Command::Leave { pane });
    let asked_to_write = owner
        .hears(|event| match event {
            Event::Sharing { asks, .. }
                if asks.iter().any(|ask| matches!(ask.kind, AskKind::Write { .. })) =>
            {
                Some(true)
            }
            Event::Model { workspace, .. } => {
                let share = workspace.find_pane(pane)?.2.share.as_ref();
                share.is_none_or(|share| share.guests.is_empty()).then_some(false)
            }
            _ => None,
        })
        .await;
    assert!(!asked_to_write, "what was asked while away is not asked later");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_left_while_its_floon_is_away_is_left_once_it_is_back() {
    let relay = relay().await;
    let mut owner = Owner::start(&relay, "jo-laptop");
    let (pane, _) = owner.pane().await;
    let link = owner.share(pane).await;
    let dir = tempfile::tempdir().unwrap();
    let (handle, guest_options) = guest_in(dir.path());
    let mut state = handle.visitor.visits();
    let floon = join(&handle, &mut owner, link).await;

    // The owner's floon goes away; the guest leaves meanwhile, and so,
    // as far as it sees, even started again.
    owner.go_away();
    state_until(&mut state, |s| (!s.floons.first()?.online).then_some(())).await;
    handle.visitor.send(&floon, Command::Leave { pane });
    let told = state_until(&mut state, |s| {
        s.floons.is_empty().then(|| s.notices.last().map(|n| n.text.clone()))
    })
    .await;
    assert!(told.is_some_and(|text| text.starts_with("You left")), "the guest is told");
    drop(handle);
    let handle = GuestFloon::start(guest_options);
    let mut state = handle.visitor.visits();
    assert_eq!(state.borrow_and_update().floons, []);

    // Back, the owner's floon hears of it, and the guest forgets it.
    owner.come_back();
    owner.until_no_guests(pane).await;
    let path = dir.path().join("guest").join("joined.json");
    timeout(WAIT, async {
        while std::fs::read_to_string(&path).unwrap().contains("jo-laptop") {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the guest forgets the floon");
    assert_eq!(state.borrow().floons, []);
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
