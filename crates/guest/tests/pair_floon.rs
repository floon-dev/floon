//! A floon on another of the user's computers pairs like a phone, end to
//! end: a relay, the owner's floon with its remote service, and the other
//! floon, which is given who syncs and the sync key once the user allows
//! it, and can come back as one of the owner's devices.

use std::{sync::Arc, time::Duration};

use e2e::{hello::DeviceHello, link::Link};
use engine::testing::{DeviceManager, Visitor};
use guest::{Connection, End, GuestKey, Incoming, Paired, RelayLink, To, pair};
use protocol::{Devices, Pairing, PairingAsk, RelayState, VisitRequest, Visits};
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

/// The owner's floon: its engine and remote service.
struct Owner {
    devices: DeviceManager,
    _remote: remote::Remote,
    identity: std::path::PathBuf,
    _started: engine::Started,
    _dir: tempfile::TempDir,
}

impl Owner {
    fn start(relay: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let started = engine::start(Saved::default(), None, dir.path());
        let identity = dir.path().join("sync-identity");
        let options = remote::Options {
            relay: relay.to_owned(),
            folder: dir.path().join("remote"),
            name: "desktop".into(),
            sync_identity: identity.clone(),
        };
        let remote =
            remote::start(options, started.handle.clone(), started.screens.clone()).unwrap();
        let devices = DeviceManager::connect(&started.handle);
        Self { devices, _remote: remote, identity, _started: started, _dir: dir }
    }

    /// Opens the invite to pair; its link.
    async fn invite(&self) -> String {
        self.devices.pair();
        until(&self.devices.devices(), |state| {
            let invite = state.invite.as_ref()?;
            (state.relay == RelayState::Connected).then(|| invite.link.clone())
        })
        .await
    }

    /// The device that asks, once it does.
    async fn asked(&self) -> PairingAsk {
        until(&self.devices.devices(), |state| state.asking.clone()).await
    }

    fn state(&self) -> Arc<Devices> {
        self.devices.devices().borrow().clone()
    }
}

async fn until<T>(
    state: &watch::Receiver<Arc<Devices>>,
    pick: impl Fn(&Devices) -> Option<T>,
) -> T {
    let mut state = state.clone();
    timeout(WAIT, async {
        loop {
            if let Some(found) = pick(&state.borrow_and_update()) {
                return found;
            }
            state.changed().await.unwrap();
        }
    })
    .await
    .expect("the expected state")
}

fn hello() -> DeviceHello {
    DeviceHello { name: "laptop".into(), platform: "floon".into(), person: None, syncs: false }
}

/// The laptop's link to the relay, with its own key.
fn laptop(relay: &str) -> RelayLink {
    RelayLink::start(relay.to_owned(), GuestKey::new(relay::wire::new_secret()))
}

/// The laptop pairs through `link`; the owner decides with `allow`. What
/// the owner was asked, and how it ended.
async fn laptop_pairs(
    through: &RelayLink,
    link: &str,
    owner: &Owner,
    allow: bool,
) -> (PairingAsk, Result<Paired, End>) {
    let (shown_tx, shown) = tokio::sync::oneshot::channel();
    let pairing = pair(through, Link::read(link).unwrap(), hello(), |code| {
        let _ = shown_tx.send(code);
    });
    let decide = async {
        let asked = owner.asked().await;
        owner.devices.answer(allow);
        asked
    };
    let (paired, asked) =
        timeout(WAIT, async { tokio::join!(pairing, decide) }).await.expect("paired in time");
    assert_eq!(shown.await.unwrap(), asked.code, "both show the same code");
    (asked, paired)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_floon_the_user_allows_is_given_the_sync_key_and_comes_back() {
    let relay = relay().await;
    let owner = Owner::start(&relay);
    let link = owner.invite().await;
    let through = laptop(&relay);

    let (asked, paired) = laptop_pairs(&through, &link, &owner, true).await;
    assert_eq!((asked.name.as_str(), asked.syncs), ("laptop", true));
    assert_eq!(asked.code.chars().filter(char::is_ascii_digit).count(), 6, "{}", asked.code);
    let paired = paired.expect("paired");
    assert_eq!(paired.name, "desktop");
    // The owner's, made as the first floon paired.
    let kept = store::load_sync_identity(&owner.identity).unwrap().expect("kept");
    assert_eq!(paired.identity, kept);

    // One of the owner's devices now, like a phone; the link is spent.
    let state =
        until(&owner.devices.devices(), |state| (!state.devices.is_empty()).then(|| state.clone()))
            .await;
    assert!(state.invite.is_none());
    assert_eq!(state.devices.len(), 1);
    assert_eq!(state.devices[0].name, "laptop");

    // It comes back as that device, without pairing again: what working
    // in the owner's sessions from another terminal starts from.
    let mut back = Connection::start(&through, To::Back { floon: paired.floon }, hello());
    let welcome = timeout(WAIT, async {
        loop {
            match back.incoming.recv().await.unwrap() {
                Incoming::Welcome { floon } => return Ok(floon),
                Incoming::Ended(end) => return Err(end),
                _ => {}
            }
        }
    })
    .await
    .expect("an answer");
    assert_eq!(welcome, Ok("desktop".into()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_floon_the_user_denies_is_given_nothing() {
    let relay = relay().await;
    let owner = Owner::start(&relay);
    let link = owner.invite().await;
    let (_, paired) = laptop_pairs(&laptop(&relay), &link, &owner, false).await;
    assert!(matches!(paired, Err(End::Denied)), "{paired:?}");
    assert_eq!(store::load_sync_identity(&owner.identity).unwrap(), None, "none made for it");
    assert_eq!(owner.state().devices, []);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_floon_gets_the_same_key() {
    let relay = relay().await;
    let owner = Owner::start(&relay);
    let link = owner.invite().await;
    let first = laptop_pairs(&laptop(&relay), &link, &owner, true).await.1.unwrap();
    let link = owner.invite().await;
    let second = laptop_pairs(&laptop(&relay), &link, &owner, true).await.1.unwrap();
    assert_eq!(first.identity, second.identity);
    until(&owner.devices.devices(), |state| (state.devices.len() == 2).then_some(())).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_to_join_a_session_does_not_pair() {
    let relay = relay().await;
    let mut link = Link::read(&Owner::start(&relay).invite().await).unwrap();
    link.purpose = e2e::link::Purpose::Join;
    let paired = pair(&laptop(&relay), link, hello(), |_| {}).await;
    assert!(matches!(paired, Err(End::Lost(_))), "{paired:?}");
}

/// As the interface pairs: through the guest's side, which keeps the
/// sync key it is given in its place.
#[tokio::test(flavor = "multi_thread")]
async fn the_guest_side_pairs_and_keeps_the_sync_key() {
    let relay = relay().await;
    let owner = Owner::start(&relay);
    let link = owner.invite().await;
    let dir = tempfile::tempdir().unwrap();
    let identity = dir.path().join("sync/identity");
    let options = guest::Options {
        folder: dir.path().join("guest"),
        device: "laptop".into(),
        keep_sync_key: {
            let identity = identity.clone();
            guest::KeepSyncKey::new(move |given| store::save_sync_identity(&identity, given))
        },
    };
    let started = engine::start(Saved::default(), None, dir.path());
    let _guest = guest::start(options, &started.handle).unwrap();
    let guest = Visitor::connect(&started.handle);
    let pairing = |state: &Visits| state.pairing.clone();
    let mut state = guest.visits();

    guest.ask(VisitRequest::Pair { link: "https://floon.dev/join#nonsense".into() });
    let shown = guest_until(&mut state, |s| pairing(s).filter(|p| *p != Pairing::Connecting)).await;
    assert!(matches!(shown, Pairing::Failed { .. }));

    guest.ask(VisitRequest::Pair { link });
    let code = guest_until(&mut state, |s| match pairing(s)? {
        Pairing::Asking { code } => Some(code),
        _ => None,
    })
    .await;
    let asked = owner.asked().await;
    assert_eq!(asked.code, code);
    assert!(asked.syncs);
    owner.devices.answer(true);
    let paired = guest_until(&mut state, |s| match pairing(s)? {
        Pairing::Paired { floon } => Some(floon),
        _ => None,
    })
    .await;
    assert_eq!(paired, "desktop");
    let kept = store::load_sync_identity(&identity).unwrap().expect("kept here");
    assert_eq!(Some(kept), store::load_sync_identity(&owner.identity).unwrap());
    // The floon paired with is kept, to reach it again.
    let paired: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.path().join("guest/paired.json")).unwrap())
            .unwrap();
    assert_eq!(paired["floons"][0]["name"], "desktop");
    guest.ask(VisitRequest::ClosePairing);
    guest_until(&mut state, |s| s.pairing.is_none().then_some(())).await;
}

async fn guest_until<T>(
    state: &mut watch::Receiver<Arc<Visits>>,
    pick: impl Fn(&Visits) -> Option<T>,
) -> T {
    timeout(WAIT, async {
        loop {
            if let Some(found) = pick(&state.borrow_and_update()) {
                return found;
            }
            state.changed().await.unwrap();
        }
    })
    .await
    .expect("the expected state")
}
