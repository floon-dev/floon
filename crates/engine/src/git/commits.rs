//! The user's own commits, wherever in a repository they are.

use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

use super::Git;

/// The most read at once.
const MOST: usize = 5000;

/// Characters kept of a message.
const MESSAGE: usize = 2000;

/// A commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Commit {
    pub(crate) id: String,
    /// When it was first made, in seconds since 1970: a rebase or an amend
    /// keeps it.
    pub(crate) time: u64,
    pub(crate) message: String,
}

/// The commits on any branch since `since`, in seconds since 1970, by who
/// commits here, without merges.
pub(crate) fn own_since(work_tree: &Path, since: u64) -> Result<Vec<Commit>, String> {
    let me = Git::new(work_tree).args(["config", "--get", "user.email"]).read().ok();
    let printed = Git::new(work_tree)
        .args(["log", "--no-show-signature", "--no-merges"])
        // Not all references: floon and stashes have some of their own.
        .args(["--branches", "--remotes", "--tags", "HEAD"])
        .arg(format!("--since=@{since}"))
        .arg(format!("--max-count={MOST}"))
        .args(["--format=%x1e%H%x1f%at%x1f%ae%x1f%B", "--"])
        .read()?;
    // One rebased is there twice where a branch still has the old one.
    let mut seen = HashSet::new();
    let read = |record: &str| {
        let mut fields = record.split('\x1f');
        let id = fields.next()?.trim().to_owned();
        let time = fields.next()?.parse().ok()?;
        let author = fields.next()?;
        let message: String = fields.next()?.trim().chars().take(MESSAGE).collect();
        let own = me.as_ref().is_none_or(|me| me.eq_ignore_ascii_case(author));
        let subject = message.lines().next().unwrap_or_default().to_owned();
        (own && time >= since && seen.insert((time, subject))).then_some(Commit {
            id,
            time,
            message,
        })
    };
    Ok(printed.split('\x1e').filter_map(read).collect())
}

/// How many lines each of the commits `ids` added and removed. Git compares
/// all their files for it: not for more than are needed.
pub(crate) fn changed_lines(work_tree: &Path, ids: &[&str]) -> HashMap<String, u64> {
    let mut lines = HashMap::new();
    // A command takes only so many.
    for ids in ids.chunks(500) {
        let printed = Git::new(work_tree)
            .args(["log", "--no-show-signature", "--no-walk=unsorted", "--shortstat"])
            .arg("--format=%x1e%H%x1f")
            .args(ids)
            .arg("--")
            .read()
            .inspect_err(|why| tracing::debug!(why, "cannot count the lines of commits"))
            .unwrap_or_default();
        let of = printed.split('\x1e').filter_map(|record| record.split_once('\x1f'));
        lines.extend(of.map(|(id, stat)| (id.to_owned(), changed(stat))));
    }
    lines
}

/// The lines of ` 2 files changed, 10 insertions(+), 3 deletions(-)`.
fn changed(stat: &str) -> u64 {
    let count = |part: &str| {
        let (count, what) = part.trim().split_once(' ')?;
        (what.starts_with("insertion") || what.starts_with("deletion"))
            .then(|| count.parse::<u64>().ok())?
    };
    stat.split(',').filter_map(count).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_lines_are_added_up() {
        assert_eq!(changed("\n\n 2 files changed, 10 insertions(+), 3 deletions(-)\n"), 13);
        assert_eq!(changed(" 1 file changed, 1 insertion(+)"), 1);
        assert_eq!(changed(""), 0);
    }
}
