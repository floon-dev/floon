//! What a plugin may do: whether the user allowed what it asks for, and
//! whether that is as good as everything.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use protocol::{PluginAccess, Right};

/// Rights a plugin may not have: they are the user's, about who else may do
/// what, or floon itself.
const NEVER: [Right; 6] =
    [Right::Host, Right::Relay, Right::Plugins, Right::Devices, Right::Visits, Right::Sync];

pub(crate) fn may_ask_for(right: Right) -> bool {
    !NEVER.contains(&right)
}

/// Whether one allowed `allowed` may do all of `asked`.
pub(crate) fn covers(allowed: &PluginAccess, asked: &PluginAccess) -> bool {
    fn all<T: PartialEq>(allowed: &[T], asked: &[T]) -> bool {
        asked.iter().all(|one| allowed.contains(one))
    }
    all(&allowed.rights, &asked.rights)
        && all(&allowed.accounts, &asked.accounts)
        && (allowed.unlimited
            || !asked.unlimited
                && all(&allowed.net, &asked.net)
                && all(&allowed.read, &asked.read)
                && (allowed.read_projects || !asked.read_projects)
                && all(&allowed.write, &asked.write))
}

/// Whether `access` lets a plugin do all the user may, if only in a
/// roundabout way. Accounts do not: the user is asked before each change. What is typed into a terminal, asked of an agent or run in
/// a new tab runs as the user, databases read and write files, and who is
/// invited may prompt agents. What is written outside the plugin's own folder
/// may be run later: settings of a shell, or of git.
pub(crate) fn is_full(access: &PluginAccess, home: Option<&Path>) -> bool {
    const REACH_OUT: [Right; 6] = [
        Right::Workspace,
        Right::Terminals,
        Right::Agents,
        Right::Files,
        Right::Databases,
        Right::Sharing,
    ];
    let holds_home = |path: &PathBuf| home.is_some_and(|home| home.starts_with(path));
    access.unlimited
        || access.rights.iter().any(|right| REACH_OUT.contains(right))
        || !access.write.is_empty()
        || access.read.iter().any(holds_home)
}

/// The folders of `projects` that a plugin allowed to read projects may
/// read: not one that holds all the user has, nor what is in one of
/// `hidden`. Each once, and in order, to tell whether they are others.
pub(crate) fn readable(
    projects: &[PathBuf],
    home: Option<&Path>,
    hidden: &[PathBuf],
) -> BTreeSet<PathBuf> {
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let home = home.map(real);
    let hidden: Vec<PathBuf> = hidden.iter().map(|path| real(path)).collect();
    let mut readable = projects.to_vec();
    readable.retain(|project| {
        let project = real(project);
        !home.as_ref().is_some_and(|home| home.starts_with(&project))
            && !hidden.iter().any(|hidden| project.starts_with(hidden))
    });
    readable.into_iter().collect()
}

/// The user's home folder.
pub(crate) fn home() -> Option<PathBuf> {
    std::env::home_dir().filter(|home| home.is_absolute())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rights(rights: &[Right]) -> PluginAccess {
        PluginAccess { rights: rights.to_vec(), ..PluginAccess::default() }
    }

    #[test]
    fn asking_for_more_than_allowed_is_not_covered() {
        let allowed = PluginAccess {
            net: vec!["api.github.com".into()],
            read: vec!["/srv".into()],
            ..rights(&[Right::AgentsRead, Right::GitRead])
        };
        assert!(covers(&allowed, &allowed));
        assert!(covers(&allowed, &rights(&[Right::GitRead])), "less is fine");
        assert!(!covers(&allowed, &rights(&[Right::Agents])));
        assert!(!covers(&allowed, &PluginAccess { net: vec!["*".into()], ..allowed.clone() }));
        let projects = PluginAccess { read_projects: true, ..allowed.clone() };
        assert!(!covers(&allowed, &projects) && covers(&projects, &allowed));
        let writes = PluginAccess { write: vec!["/srv".into()], ..allowed.clone() };
        assert!(!covers(&allowed, &writes));
        let accounts = PluginAccess { accounts: vec!["github.com".into()], ..allowed.clone() };
        assert!(!covers(&allowed, &accounts) && covers(&accounts, &allowed));
        // Allowed all on the computer, but still not all in floon.
        let unlimited = PluginAccess { unlimited: true, ..rights(&[Right::GitRead]) };
        assert!(!covers(&allowed, &unlimited));
        assert!(covers(&unlimited, &PluginAccess { rights: vec![Right::GitRead], ..writes }));
        assert!(!covers(&unlimited, &rights(&[Right::Agents])));
    }

    #[test]
    fn what_reaches_out_of_the_sandbox_is_full_access() {
        let home = Some(Path::new("/home/me"));
        for right in [Right::Agents, Right::Terminals, Right::Workspace, Right::Databases] {
            assert!(is_full(&rights(&[right]), home), "{right:?}");
        }
        assert!(!is_full(&rights(&[Right::AgentsRead, Right::Git, Right::WorkspaceRead]), home));
        let write = PluginAccess { write: vec!["/home/me/notes".into()], ..rights(&[]) };
        assert!(is_full(&write, home));
        let read = |path: &str| PluginAccess { read: vec![path.into()], ..rights(&[]) };
        assert!(is_full(&read("/home/me"), home) && is_full(&read("/"), home));
        assert!(!is_full(&read("/home/me/notes"), home));
        assert!(!is_full(&PluginAccess { read_projects: true, ..rights(&[]) }, home));
    }

    #[test]
    fn a_project_that_holds_the_home_folder_is_not_read() {
        let paths = |paths: &[&str]| -> Vec<PathBuf> { paths.iter().map(PathBuf::from).collect() };
        let projects =
            paths(&["/home/me/b", "/home/me", "/home/me/a", "/", "/home/me/a", "/home/me/.x/y"]);
        let found = readable(&projects, Some(Path::new("/home/me")), &paths(&["/home/me/.x"]));
        assert_eq!(found.into_iter().collect::<Vec<_>>(), paths(&["/home/me/a", "/home/me/b"]));
    }
}
