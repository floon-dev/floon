//! Reads what agents did in saved sessions, for clients that ask
//! (`agent.read_work`), prices the tokens they took, and matches it with
//! the commits made meanwhile.
//!
//! Sessions can be hundreds of megabytes: they are read off the engine's
//! task, one at a time, and those read last are kept open, so that asking
//! again reads only what came since.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use model::ProjectId;
use protocol::{
    AgentKind, Answer, ErrorCode, Failure, Right, SessionWork, TokenCosts, WorkCommit, WorkTokens,
};

use crate::{
    Engine,
    agents::{
        self,
        work::{CommitRun, Ledger, WorkReader, stretches},
    },
    due::Due,
    git::{self, commits::Commit},
};

/// How many sessions are kept open.
const OPEN: usize = 8;

/// How far a commit's time may be off the command that made it, in
/// milliseconds: it is told in whole seconds.
const SLACK: u64 = 1500;

/// How long after a session's end a commit by hand may still be of it, in
/// milliseconds.
const AFTER: u64 = 24 * 60 * 60 * 1000;

/// The sessions read last, the latest at the end.
#[derive(Default)]
struct Shelf {
    open: Vec<((AgentKind, String), Box<dyn WorkReader>)>,
    /// The lines each commit changed, by its id: they stay, and take git long.
    lines: HashMap<String, u64>,
}

/// Hands sessions to be read to the background.
#[derive(Clone, Default)]
pub(crate) struct WorkBooks {
    shelf: Arc<Mutex<Shelf>>,
    /// What tokens cost; without, none is priced.
    prices: Option<prices::Prices>,
}

impl WorkBooks {
    pub(crate) fn new(prices: Option<prices::Prices>) -> Self {
        Self { shelf: Arc::default(), prices }
    }
}

impl Engine {
    /// Answers what the agent did in `session` of `project`.
    pub(crate) fn read_work(
        &mut self,
        due: Due,
        project: ProjectId,
        agent: AgentKind,
        session: &str,
    ) {
        let Some(found) = self.agent_sessions.find(project, agent, session).cloned() else {
            return due.fail(ErrorCode::NotFound, "That session is not here");
        };
        // Commits are git's to tell.
        let reads_git = self
            .clients
            .get(due.client())
            .is_some_and(|client| client.permit().has(Right::GitRead));
        let started = self.monitor.started(session).map(|seconds| seconds * 1000);
        let books = self.work_books.clone();
        tokio::task::spawn_blocking(move || {
            let mut open = books.shelf.lock().unwrap_or_else(PoisonError::into_inner);
            let mut read = open.read(agent, &found.id, &found.cwd, reads_git, started);
            drop(open);
            if let (Ok(work), Some(prices)) = (&mut read, &books.prices) {
                price(work, agent, prices);
            }
            due.settle(read.map(|work| Answer::Work(Arc::new(work))));
        });
    }
}

impl Engine {
    /// Answers what `tokens` of `agent` cost at list prices.
    pub(crate) fn price_tokens(&self, due: Due, agent: AgentKind, tokens: &[WorkTokens]) {
        let prices = self.work_books.prices.as_ref();
        let costs = tokens.iter().map(|tokens| prices?.cost(agent, tokens)).collect();
        due.settle(Ok(Answer::Costs(TokenCosts { costs })));
    }
}

impl Shelf {
    fn read(
        &mut self,
        agent: AgentKind,
        id: &str,
        folder: &Path,
        reads_git: bool,
        started: Option<u64>,
    ) -> Result<SessionWork, Failure> {
        let gone = |why: &str| Failure::new(ErrorCode::NotFound, why);
        let key = (agent, id.to_owned());
        // Taken out: one that fails is read anew the next time.
        let mut reader = match self.open.iter().position(|(open, _)| *open == key) {
            Some(at) => self.open.remove(at).1,
            None => agents::work(agent, id).ok_or_else(|| gone("The session has no record"))?,
        };
        let ledgers = reader.read().map_err(|err| {
            tracing::debug!(%err, ?agent, "cannot read a session's work");
            gone("The session cannot be read")
        })?;
        let runs: Vec<&CommitRun> = ledgers.all().flat_map(Ledger::commit_runs).collect();
        let commits = match ledgers.main.span().filter(|_| reads_git) {
            Some((began, ended)) => {
                commits(folder, &runs, began, ended.saturating_add(AFTER), &mut self.lines)
            }
            None => Vec::new(),
        };
        let cuts: Vec<u64> = commits.iter().map(|commit| commit.at).collect();
        let work = SessionWork {
            stretches: stretches(&ledgers, &cuts),
            begun: ledgers.main.begun(),
            shown_since: started.and_then(|started| ledgers.main.shown_since(started)),
            commits,
        };
        self.open.push((key, reader));
        if self.open.len() > OPEN {
            self.open.remove(0);
        }
        Ok(work)
    }
}

/// Gives the tokens of each stretch of `work` by `agent` what they cost.
fn price(work: &mut SessionWork, agent: AgentKind, prices: &prices::Prices) {
    for tokens in work.stretches.iter_mut().flat_map(|stretch| &mut stretch.tokens) {
        tokens.cost = prices.cost(agent, tokens);
    }
}

/// The user's commits from `began` to `until` in the repository around
/// `folder`, and those made by `runs` in others, by their time. `lines` are
/// those counted before.
fn commits(
    folder: &Path,
    runs: &[&CommitRun],
    began: u64,
    until: u64,
    lines: &mut HashMap<String, u64>,
) -> Vec<WorkCommit> {
    let mut trees: Vec<PathBuf> = Vec::new();
    let folders = std::iter::once(folder)
        .chain(runs.iter().flat_map(|run| run.folders.iter().map(PathBuf::as_path)));
    for tree in folders.filter_map(git::repository).map(|repository| repository.work_tree) {
        if !trees.contains(&tree) {
            trees.push(tree);
        }
    }
    let home = git::repository(folder).map(|repository| repository.work_tree);
    let mut found: Vec<(u64, WorkCommit)> = Vec::new();
    for tree in trees {
        let read = git::commits::own_since(&tree, began / 1000)
            .inspect_err(|why| tracing::debug!(why, tree = %tree.display(), "no commits read"))
            .unwrap_or_default();
        let first = found.len();
        for commit in read {
            // Another work tree of the same repository has it too.
            if found.iter().any(|(_, known)| known.id == commit.id) {
                continue;
            }
            let run =
                runs.iter().filter(|run| made(run, &commit)).min_by_key(|run| run.to - run.from);
            let made = commit.time * 1000;
            let at = match run {
                Some(run) => run.to,
                None if home.as_ref() == Some(&tree) && made <= until => made,
                None => continue,
            };
            let Commit { id, message, .. } = commit;
            let by_agent = run.is_some();
            found.push((made, WorkCommit { id, at, message, lines: 0, by_agent }));
        }
        let of_it = &mut found[first..];
        let ids = of_it.iter().map(|(_, commit)| commit.id.as_str());
        let unknown: Vec<&str> = ids.filter(|id| !lines.contains_key(*id)).collect();
        lines.extend(git::commits::changed_lines(&tree, &unknown));
        for (_, commit) in of_it {
            commit.lines = lines.get(&commit.id).copied().unwrap_or(0);
        }
    }
    found.sort_by_key(|(made, commit)| (commit.at, *made));
    found.into_iter().map(|(_, commit)| commit).collect()
}

/// Whether `run` made `commit`, by its time: commands seldom print what
/// they committed.
fn made(run: &CommitRun, commit: &Commit) -> bool {
    let time = commit.time * 1000;
    // The commit's time has no milliseconds.
    time + SLACK >= run.from && time <= run.to + SLACK
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    /// Git takes no `--since` close to 1970. In seconds.
    const DAY: u64 = 1_790_000_000;

    #[test]
    fn commits_are_the_agents_where_it_ran_one_then() {
        let dir = tempfile::tempdir().unwrap();
        let (here, there) = (dir.path().join("here"), dir.path().join("there"));
        let git = |tree: &Path, at: u64, args: &[&str]| {
            let date = format!("@{} +0000", DAY + at);
            let done = Command::new("git")
                .current_dir(tree)
                .args(args)
                .env("GIT_AUTHOR_DATE", &date)
                .env("GIT_COMMITTER_DATE", &date)
                .status();
            assert!(done.unwrap().success());
        };
        let commit = |tree: &Path, at: u64, message: &str| {
            std::fs::write(tree.join(at.to_string()), "a line\n").unwrap();
            git(tree, at, &["add", "."]);
            git(tree, at, &["commit", "-qm", message]);
        };
        for tree in [&here, &there] {
            std::fs::create_dir(tree).unwrap();
            git(tree, 0, &["init", "-q"]);
            git(tree, 0, &["config", "user.email", "me@example.com"]);
            git(tree, 0, &["config", "user.name", "Me"]);
            git(tree, 0, &["config", "commit.gpgsign", "false"]);
        }
        commit(&here, 50, "Before");
        commit(&here, 100, "The agent's\n\nWith more to say");
        commit(&here, 200, "By hand");
        commit(&here, 90_000, "Days later");
        commit(&there, 300, "Elsewhere");
        commit(&there, 400, "Elsewhere, by hand");
        let run = |from: u64, to: u64, folders: &[&Path]| CommitRun {
            from: (DAY + from) * 1000,
            to: (DAY + to) * 1000,
            folders: folders.iter().map(|folder| (*folder).to_owned()).collect(),
        };
        let runs = [run(95, 101, &[]), run(299, 305, &[&there])];
        let found = commits(
            &here,
            &runs.iter().collect::<Vec<_>>(),
            (DAY + 60) * 1000,
            (DAY + 500) * 1000,
            &mut HashMap::new(),
        );
        let told: Vec<_> = found
            .iter()
            .map(|c| (c.message.lines().next().unwrap(), c.at / 1000 - DAY, c.by_agent, c.lines))
            .collect();
        assert_eq!(
            told,
            [
                ("The agent's", 101, true, 1),
                ("By hand", 200, false, 1),
                ("Elsewhere", 305, true, 1)
            ]
        );
        assert_eq!(found[0].message, "The agent's\n\nWith more to say");
    }
}
