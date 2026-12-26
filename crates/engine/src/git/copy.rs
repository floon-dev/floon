//! What a repository elsewhere holds, copied without its history: for code
//! of others, which is not trusted. Nothing in it runs, no link in it leads
//! anywhere, and git reaches it by safe ways only.

use std::path::Path;

use super::{Git, Network};

/// How git may reach a repository: not by programs an address could name,
/// nor in the open.
const PROTOCOLS: &str = "https:ssh:file";

/// The newest commit of the repository at `address`: of `version`, a tag, a
/// branch or a commit, or of its main branch. Asks nobody. Blocks.
pub fn newest_commit(address: &str, version: Option<&str>) -> Result<String, String> {
    if let Some(commit) = version.filter(|version| is_commit(version)) {
        return Ok(commit.to_owned());
    }
    let wanted = match version {
        // A tag may be an object of its own, which leads to the commit.
        Some(version) => vec![
            format!("refs/tags/{version}^{{}}"),
            format!("refs/tags/{version}"),
            format!("refs/heads/{version}"),
        ],
        None => vec!["HEAD".to_owned()],
    };
    let told = Git::new(Path::new("/"))
        .args(["ls-remote", "--", address])
        .args(&wanted)
        .env("GIT_ALLOW_PROTOCOL", PROTOCOLS)
        .network(Network::Background)
        .read()?;
    let commit_of = |name: &String| {
        told.lines().find_map(|line| {
            let (commit, told) = line.split_once('\t')?;
            (told == name).then(|| commit.to_owned())
        })
    };
    wanted.iter().find_map(commit_of).ok_or_else(|| match version {
        Some(version) => format!("It has no version {version}"),
        None => "It is empty".to_owned(),
    })
}

/// Copies what the repository at `address` holds into `folder`, which is
/// empty, and gives the commit it is of. The user waits for it, and may be
/// asked for a password. Blocks.
pub fn copy_repository(
    address: &str,
    version: Option<&str>,
    folder: &Path,
) -> Result<String, String> {
    let git = || {
        Git::new(folder)
            .args(["-c", "core.hooksPath=/dev/null", "-c", "core.symlinks=false"])
            .args(["-c", "advice.detachedHead=false"])
            .env("GIT_ALLOW_PROTOCOL", PROTOCOLS)
    };
    git().args(["init", "--quiet", "--template="]).run()?;
    git()
        .args(["fetch", "--quiet", "--depth=1", "--no-tags", "--no-recurse-submodules", "--"])
        .args([address, version.unwrap_or("HEAD")])
        .network(Network::Interactive)
        .run()?;
    git().args(["checkout", "--quiet", "FETCH_HEAD"]).run()?;
    let commit = git().args(["rev-parse", "HEAD"]).read()?;
    std::fs::remove_dir_all(folder.join(".git"))
        .map_err(|err| format!("Its history could not be removed: {err}"))?;
    Ok(commit)
}

/// Where the repository whose top is `folder` is pushed to, and its commit,
/// if there is nothing in it that is not committed.
pub fn pushed(folder: &Path) -> Result<(String, String), String> {
    let git = |args: &[&str]| Git::new(folder).args(args).read();
    let top = git(&["rev-parse", "--show-toplevel"])
        .map_err(|_| "It is in no git repository".to_owned())?;
    if Path::new(&top).canonicalize().ok() != folder.canonicalize().ok() {
        return Err(format!("It has to be at the top of its git repository, which is {top}"));
    }
    if !git(&["status", "--porcelain"])?.is_empty() {
        return Err("Commit your changes first".to_owned());
    }
    let commit =
        git(&["rev-parse", "--verify", "HEAD"]).map_err(|_| "Nothing is committed".to_owned())?;
    let remotes = git(&["remote"])?;
    let origin = remotes.lines().find(|name| *name == "origin").or(remotes.lines().next());
    let remote = origin.ok_or("Push it to a host such as GitHub first: it has no remote")?;
    Ok((git(&["remote", "get-url", remote])?, commit))
}

/// Whether `version` names a commit in full.
fn is_commit(version: &str) -> bool {
    version.len() == 40 && version.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(folder: &Path, args: &[&str]) -> String {
        let who = ["-c", "user.name=Test", "-c", "user.email=test@example.com"];
        Git::new(folder).args(who).args(args).read().unwrap()
    }

    #[test]
    fn a_copy_is_of_the_version_asked_for_and_holds_nothing_that_acts() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("from");
        std::fs::create_dir(&from).unwrap();
        run(&from, &["init", "--quiet", "--initial-branch=main"]);
        std::fs::write(from.join("a"), "one").unwrap();
        std::os::unix::fs::symlink("/etc/passwd", from.join("link")).unwrap();
        run(&from, &["add", "."]);
        run(&from, &["commit", "--quiet", "--message=one"]);
        run(&from, &["tag", "--annotate", "v1", "--message=one"]);
        let first = run(&from, &["rev-parse", "HEAD"]);
        std::fs::write(from.join("a"), "two").unwrap();
        run(&from, &["commit", "--quiet", "--all", "--message=two"]);
        let second = run(&from, &["rev-parse", "HEAD"]);

        let address = format!("file://{}", from.display());
        for (version, commit, text) in [
            (None, &second, "two"),
            (Some("main"), &second, "two"),
            (Some("v1"), &first, "one"),
            (Some(&*second), &second, "two"),
        ] {
            assert_eq!(newest_commit(&address, version).as_ref(), Ok(commit));
            let into = tempfile::tempdir().unwrap();
            assert_eq!(copy_repository(&address, version, into.path()).as_ref(), Ok(commit));
            assert_eq!(std::fs::read_to_string(into.path().join("a")).unwrap(), text);
            assert!(!into.path().join(".git").exists());
            // As text: it leads nowhere.
            assert!(into.path().join("link").symlink_metadata().unwrap().is_file());
        }
        assert_eq!(newest_commit(&address, Some("v2")), Err("It has no version v2".to_owned()));
        let into = tempfile::tempdir().unwrap();
        for unsafe_one in ["ext::touch /tmp/x", "http://localhost/x", "git://localhost/x"] {
            assert!(newest_commit(unsafe_one, None).unwrap_err().contains("not allowed"));
            assert!(copy_repository(unsafe_one, None, into.path()).is_err());
        }
    }
}
