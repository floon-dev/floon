//! Finding files by name, fast enough to answer every keystroke.
//!
//! Each searched folder is read once into an index of the paths below it
//! (what git ignores left out, like editors do), and read again in the
//! background when a search comes after a while. A query is matched
//! against an index on a blocking thread; a newer query of the same client
//! cancels it, so only each client's latest is answered.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use nucleo_matcher::{
    Config, Matcher, Utf32String,
    pattern::{CaseMatching, Normalization, Pattern},
};
use protocol::{Answer, EntryKind, ErrorCode, Event, FileMatch, Found};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use crate::{ClientId, background::unwinding, clients::Outbox, due::Due};

/// Matches sent at most; nobody reads further down.
const LIMIT: usize = 200;
/// Entries indexed at most per folder, so that searching from the home
/// folder stays quick.
const MAX_ENTRIES: usize = 300_000;
/// After this long, an index is read again for the next search.
const STALE_AFTER: Duration = Duration::from_secs(10);
/// Entries matched between checks whether a newer query came.
const CHECK_EVERY: usize = 4096;

/// The paths below one folder.
pub(crate) struct Index {
    root: PathBuf,
    entries: Vec<Entry>,
    truncated: bool,
    built: Instant,
}

struct Entry {
    /// Relative to the root, with `/` between its parts.
    relative: Utf32String,
    /// Where its name starts in `relative`, in chars.
    name_start: usize,
    kind: EntryKind,
}

pub(crate) struct Search {
    indexes: HashMap<PathBuf, Arc<Index>>,
    building: HashSet<PathBuf>,
    /// Folders whose index is out of date: something in them changed.
    changed: HashSet<PathBuf>,
    built: UnboundedSender<Arc<Index>>,
    /// Each client's latest query, answered again when an index it waits
    /// for is ready.
    latest: HashMap<ClientId, Asked>,
}

/// A client's query.
struct Asked {
    /// The answer due, until some job gives it: what is found later is an
    /// event.
    due: Arc<Mutex<Option<Due>>>,
    roots: Vec<PathBuf>,
    query: String,
    /// Counts the client's queries; a match job whose number is not the
    /// latest stops.
    generation: Arc<AtomicU64>,
}

impl Search {
    pub(crate) fn new() -> (Self, UnboundedReceiver<Arc<Index>>) {
        let (built, finished) = mpsc::unbounded_channel();
        let search = Self {
            indexes: HashMap::new(),
            building: HashSet::new(),
            changed: HashSet::new(),
            built,
            latest: HashMap::new(),
        };
        (search, finished)
    }

    /// Answers `query` in `roots` to the client that asked, reading the
    /// folders first where needed.
    pub(crate) fn find(&mut self, due: Due, roots: Vec<PathBuf>, query: String, outbox: &Outbox) {
        let searched = outermost(&roots);
        let client = due.client();
        let generation = match self.latest.remove(&client) {
            Some(before) => {
                if let Some(due) = take(&before.due) {
                    due.fail(ErrorCode::Cancelled, "A newer search took its place");
                }
                before.generation
            }
            None => Arc::default(),
        };
        let due = Arc::new(Mutex::new(Some(due)));
        self.latest.insert(client, Asked { due, roots, query, generation });
        // Indexes of folders no longer searched are dropped.
        let wanted: Vec<PathBuf> =
            self.latest.values().flat_map(|asked| outermost(&asked.roots)).collect();
        self.indexes.retain(|root, _| wanted.contains(root));
        for root in &searched {
            // Read again once something in it changed, or after a while,
            // for changes that were not seen.
            let changed = self.changed.remove(root);
            let stale = changed
                || self.indexes.get(root).is_none_or(|index| index.built.elapsed() > STALE_AFTER);
            if stale && self.building.insert(root.clone()) {
                let (root, built) = (root.clone(), self.built.clone());
                tokio::task::spawn_blocking(move || {
                    // One that could not be read is empty until it is due again.
                    let index = unwinding("search index", || index(&root)).unwrap_or_else(|| {
                        Index { root, entries: Vec::new(), truncated: false, built: Instant::now() }
                    });
                    let _ = built.send(Arc::new(index));
                });
            }
        }
        self.answer(client, outbox);
    }

    /// Forgets a client that went away.
    pub(crate) fn forget(&mut self, client: ClientId) {
        if let Some(asked) = self.latest.remove(&client) {
            // Its matching still running stops.
            asked.generation.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Notes that something at `path` changed: the indexes it is in are
    /// read again for the next query.
    pub(crate) fn changed(&mut self, path: &Path) {
        let roots = self.indexes.keys().filter(|root| path.starts_with(root));
        self.changed.extend(roots.cloned());
    }

    /// Takes a finished index, and answers the latest query again with it.
    pub(crate) fn indexed(&mut self, index: Arc<Index>, outbox: &Outbox) {
        self.building.remove(&index.root);
        let waiting: Vec<ClientId> = self
            .latest
            .iter()
            .filter(|(_, asked)| outermost(&asked.roots).contains(&index.root))
            .map(|(client, _)| *client)
            .collect();
        if waiting.is_empty() {
            return;
        }
        self.indexes.insert(index.root.clone(), index);
        for client in waiting {
            self.answer(client, outbox);
        }
    }

    /// Answers `client`'s latest query with the indexes there are.
    fn answer(&self, client: ClientId, outbox: &Outbox) {
        let Some(latest) = self.latest.get(&client) else { return };
        let (roots, query) = (latest.roots.clone(), latest.query.clone());
        let due = Arc::clone(&latest.due);
        let searched = outermost(&roots);
        let indexes: Vec<Arc<Index>> =
            searched.iter().filter_map(|root| self.indexes.get(root).cloned()).collect();
        let indexing = indexes.len() < searched.len();
        let generation = latest.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let current = Arc::clone(&latest.generation);
        let outbox = outbox.clone();
        tokio::task::spawn_blocking(move || {
            let cancelled = || current.load(Ordering::Relaxed) != generation;
            if let Some(mut found) = find(&indexes, &query, cancelled) {
                found.indexing = indexing;
                let found = Arc::new(found);
                match take(&due) {
                    Some(due) => due.answer(Answer::Found(found)),
                    None => outbox.to(client, Event::FilesFound { roots, query, found }),
                }
            }
        });
    }
}

/// The answer still due, for the one who takes it to give.
fn take(due: &Mutex<Option<Due>>) -> Option<Due> {
    due.lock().unwrap_or_else(PoisonError::into_inner).take()
}

/// `roots` without those inside another one, which it covers.
fn outermost(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut outer: Vec<PathBuf> = Vec::new();
    for root in roots {
        let covered = roots.iter().any(|other| other != root && root.starts_with(other));
        if !covered && !outer.contains(root) {
            outer.push(root.clone());
        }
    }
    outer
}

/// Reads the paths below `root`, on all cores: what git ignores and the
/// `.git` folder are left out; hidden files are kept.
pub(crate) fn index(root: &Path) -> Index {
    let entries = Mutex::new(Vec::new());
    let count = AtomicUsize::new(0);
    ignore::WalkBuilder::new(root)
        .hidden(false)
        .ignore(false)
        .parents(true)
        .git_ignore(true)
        .git_global(true)
        .git_exclude(true)
        .filter_entry(|entry| entry.file_name() != ".git")
        .build_parallel()
        .run(|| {
            let mut batch = Batch { found: Vec::new(), entries: &entries };
            let count = &count;
            Box::new(move |entry| {
                use ignore::WalkState;
                let Ok(entry) = entry else { return WalkState::Continue };
                if entry.depth() == 0 {
                    return WalkState::Continue;
                }
                if count.fetch_add(1, Ordering::Relaxed) >= MAX_ENTRIES {
                    return WalkState::Quit;
                }
                let Ok(relative) = entry.path().strip_prefix(root) else {
                    return WalkState::Continue;
                };
                let relative = relative.to_string_lossy().replace('\\', "/");
                let name_start =
                    relative.rfind('/').map_or(0, |slash| relative[..=slash].chars().count());
                let folder = entry.file_type().is_some_and(|kind| kind.is_dir());
                batch.found.push(Entry {
                    relative: by_chars(&relative),
                    name_start,
                    kind: if folder { EntryKind::Folder } else { EntryKind::File },
                });
                if batch.found.len() >= Batch::SIZE {
                    batch.hand_over();
                }
                WalkState::Continue
            })
        });
    let entries = entries.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
    Index {
        root: root.to_owned(),
        truncated: count.load(Ordering::Relaxed) > MAX_ENTRIES,
        entries,
        built: Instant::now(),
    }
}

/// `text` for matching, a unit per char: nucleo would join a letter and
/// its combining marks into one, while names, and where they start, are
/// counted in chars here and in the interface.
fn by_chars(text: &str) -> Utf32String {
    if text.is_ascii() {
        Utf32String::from(text)
    } else {
        Utf32String::Unicode(text.chars().collect())
    }
}

/// Entries one walker thread found, handed over in batches so that
/// threads rarely wait for each other; the rest when the thread is done.
struct Batch<'a> {
    found: Vec<Entry>,
    entries: &'a Mutex<Vec<Entry>>,
}

impl Batch<'_> {
    const SIZE: usize = 1024;

    fn hand_over(&mut self) {
        let mut entries = self.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        entries.append(&mut self.found);
    }
}

impl Drop for Batch<'_> {
    fn drop(&mut self) {
        self.hand_over();
    }
}

/// The best matches of `query` in `indexes`; `None` if `cancelled` said
/// so on the way. A match in the name counts more than one in the
/// folders above, and shorter paths win ties.
fn find(indexes: &[Arc<Index>], query: &str, cancelled: impl Fn() -> bool) -> Option<Found> {
    let pattern = Pattern::parse(query, CaseMatching::Smart, Normalization::Smart);
    let mut config = Config::DEFAULT;
    config.set_match_paths();
    let mut matcher = Matcher::new(config);
    let mut scored: Vec<(u32, &Index, &Entry)> = Vec::new();
    let mut checked = 0;
    for index in indexes {
        for entry in &index.entries {
            checked += 1;
            if checked % CHECK_EVERY == 0 && cancelled() {
                return None;
            }
            let Some(path) = pattern.score(entry.relative.slice(..), &mut matcher) else {
                continue;
            };
            let name = pattern.score(entry.relative.slice(entry.name_start..), &mut matcher);
            scored.push((path + name.unwrap_or(0), index, entry));
        }
    }
    let total = scored.len();
    let by_rank = |a: &(u32, &Index, &Entry), b: &(u32, &Index, &Entry)| {
        b.0.cmp(&a.0).then_with(|| a.2.relative.len().cmp(&b.2.relative.len()))
    };
    if scored.len() > LIMIT {
        scored.select_nth_unstable_by(LIMIT, by_rank);
        scored.truncate(LIMIT);
    }
    scored.sort_by(by_rank);
    let mut positions = Vec::new();
    let best = scored
        .into_iter()
        .map(|(_, index, entry)| {
            positions.clear();
            pattern.indices(entry.relative.slice(..), &mut matcher, &mut positions);
            positions.sort_unstable();
            positions.dedup();
            FileMatch {
                path: index.root.join(entry.relative.to_string()),
                root: index.root.clone(),
                kind: entry.kind,
                positions: positions.clone(),
            }
        })
        .collect();
    let truncated = indexes.iter().any(|index| index.truncated);
    Some(Found { matches: best, total, indexing: false, truncated })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_by_letters_in_order_best_first() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for path in ["src/main.rs", "src/views/files.rs", "docs/main_notes.md", "target/x.rs"] {
            std::fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
            std::fs::write(root.join(path), "").unwrap();
        }
        std::fs::write(root.join(".gitignore"), "target/\n").unwrap();
        std::fs::create_dir(root.join(".git")).unwrap();
        let index = Arc::new(index(root));
        let found = |query| find(std::slice::from_ref(&index), query, || false).unwrap();

        let paths =
            |found: Found| found.matches.iter().map(FileMatch::relative).collect::<Vec<_>>();
        assert_eq!(paths(found("vfil")), ["src/views/files.rs"]);
        // A name that matches beats folders that do.
        assert_eq!(paths(found("main"))[0], "src/main.rs");
        // Ignored and git's own files are not searched.
        assert_eq!(paths(found("x.rs")), Vec::<String>::new());
        assert_eq!(found("main").total, 2);
        let views = found("views").matches.into_iter().next().unwrap();
        assert_eq!(views.kind, EntryKind::Folder);
        assert_eq!(views.positions, [4, 5, 6, 7, 8]);
    }

    #[test]
    fn names_below_folders_with_combining_marks_are_found() {
        let dir = tempfile::tempdir().unwrap();
        // "café" written with a combining accent, as macOS may store it.
        let folder = dir.path().join("cafe\u{301}");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("menu.txt"), "").unwrap();
        let index = Arc::new(index(dir.path()));
        let found = find(std::slice::from_ref(&index), "menu", || false).unwrap();
        let menu = &found.matches[0];
        assert_eq!(menu.relative(), "cafe\u{301}/menu.txt");
        // Positions count chars, like the interface does.
        assert_eq!(menu.positions, [6, 7, 8, 9]);
    }

    #[test]
    fn folders_inside_others_are_searched_once() {
        let roots = [PathBuf::from("/p/src"), PathBuf::from("/p"), PathBuf::from("/q")];
        assert_eq!(outermost(&roots), [PathBuf::from("/p"), PathBuf::from("/q")]);
    }
}
