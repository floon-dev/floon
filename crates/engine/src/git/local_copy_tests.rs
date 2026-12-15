//! floon's local copy against a remote that is a folder: two computers'
//! copies, taking turns.

use std::path::{Path, PathBuf};

use super::local_copy::{LocalCopy, NewCommit, Pushed, copy_name};
use crate::git::Git;

const REF: &str = "refs/floon/me/p1/s1/v1";

/// A remote that serves partial clones, as GitHub does.
fn remote(dir: &Path) -> String {
    let path = dir.join("remote.git");
    assert!(Git::new(dir).args(["init", "--quiet", "--bare"]).arg(&path).succeeds());
    assert!(Git::new(&path).args(["config", "uploadpack.allowFilter", "true"]).succeeds());
    assert!(Git::new(&path).args(["config", "uploadpack.allowAnySHA1InWant", "true"]).succeeds());
    format!("file://{}", path.display())
}

fn copy(dir: &Path, name: &str, url: &str) -> (LocalCopy, PathBuf) {
    let path = dir.join(name);
    (LocalCopy::open(&path, url).unwrap(), path)
}

fn commit(
    copy: &LocalCopy,
    parent: Option<&str>,
    message: &str,
    put: &[(&str, &[u8])],
) -> Result<String, String> {
    copy.commit(&NewCommit {
        reference: REF,
        parent,
        message,
        put: put.to_vec(),
        remove: Vec::new(),
    })
}

#[test]
fn a_version_goes_back_and_forth_between_two_computers() {
    let dir = tempfile::tempdir().unwrap();
    let url = remote(dir.path());
    let (laptop, _) = copy(dir.path(), "laptop", &url);
    let (desktop, _) = copy(dir.path(), "desktop", &url);

    let first = commit(&laptop, None, "one", &[("manifest", b"m1"), ("p/aa", b"piece a")]).unwrap();
    laptop.queue(REF).unwrap();
    assert_eq!(laptop.push_queued().unwrap(), vec![(REF.to_owned(), Pushed::Done)]);
    assert_eq!(laptop.queued().unwrap(), Vec::<String>::new());
    assert_eq!(laptop.fetched(REF).as_deref(), Some(first.as_str()));

    // The desktop lists it, fetches commits and trees only, and reads.
    let listed = desktop.list("refs/floon/me/p1").unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!((listed[0].name.as_str(), listed[0].commit.as_str()), (REF, first.as_str()));
    desktop.fetch(&[REF]).unwrap();
    assert_eq!(desktop.fetched(REF).as_deref(), Some(first.as_str()));
    assert_eq!(desktop.message(&first).unwrap(), "one");
    let files = desktop.files(&first).unwrap();
    let piece = files["p/aa"].clone();
    let read = desktop.read(&[&piece, &files["manifest"]]).unwrap();
    assert_eq!(read[&piece], b"piece a");

    // It goes on there, on top of what it fetched.
    let second = desktop
        .commit(&NewCommit {
            reference: REF,
            parent: Some(&first),
            message: "two",
            put: vec![("manifest", b"m2"), ("p/bb", b"piece b")],
            remove: vec!["p/aa"],
        })
        .unwrap();
    assert_eq!(desktop.push(&[REF]).unwrap(), vec![(REF.to_owned(), Pushed::Done)]);
    let mut paths: Vec<String> = desktop.files(&second).unwrap().into_keys().collect();
    paths.sort();
    assert_eq!(paths, ["manifest", "p/bb"]);

    // Back on the laptop.
    laptop.fetch(&[REF]).unwrap();
    assert_eq!(laptop.fetched(REF).as_deref(), Some(second.as_str()));
}

#[test]
fn a_version_that_went_on_elsewhere_is_not_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let url = remote(dir.path());
    let (laptop, _) = copy(dir.path(), "laptop", &url);
    let (desktop, _) = copy(dir.path(), "desktop", &url);
    let first = commit(&laptop, None, "one", &[("manifest", b"m1")]).unwrap();
    laptop.push(&[REF]).unwrap();
    desktop.fetch(&[REF]).unwrap();
    commit(&desktop, Some(&first), "desktop", &[("manifest", b"m2")]).unwrap();
    assert_eq!(desktop.push(&[REF]).unwrap(), vec![(REF.to_owned(), Pushed::Done)]);

    // The laptop went on too, from the same point.
    let own = commit(&laptop, Some(&first), "laptop", &[("manifest", b"m3")]).unwrap();
    laptop.queue(REF).unwrap();
    assert_eq!(laptop.push_queued().unwrap(), vec![(REF.to_owned(), Pushed::Behind)]);
    assert_eq!(laptop.queued().unwrap(), [REF], "kept for floon to decide");
    assert_eq!(laptop.tip(REF).as_deref(), Some(own.as_str()), "its turns are kept here");
    laptop.unqueue(REF).unwrap();
    assert_eq!(laptop.queued().unwrap(), Vec::<String>::new());
}

#[test]
fn a_commit_that_does_not_follow_its_ref_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (copy, _) = copy(dir.path(), "copy", &remote(dir.path()));
    let first = commit(&copy, None, "one", &[("manifest", b"1")]).unwrap();
    commit(&copy, Some(&first), "two", &[("manifest", b"2")]).unwrap();
    assert!(commit(&copy, Some(&first), "three", &[("manifest", b"3")]).is_err());
    assert!(commit(&copy, None, "orphan", &[("manifest", b"4")]).is_err());
}

#[test]
fn only_floons_refs_and_paths_are_taken() {
    let dir = tempfile::tempdir().unwrap();
    let (copy, _) = copy(dir.path(), "copy", &remote(dir.path()));
    let odd = |reference, path: &'static str| {
        copy.commit(&NewCommit {
            reference,
            parent: None,
            message: "x",
            put: vec![(path, b"x".as_slice())],
            remove: Vec::new(),
        })
    };
    assert!(odd("refs/heads/main", "manifest").is_err());
    assert!(odd("refs/floon/me/A", "manifest").is_err());
    assert!(odd("refs/floon/me/../x", "manifest").is_err());
    assert!(odd(REF, "../manifest").is_err());
    assert!(odd(REF, "p/a b").is_err());
    assert!(copy.push(&["refs/heads/main"]).is_err());
    assert!(copy.list("refs/heads").is_err());
}

#[test]
fn a_push_the_host_refuses_says_why_and_stays_queued() {
    let dir = tempfile::tempdir().unwrap();
    let url = remote(dir.path());
    let hook = dir.path().join("remote.git/hooks/pre-receive");
    std::fs::write(&hook, "#!/bin/sh\necho 'push declined by a rule' >&2\nexit 1\n").unwrap();
    std::os::unix::fs::PermissionsExt::set_mode(
        &mut std::fs::metadata(&hook).unwrap().permissions(),
        0o755,
    );
    std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let (copy, _) = copy(dir.path(), "copy", &url);
    commit(&copy, None, "one", &[("manifest", b"1")]).unwrap();
    copy.queue(REF).unwrap();
    let pushed = copy.push_queued().unwrap();
    assert!(
        matches!(&pushed[..], [(r, Pushed::Refused(why))] if r == REF && why.contains("declined")),
        "{pushed:?}"
    );
    assert_eq!(copy.queued().unwrap(), [REF]);
}

#[test]
fn an_unreachable_remote_keeps_the_queue() {
    let dir = tempfile::tempdir().unwrap();
    let missing = format!("file://{}", dir.path().join("gone.git").display());
    let (copy, _) = copy(dir.path(), "copy", &missing);
    commit(&copy, None, "one", &[("manifest", b"1")]).unwrap();
    copy.queue(REF).unwrap();
    assert!(copy.push_queued().is_err());
    assert_eq!(copy.queued().unwrap(), [REF]);
    assert!(copy.list("refs/floon/me").is_err());
}

#[test]
fn a_copy_follows_its_remote_to_a_new_address() {
    let dir = tempfile::tempdir().unwrap();
    let url = remote(dir.path());
    let path = dir.path().join("copy");
    LocalCopy::open(&path, "file:///elsewhere.git").unwrap();
    let copy = LocalCopy::open(&path, &url).unwrap();
    commit(&copy, None, "one", &[("manifest", b"1")]).unwrap();
    assert_eq!(copy.push(&[REF]).unwrap(), vec![(REF.to_owned(), Pushed::Done)]);
}

#[test]
fn every_address_of_a_repository_has_one_copy() {
    for url in [
        "git@github.com:Owner/Name.git",
        "https://github.com/owner/name",
        "https://user@GitHub.com/owner/name.git/",
        "ssh://git@github.com:22/owner/name.git",
    ] {
        assert_eq!(copy_name(url), "github.com/owner/name", "{url}");
    }
    assert_eq!(copy_name("git@gitlab.com:group/sub/project.git"), "gitlab.com/group/sub/project");
    assert_eq!(copy_name("/srv/git/project.git"), "local/srv/git/project");
    assert_eq!(copy_name("file:///srv/git/project.git"), "local/srv/git/project");
    assert_eq!(copy_name("https://host/../x"), "host/-/x");
}

/// The round trip against a real host, run by hand:
/// `FLOON_SYNC_REMOTE=<url> cargo test -p engine -- --ignored a_real_host`.
/// Pushes 20 MB of random objects under a ref of its own, and deletes
/// the ref again only if `FLOON_SYNC_CLEAN=1`.
#[test]
#[ignore = "needs a remote of its own, by hand"]
fn a_real_host_takes_floons_refs_and_serves_them_partly() {
    let url = std::env::var("FLOON_SYNC_REMOTE").expect("FLOON_SYNC_REMOTE");
    let dir = tempfile::tempdir().unwrap();
    let (laptop, _) = copy(dir.path(), "laptop", &url);
    let (desktop, _) = copy(dir.path(), "desktop", &url);
    let reference = format!("refs/floon/me/test/{}/v1", std::process::id());
    let noise = |seed: u64, len: usize| -> Vec<u8> {
        let mut state = seed | 1;
        (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state.to_le_bytes()[0]
            })
            .collect()
    };
    let pieces: Vec<(String, Vec<u8>)> =
        (0..20).map(|n| (format!("p/{n:02}"), noise(n * 2 + 1, 1 << 20))).collect();
    let mut put: Vec<(&str, &[u8])> =
        pieces.iter().map(|(path, bytes)| (path.as_str(), bytes.as_slice())).collect();
    put.push(("manifest", b"m1"));

    let started = std::time::Instant::now();
    let first = laptop
        .commit(&NewCommit {
            reference: &reference,
            parent: None,
            message: "one",
            put,
            remove: Vec::new(),
        })
        .unwrap();
    laptop.queue(&reference).unwrap();
    assert_eq!(laptop.push_queued().unwrap(), vec![(reference.clone(), Pushed::Done)]);
    eprintln!("first push of 20 MB: {:.1?}", started.elapsed());

    let started = std::time::Instant::now();
    let listed = desktop.list("refs/floon/me/test").unwrap();
    assert!(listed.iter().any(|r| r.name == reference && r.commit == first));
    desktop.fetch(&[&reference]).unwrap();
    eprintln!("list and fetch without blobs: {:.1?}", started.elapsed());
    let files = desktop.files(&first).unwrap();
    let missing: Vec<&str> = files.values().map(String::as_str).collect();
    let started = std::time::Instant::now();
    let read = desktop.read(&missing).unwrap();
    eprintln!("blobs read on demand: {} in {:.1?}", read.len(), started.elapsed());
    assert_eq!(read[&files["p/07"]], pieces[7].1);

    let started = std::time::Instant::now();
    desktop
        .commit(&NewCommit {
            reference: &reference,
            parent: Some(&first),
            message: "two",
            put: vec![("manifest", b"m2"), ("p/20", b"new")],
            remove: Vec::new(),
        })
        .unwrap();
    assert_eq!(desktop.push(&[&reference]).unwrap(), vec![(reference.clone(), Pushed::Done)]);
    eprintln!("push after a turn: {:.1?}", started.elapsed());

    let own = laptop
        .commit(&NewCommit {
            reference: &reference,
            parent: Some(&first),
            message: "laptop",
            put: vec![("manifest", b"m3")],
            remove: Vec::new(),
        })
        .unwrap();
    assert_eq!(laptop.push(&[&reference]).unwrap(), vec![(reference.clone(), Pushed::Behind)]);
    assert_eq!(laptop.tip(&reference).as_deref(), Some(own.as_str()));

    if std::env::var("FLOON_SYNC_CLEAN").is_ok_and(|clean| clean == "1") {
        let deleted = Git::new(dir.path().join("laptop").as_path())
            .args(["push", "origin", "--delete", &reference])
            .network(crate::git::Network::Background)
            .run();
        eprintln!("deleted: {}", deleted.is_ok());
    }
}
