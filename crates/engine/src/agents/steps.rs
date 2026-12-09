//! Conversations kept as numbered steps, one JSON line each, as
//! Antigravity CLI and Codex keep theirs: an agent's format says what a
//! line is and how its steps show; [`StepsTranscript`] follows the file,
//! from its end and on as it grows, and pages back through it.

use std::{
    collections::BTreeMap,
    fmt::Debug,
    ops::RangeBounds,
    path::{Path, PathBuf},
};

use protocol::{AgentKind, Conversation, Entry};
use serde_json::Value;

use super::transcript::{
    ENTRIES, Grown, Image, LinesFile, MOST_BYTES, MOST_ENTRIES, PAGE_BYTES, Page, Transcript,
};

/// Bytes read from the end of a file first; more, up to the most, while
/// that holds too few entries.
const WINDOW: u64 = 4 << 20;
const MOST: u64 = 64 << 20;

/// An agent's record of numbered steps.
pub(crate) trait Steps: Send + 'static {
    /// A step, as far as it is shown.
    type Step: Debug + Clone + PartialEq + Send;

    const AGENT: AgentKind;

    /// The step `line` records, with its number; `None` for a line that
    /// shows nothing.
    fn step(line: &Value) -> Option<(u64, Self::Step)>;

    /// The entries of the steps in `range`, each with its step's number.
    /// An entry's id starts with that number, alone or before a `.`: an
    /// earlier page is found by it.
    fn entries(
        steps: &BTreeMap<u64, Self::Step>,
        range: impl RangeBounds<u64>,
    ) -> Vec<(u64, Entry)>;

    /// Image `index` of what the tool call `tool` returned, read from the
    /// file at `path`; `None` where the agent keeps none.
    fn image(
        steps: &BTreeMap<u64, Self::Step>,
        path: &Path,
        tool: &str,
        index: usize,
    ) -> Option<Image> {
        let _ = (steps, path, tool, index);
        None
    }
}

/// Follows a conversation kept as numbered steps.
#[derive(Debug)]
pub(crate) struct StepsTranscript<S: Steps> {
    session: String,
    path: PathBuf,
    /// `None` until read, and after the file was written anew.
    file: Option<LinesFile>,
    /// The steps read, by their number.
    steps: BTreeMap<u64, S::Step>,
    /// The step the conversation shown starts with, once read: it grows
    /// from there.
    first: Option<u64>,
    /// The conversation last read.
    last: Option<Conversation>,
}

impl<S: Steps> StepsTranscript<S> {
    pub(crate) fn new(session: &str, path: PathBuf) -> Self {
        Self {
            session: session.to_owned(),
            path,
            file: None,
            steps: BTreeMap::new(),
            first: None,
            last: None,
        }
    }

    /// Reads the file from the end, as far back as it takes to fill the
    /// conversation, or as far as is reasonable.
    fn open(&mut self) -> Option<()> {
        let mut window = WINDOW;
        loop {
            let (file, lines) = LinesFile::open(&self.path, window)
                .inspect_err(|err| tracing::debug!(%err, path = %self.path.display(), "unread"))
                .ok()?;
            self.steps.clear();
            self.first = None;
            self.add(&lines);
            let short = S::entries(&self.steps, ..).len() < ENTRIES && !file.reaches_start();
            self.file = Some(file);
            if !short || window >= MOST {
                return Some(());
            }
            window *= 4;
        }
    }

    fn add(&mut self, lines: &[Value]) {
        self.steps.extend(lines.iter().filter_map(S::step));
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
            || self.file.as_ref().is_some_and(|file| !file.reaches_start());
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
        match self.file.as_mut().map(LinesFile::grown) {
            None | Some(Ok(Grown::Rewritten)) => self.open()?,
            Some(Ok(Grown::Lines(lines))) if lines.is_empty() => return None,
            Some(Ok(Grown::Lines(lines))) => self.add(&lines),
            Some(Err(err)) => {
                tracing::debug!(%err, path = %self.path.display(), "unread");
                return None;
            }
        }
        let (entries, earlier) = self.walk();
        let conversation =
            Conversation { agent: S::AGENT, session: self.session.clone(), entries, earlier };
        if self.last.as_ref() == Some(&conversation) {
            return None;
        }
        self.last = Some(conversation.clone());
        Some(conversation)
    }

    /// The steps before the one of `before`, reading further back in the
    /// file while they are too few, more each time, up to [`MOST`].
    fn earlier(&mut self, before: &str) -> Option<Page> {
        let number: u64 = before.split('.').next()?.parse().ok()?;
        let mut window = WINDOW;
        let mut read = 0;
        loop {
            // The entries of its own step that come before it.
            let own: Vec<(u64, Entry)> = S::entries(&self.steps, number..=number)
                .into_iter()
                .take_while(|(_, entry)| entry.id != before)
                .collect();
            let room = ENTRIES.saturating_sub(own.len());
            let first = self.last_steps_before(number, room, PAGE_BYTES);
            let file = self.file.as_mut()?;
            let enough = first.is_some_and(|first| self.steps.range(..first).next().is_some());
            if enough || file.reaches_start() || read >= MOST {
                let start = first.unwrap_or(number);
                let earlier = self.steps.range(..start).next().is_some() || !file.reaches_start();
                let mut page: Vec<Entry> = S::entries(&self.steps, start..number)
                    .into_iter()
                    .map(|(_, entry)| entry)
                    .collect();
                page.extend(own.into_iter().map(|(_, entry)| entry));
                return Some(Page { entries: page, earlier });
            }
            let lines = file
                .before(window)
                .inspect_err(|err| tracing::debug!(%err, path = %self.path.display(), "unread"))
                .ok()?;
            self.add(&lines);
            read += window;
            window *= 4;
        }
    }

    fn image(&mut self, tool: &str, index: usize) -> Option<Image> {
        S::image(&self.steps, &self.path, tool, index)
    }
}

/// About how many bytes `entries` are, sent.
fn size(entries: &[(u64, Entry)]) -> usize {
    entries.iter().map(|(_, entry)| serde_json::to_vec(entry).map_or(0, |json| json.len())).sum()
}
