//! Conversations kept as numbered steps, as Antigravity CLI and Codex keep
//! theirs, one JSON line each, and `OpenCode` its messages: an agent's
//! format says what a record is and how its steps show; [`StepsTranscript`]
//! follows the records, from the last and on as more come, and pages back
//! through them.

use std::{
    collections::BTreeMap,
    fmt::Debug,
    io,
    ops::RangeBounds,
    path::{Path, PathBuf},
};

use protocol::{AgentKind, Conversation, Entry};
use serde_json::Value;

use super::transcript::{
    ENTRIES, Grown, Image, LinesFile, MOST_BYTES, MOST_ENTRIES, PAGE_BYTES, Page, Transcript,
};

/// An agent's record of numbered steps.
pub(crate) trait Steps: Send + 'static {
    /// A step, as far as it is shown.
    type Step: Debug + Clone + PartialEq + Send;

    /// Where the agent keeps them.
    type Records: Records;

    const AGENT: AgentKind;

    /// The step a record holds, with its number; `None` for one that
    /// shows nothing. A step read again takes the place of the one before.
    fn step(record: &Value) -> Option<(u64, Self::Step)>;

    /// The entries of the steps in `range`, each with its step's number.
    /// An entry's id starts with that number, alone or before a `.`: an
    /// earlier page is found by it.
    fn entries(
        steps: &BTreeMap<u64, Self::Step>,
        range: impl RangeBounds<u64>,
    ) -> Vec<(u64, Entry)>;

    /// Image `index` of what the tool call `tool` returned, read from the
    /// records; `None` where the agent keeps none.
    fn image(
        steps: &BTreeMap<u64, Self::Step>,
        records: &mut Self::Records,
        tool: &str,
        index: usize,
    ) -> Option<Image> {
        let _ = (steps, records, tool, index);
        None
    }
}

/// Where an agent keeps the records of a session, each a JSON value: read
/// from the last back, and on as more come.
pub(crate) trait Records: Debug + Send {
    /// How much is read first, in the records' own measure; more, up to
    /// [`Records::MOST`], while that holds too few entries.
    const WINDOW: u64;
    const MOST: u64;

    /// Reads the last `window` of them, anew.
    fn open(&mut self, window: u64) -> io::Result<Vec<Value>>;

    /// Those added or changed since the last read; [`Grown::Rewritten`]
    /// before the first, and when they were written anew.
    fn grown(&mut self) -> io::Result<Grown>;

    /// The `window` of them before those read so far.
    fn before(&mut self, window: u64) -> io::Result<Vec<Value>>;

    /// Whether those read reach back to the first.
    fn reaches_start(&self) -> bool;
}

/// A JSON Lines file: a line a record, those changed written again after.
#[derive(Debug)]
pub(crate) struct Lines {
    path: PathBuf,
    /// `None` until read.
    file: Option<LinesFile>,
}

impl Lines {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self { path, file: None }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Records for Lines {
    /// In bytes.
    const WINDOW: u64 = 4 << 20;
    const MOST: u64 = 64 << 20;

    fn open(&mut self, window: u64) -> io::Result<Vec<Value>> {
        let (file, lines) = LinesFile::open(&self.path, window)?;
        self.file = Some(file);
        Ok(lines)
    }

    fn grown(&mut self) -> io::Result<Grown> {
        self.file.as_mut().map_or(Ok(Grown::Rewritten), LinesFile::grown)
    }

    fn before(&mut self, window: u64) -> io::Result<Vec<Value>> {
        self.file.as_mut().map_or_else(|| Ok(Vec::new()), |file| file.before(window))
    }

    fn reaches_start(&self) -> bool {
        self.file.as_ref().is_none_or(LinesFile::reaches_start)
    }
}

/// Follows a conversation kept as numbered steps.
#[derive(Debug)]
pub(crate) struct StepsTranscript<S: Steps> {
    session: String,
    records: S::Records,
    /// The steps read, by their number.
    steps: BTreeMap<u64, S::Step>,
    /// The step the conversation shown starts with, once read: it grows
    /// from there.
    first: Option<u64>,
    /// The conversation last read.
    last: Option<Conversation>,
}

impl<S: Steps> StepsTranscript<S> {
    pub(crate) fn new(session: &str, records: S::Records) -> Self {
        Self {
            session: session.to_owned(),
            records,
            steps: BTreeMap::new(),
            first: None,
            last: None,
        }
    }

    /// Reads the records from the last, as far back as it takes to fill
    /// the conversation, or as far as is reasonable.
    fn open(&mut self) -> Option<()> {
        let mut window = S::Records::WINDOW;
        loop {
            let records = self
                .records
                .open(window)
                .inspect_err(|err| tracing::debug!(%err, records = ?self.records, "unread"))
                .ok()?;
            self.steps.clear();
            self.first = None;
            self.add(&records);
            let short =
                S::entries(&self.steps, ..).len() < ENTRIES && !self.records.reaches_start();
            if !short || window >= S::Records::MOST {
                return Some(());
            }
            window *= 4;
        }
    }

    fn add(&mut self, records: &[Value]) {
        self.steps.extend(records.iter().filter_map(S::step));
    }

    /// The conversation from the step it was shown from first, else its
    /// last [`ENTRIES`] entries. Grown beyond [`MOST_ENTRIES`] or
    /// [`MOST_BYTES`], it starts again from its last entries.
    fn walk(&mut self) -> (Vec<Entry>, bool) {
        let grown = self.first.map(|first| S::entries(&self.steps, first..));
        let shown = match grown {
            Some(shown) if shown.len() <= MOST_ENTRIES && size(&shown) < MOST_BYTES => shown,
            _ => {
                let first = self.last_steps_before(u64::MAX, ENTRIES, MOST_BYTES);
                self.first = first;
                first.map_or_else(Vec::new, |first| S::entries(&self.steps, first..))
            }
        };
        let earlier = self.first.is_some_and(|first| self.steps.range(..first).next().is_some())
            || !self.records.reaches_start();
        (shown.into_iter().map(|(_, entry)| entry).collect(), earlier)
    }

    /// The first of the last steps before `before` that hold `count`
    /// entries, or about `bytes` of them; `None` without any.
    fn last_steps_before(&self, before: u64, count: usize, bytes: usize) -> Option<u64> {
        let (mut found, mut held, mut size_held) = (None, 0, 0);
        for &number in self.steps.range(..before).map(|(number, _)| number).rev() {
            if held >= count || size_held >= bytes {
                break;
            }
            let shown = S::entries(&self.steps, number..=number);
            // A step that shows nothing alone may show with another.
            if !shown.is_empty() || found.is_none() {
                found = Some(number);
            }
            held += shown.len();
            size_held += size(&shown);
        }
        found
    }
}

impl<S: Steps> Transcript for StepsTranscript<S> {
    fn read(&mut self) -> Option<Conversation> {
        match self.records.grown() {
            Ok(Grown::Rewritten) => self.open()?,
            Ok(Grown::Lines(records)) if records.is_empty() => return None,
            Ok(Grown::Lines(records)) => self.add(&records),
            Err(err) => {
                tracing::debug!(%err, records = ?self.records, "unread");
                return None;
            }
        }
        let (entries, earlier) = self.walk();
        let session = self.session.clone();
        let conversation =
            Conversation { agent: S::AGENT, session, entries, earlier, waiting: Vec::new() };
        if self.last.as_ref() == Some(&conversation) {
            return None;
        }
        self.last = Some(conversation.clone());
        Some(conversation)
    }

    /// The steps before the one of `before`, reading further back in the
    /// records while they are too few, more each time, up to
    /// [`Records::MOST`].
    fn earlier(&mut self, before: &str) -> Option<Page> {
        let number: u64 = before.split('.').next()?.parse().ok()?;
        self.steps.contains_key(&number).then_some(())?;
        let mut window = S::Records::WINDOW;
        let mut read = 0;
        loop {
            // The entries of its own step that come before it.
            let own: Vec<(u64, Entry)> = S::entries(&self.steps, number..=number)
                .into_iter()
                .take_while(|(_, entry)| entry.id != before)
                .collect();
            let room = ENTRIES.saturating_sub(own.len());
            let first = self.last_steps_before(number, room, PAGE_BYTES);
            let enough = first.is_some_and(|first| self.steps.range(..first).next().is_some());
            let start_reached = self.records.reaches_start();
            if enough || start_reached || read >= S::Records::MOST {
                let start = first.unwrap_or(number);
                let earlier = self.steps.range(..start).next().is_some() || !start_reached;
                let mut page: Vec<Entry> = S::entries(&self.steps, start..number)
                    .into_iter()
                    .map(|(_, entry)| entry)
                    .collect();
                page.extend(own.into_iter().map(|(_, entry)| entry));
                return Some(Page { entries: page, earlier });
            }
            let records = self
                .records
                .before(window)
                .inspect_err(|err| tracing::debug!(%err, records = ?self.records, "unread"))
                .ok()?;
            self.add(&records);
            read += window;
            window *= 4;
        }
    }

    fn image(&mut self, tool: &str, index: usize) -> Option<Image> {
        S::image(&self.steps, &mut self.records, tool, index)
    }
}

/// About how many bytes `entries` are, sent.
fn size(entries: &[(u64, Entry)]) -> usize {
    entries.iter().map(|(_, entry)| serde_json::to_vec(entry).map_or(0, |json| json.len())).sum()
}
