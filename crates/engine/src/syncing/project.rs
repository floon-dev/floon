//! What sync needs of a project's checkout: the remote its sessions go
//! to, and the code at a sync. Read only; the checkout is never changed.

use std::path::Path;

use crate::git::Git;

/// The code a session was on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Code {
    pub branch: Option<String>,
    pub commit: Option<String>,
    /// The commit is on a remote.
    pub pushed: bool,
}

/// The address of the remote the sessions of the checkout at `folder`
/// go to: the one its branch tracks, else `origin`; `None` without one.
pub(crate) fn remote_url(folder: &Path) -> Option<String> {
    let git = || Git::new(folder);
    let branch = git().args(["symbolic-ref", "--quiet", "--short", "HEAD"]).read().ok();
    let tracked = branch.and_then(|branch| {
        git().args(["config", "--get", &format!("branch.{branch}.remote")]).read().ok()
    });
    // "." is the checkout itself.
    let remote = tracked.filter(|remote| remote != ".").unwrap_or_else(|| "origin".into());
    git().args(["remote", "get-url", "--", &remote]).read().ok().filter(|url| !url.is_empty())
}

/// The code of the checkout at `folder` now.
pub(crate) fn code(folder: &Path) -> Code {
    let git = || Git::new(folder);
    let branch = git().args(["symbolic-ref", "--quiet", "--short", "HEAD"]).read().ok();
    let commit = git().args(["rev-parse", "--verify", "--quiet", "HEAD"]).read().ok();
    // Pushed when no commit up to it is missing from every remote.
    let pushed = commit.as_ref().is_some_and(|commit| {
        git()
            .args(["rev-list", "-1", commit, "--not", "--remotes"])
            .read()
            .is_ok_and(|unpushed| unpushed.is_empty())
    });
    Code { branch, commit, pushed }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn the_remote_and_the_code_of_a_checkout() {
        let dir = tempfile::tempdir().unwrap();
        let (remote, work) = (dir.path().join("remote.git"), dir.path().join("work"));
        git(dir.path(), &["init", "--quiet", "--bare", remote.to_str().unwrap()]);
        git(dir.path(), &["init", "--quiet", "-b", "main", work.to_str().unwrap()]);
        assert_eq!(remote_url(&work), None);
        assert_eq!(code(&work), Code { branch: Some("main".into()), ..Code::default() });

        git(&work, &["remote", "add", "origin", remote.to_str().unwrap()]);
        git(&work, &["commit", "--quiet", "--allow-empty", "-m", "one"]);
        assert_eq!(remote_url(&work).as_deref(), remote.to_str());
        let unpushed = code(&work);
        assert_eq!(unpushed.branch.as_deref(), Some("main"));
        assert_eq!(unpushed.commit.as_ref().map(String::len), Some(40));
        assert!(!unpushed.pushed);

        git(&work, &["push", "--quiet", "-u", "origin", "main"]);
        assert!(code(&work).pushed);
    }
}
