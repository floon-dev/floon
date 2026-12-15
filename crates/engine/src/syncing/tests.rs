//! The engine's syncing end to end, on its worker: two computers of one
//! person, a checkout on each, and a remote on this computer.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use model::AgentKind;
use tokio::sync::mpsc::UnboundedReceiver;

use super::{
    Finished, IDLE_FOR, Kept, PUSH_EVERY, Plan, SyncOptions, Syncer,
    work_tests::{Agent, SESSION},
};
use crate::background::Done;

fn git(dir: &Path, args: &[&str]) {
    let status = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"])
        .args(args)
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

/// A computer: its floon's syncing, its agent, and its checkout.
struct Computer {
    syncer: Syncer,
    finished: UnboundedReceiver<Done<Kept, Finished>>,
    agent: Arc<Agent>,
    checkout: PathBuf,
}

impl Computer {
    fn new(dir: &Path, name: &str, identity: &sync::Identity, remote: &Path) -> Self {
        let data = dir.join(name);
        let checkout = data.join("project");
        git(dir, &["clone", "--quiet", remote.to_str().unwrap(), checkout.to_str().unwrap()]);
        let options = SyncOptions {
            folder: data.join("sync"),
            identity: data.join("sync/identity"),
            computer_name: name.into(),
        };
        store::save_sync_identity(&options.identity, identity).unwrap();
        let agent = Arc::new(Agent::default());
        let (syncer, finished) = Syncer::with_sessions(Some(options), agent.clone());
        Self { syncer, finished, agent, checkout }
    }

    /// Lets the worker do all it was asked.
    async fn settle(&mut self) {
        tokio::time::timeout(Duration::from_secs(20), async {
            while self.syncer.worker.busy() || !self.syncer.jobs.is_empty() {
                let done = self.finished.recv().await.unwrap();
                self.syncer.finished(done, Instant::now());
            }
        })
        .await
        .expect("the sync jobs finished");
    }

    fn remote(&self) -> String {
        super::project::remote_url(&self.checkout).unwrap()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_on_the_laptop_is_continued_on_the_desktop() {
    let dir = tempfile::tempdir().unwrap();
    let remote = dir.path().join("remote.git");
    git(dir.path(), &["init", "--quiet", "--bare", "-b", "main", remote.to_str().unwrap()]);
    let identity = sync::Identity::generate();
    let mut laptop = Computer::new(dir.path(), "laptop", &identity, &remote);
    let mut desktop = Computer::new(dir.path(), "desktop", &identity, &remote);

    // Not synced until turned on.
    laptop.agent.write(SESSION, &[("session.jsonl", b"{\"turn\":1}\n")]);
    let checkout = laptop.checkout.clone();
    laptop.syncer.turn_finished(AgentKind::ClaudeCode, SESSION, checkout.clone(), None);
    laptop.settle().await;
    assert!(laptop.syncer.plans.is_empty());

    laptop.syncer.set(AgentKind::ClaudeCode, SESSION, checkout.clone(), true);
    laptop.settle().await;
    let title = Some("Fix the login".to_owned());
    laptop.syncer.turn_finished(AgentKind::ClaudeCode, SESSION, checkout.clone(), title);
    laptop.settle().await;
    let remote_url = laptop.remote();
    assert!(laptop.syncer.plans[&remote_url].waiting);

    // The first push goes at once.
    laptop.syncer.tick(Instant::now());
    laptop.settle().await;
    assert!(!laptop.syncer.plans[&remote_url].waiting);
    assert!(laptop.syncer.synced[0].base.is_some());

    // The desktop lists it and continues it.
    let folder = desktop.checkout.clone();
    desktop.syncer.list(folder.clone());
    desktop.settle().await;
    let versions = desktop.syncer.versions(&desktop.remote());
    assert_eq!(versions.len(), 1);
    let listed = versions[0].0.clone();
    assert_eq!(listed.version.title.as_deref(), Some("Fix the login"));
    assert_eq!(listed.version.computer_name, "laptop");
    desktop.syncer.take(listed, folder.clone());
    desktop.settle().await;
    assert_eq!(desktop.agent.read(SESSION), laptop.agent.read(SESSION));
    assert!(desktop.syncer.synced[0].on);

    // It goes on there; the laptop sees it newer.
    desktop.agent.append(SESSION, "{\"turn\":2}\n");
    desktop.syncer.turn_finished(AgentKind::ClaudeCode, SESSION, folder, None);
    desktop.settle().await;
    desktop.syncer.closed(AgentKind::ClaudeCode, SESSION);
    desktop.syncer.tick(Instant::now());
    desktop.settle().await;
    laptop.syncer.list(checkout);
    laptop.settle().await;
    let versions = laptop.syncer.versions(&remote_url);
    assert_eq!((versions.len(), versions[0].1), (1, true), "newer on the desktop");
    assert_eq!(versions[0].0.version.computer_name, "desktop");
}

#[test]
fn pushes_wait_for_a_quiet_minute_or_two_since_the_last() {
    let start = Instant::now();
    let plan =
        Plan { waiting: true, last_save: Some(start), last_push: Some(start), urgent: false };
    assert!(!plan.due(start + Duration::from_secs(30)));
    assert!(plan.due(start + IDLE_FOR));
    let busy = Plan { last_save: Some(start + Duration::from_secs(110)), ..plan };
    assert!(!busy.due(start + Duration::from_secs(115)));
    assert!(busy.due(start + PUSH_EVERY));
    assert!(Plan { urgent: true, ..busy }.due(start + Duration::from_secs(111)));
    assert!(!Plan { waiting: false, ..plan }.due(start + PUSH_EVERY));
    // The first goes at once.
    assert!(Plan { last_push: None, ..busy }.due(start + Duration::from_secs(111)));
}
