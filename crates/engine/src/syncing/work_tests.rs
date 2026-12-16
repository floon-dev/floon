//! Two computers of one person sync a session through a remote on this
//! computer: each with its own copy, records and agent, the same key.

use std::{
    collections::HashMap,
    fmt::Write as _,
    io,
    path::{Path, PathBuf},
    sync::Mutex,
};

use model::{AgentKind, SyncMode};

use super::{
    content::About,
    error::SyncError,
    me::Me,
    project::Code,
    record::{Records, Synced},
    work::{self, Listed, Outcome, Sessions},
};
use crate::{
    agents::{RelPath, SavedFile, Snapshot},
    git::local_copy::LocalCopy,
};

pub(super) const SESSION: &str = "0b5c6a1e-7d2f-4f7e-9a51-2c3d4e5f6a7b";

/// An agent that keeps its sessions in memory.
#[derive(Default)]
pub(super) struct Agent(Mutex<HashMap<String, Files>>);

/// A session's files: each path, and its bytes.
type Files = Vec<(String, Vec<u8>)>;

impl Agent {
    pub(super) fn write(&self, id: &str, files: &[(&str, &[u8])]) {
        let files =
            files.iter().map(|(path, bytes)| ((*path).to_owned(), bytes.to_vec())).collect();
        self.0.lock().unwrap().insert(id.to_owned(), files);
    }

    pub(super) fn append(&self, id: &str, text: &str) {
        let mut sessions = self.0.lock().unwrap();
        sessions.get_mut(id).unwrap()[0].1.extend_from_slice(text.as_bytes());
    }

    pub(super) fn read(&self, id: &str) -> Vec<(String, Vec<u8>)> {
        self.0.lock().unwrap().get(id).cloned().unwrap_or_default()
    }
}

impl Sessions for Agent {
    fn export(&self, agent: AgentKind, id: &str) -> io::Result<Snapshot> {
        let files = self.read(id);
        if files.is_empty() {
            return Err(io::Error::new(io::ErrorKind::NotFound, "no such session"));
        }
        let files = files
            .into_iter()
            .map(|(path, bytes)| SavedFile { path: RelPath::new(&path).unwrap(), bytes })
            .collect();
        Ok(Snapshot { agent, id: id.to_owned(), files })
    }

    fn import(&self, snapshot: &Snapshot, _folder: &Path) -> io::Result<()> {
        let files: Vec<(&str, &[u8])> =
            snapshot.files.iter().map(|file| (file.path.as_str(), file.bytes.as_slice())).collect();
        self.write(&snapshot.id, &files);
        Ok(())
    }
}

/// One of the person's computers.
struct Computer {
    identity: sync::Identity,
    me: Me,
    copy: LocalCopy,
    records: Records,
    agent: Agent,
    url: String,
}

impl Computer {
    fn new(dir: &Path, name: &str, identity: &sync::Identity, url: &str) -> Self {
        let data = dir.join(name);
        Self {
            identity: identity.clone(),
            me: Me::new(identity, sync::new_id(), name.into()),
            copy: LocalCopy::open(&data.join("copy"), url).unwrap(),
            records: Records::new(data.join("sessions.json")),
            agent: Agent::default(),
            url: url.to_owned(),
        }
    }

    /// Starts syncing the agent's session: a new session and version.
    fn sync_on(&self) {
        let synced = Synced {
            agent: AgentKind::ClaudeCode,
            agent_session: SESSION.into(),
            session: sync::new_id(),
            version: sync::new_id(),
            from: None,
            remote: self.url.clone(),
            base: None,
            turns: 0,
            mode: SyncMode::Private,
            problem: None,
            code_not_pushed: false,
        };
        self.records.update(|sessions| sessions.push(synced)).unwrap();
    }

    fn synced(&self) -> Synced {
        self.records.load().unwrap().into_iter().next().expect("a session synced")
    }

    fn save(&self) -> work::Saved {
        let about = About {
            title: Some("Fix the login".into()),
            code: Code { branch: Some("main".into()), commit: None, pushed: false },
            at: 1_800_000_000,
        };
        work::save(&self.copy, &self.me, &self.agent, &self.records, &self.synced(), &about)
            .unwrap()
    }

    fn push(&self) -> Vec<Outcome> {
        work::push(&self.copy, &self.me, &self.records).unwrap()
    }

    fn list(&self) -> Vec<Listed> {
        let mut listed = work::list(&self.copy, &self.me).unwrap();
        listed.sort_by_key(|listed| listed.version.turns);
        listed
    }

    fn take(&self, listed: &Listed) -> Result<Synced, SyncError> {
        let folder = PathBuf::from("/project");
        work::take(&self.copy, &self.me, &self.agent, &self.records, listed, &folder, &self.url)
    }
}

/// A remote on this computer, and two computers of one person.
fn setup() -> (tempfile::TempDir, Computer, Computer) {
    let dir = tempfile::tempdir().unwrap();
    let remote = dir.path().join("remote.git");
    let status = std::process::Command::new("git")
        .args(["init", "--quiet", "--bare"])
        .arg(&remote)
        .status()
        .unwrap();
    assert!(status.success());
    let url = remote.to_str().unwrap().to_owned();
    let identity = sync::Identity::generate();
    let laptop = Computer::new(dir.path(), "laptop", &identity, &url);
    let desktop = Computer::new(dir.path(), "desktop", &identity, &url);
    (dir, laptop, desktop)
}

#[test]
fn a_session_goes_back_and_forth_between_two_computers() {
    let (_dir, laptop, desktop) = setup();
    laptop.agent.write(SESSION, &[("session.jsonl", b"{\"turn\":1}\n"), ("files/a", b"x")]);
    laptop.sync_on();
    assert_eq!(laptop.save().turns, 1);
    let version = laptop.synced().version;
    let pushed = laptop.push();
    assert!(matches!(&pushed[..], [Outcome::Pushed { .. }]), "{pushed:?}");
    assert!(laptop.synced().base.is_some());

    // The desktop lists it, with what it is, and continues it.
    let listed = desktop.list();
    assert_eq!(listed.len(), 1);
    let found = &listed[0].version;
    assert_eq!((found.id.as_str(), found.turns), (version.as_str(), 1));
    assert_eq!(
        (found.title.as_deref(), found.computer_name.as_str()),
        (Some("Fix the login"), "laptop")
    );
    desktop.take(&listed[0]).unwrap();
    assert_eq!(desktop.agent.read(SESSION), laptop.agent.read(SESSION));

    // It goes on there, and the laptop takes the newer part.
    desktop.agent.append(SESSION, "{\"turn\":2}\n");
    assert_eq!(desktop.save().turns, 2);
    assert!(matches!(&desktop.push()[..], [Outcome::Pushed { .. }]));
    let listed = laptop.list();
    assert_eq!(listed.len(), 1, "still one version");
    assert_eq!(listed[0].version.computer_name, "desktop");
    assert_ne!(Some(&listed[0].commit), laptop.synced().base.as_ref(), "newer than the laptop's");
    laptop.take(&listed[0]).unwrap();
    assert_eq!(laptop.agent.read(SESSION), desktop.agent.read(SESSION));

    // And on again from the laptop, after what the desktop added.
    laptop.agent.append(SESSION, "{\"turn\":3}\n");
    assert_eq!(laptop.save().turns, 3);
    assert!(matches!(&laptop.push()[..], [Outcome::Pushed { .. }]));
    assert_eq!(desktop.list()[0].version.turns, 3);
}

#[test]
fn two_computers_that_both_went_on_keep_both() {
    let (dir, laptop, desktop) = setup();
    laptop.agent.write(SESSION, &[("session.jsonl", b"{\"turn\":1}\n")]);
    laptop.sync_on();
    laptop.save();
    laptop.push();
    let first = laptop.synced().version;
    desktop.take(&desktop.list()[0]).unwrap();

    // Both go on without syncing between.
    desktop.agent.append(SESSION, "{\"desktop\":2}\n");
    desktop.save();
    assert!(matches!(&desktop.push()[..], [Outcome::Pushed { .. }]));
    laptop.agent.append(SESSION, "{\"laptop\":2}\n");
    laptop.save();
    let pushed = laptop.push();
    let [Outcome::Split { version, .. }, Outcome::Pushed { .. }] = &pushed[..] else {
        panic!("{pushed:?}")
    };

    // The laptop goes on in its own version, from where they split.
    let synced = laptop.synced();
    assert_eq!(&synced.version, version);
    assert!(synced.base.is_some(), "pushed");
    let listed = laptop.list();
    assert_eq!(listed.len(), 2);
    let desktops = listed.iter().find(|listed| listed.version.id == first).unwrap();
    let laptops = listed.iter().find(|listed| &listed.version.id == version).unwrap();
    assert_eq!(laptops.version.from, Some(sync::Point { version: first.clone(), turn: 1 }));
    assert_eq!((desktops.version.computer_name.as_str(), desktops.version.turns), ("desktop", 2));

    // Each version holds its own computer's turns.
    let other = Computer::new(dir.path(), "other", &laptop.identity, &laptop.url);
    other.take(laptops).unwrap();
    assert_eq!(other.agent.read(SESSION), laptop.agent.read(SESSION));
    other.take(desktops).unwrap();
    assert_eq!(other.agent.read(SESSION), desktop.agent.read(SESSION));

    // The laptop's next turn goes on its version.
    laptop.agent.append(SESSION, "{\"laptop\":3}\n");
    laptop.save();
    assert!(matches!(&laptop.push()[..], [Outcome::Pushed { .. }]));
}

#[test]
fn a_turn_sends_only_what_it_added() {
    let (_dir, laptop, _) = setup();
    let mut text = String::new();
    let mut seed = 1_u64;
    while text.len() < 24 << 20 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let _ = writeln!(text, "{{\"line\":{seed}}}");
    }
    laptop.agent.write(SESSION, &[("session.jsonl", text.as_bytes())]);
    laptop.sync_on();
    let first = laptop.save();
    laptop.agent.append(SESSION, "{\"turn\":2}\n");
    let second = laptop.save();
    assert!(second.new_bytes * 4 < first.new_bytes, "{} of {}", second.new_bytes, first.new_bytes);
    assert!(matches!(&laptop.push()[..], [Outcome::Pushed { .. }]));
}

#[test]
fn a_computer_with_turns_not_synced_does_not_take_the_remotes() {
    let (_dir, laptop, desktop) = setup();
    laptop.agent.write(SESSION, &[("session.jsonl", b"1\n")]);
    laptop.sync_on();
    laptop.save();
    laptop.push();
    desktop.take(&desktop.list()[0]).unwrap();
    desktop.agent.append(SESSION, "2\n");
    desktop.save();
    desktop.push();
    // The laptop saved a turn it didn't push yet.
    laptop.agent.append(SESSION, "laptop\n");
    laptop.save();
    let err = laptop.take(&laptop.list()[0]).unwrap_err();
    assert!(matches!(err, SyncError::NotPushedYet), "{err}");
    assert!(laptop.agent.read(SESSION)[0].1.ends_with(b"laptop\n"), "left as it was");
}

#[test]
fn a_push_the_remote_refuses_is_told_and_not_tried_again() {
    let (dir, laptop, _) = setup();
    let hook = dir.path().join("remote.git/hooks/pre-receive");
    std::fs::write(&hook, "#!/bin/sh\necho 'GH013: secret found' >&2\nexit 1\n").unwrap();
    std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    laptop.agent.write(SESSION, &[("session.jsonl", b"1\n")]);
    laptop.sync_on();
    laptop.save();
    let pushed = laptop.push();
    assert!(matches!(&pushed[..], [Outcome::Refused { .. }]), "{pushed:?}");
    assert!(laptop.synced().problem.is_some());
    assert_eq!(laptop.copy.queued().unwrap(), Vec::<String>::new());
    assert_eq!(laptop.push(), []);
}

#[test]
fn versions_sealed_with_another_key_are_left_out() {
    let (dir, laptop, _) = setup();
    laptop.agent.write(SESSION, &[("session.jsonl", b"1\n")]);
    laptop.sync_on();
    laptop.save();
    laptop.push();
    // Under the same person, another key: e.g. a computer that made its
    // own before it was paired.
    let other = sync::Identity { person: laptop.me.person.clone(), ..sync::Identity::generate() };
    let stranger = Computer::new(dir.path(), "stranger", &other, &laptop.url);
    assert_eq!(stranger.list(), []);
    assert_eq!(laptop.list().len(), 1);
}

/// Real agents' exports, with imports kept here: nothing of theirs is
/// written.
#[derive(Default)]
struct RealExports(Mutex<Option<Snapshot>>);

impl Sessions for RealExports {
    fn export(&self, agent: AgentKind, id: &str) -> io::Result<Snapshot> {
        crate::agents::export(agent, id)
    }

    fn import(&self, snapshot: &Snapshot, _folder: &Path) -> io::Result<()> {
        *self.0.lock().unwrap() = Some(snapshot.clone());
        Ok(())
    }
}

/// Real sessions of this computer's agents go through the whole sync and
/// come back byte for byte. Run with `FLOON_SYNC_SESSIONS` set to
/// `<agent>:<id>` pairs, comma-separated, e.g. `codex:019…,open_code:ses_…`.
#[test]
#[ignore = "reads this computer's agent sessions"]
fn real_sessions_come_back_byte_for_byte() {
    let wanted = std::env::var("FLOON_SYNC_SESSIONS").expect("FLOON_SYNC_SESSIONS");
    for pair in wanted.split(',') {
        let (agent, id) = pair.split_once(':').expect("<agent>:<id>");
        let agent: AgentKind =
            serde_json::from_value(serde_json::Value::String(agent.into())).expect("an agent");
        let (dir, laptop, desktop) = setup();
        let exports = RealExports::default();
        let synced = Synced {
            agent,
            agent_session: id.into(),
            session: sync::new_id(),
            version: sync::new_id(),
            from: None,
            remote: laptop.url.clone(),
            base: None,
            turns: 0,
            mode: SyncMode::Private,
            problem: None,
            code_not_pushed: false,
        };
        laptop.records.update(|sessions| sessions.push(synced.clone())).unwrap();
        let started = std::time::Instant::now();
        let about = About::default();
        let saved =
            work::save(&laptop.copy, &laptop.me, &exports, &laptop.records, &synced, &about)
                .unwrap();
        let save_took = started.elapsed();
        // A turn later: here, nothing new; what a sync costs however
        // little a turn added.
        let synced = laptop.records.load().unwrap().remove(0);
        let started = std::time::Instant::now();
        let again =
            work::save(&laptop.copy, &laptop.me, &exports, &laptop.records, &synced, &about)
                .unwrap();
        let again_took = started.elapsed();
        assert!(matches!(&laptop.push()[..], [Outcome::Pushed { .. }]));
        let started = std::time::Instant::now();
        let listed = desktop.list();
        let folder = dir.path().join("project");
        work::take(
            &desktop.copy,
            &desktop.me,
            &exports,
            &desktop.records,
            &listed[0],
            &folder,
            &desktop.url,
        )
        .unwrap();
        let take_took = started.elapsed();
        let restored = exports.0.lock().unwrap().take().unwrap();
        let exported = crate::agents::export(agent, id).unwrap();
        assert_eq!(restored, exported, "{agent:?} {id}");
        let size: usize = exported.files.iter().map(|file| file.bytes.len()).sum();
        println!(
            "{agent:?}: {} files, {size} bytes; stored {} bytes in {save_took:?}; \
             again {} bytes in {again_took:?}; continued in {take_took:?}",
            exported.files.len(),
            saved.new_bytes,
            again.new_bytes,
        );
    }
}
