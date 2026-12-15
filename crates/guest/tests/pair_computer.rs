//! Another of the user's computers pairs for session sync, end to end:
//! a relay, the owner's floon with its remote service, and the computer,
//! which is given who syncs and the sync key once the user allows it.

use std::{sync::Arc, time::Duration};

use e2e::{hello::DeviceHello, link::Link};
use guest::{End, GuestKey, RelayLink, pair_computer};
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
    remote: remote::RemoteHandle,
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
        Self { remote, identity, _started: started, _dir: dir }
    }

    /// Opens an invite for a computer; its link.
    async fn invite(&self) -> String {
        self.remote.pair_computer();
        until(&self.remote.state(), |state| {
            let invite = state.invite.as_ref().filter(|invite| invite.computer)?;
            (state.relay == remote::RelayState::Connected).then(|| invite.link.clone())
        })
        .await
    }

    /// The computer that asks, once it does: its name and the code.
    async fn asked(&self) -> (String, String) {
        until(&self.remote.state(), |state| {
            let asking = state.asking.as_ref().filter(|asking| asking.computer)?;
            Some((asking.name.clone(), asking.code.clone()))
        })
        .await
    }
}

async fn until<T>(
    state: &watch::Receiver<Arc<remote::RemoteState>>,
    pick: impl Fn(&remote::RemoteState) -> Option<T>,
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
    DeviceHello { name: "laptop".into(), platform: "linux".into(), person: None }
}

/// The laptop pairs with the link; the code it was shown, and how it
/// ended, once the owner decided with `decide`.
async fn laptop_pairs(
    relay: &str,
    link: &str,
    owner: &Owner,
    allow: bool,
) -> (String, String, Result<sync::Identity, End>) {
    let through = RelayLink::start(relay.to_owned(), GuestKey::new(relay::wire::new_secret()));
    let link = Link::read(link).unwrap();
    let (shown_tx, shown) = tokio::sync::oneshot::channel();
    let hello = hello();
    let pairing = pair_computer(&through, link, &hello, |code| {
        let _ = shown_tx.send(code);
    });
    let decide = async {
        let (name, code) = owner.asked().await;
        owner.remote.decide(allow);
        (name, code)
    };
    let (paired, (name, asked_code)) =
        timeout(WAIT, async { tokio::join!(pairing, decide) }).await.expect("paired in time");
    let shown = shown.await.unwrap();
    assert_eq!(shown, asked_code, "both show the same code");
    (name, shown, paired)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_computer_the_user_allows_is_given_the_sync_key() {
    let relay = relay().await;
    let owner = Owner::start(&relay);
    let link = owner.invite().await;
    assert!(link.contains("/computer#"), "{link}");

    let (name, code, paired) = laptop_pairs(&relay, &link, &owner, true).await;
    assert_eq!(name, "laptop");
    assert_eq!(code.chars().filter(char::is_ascii_digit).count(), 6, "{code}");
    let given = paired.expect("given the sync key");
    // The owner's, made when the first computer paired.
    let kept = store::load_sync_identity(&owner.identity).unwrap().expect("kept");
    assert_eq!(given, kept);

    // The link is spent, and the laptop is no device of the owner's.
    let state = owner.remote.state().borrow().clone();
    assert!(state.invite.is_none());
    assert_eq!(state.devices, []);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_computer_the_user_denies_is_given_nothing() {
    let relay = relay().await;
    let owner = Owner::start(&relay);
    let link = owner.invite().await;
    let (_, _, paired) = laptop_pairs(&relay, &link, &owner, false).await;
    assert!(matches!(paired, Err(End::Denied)), "{paired:?}");
    assert_eq!(store::load_sync_identity(&owner.identity).unwrap(), None, "none made for it");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_computer_gets_the_same_key() {
    let relay = relay().await;
    let owner = Owner::start(&relay);
    let link = owner.invite().await;
    let first = laptop_pairs(&relay, &link, &owner, true).await.2.unwrap();
    let link = owner.invite().await;
    let second = laptop_pairs(&relay, &link, &owner, true).await.2.unwrap();
    assert_eq!(first, second);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_to_join_or_pair_a_phone_does_not_pair_a_computer() {
    let relay = relay().await;
    let owner = Owner::start(&relay);
    owner.remote.pair();
    let link = until(&owner.remote.state(), |state| {
        let invite = state.invite.as_ref().filter(|invite| !invite.computer)?;
        (state.relay == remote::RelayState::Connected).then(|| invite.link.clone())
    })
    .await;
    let through = RelayLink::start(relay.clone(), GuestKey::new(relay::wire::new_secret()));
    let paired = pair_computer(&through, Link::read(&link).unwrap(), &hello(), |_| {}).await;
    assert!(matches!(paired, Err(End::Lost(_))), "{paired:?}");
}
