//! The engine's syncing end to end, on its worker: two computers of one
//! person, a checkout on each, and a remote on this computer.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use model::{AgentKind, ProjectId, SyncMode};
use protocol::SyncProgress;
use tokio::sync::mpsc::UnboundedReceiver;

use super::{
    Continued, DEFAULT_AGAIN_AFTER, Finished, IDLE_FOR, Kept, PUSH_EVERY, Plan, SyncOptions,
    Syncer,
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

    /// Lets the worker do all it was asked; what became of continues.
    async fn settle(&mut self) -> Vec<Continued> {
        tokio::time::timeout(Duration::from_secs(20), async {
            let mut continued = Vec::new();
            while self.syncer.worker.busy() || !self.syncer.jobs.is_empty() {
                let done = self.finished.recv().await.unwrap();
                continued.extend(self.syncer.finished(done, Instant::now()));
            }
            continued
        })
        .await
        .expect("the sync jobs finished")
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
    let none_open = |_: AgentKind, _: &str| false;

    // Not synced until turned on.
    laptop.agent.write(SESSION, &[("session.jsonl", b"{\"turn\":1}\n")]);
    let checkout = laptop.checkout.clone();
    laptop.syncer.turn_finished(AgentKind::ClaudeCode, SESSION, checkout.clone(), None);
    laptop.settle().await;
    assert!(laptop.syncer.plans.is_empty());

    // Turned on, it syncs at once.
    laptop.syncer.set(AgentKind::ClaudeCode, SESSION, checkout.clone(), None, SyncMode::Private);
    let state = laptop.syncer.state(&[], none_open);
    assert_eq!(state.sessions.len(), 0, "not on until its job ran");
    laptop.settle().await;
    let remote_url = laptop.remote();
    assert!(laptop.syncer.plans[&remote_url].urgent);
    let state = laptop.syncer.state(&[], none_open);
    assert_eq!(state.sessions[0].progress, SyncProgress::Waiting);
    laptop.syncer.tick(Instant::now(), []);
    assert_eq!(laptop.syncer.state(&[], none_open).sessions[0].progress, SyncProgress::Syncing);
    laptop.settle().await;
    assert_eq!(laptop.syncer.state(&[], none_open).sessions[0].progress, SyncProgress::Synced);

    let title = Some("Fix the login".to_owned());
    laptop.syncer.turn_finished(AgentKind::ClaudeCode, SESSION, checkout.clone(), title);
    laptop.settle().await;
    assert!(laptop.syncer.plans[&remote_url].waiting);
    assert!(!laptop.syncer.plans[&remote_url].due(Instant::now()), "pushed a moment ago");
    laptop.syncer.sync_now(AgentKind::ClaudeCode, SESSION, checkout.clone(), None);
    laptop.settle().await;
    laptop.syncer.tick(Instant::now(), []);
    laptop.settle().await;
    assert!(!laptop.syncer.plans[&remote_url].waiting, "Sync now pushes at once");
    assert!(laptop.syncer.synced[0].base.is_some());

    // Its own version is not offered on the laptop.
    let project = ProjectId::new();
    let projects = [(project, checkout.clone())];
    laptop.syncer.list([checkout.clone()]);
    laptop.settle().await;
    assert_eq!(laptop.syncer.state(&projects, none_open).versions(project), []);

    // The desktop lists it and continues it, with the title it was given.
    let folder = desktop.checkout.clone();
    let on_desktop = [(project, folder.clone())];
    desktop.syncer.list([folder.clone()]);
    desktop.settle().await;
    let state = desktop.syncer.state(&on_desktop, none_open);
    let versions = state.versions(project);
    assert_eq!(versions.len(), 1);
    assert_eq!(versions[0].title.as_deref(), Some("Fix the login"));
    assert_eq!((versions[0].computer.as_str(), versions[0].turns), ("laptop", 3));
    assert!(!versions[0].newer);
    // Open there already, it isn't offered.
    let open = desktop.syncer.state(&on_desktop, |_, id| id == SESSION);
    assert_eq!(open.versions(project), []);
    let ticket = desktop.syncer.take(&versions[0].version, folder.clone()).unwrap();
    let continued = desktop.settle().await;
    assert!(matches!(&continued[..],
        [Continued::Ready { ticket: t, agent_session, .. }] if agent_session == SESSION && *t == ticket));
    assert_eq!(desktop.agent.read(SESSION), laptop.agent.read(SESSION));
    assert!(desktop.syncer.synced[0].is_on());
    assert_eq!(desktop.syncer.state(&on_desktop, none_open).versions(project), []);

    // It goes on there; the laptop sees it newer.
    desktop.agent.append(SESSION, "{\"turn\":2}\n");
    desktop.syncer.turn_finished(AgentKind::ClaudeCode, SESSION, folder, None);
    desktop.settle().await;
    desktop.syncer.closed(AgentKind::ClaudeCode, SESSION);
    desktop.syncer.tick(Instant::now(), []);
    desktop.settle().await;
    laptop.syncer.list([checkout]);
    laptop.settle().await;
    let state = laptop.syncer.state(&projects, none_open);
    let versions = state.versions(project);
    assert_eq!((versions.len(), versions[0].newer), (1, true), "newer on the desktop");
    assert_eq!(versions[0].computer, "desktop");
    let newer = state.session(AgentKind::ClaudeCode, SESSION).unwrap().newer.as_ref().unwrap();
    assert_eq!(newer.computer, "desktop");
    // A version gone from the remote can't be continued.
    let gone = laptop.syncer.take("0".repeat(32).as_str(), PathBuf::from("/nowhere"));
    assert!(gone.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_save_is_told_until_one_works() {
    let dir = tempfile::tempdir().unwrap();
    let remote = dir.path().join("remote.git");
    git(dir.path(), &["init", "--quiet", "--bare", "-b", "main", remote.to_str().unwrap()]);
    let mut laptop = Computer::new(dir.path(), "laptop", &sync::Identity::generate(), &remote);
    let checkout = laptop.checkout.clone();
    // The agent has no such session.
    laptop.syncer.set(AgentKind::Codex, SESSION, checkout.clone(), None, SyncMode::Private);
    laptop.settle().await;
    let state = laptop.syncer.state(&[], |_, _| false);
    assert!(state.sessions[0].problem.as_deref().unwrap().contains("Could not read the session"));
    laptop.agent.write(SESSION, &[("rollout.jsonl", b"{}\n")]);
    laptop.syncer.sync_now(AgentKind::Codex, SESSION, checkout, None);
    laptop.settle().await;
    assert_eq!(laptop.syncer.state(&[], |_, _| false).sessions[0].problem, None);
}

/// A project's sessions sync by default, unless one was set on its own.
#[tokio::test(flavor = "multi_thread")]
async fn sessions_sync_by_default_unless_set_on_their_own() {
    let dir = tempfile::tempdir().unwrap();
    let remote = dir.path().join("remote.git");
    git(dir.path(), &["init", "--quiet", "--bare", "-b", "main", remote.to_str().unwrap()]);
    let mut laptop = Computer::new(dir.path(), "laptop", &sync::Identity::generate(), &remote);
    let checkout = laptop.checkout.clone();
    laptop.agent.write(SESSION, &[("session.jsonl", b"{}\n")]);
    let now = Instant::now();
    laptop.syncer.sync_by_default(AgentKind::ClaudeCode, SESSION, &checkout, None, now);
    laptop.syncer.sync_by_default(AgentKind::ClaudeCode, SESSION, &checkout, None, now);
    laptop.settle().await;
    assert_eq!(laptop.syncer.synced.len(), 1);
    assert!(laptop.syncer.synced[0].is_on());
    laptop.syncer.set(AgentKind::ClaudeCode, SESSION, checkout.clone(), None, SyncMode::Off);
    laptop.syncer.sync_by_default(AgentKind::ClaudeCode, SESSION, &checkout, None, now);
    laptop.settle().await;
    assert!(!laptop.syncer.synced[0].is_on(), "turned off stays off");
}

/// A checkout without a remote can't sync: the session says why, and a
/// project's default doesn't try again at every tick.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_without_a_remote_says_why_and_is_not_tried_at_every_tick() {
    let dir = tempfile::tempdir().unwrap();
    let remote = dir.path().join("remote.git");
    git(dir.path(), &["init", "--quiet", "--bare", "-b", "main", remote.to_str().unwrap()]);
    let mut laptop = Computer::new(dir.path(), "laptop", &sync::Identity::generate(), &remote);
    let alone = dir.path().join("alone");
    git(dir.path(), &["init", "--quiet", "-b", "main", alone.to_str().unwrap()]);
    laptop.agent.write(SESSION, &[("session.jsonl", b"{}\n")]);

    let now = Instant::now();
    laptop.syncer.sync_by_default(AgentKind::ClaudeCode, SESSION, &alone, None, now);
    laptop.settle().await;
    let state = laptop.syncer.state(&[], |_, _| false);
    let session = state.session(AgentKind::ClaudeCode, SESSION).expect("shown, with why");
    assert_eq!(session.mode, SyncMode::Private);
    assert!(session.problem.as_deref().unwrap().contains("no remote"));

    laptop.syncer.sync_by_default(AgentKind::ClaudeCode, SESSION, &alone, None, now);
    assert!(laptop.syncer.jobs.is_empty() && !laptop.syncer.worker.busy(), "not tried again");
    let later = Instant::now() + DEFAULT_AGAIN_AFTER;
    laptop.syncer.sync_by_default(AgentKind::ClaudeCode, SESSION, &alone, None, later);
    assert!(!laptop.syncer.jobs.is_empty() || laptop.syncer.worker.busy(), "tried again later");
    laptop.settle().await;

    // Turned off, nothing is left to say.
    laptop.syncer.set(AgentKind::ClaudeCode, SESSION, alone, None, SyncMode::Off);
    laptop.settle().await;
    assert_eq!(laptop.syncer.state(&[], |_, _| false).sessions, []);
}

#[test]
fn pushes_wait_for_a_quiet_minute_or_two_since_the_last() {
    let start = Instant::now();
    let plan =
        Plan { waiting: true, last_save: Some(start), last_push: Some(start), ..Plan::default() };
    assert!(!plan.due(start + Duration::from_secs(30)));
    assert!(plan.due(start + IDLE_FOR));
    let busy = Plan { last_save: Some(start + Duration::from_secs(110)), ..plan.clone() };
    assert!(!busy.due(start + Duration::from_secs(115)));
    assert!(busy.due(start + PUSH_EVERY));
    assert!(Plan { urgent: true, ..busy.clone() }.due(start + Duration::from_secs(111)));
    assert!(!Plan { waiting: false, ..plan }.due(start + PUSH_EVERY));
    // The first goes at once.
    assert!(Plan { last_push: None, ..busy }.due(start + Duration::from_secs(111)));
}
