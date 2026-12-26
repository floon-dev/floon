//! floon's own copies of plugins that come from git repositories.

use std::{io, path::Path};

use engine::{copy_repository, newest_commit};
use protocol::{PluginId, PluginRepository};
use tempfile::TempDir;

use crate::{Folders, MANIFEST, Manifest};

/// A plugin fetched, and not in its place yet.
#[derive(Debug)]
pub(crate) struct Copy {
    folder: TempDir,
    pub(crate) commit: String,
    pub(crate) manifest: Manifest,
}

impl Copy {
    pub(crate) fn folder(&self) -> &Path {
        self.folder.path()
    }
}

/// Whether git may be asked for `from`; why not, for people.
pub(crate) fn check(from: &PluginRepository) -> Result<(), String> {
    let PluginRepository { address, version } = from;
    let plain = |text: &str| !text.chars().any(|c| c.is_control() || c.is_whitespace());
    let wrong = || Err(format!("{address:?} is not the address of a git repository"));
    if !plain(address) || address.starts_with('-') {
        return wrong();
    }
    // `git@host:path`, as ssh has it, is no URL.
    if address.contains("://") {
        let Ok(url) = url::Url::parse(address) else { return wrong() };
        if !["https", "ssh", "file"].contains(&url.scheme()) {
            return Err(format!("Plugins come over https or ssh, not {}", url.scheme()));
        }
        if url.password().is_some() || url.scheme() == "https" && !url.username().is_empty() {
            // It would be kept, and shown.
            return Err("Leave the password out of the address: git asks for it".to_owned());
        }
    } else if !address.contains(':') || address.contains("::") {
        return wrong();
    }
    let named = |version: &str| {
        version.starts_with(|c: char| c.is_ascii_alphanumeric())
            && version.chars().all(|c| c.is_alphanumeric() || "._/-+@".contains(c))
            && !version.contains("..")
    };
    match version {
        Some(version) if !named(version) => Err(format!("{version:?} is no tag, branch or commit")),
        _ => Ok(()),
    }
}

/// Fetches the plugin that is at `from` now. Blocks.
pub(crate) fn fetch(folders: &Folders, from: &PluginRepository) -> Result<Copy, String> {
    let PluginRepository { address, version } = from;
    let folder = temporary(folders).map_err(|err| format!("It cannot be kept: {err}"))?;
    let commit = copy_repository(address, version.as_deref(), folder.path())
        .map_err(|why| not_reached(from, &why))?;
    if !folder.path().join(MANIFEST).is_file() {
        return Err(format!("{address} holds no plugin: there is no {MANIFEST} in it"));
    }
    let manifest = Manifest::read(folder.path())?;
    Ok(Copy { folder, commit, manifest })
}

/// What git's `why` means to someone who typed `from`.
fn not_reached(from: &PluginRepository, why: &str) -> String {
    let PluginRepository { address, version } = from;
    let no_version = ["couldn't find remote ref", "not our ref"].iter().any(|no| why.contains(no));
    match version {
        Some(version) if no_version => format!("{address} has no version {version}"),
        _ if is_missing(why) => {
            format!("There is no repository at {address}, or git may not read it")
        }
        _ => format!("{address} cannot be fetched: {}", plain(why)),
    }
}

/// Whether git's `why` says that there is no such repository, or that it
/// may not be read: hosts do not tell which of the two.
pub(crate) fn is_missing(why: &str) -> bool {
    const SAYS: [&str; 6] = [
        "could not read Username",
        "Authentication failed",
        "not found",
        "does not appear to be a git repository",
        "does not exist",
        "Permission denied",
    ];
    SAYS.iter().any(|says| why.contains(says))
}

/// Git's `why` as people say it.
pub(crate) fn plain(why: &str) -> &str {
    why.trim_start_matches("fatal: ")
}

/// What there is at `from`, where that is not of one of the commits
/// `known`: its commit and version. Blocks.
pub(crate) fn newer(
    folders: &Folders,
    from: &PluginRepository,
    known: &[String],
) -> Result<Option<(String, String)>, String> {
    let commit = newest_commit(&from.address, from.version.as_deref())
        .map_err(|why| not_reached(from, &why))?;
    if known.contains(&commit) {
        return Ok(None);
    }
    let copy = fetch(folders, from)?;
    Ok(Some((copy.commit, copy.manifest.about.version)))
}

/// Moves `copy` to its place. The one that was there is gone once what is
/// returned is dropped: its program may still run.
pub(crate) fn put(folders: &Folders, copy: &Copy) -> io::Result<TempDir> {
    let place = folders.copy_of(&copy.manifest.id);
    let old = take_away(folders, &copy.manifest.id)?;
    if let Some(all) = place.parent() {
        std::fs::create_dir_all(all)?;
    }
    if let Err(err) = std::fs::rename(copy.folder.path(), &place) {
        // Better the old one than none.
        let _ = std::fs::rename(old.path().join(OLD), &place);
        return Err(err);
    }
    Ok(old)
}

/// Takes the copy of `plugin` away, if there is one, as [`put`] does.
pub(crate) fn take_away(folders: &Folders, plugin: &PluginId) -> io::Result<TempDir> {
    let away = temporary(folders)?;
    match std::fs::rename(folders.copy_of(plugin), away.path().join(OLD)) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(away),
    }
}

/// Removes what was being fetched when floon ended.
pub(crate) fn clear(folders: &Folders) {
    let _ = std::fs::remove_dir_all(folders.fetching());
}

const OLD: &str = "old";

/// A folder beside the copies, so that one can be moved to the other.
pub(crate) fn temporary(folders: &Folders) -> io::Result<TempDir> {
    let within: &Path = &folders.fetching();
    std::fs::create_dir_all(within)?;
    tempfile::tempdir_in(within)
}

#[test]
fn only_addresses_that_are_safe_to_ask_git_for_are_right() {
    let repository = |address: &str, version: Option<&str>| {
        let version = version.map(str::to_owned);
        check(&PluginRepository { address: address.to_owned(), version })
    };
    for right in ["https://github.com/a/b", "ssh://git@host/x", "git@github.com:a/b", "file:///x"] {
        assert_eq!(repository(right, None), Ok(()), "{right}");
    }
    for wrong in [
        "http://github.com/a/b",
        "https://me:secret@github.com/a/b",
        "https://token@github.com/a/b",
        "ext::sh -c id",
        "ext::id",
        "--upload-pack=x:y",
        "just-a-name",
        "https://a b",
    ] {
        assert!(repository(wrong, None).is_err(), "{wrong}");
    }
    for (version, right) in [
        ("v1.2.0", true),
        ("feature/x", true),
        ("--all", false),
        ("a:refs/x", false),
        ("a..b", false),
    ] {
        assert_eq!(repository("https://a.b/c", Some(version)).is_ok(), right, "{version}");
    }
}

#[test]
fn what_git_says_is_told_in_plain_words() {
    let from = |version: Option<&str>| PluginRepository {
        address: "https://github.com/a/b".to_owned(),
        version: version.map(str::to_owned),
    };
    let private =
        "fatal: could not read Username for 'https://github.com': terminal prompts disabled";
    let none = "There is no repository at https://github.com/a/b, or git may not read it";
    assert_eq!(not_reached(&from(None), private), none);
    let gone = "fatal: couldn't find remote ref v9";
    assert_eq!(not_reached(&from(Some("v9")), gone), "https://github.com/a/b has no version v9");
    let offline = "fatal: unable to access 'https://github.com/a/b/': Could not resolve host";
    assert!(not_reached(&from(None), offline).ends_with(
        "fetched: unable to access \
        'https://github.com/a/b/': Could not resolve host"
    ));
}
