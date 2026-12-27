//! Making an entry of the public list from a plugin, and checking one that
//! someone made: that what is listed is what others get.

use std::path::Path;

use protocol::{ListedPlugin, PluginAbout, PluginRepository};

use crate::{
    CheckError, Folders, Manifest, access,
    copies::{self, Copy},
    list::{List, portable, read_entry, repository_of},
    listing, scaffold,
};

/// A plugin that is right to be listed.
#[derive(Debug)]
pub struct Publishing {
    pub entry: ListedPlugin,
    /// How it is listed now, if it is.
    pub before: Option<ListedPlugin>,
}

/// Makes the entry of the plugin in `folder`, for the list at `list`, once
/// all is right with it and others can fetch it. Blocks.
pub fn prepare(folders: &Folders, list: &str, folder: &Path) -> Result<Publishing, String> {
    let manifest = Manifest::read(folder)?;
    let about = &manifest.about;
    has_all(folder, about)?;
    let (address, commit) = engine::pushed(folder)?;
    let from = PluginRepository { address: open_address(&address), version: Some(commit) };
    // As others get it, which finds what was not pushed or is private.
    let copy = copies::fetch(folders, &from).map_err(|why| format!("Push it first. {why}"))?;
    let entry = entry_of(&copy, from.address);
    let before = List::fetch(folders, list, None)?.unwrap_or_default().find(&entry.id).cloned();
    if let Some(before) = &before {
        if before.repository != entry.repository {
            let other = &before.repository;
            return Err(format!("Another plugin is listed as {}, from {other}", entry.id));
        }
        if before.commit == entry.commit {
            return Err(format!("{} {} is listed already", about.name, about.version));
        }
        let number = |plugin: &ListedPlugin| semver::Version::parse(&plugin.about.version).ok();
        if number(before) >= number(&entry) {
            let listed = &before.about.version;
            return Err(format!("Raise `version` in plugin.toml: {listed} is listed already"));
        }
    }
    Ok(Publishing { entry, before })
}

/// Checks the entry in `file`, which is for the list at `list`, against the
/// plugin it names: as [`crate::check`] does, and that both say the same.
/// Blocks.
pub fn check_entry(
    folders: &Folders,
    list: &str,
    file: &Path,
    fetching: impl FnOnce(),
) -> Result<ListedPlugin, CheckError> {
    let wrong = |why: String| CheckError::Wrong(format!("{}: {why}", file.display()));
    let entry = read_entry(file, list).map_err(wrong)?;
    let copy = copies::fetch(folders, &repository_of(&entry)).map_err(wrong)?;
    if entry_of(&copy, entry.repository.clone()) != entry {
        let make = format!("`{} plugin publish` makes the entry", meta::APP_NAME);
        return Err(wrong(format!("It says something else than the plugin's plugin.toml. {make}")));
    }
    has_all(copy.folder(), &entry.about).map_err(wrong)?;
    scaffold::check(folders, copy.folder(), fetching)?;
    Ok(entry)
}

/// Checks that the plugin in `folder` has all that its page is made of.
fn has_all(folder: &Path, about: &PluginAbout) -> Result<(), String> {
    let missing = listing::missing(folder, about);
    if missing.is_empty() {
        return Ok(());
    }
    Err(format!("To be listed, it still needs:\n- {}", missing.join("\n- ")))
}

/// What the list says of `copy`, which came from `repository`.
fn entry_of(copy: &Copy, repository: String) -> ListedPlugin {
    let home = access::home();
    let Manifest { id, about, mut access, .. } = copy.manifest.clone();
    for path in access.read.iter_mut().chain(&mut access.write) {
        *path = portable(path, home.as_deref());
    }
    ListedPlugin { id, repository, commit: copy.commit.clone(), about, access }
}

/// The address all can read a repository at, for one its author pushes to:
/// without who that is, and what they sign in with.
fn open_address(address: &str) -> String {
    let plain = address.trim_end_matches('/');
    let plain = plain.strip_suffix(".git").unwrap_or(plain);
    let ssh = plain.strip_prefix("ssh://").and_then(|rest| rest.split_once('/'));
    let short = || plain.split_once(':').filter(|(host, _)| !host.contains('/'));
    let at = match (ssh, plain.contains("://")) {
        (Some(at), _) => Some(at),
        (None, true) => None,
        (None, false) => short(),
    };
    let Some((host, path)) = at else {
        let Some((scheme, rest)) = plain.split_once("://") else { return plain.to_owned() };
        let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
        let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
        return format!("{scheme}://{host}/{path}");
    };
    let host = host.split_once('@').map_or(host, |(_, host)| host);
    let host = host.split_once(':').map_or(host, |(host, _)| host);
    format!("https://{host}/{path}")
}

#[test]
fn what_an_author_pushes_to_is_told_as_others_read_it() {
    for (pushed, read) in [
        ("git@github.com:ada/ci-status.git", "https://github.com/ada/ci-status"),
        ("ssh://git@github.com/ada/ci-status", "https://github.com/ada/ci-status"),
        ("ssh://git@host.org:2222/ada/x.git", "https://host.org/ada/x"),
        ("https://github.com/ada/ci-status.git", "https://github.com/ada/ci-status"),
        ("https://github.com/ada/ci-status/", "https://github.com/ada/ci-status"),
        ("https://ada:secret@github.com/ada/ci-status.git", "https://github.com/ada/ci-status"),
        ("https://token@github.com/ada/ci-status", "https://github.com/ada/ci-status"),
        ("file:///srv/x", "file:///srv/x"),
    ] {
        assert_eq!(open_address(pushed), read);
    }
}
