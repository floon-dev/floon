//! Listing and switching branches in real repositories: a bare remote and
//! two clones of it, `here` (where floon works) and `there` (someone else).

use protocol::{Operation, Refusal};

use super::{
    branches,
    ops::Stop,
    ops_tests::{commit_all, git, refusal, repos, write},
};

/// `there` publishes a branch `feature` that changes `a.txt`; `here`
/// fetches it.
fn with_feature() -> Option<super::ops_tests::Repos> {
    let repos = repos()?;
    git(&repos.there, &["switch", "-q", "-c", "feature"]);
    write(&repos.there, "a.txt", "one\nTWO\nthree\n");
    commit_all(&repos.there, "feature work");
    git(&repos.there, &["push", "-q", "-u", "origin", "feature"]);
    branches::fetch_all(&repos.here).unwrap();
    Some(repos)
}

#[test]
fn branches_are_listed_current_first_then_local_and_remote_ones() {
    let Some(repos) = with_feature() else { return };
    let here = &repos.here;
    git(here, &["branch", "-q", "dev"]);
    git(here, &["switch", "-q", "dev"]);
    git(here, &["switch", "-q", "main"]);
    let list = branches::list(here).unwrap();
    assert_eq!(list.current.as_deref(), Some("main"));
    assert_eq!(list.recent, ["dev"]);
    let local: Vec<&str> = list.local.iter().map(|b| b.name.as_str()).collect();
    assert!(local.contains(&"main") && local.contains(&"dev"));
    let main = list.local.iter().find(|b| b.name == "main").unwrap();
    assert_eq!(main.upstream.as_deref(), Some("origin/main"));
    // `origin/main` goes with the local `main`; `origin/HEAD` is no branch.
    let remote: Vec<&str> = list.remote.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(remote, ["origin/feature"]);
    assert_eq!(list.remote[0].local_name(), "feature");
}

#[test]
fn a_remote_branch_becomes_a_local_one_that_tracks_it() {
    let Some(repos) = with_feature() else { return };
    let here = &repos.here;
    let plan = branches::check_switch(here, "origin/feature", true).unwrap();
    assert_eq!(plan.branch, "feature");
    assert_eq!(plan.create_from.as_deref(), Some("origin/feature"));
    assert_eq!(plan.carried, Vec::<std::path::PathBuf>::new());
    let summary = branches::switch(&plan).unwrap();
    assert_eq!(summary, "Switched to feature, a new branch tracking origin/feature");
    assert_eq!(git(here, &["rev-parse", "--abbrev-ref", "feature@{upstream}"]), "origin/feature");
    assert_eq!(std::fs::read_to_string(here.join("a.txt")).unwrap(), "one\nTWO\nthree\n");
    // Back to main, a local branch, which is listed as recent.
    let plan = branches::check_switch(here, "main", false).unwrap();
    branches::switch(&plan).unwrap();
    assert_eq!(branches::list(here).unwrap().recent, ["feature"]);
    // The remote's branch now goes through the local one.
    let again = branches::check_switch(here, "origin/feature", true).unwrap();
    assert_eq!((again.branch.as_str(), again.create_from), ("feature", None));
}

#[test]
fn changes_come_along_where_the_other_branch_leaves_their_files_alone() {
    let Some(repos) = with_feature() else { return };
    let here = &repos.here;
    write(here, "b.txt", "mine\n");
    write(here, "new.txt", "new\n");
    let plan = branches::check_switch(here, "origin/feature", true).unwrap();
    assert_eq!(plan.carried, [here.join("b.txt"), here.join("new.txt")]);
    let summary = branches::switch(&plan).unwrap();
    assert!(summary.ends_with("; 2 changed files came along"), "{summary}");
    assert_eq!(std::fs::read_to_string(here.join("b.txt")).unwrap(), "mine\n");
    assert_eq!(std::fs::read_to_string(here.join("new.txt")).unwrap(), "new\n");
}

#[test]
fn changes_the_other_branch_would_overwrite_are_kept_and_switching_refused() {
    let Some(repos) = with_feature() else { return };
    let here = &repos.here;
    write(here, "a.txt", "my own\n");
    let refused = refusal(branches::check_switch(here, "origin/feature", true));
    assert_eq!(refused, Refusal::WouldOverwrite { files: vec![here.join("a.txt")] });

    // An untracked file the other branch has, too.
    git(here, &["checkout", "-q", "--", "a.txt"]);
    git(&repos.there, &["switch", "-q", "feature"]);
    write(&repos.there, "c.txt", "theirs\n");
    commit_all(&repos.there, "add c");
    git(&repos.there, &["push", "-q"]);
    branches::fetch_all(here).unwrap();
    write(here, "c.txt", "mine\n");
    let refused = refusal(branches::check_switch(here, "origin/feature", true));
    assert_eq!(refused, Refusal::WouldOverwrite { files: vec![here.join("c.txt")] });
    assert_eq!(std::fs::read_to_string(here.join("c.txt")).unwrap(), "mine\n");
}

#[test]
fn a_plan_is_refused_once_the_repository_changed() {
    let Some(repos) = with_feature() else { return };
    let here = &repos.here;
    let plan = branches::check_switch(here, "origin/feature", true).unwrap();
    // A change to a file the branch has another version of, made after
    // the check.
    write(here, "a.txt", "typed meanwhile\n");
    let refused = refusal(branches::switch(&plan));
    assert_eq!(refused, Refusal::WouldOverwrite { files: vec![here.join("a.txt")] });
    git(here, &["checkout", "-q", "--", "a.txt"]);
    // A commit made after the check.
    write(here, "b.txt", "committed\n");
    commit_all(here, "meanwhile");
    assert_eq!(refusal(branches::switch(&plan)), Refusal::Changed);
}

#[test]
fn switching_waits_for_git_and_keeps_commits_on_no_branch() {
    let Some(repos) = with_feature() else { return };
    let here = &repos.here;
    assert_eq!(
        refusal(branches::check_switch(here, "main", false)),
        Refusal::AlreadyOn { branch: "main".into() }
    );
    // A local branch of the name that tracks something else.
    git(here, &["branch", "-q", "--no-track", "feature", "main"]);
    assert_eq!(
        refusal(branches::check_switch(here, "origin/feature", true)),
        Refusal::BranchExists { branch: "feature".into() }
    );
    git(here, &["branch", "-q", "-D", "feature"]);
    // A commit made on no branch.
    git(here, &["switch", "-q", "--detach"]);
    write(here, "b.txt", "lost?\n");
    commit_all(here, "detached work");
    assert_eq!(refusal(branches::check_switch(here, "main", false)), Refusal::DetachedCommits);
    // Detached on a commit a branch has: nothing to lose.
    git(here, &["switch", "-q", "--detach", "main"]);
    assert!(branches::check_switch(here, "origin/feature", true).is_ok());
    // In the middle of a merge.
    git(here, &["switch", "-q", "main"]);
    git(here, &["merge", "-q", "--no-commit", "--no-ff", "origin/feature"]);
    assert_eq!(
        refusal(branches::check_switch(here, "origin/feature", true)),
        Refusal::InProgress { operation: Operation::Merge }
    );
}

#[test]
fn a_branch_gone_meanwhile_fails_plainly() {
    let Some(repos) = with_feature() else { return };
    match branches::check_switch(&repos.here, "nothing", false) {
        Err(Stop::Failed(message)) => assert!(message.contains("nothing"), "{message}"),
        other => panic!("expected a failure, got {other:?}"),
    }
}

#[test]
fn branches_deleted_on_the_remote_are_forgotten_and_their_local_ones_gone() {
    let Some(repos) = with_feature() else { return };
    let here = &repos.here;
    git(&repos.there, &["switch", "-q", "-c", "old"]);
    git(&repos.there, &["push", "-q", "-u", "origin", "old"]);
    branches::fetch_all(here).unwrap();
    // `feature` gets a local branch here; `old` stays on the remote only.
    let plan = branches::check_switch(here, "origin/feature", true).unwrap();
    branches::switch(&plan).unwrap();
    let remote = |list: &protocol::Branches| -> Vec<String> {
        list.remote.iter().map(|b| b.name.clone()).collect()
    };
    assert_eq!(remote(&branches::list(here).unwrap()), ["origin/old"]);

    git(&repos.there, &["push", "-q", "origin", "--delete", "feature", "old"]);
    branches::fetch_all(here).unwrap();
    let list = branches::list(here).unwrap();
    assert_eq!(remote(&list), Vec::<String>::new());
    let feature = list.local.iter().find(|b| b.name == "feature").unwrap();
    assert!(feature.gone);
    // The local branch keeps its commits.
    assert_eq!(git(here, &["log", "-1", "--format=%s", "feature"]), "feature work");
}
