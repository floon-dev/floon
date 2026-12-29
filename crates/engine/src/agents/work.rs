//! When agents worked, and the tokens it took: what the handlers share. A
//! handler reads its agent's record of a session into a [`Ledger`], in the
//! order it was written; [`stretches`] makes of it what clients are told.
//! [`LinesReader`] follows the JSON Lines files most agents write: each is
//! read once from the start, then only what was added.

use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
    io::{self, BufRead, BufReader, Seek, SeekFrom},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

use protocol::{WorkBegun, WorkStretch, WorkTokens};

use super::headings::headings;

/// How long an agent at work may write nothing, in milliseconds. After more
/// it did not work: it waited for a permission, or the computer slept.
const SILENCE: u64 = 15 * 60 * 1000;

/// Characters kept of a prompt: all of nearly every one.
const PROMPT: usize = 10_000;

/// Requests that sent as much are told together, by steps of so many tokens:
/// some models cost more for long ones.
const SENT: u64 = 50_000;

/// Reads what the agent did in one session.
pub(crate) trait WorkReader: Send {
    /// Reads what came since the last time. Reads the file system: called
    /// from a background worker.
    fn read(&mut self) -> io::Result<Ledgers<'_>>;
}

/// What a session's records say.
pub(crate) struct Ledgers<'a> {
    pub(crate) main: &'a Ledger,
    /// Those of its helpers (subagents): they work while it does, or on
    /// after it, and only their requests and edits count.
    pub(crate) helpers: Vec<&'a Ledger>,
}

impl<'a> Ledgers<'a> {
    pub(crate) fn all(&self) -> impl Iterator<Item = &'a Ledger> + '_ {
        std::iter::once(self.main).chain(self.helpers.iter().copied())
    }
}

/// A time the agent worked. All times are in milliseconds since 1970.
#[derive(Debug, Clone, PartialEq)]
struct Stretch {
    began: u64,
    ended: u64,
    prompt: Option<String>,
    branch: Option<String>,
}

/// A request to a model.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Request {
    pub(crate) at: u64,
    /// With what it took; `requests` is 1.
    pub(crate) tokens: WorkTokens,
}

/// A command the agent ran that may have made a commit.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CommitRun {
    pub(crate) from: u64,
    pub(crate) to: u64,
    /// The folders it may have made it in, besides the session's.
    pub(crate) folders: Vec<PathBuf>,
}

/// What the record of a session says of the agent's work, so far.
#[derive(Debug, Default)]
pub(crate) struct Ledger {
    stretches: Vec<Stretch>,
    /// Whether the last of them may go on.
    works: bool,
    requests: Vec<Request>,
    /// The files it changed, and when.
    edits: Vec<(u64, PathBuf)>,
    /// The headings of its answers, and when it wrote them.
    headings: Vec<(u64, String)>,
    runs: Vec<CommitRun>,
    /// When the conversation was summarized, and from when on it was kept
    /// as it was.
    summaries: Vec<(u64, u64)>,
    branch: Option<String>,
}

impl Ledger {
    /// The branch from now on.
    pub(crate) fn on_branch(&mut self, branch: Option<&str>) {
        // A commit without a branch checked out.
        let branch = branch.filter(|branch| !branch.is_empty() && *branch != "HEAD");
        if self.branch.as_deref() != branch {
            self.branch = branch.map(str::to_owned);
        }
    }

    /// The user sent a prompt.
    pub(crate) fn prompt(&mut self, at: u64, text: &str) {
        self.begin(at, Some(text.chars().take(PROMPT).collect()));
    }

    fn begin(&mut self, at: u64, prompt: Option<String>) {
        let branch = self.branch.clone();
        self.stretches.push(Stretch { began: at, ended: at, prompt, branch });
        self.works = true;
    }

    /// The agent was at work.
    pub(crate) fn works(&mut self, at: u64) {
        self.runs(at, at);
    }

    /// Something it started ran from `from` to `to`, however long.
    pub(crate) fn runs(&mut self, from: u64, to: u64) {
        match self.stretches.last_mut().filter(|_| self.works) {
            Some(last) if from <= last.ended.saturating_add(SILENCE) => {
                last.ended = last.ended.max(to);
            }
            _ => {
                self.begin(from, None);
                self.stretches.last_mut().expect("it just began").ended = to.max(from);
            }
        }
    }

    /// It asked the user something, or ended its turn: it works no more,
    /// until something says so.
    pub(crate) fn rests(&mut self, at: u64) {
        if let Some(last) = self.stretches.last_mut().filter(|_| self.works)
            && at <= last.ended.saturating_add(SILENCE)
        {
            last.ended = last.ended.max(at);
        }
        self.works = false;
    }

    /// Adds a request; gives its place, to set again.
    pub(crate) fn request(&mut self, at: u64, tokens: WorkTokens) -> usize {
        self.requests.push(Request { at, tokens });
        self.requests.len() - 1
    }

    /// Sets what the request at `place` took, as told since.
    pub(crate) fn set_request(&mut self, place: usize, tokens: WorkTokens) {
        if let Some(request) = self.requests.get_mut(place) {
            request.tokens = tokens;
        }
    }

    /// It changed `file` with a tool of its own.
    pub(crate) fn edited(&mut self, at: u64, file: PathBuf) {
        self.edits.push((at, file));
    }

    /// It answered with `text`, or a part of it.
    pub(crate) fn answered(&mut self, at: u64, text: &str) {
        self.headings.extend(headings(text).map(|heading| (at, heading)));
    }

    pub(crate) fn ran_commit(&mut self, run: CommitRun) {
        self.runs.push(run);
    }

    pub(crate) fn commit_runs(&self) -> &[CommitRun] {
        &self.runs
    }

    /// The conversation was summarized, but for what came from `kept` on.
    pub(crate) fn summarized(&mut self, at: u64, kept: u64) {
        self.summaries.push((at, kept));
    }

    /// From when on an agent started at `started` shows the conversation;
    /// `None` for all of it.
    pub(crate) fn shown_since(&self, started: u64) -> Option<u64> {
        self.summaries.iter().rfind(|(at, _)| *at <= started).map(|(_, kept)| *kept)
    }

    /// The prompt nothing came of yet, if it ends with one.
    pub(crate) fn begun(&self) -> Option<WorkBegun> {
        let last = self.stretches.last().filter(|last| self.works && last.ended == last.began)?;
        let answered = self.requests.last().is_some_and(|request| request.at >= last.began);
        let prompt = last.prompt.clone().filter(|_| !answered)?;
        Some(WorkBegun { at: last.began, prompt })
    }

    /// When the first stretch began, and the last ended.
    pub(crate) fn span(&self) -> Option<(u64, u64)> {
        Some((self.stretches.first()?.began, self.stretches.last()?.ended))
    }
}

/// The stretches of a session, one ending at each of `cuts`, sorted.
pub(crate) fn stretches(ledgers: &Ledgers<'_>, cuts: &[u64]) -> Vec<WorkStretch> {
    let mut found: Vec<WorkStretch> = Vec::new();
    for stretch in &ledgers.main.stretches {
        let mut began = stretch.began;
        let mut prompt = stretch.prompt.clone();
        let first = cuts.partition_point(|cut| *cut <= stretch.began);
        let within = cuts[first..].iter().copied().take_while(|cut| *cut < stretch.ended);
        for ended in within.chain([stretch.ended]) {
            // Two commits at once end one stretch.
            if ended > began || (ended == stretch.ended && began == stretch.began) {
                let (prompt, branch) = (prompt.take(), stretch.branch.clone());
                found.push(WorkStretch { began, ended, prompt, branch, ..WorkStretch::default() });
            }
            began = ended;
        }
    }
    // Records are not always in order.
    found.sort_by_key(|stretch| stretch.began);
    let begins: Vec<u64> = found.iter().map(|stretch| stretch.began).collect();
    let within = |at: u64| begins.partition_point(|began| *began <= at).saturating_sub(1);
    for (at, file) in ledgers.all().flat_map(|ledger| &ledger.edits) {
        let Some(stretch) = found.get_mut(within(*at)) else { continue };
        if !stretch.files.contains(file) {
            stretch.files.push(file.clone());
        }
    }
    for (at, heading) in &ledgers.main.headings {
        if let Some(stretch) = found.get_mut(within(*at)) {
            stretch.headings.push(heading.clone());
        }
    }
    let mut took: Vec<BTreeMap<Kind<'_>, WorkTokens>> = vec![BTreeMap::new(); found.len()];
    for Request { at, tokens } in ledgers.all().flat_map(|ledger| &ledger.requests) {
        let Some(took) = took.get_mut(within(*at)) else { continue };
        let sent = tokens.input + tokens.cache_read + tokens.cache_write;
        let kind = (tokens.model.as_str(), tokens.provider.as_deref(), sent / SENT);
        add(took.entry(kind).or_default(), tokens);
    }
    for (stretch, took) in found.iter_mut().zip(took) {
        stretch.tokens = took.into_values().collect();
    }
    // Commands of the agent's own program, such as `/model`, are no work.
    found.retain(|stretch| stretch.ended > stretch.began || !stretch.tokens.is_empty());
    found
}

/// Tokens are told apart by model, provider and how much was sent, in steps.
type Kind<'a> = (&'a str, Option<&'a str>, u64);

fn add(sum: &mut WorkTokens, more: &WorkTokens) {
    if sum.requests == 0 {
        sum.model.clone_from(&more.model);
        sum.provider.clone_from(&more.provider);
    }
    sum.requests += more.requests;
    sum.input += more.input;
    sum.cache_read += more.cache_read;
    sum.cache_write += more.cache_write;
    sum.cache_write_hour += more.cache_write_hour;
    sum.output += more.output;
}

/// The folders `command`, run in `folder`, may commit in: where it goes and
/// what it names to git. `None` if it does not look like it commits.
pub(crate) fn commit_folders(command: &str, folder: Option<&Path>) -> Option<Vec<PathBuf>> {
    if !command.contains("commit") || !command.contains("git") {
        return None;
    }
    let mut folders: Vec<PathBuf> = folder.map(Path::to_owned).into_iter().collect();
    let mut words = command.split(|c: char| c.is_whitespace() || ";&|()".contains(c));
    while let Some(word) = words.next() {
        if word != "cd" && word != "-C" {
            continue;
        }
        let Some(named) = words.next().map(|name| name.trim_matches(['"', '\''])) else { break };
        let named = match named.strip_prefix("~/") {
            Some(rest) => std::env::home_dir().map(|home| home.join(rest)),
            None if named.starts_with('/') => Some(PathBuf::from(named)),
            None => folders.last().map(|from| from.join(named)),
        };
        folders.extend(named.filter(|named| !folders.contains(named)));
    }
    Some(folders)
}

/// Reads an agent's lines into a ledger.
pub(crate) trait LineFormat: Default + Send {
    /// Takes the next line; one it does not know says nothing.
    fn line(&mut self, line: &[u8], ledger: &mut Ledger);
}

/// A JSON Lines file, read as far as it goes.
#[derive(Debug, Default)]
struct Followed<F> {
    /// Its bytes read, all whole lines, and which file it was.
    read: u64,
    file: Option<u64>,
    format: F,
    ledger: Ledger,
}

impl<F: LineFormat> Followed<F> {
    fn read(&mut self, path: &Path) -> io::Result<()> {
        let mut file = File::open(path)?;
        let meta = file.metadata()?;
        // Another file in its place, as after a sync, or one written anew.
        if meta.len() < self.read || self.file.is_some_and(|file| file != meta.ino()) {
            *self = Self::default();
        }
        self.file = Some(meta.ino());
        if meta.len() == self.read {
            return Ok(());
        }
        file.seek(SeekFrom::Start(self.read))?;
        let mut file = BufReader::with_capacity(1 << 20, file);
        let mut line = Vec::new();
        loop {
            line.clear();
            let count = file.read_until(b'\n', &mut line)?;
            // The agent still writes the last one.
            if line.last() != Some(&b'\n') {
                return Ok(());
            }
            self.read += count as u64;
            self.format.line(&line, &mut self.ledger);
        }
    }
}

/// Reads a session kept in a JSON Lines file, with those of its helpers.
pub(crate) struct LinesReader<F> {
    path: PathBuf,
    main: Followed<F>,
    helpers: HashMap<PathBuf, Followed<F>>,
    /// The files of its helpers there are now.
    find_helpers: Box<dyn Fn() -> Vec<PathBuf> + Send>,
}

impl<F: LineFormat> LinesReader<F> {
    pub(crate) fn new(
        path: PathBuf,
        find_helpers: impl Fn() -> Vec<PathBuf> + Send + 'static,
    ) -> Self {
        Self {
            path,
            main: Followed::default(),
            helpers: HashMap::new(),
            find_helpers: Box::new(find_helpers),
        }
    }
}

impl<F: LineFormat> WorkReader for LinesReader<F> {
    fn read(&mut self) -> io::Result<Ledgers<'_>> {
        self.main.read(&self.path)?;
        for path in (self.find_helpers)() {
            let helper = self.helpers.entry(path.clone()).or_default();
            if let Err(err) = helper.read(&path) {
                tracing::debug!(%err, path = %path.display(), "cannot read a helper's session");
            }
        }
        let helpers = self.helpers.values().map(|helper| &helper.ledger).collect();
        Ok(Ledgers { main: &self.main.ledger, helpers })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::Write;

    use super::*;

    const MINUTE: u64 = 60_000;

    /// What `lines` say, read as `F` does.
    pub(crate) fn told<F: LineFormat>(lines: &[serde_json::Value]) -> (Vec<WorkStretch>, Ledger) {
        let (mut format, mut ledger) = (F::default(), Ledger::default());
        for line in lines {
            format.line(format!("{line}\n").as_bytes(), &mut ledger);
        }
        (stretches(&Ledgers { main: &ledger, helpers: Vec::new() }, &[]), ledger)
    }

    fn alone(ledger: &Ledger, cuts: &[u64]) -> Vec<(u64, u64)> {
        let ledgers = Ledgers { main: ledger, helpers: Vec::new() };
        stretches(&ledgers, cuts).iter().map(|s| (s.began / MINUTE, s.ended / MINUTE)).collect()
    }

    fn tokens(model: &str, input: u64) -> WorkTokens {
        WorkTokens { model: model.into(), requests: 1, input, ..WorkTokens::default() }
    }

    #[test]
    fn an_agent_that_asks_or_falls_silent_does_not_work() {
        let mut ledger = Ledger::default();
        ledger.prompt(0, "go");
        ledger.works(5 * MINUTE);
        ledger.rests(6 * MINUTE);
        // It has its answer an hour later.
        ledger.works(66 * MINUTE);
        ledger.works(70 * MINUTE);
        // A permission given after a night.
        ledger.works(700 * MINUTE);
        // A command known to have taken long.
        ledger.runs(701 * MINUTE, 760 * MINUTE);
        ledger.rests(761 * MINUTE);
        // Nothing came of this one.
        ledger.prompt(800 * MINUTE, "/model");
        assert_eq!(alone(&ledger, &[]), [(0, 6), (66, 70), (700, 761)]);
        assert_eq!(ledger.begun().unwrap().prompt, "/model");
        ledger.works(801 * MINUTE);
        assert_eq!(ledger.begun(), None);
    }

    #[test]
    fn a_stretch_ends_with_each_commit() {
        let mut ledger = Ledger::default();
        ledger.prompt(10 * MINUTE, "go");
        ledger.request(11 * MINUTE, tokens("a", 1));
        ledger.request(21 * MINUTE, tokens("a", 2));
        ledger.request(22 * MINUTE, tokens("b", 4));
        for (minute, file) in [(12, "a.rs"), (13, "b.rs"), (14, "a.rs"), (21, "a.rs")] {
            ledger.edited(minute * MINUTE, file.into());
        }
        ledger.works(24 * MINUTE);
        let cuts = [5, 10, 20, 20, 24, 30].map(|minute| minute * MINUTE);
        assert_eq!(alone(&ledger, &cuts), [(10, 20), (20, 24)]);
        let mut helper = Ledger::default();
        helper.request(23 * MINUTE, tokens("a", 60_000));
        helper.edited(23 * MINUTE, "c.rs".into());
        // Long after the session's own work: it was started there.
        helper.request(90 * MINUTE, tokens("a", 8));
        let ledgers = Ledgers { main: &ledger, helpers: vec![&helper] };
        let found = stretches(&ledgers, &cuts);
        assert_eq!(found[0].prompt.as_deref(), Some("go"));
        assert_eq!(found[1].prompt, None);
        assert_eq!(found[0].files, [PathBuf::from("a.rs"), "b.rs".into()]);
        assert_eq!(found[1].files, [PathBuf::from("a.rs"), "c.rs".into()]);
        let input = |stretch: &WorkStretch| {
            stretch
                .tokens
                .iter()
                .map(|t| (t.model.clone(), t.requests, t.input))
                .collect::<Vec<_>>()
        };
        assert_eq!(input(&found[0]), [("a".to_owned(), 1, 1)]);
        // One that sent much more is told apart.
        let after = [("a".to_owned(), 2, 10), ("a".to_owned(), 1, 60_000), ("b".to_owned(), 1, 4)];
        assert_eq!(input(&found[1]), after);
    }

    #[test]
    fn a_command_names_the_folders_it_commits_in() {
        let at = |command: &str| {
            commit_folders(command, Some(Path::new("/src"))).map(|folders| {
                folders.iter().map(|folder| folder.display().to_string()).collect::<Vec<_>>()
            })
        };
        assert_eq!(at("git status"), None);
        assert_eq!(at("git commit -qm x").unwrap(), ["/src"]);
        assert_eq!(at("cd '/other' && git commit -m x").unwrap(), ["/src", "/other"]);
        assert_eq!(at("cd api; git -C lib commit").unwrap(), ["/src", "/src/api", "/src/api/lib"]);
    }

    #[test]
    fn a_file_is_read_on_from_its_last_whole_line() {
        #[derive(Default)]
        struct Times;
        impl LineFormat for Times {
            fn line(&mut self, line: &[u8], ledger: &mut Ledger) {
                let minute: u64 = std::str::from_utf8(line).unwrap().trim().parse().unwrap();
                ledger.works(minute * MINUTE);
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.jsonl");
        let mut file = File::create(&path).unwrap();
        write!(file, "1\n2\n3").unwrap();
        let mut reader = LinesReader::<Times>::new(path.clone(), Vec::new);
        assert_eq!(alone(reader.read().unwrap().main, &[]), [(1, 2)]);
        writeln!(file, "0\n31").unwrap();
        // The line cut is read whole: 30, not 3. It is a silence later.
        assert_eq!(alone(reader.read().unwrap().main, &[]), [(1, 2), (30, 31)]);
        // Another file in its place.
        let other = dir.path().join("other");
        std::fs::write(&other, "50\n51\n52\n53\n54\n55\n").unwrap();
        std::fs::rename(&other, &path).unwrap();
        assert_eq!(alone(reader.read().unwrap().main, &[]), [(50, 55)]);
    }
}
