//! Finding the folder of a project: by a part of its name, by its path as
//! it is typed, or, while nothing is typed, the ones worked in lately.
//!
//! The home folder is read some levels deep, and the folders beside the
//! projects there are. A repository is one project, so nothing below it is
//! read: that leaves so little that it is read anew each time the user
//! starts, and kept while they type.

use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet, VecDeque},
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant, UNIX_EPOCH},
};

use nucleo_matcher::{
    Config, Matcher, Utf32String,
    pattern::{CaseMatching, Normalization, Pattern},
};
use protocol::{FoundFolder, FoundFolders, natural_order};

use crate::folders::expand_home;

/// Folders told at most; nobody reads further down.
const LIMIT: usize = 100;
/// Levels read below the home folder.
const DEPTH: usize = 5;
/// Folders read at most, and for how long: the nearest come first.
const MAX_FOLDERS: usize = 20_000;
const MAX_TIME: Duration = Duration::from_secs(2);
/// Never a project, and large.
const SKIPPED: [&str; 2] = ["node_modules", "__pycache__"];
/// Folders of the home folder that macOS asks the user about before a
/// program may read them. By their path they are found all the same.
const GUARDED: &[&str] = if cfg!(target_os = "macos") {
    &["Desktop", "Documents", "Downloads", "Library", "Movies", "Music", "Pictures"]
} else {
    &[]
};
/// What a match is worth more for being the whole name, and a repository.
/// A letter that matches is worth 16.
const WHOLE_NAME: u32 = 200;
const REPOSITORY: u32 = 12;

/// Where the user works already.
pub(crate) struct Places {
    /// The projects' folders.
    pub projects: Vec<PathBuf>,
    /// The folders terminals are in.
    pub terminals: Vec<PathBuf>,
}

/// Finds folders, off the engine's task.
#[derive(Clone)]
pub(crate) struct ProjectFolders {
    home: Option<PathBuf>,
    /// The folders last read. Locked while they are read, so that what is
    /// typed meanwhile waits for them.
    known: Arc<Mutex<Option<Arc<Vec<Known>>>>>,
}

/// A folder that may be a project's.
struct Known {
    path: PathBuf,
    shown: Utf32String,
    /// Where its name starts in `shown`, in chars.
    name_start: usize,
    repository: bool,
    changed: u64,
    /// Whether a terminal is in it.
    terminal: bool,
    /// Whether it is beside a project.
    beside: bool,
}

impl ProjectFolders {
    pub(crate) fn new() -> Self {
        Self::of(std::env::home_dir())
    }

    fn of(home: Option<PathBuf>) -> Self {
        Self { home, known: Arc::default() }
    }

    /// The folders `typed` may mean, best first. Blocks.
    pub(crate) fn find(&self, typed: &str, places: &Places) -> FoundFolders {
        let typed = typed.trim();
        if typed.is_empty() {
            FoundFolders { folders: self.lately(places), create: None }
        } else if typed.starts_with('/') || typed == "~" || typed.starts_with("~/") {
            self.at_path(typed)
        } else {
            FoundFolders { folders: self.named(typed, places), create: self.new_at(typed, places) }
        }
    }

    /// Those worked in lately that are no projects yet: where terminals
    /// are, then repositories and what is beside projects, changed last
    /// first.
    fn lately(&self, places: &Places) -> Vec<FoundFolder> {
        let known = self.known(places, true);
        let is_new = |folder: &&Known| {
            // Neither a project's, nor one that projects are in, nor home.
            let holds = |project: &PathBuf| project.starts_with(&folder.path);
            !places.projects.iter().any(holds) && Some(&folder.path) != self.home.as_ref()
        };
        let mut folders: Vec<&Known> = known
            .iter()
            .filter(|folder| folder.terminal || folder.repository || folder.beside)
            .filter(is_new)
            .collect();
        if folders.is_empty() {
            // Nothing to go by yet: what is in the home folder.
            let in_home = |folder: &&Known| folder.path.parent() == self.home.as_deref();
            folders = known.iter().filter(in_home).filter(is_new).collect();
        }
        folders.sort_by_key(|folder| (!folder.terminal, Reverse(folder.changed)));
        folders.into_iter().take(LIMIT).map(|folder| folder.found(Vec::new())).collect()
    }

    /// Those whose path has the letters of `typed`, best first.
    fn named(&self, typed: &str, places: &Places) -> Vec<FoundFolder> {
        let known = self.known(places, false);
        let pattern = Pattern::parse(typed, CaseMatching::Smart, Normalization::Smart);
        let mut config = Config::DEFAULT;
        config.set_match_paths();
        let mut matcher = Matcher::new(config);
        let mut scored: Vec<(u32, &Known)> = known
            .iter()
            .filter_map(|folder| {
                let path = pattern.score(folder.shown.slice(..), &mut matcher)?;
                let name = folder.shown.slice(folder.name_start..);
                let in_name = pattern.score(name, &mut matcher).unwrap_or(0);
                let whole = name.to_string().to_lowercase() == typed.to_lowercase();
                let more = if whole { WHOLE_NAME } else { 0 }
                    + if folder.repository { REPOSITORY } else { 0 };
                Some((path + in_name + more, folder))
            })
            .collect();
        scored.sort_by(|(a, one), (b, other)| {
            b.cmp(a)
                .then_with(|| one.shown.len().cmp(&other.shown.len()))
                .then_with(|| other.changed.cmp(&one.changed))
        });
        let mut positions = Vec::new();
        let found = scored.into_iter().take(LIMIT).map(|(_, folder)| {
            positions.clear();
            pattern.indices(folder.shown.slice(..), &mut matcher, &mut positions);
            positions.sort_unstable();
            positions.dedup();
            folder.found(positions.clone())
        });
        found.collect()
    }

    /// The folder at the path `typed`, or those it may become.
    fn at_path(&self, typed: &str) -> FoundFolders {
        let (above, part) = match typed.rfind('/') {
            Some(slash) => typed.split_at(slash + 1),
            None => ("~/", ""),
        };
        let above = expand_home(Path::new(above));
        let start = self.shown(&above.join("x")).chars().count() - 1;
        let mut inside: Vec<(usize, String)> = fs::read_dir(&above)
            .into_iter()
            .flatten()
            .flatten()
            // Links too, where they lead to a folder.
            .filter(|entry| entry.path().is_dir())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| part.starts_with('.') || !name.starts_with('.'))
            .filter_map(|name| Some((position_in(&name, part)?, name)))
            .collect();
        inside.sort_by(|(a, one), (b, other)| {
            let rank = |at: usize, name: &str| (name != part, at > 0);
            rank(*a, one).cmp(&rank(*b, other)).then_with(|| natural_order(one, other))
        });
        let whole = expand_home(Path::new(typed));
        let there = whole.is_dir();
        // The one named is first, where it is not among them: all are in
        // it, or it is named by `..` or in other letters.
        let itself = (there && inside.first().is_none_or(|(_, name)| name != part))
            .then(|| whole.canonicalize().ok())
            .flatten()
            .map(|path| if part.is_empty() { above.clone() } else { path })
            .map(|path| self.found(&path, Vec::new()));
        let inside = inside.into_iter().map(|(at, name)| {
            let from = start + at;
            let lit = (from..from + part.chars().count()).filter_map(|at| u32::try_from(at).ok());
            self.found(&above.join(name), lit.collect())
        });
        let folders = itself.into_iter().chain(inside).take(LIMIT).collect();
        let create = (!part.is_empty() && !matches!(part, "." | "..") && !whole.exists())
            .then(|| self.shown(&whole));
        FoundFolders { folders, create }
    }

    /// Where a new folder called `typed` would be: beside most projects.
    fn new_at(&self, typed: &str, places: &Places) -> Option<String> {
        // Words are joined, as nearly all names of projects are.
        let name = typed.split_whitespace().collect::<Vec<_>>().join("-");
        if name.contains('/') || matches!(name.as_str(), "." | "..") {
            return None;
        }
        let mut beside: HashMap<&Path, usize> = HashMap::new();
        for above in places.projects.iter().filter_map(|project| project.parent()) {
            *beside.entry(above).or_default() += 1;
        }
        let most = beside.into_iter().max_by_key(|(path, count)| (*count, Reverse(*path)));
        let folder = most.map_or(self.home.as_deref()?, |(path, _)| path).join(name);
        (!folder.exists()).then(|| self.shown(&folder))
    }

    /// The folders there are, read before, unless they are to be read
    /// `anew`.
    fn known(&self, places: &Places, anew: bool) -> Arc<Vec<Known>> {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        match &*known {
            Some(known) if !anew => Arc::clone(known),
            _ => Arc::clone(known.insert(Arc::new(self.read(places)))),
        }
    }

    fn read(&self, places: &Places) -> Vec<Known> {
        let mut reading = Reading { by: self, seen: HashSet::new(), found: Vec::new() };
        for terminal in &places.terminals {
            let in_project = places.projects.iter().any(|project| terminal.starts_with(project));
            if !in_project && Some(terminal) != self.home.as_ref() && terminal.is_dir() {
                reading.add(terminal, |known| known.terminal = true);
            }
        }
        for above in places.projects.iter().filter_map(|project| project.parent()) {
            reading.below(above, 1, |known| known.beside = true);
        }
        if let Some(home) = &self.home {
            reading.below(home, DEPTH, |_| {});
        }
        reading.found
    }

    /// `path` as the user types it, with `~` for the home folder.
    fn shown(&self, path: &Path) -> String {
        match self.home.as_ref().and_then(|home| path.strip_prefix(home).ok()) {
            Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
            Some(rest) => format!("~/{}", rest.display()),
            None => path.display().to_string(),
        }
    }

    fn found(&self, path: &Path, positions: Vec<u32>) -> FoundFolder {
        FoundFolder {
            shown: self.shown(path),
            positions,
            repository: is_repository(path),
            changed: changed(path),
            path: path.to_owned(),
        }
    }
}

impl Known {
    fn found(&self, positions: Vec<u32>) -> FoundFolder {
        FoundFolder {
            path: self.path.clone(),
            shown: self.shown.to_string(),
            positions,
            repository: self.repository,
            changed: self.changed,
        }
    }
}

/// Folders being read, each once.
struct Reading<'a> {
    by: &'a ProjectFolders,
    seen: HashSet<PathBuf>,
    found: Vec<Known>,
}

impl Reading<'_> {
    /// Takes `path`, unless it was before; gives whether it is a repository.
    fn add(&mut self, path: &Path, note: impl Fn(&mut Known)) -> bool {
        let repository = is_repository(path);
        if !self.seen.insert(path.to_owned()) {
            return repository;
        }
        let shown = self.by.shown(path);
        let name_start = shown.rfind('/').map_or(0, |slash| shown[..=slash].chars().count());
        let mut known = Known {
            path: path.to_owned(),
            // A unit per char, as the interface counts them.
            shown: Utf32String::Unicode(shown.chars().collect()),
            name_start,
            repository,
            changed: changed(path),
            terminal: false,
            beside: false,
        };
        note(&mut known);
        self.found.push(known);
        repository
    }

    /// Takes the folders below `root`, the nearest first, `depth` levels
    /// down: not what is hidden, below a repository or on another disk,
    /// which may be far away.
    fn below(&mut self, root: &Path, depth: usize, note: impl Fn(&mut Known)) {
        let Ok(disk) = fs::metadata(root).map(|root| root.dev()) else { return };
        let started = Instant::now();
        let mut open = VecDeque::from([(root.to_owned(), depth)]);
        while let Some((folder, depth)) = open.pop_front() {
            for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
                if self.found.len() >= MAX_FOLDERS || started.elapsed() > MAX_TIME {
                    return;
                }
                let name = entry.file_name();
                let name = name.to_string_lossy();
                let guarded = GUARDED.contains(&&*name) && self.by.home.as_ref() == Some(&folder);
                if name.starts_with('.') || SKIPPED.contains(&&*name) || guarded {
                    continue;
                }
                let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
                if !is_folder || !entry.metadata().is_ok_and(|entry| entry.dev() == disk) {
                    continue;
                }
                let path = entry.path();
                let repository = self.add(&path, &note);
                if !repository && depth > 1 {
                    open.push_back((path, depth - 1));
                }
            }
        }
    }
}

fn is_repository(folder: &Path) -> bool {
    folder.join(".git").exists()
}

/// When something was last done in `folder`, as far as it and its
/// repository tell: in seconds since 1970.
fn changed(folder: &Path) -> u64 {
    let of = |path: &Path| {
        let changed = fs::metadata(path).and_then(|there| there.modified()).ok()?;
        Some(changed.duration_since(UNIX_EPOCH).ok()?.as_secs())
    };
    of(folder).max(of(&folder.join(".git"))).unwrap_or(0)
}

/// Where `part` is in `name`, in chars and whatever the case.
fn position_in(name: &str, part: &str) -> Option<usize> {
    let lower = |text: &str| -> Vec<String> {
        text.chars().map(|char| char.to_lowercase().collect()).collect()
    };
    let (name, part) = (lower(name), lower(part));
    (0..=name.len().checked_sub(part.len())?).find(|at| name[*at..].starts_with(&part))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A home folder with `folders`, those that end in `*` repositories.
    fn home(folders: &[&str]) -> (tempfile::TempDir, ProjectFolders) {
        let dir = tempfile::tempdir().unwrap();
        for folder in folders {
            let path = dir.path().join(folder.trim_end_matches('*'));
            fs::create_dir_all(&path).unwrap();
            if folder.ends_with('*') {
                fs::create_dir(path.join(".git")).unwrap();
            }
        }
        let folders = ProjectFolders::of(Some(dir.path().to_owned()));
        (dir, folders)
    }

    fn places(dir: &tempfile::TempDir, projects: &[&str], terminals: &[&str]) -> Places {
        let all = |folders: &[&str]| folders.iter().map(|folder| dir.path().join(folder)).collect();
        Places { projects: all(projects), terminals: all(terminals) }
    }

    fn shown(found: &FoundFolders) -> Vec<&str> {
        found.folders.iter().map(|folder| folder.shown.as_str()).collect()
    }

    /// Says that `folder` was changed `at`.
    fn change(dir: &tempfile::TempDir, folder: &str, at: u64) {
        let time = UNIX_EPOCH + Duration::from_secs(at);
        for path in [folder.to_owned(), format!("{folder}/.git")] {
            if let Ok(file) = fs::File::open(dir.path().join(path)) {
                file.set_modified(time).unwrap();
            }
        }
    }

    #[test]
    fn a_part_of_the_name_finds_it() {
        let (dir, folders) = home(&[
            "Code/umex-scripts*",
            "Code/umex",
            "Code/shop*",
            "Code/shop/umex",
            "work/clients/acme/umex-wiki*",
            ".cache/umex",
            "web/node_modules/umex",
        ]);
        let places = places(&dir, &["Code/shop"], &[]);
        // The whole name first; nothing hidden, or inside of a repository.
        let found = folders.find("umex", &places);
        assert_eq!(
            shown(&found),
            ["~/Code/umex", "~/Code/umex-scripts", "~/work/clients/acme/umex-wiki"]
        );
        assert_eq!(found.folders[0].positions, [7, 8, 9, 10]);
        assert!(found.folders[1].repository && !found.folders[0].repository);
        // Letters are enough, also of the folders it is in.
        assert_eq!(shown(&folders.find("acwiki", &places)), ["~/work/clients/acme/umex-wiki"]);
    }

    #[test]
    fn those_worked_in_lately_are_offered_first() {
        let (dir, folders) = home(&["Code/a*", "Code/b*", "Code/c", "old/d*", "Notes", "here/now"]);
        for (at, folder) in ["Code/c", "old/d", "Code/b", "Notes"].into_iter().enumerate() {
            change(&dir, folder, 1_000 * (at as u64 + 1));
        }
        let some = places(&dir, &["Code/a"], &["Code/a", "here/now"]);
        // Not the project, nor what is neither a repository nor beside one.
        let found = folders.find("", &some);
        assert_eq!(shown(&found), ["~/here/now", "~/Code/b", "~/old/d", "~/Code/c"]);
        assert_eq!(found.create, None);
        // Where nothing tells, the home folder's.
        let (dir, folders) = home(&["Code/new", "Notes"]);
        let found = folders.find("", &places(&dir, &[], &[]));
        assert_eq!(found.folders.len(), 2);
    }

    #[test]
    fn the_home_folder_is_not_offered_beside_a_project() {
        let (dir, folders) = home(&["me/Code/a*", "project"]);
        let folders = ProjectFolders { home: Some(dir.path().join("me")), ..folders };
        let found = folders.find("", &places(&dir, &["project"], &[]));
        assert_eq!(shown(&found), ["~/Code/a"]);
    }

    #[test]
    fn a_path_is_followed_as_it_is_typed() {
        let (dir, folders) = home(&["Code/umex-ui", "Code/umex", "Code/my-umex", "Code/.hidden"]);
        std::os::unix::fs::symlink(dir.path().join("Code/umex"), dir.path().join("Code/zlink"))
            .unwrap();
        fs::write(dir.path().join("Code/umex.txt"), "").unwrap();
        let places = places(&dir, &[], &[]);
        let at = |path: &str| folders.find(&dir.path().join(path).display().to_string(), &places);
        assert_eq!(shown(&at("Code/UM")), ["~/Code/umex", "~/Code/umex-ui", "~/Code/my-umex"]);
        assert_eq!(at("Code/UM").folders[2].positions, [10, 11]);
        // The one typed first, then what goes on like it.
        assert_eq!(shown(&at("Code/umex"))[0], "~/Code/umex");
        assert_eq!(
            shown(&at("Code/")),
            ["~/Code", "~/Code/my-umex", "~/Code/umex", "~/Code/umex-ui", "~/Code/zlink"]
        );
        assert_eq!(shown(&at("Code/.h")), ["~/Code/.hidden"]);
        assert_eq!(at("Code/.h").folders[0].positions, [7, 8]);
        assert_eq!(shown(&folders.find("/", &places))[0], "/");
        assert_eq!(at("Code/..").folders[0].path, dir.path().canonicalize().unwrap());
        // Only where nothing is can one be made.
        assert_eq!(at("Code/um").create.as_deref(), Some("~/Code/um"));
        assert_eq!(at("Code/new/deep").create.as_deref(), Some("~/Code/new/deep"));
        for there in ["Code/umex", "Code/umex.txt", "Code/", "Code/.."] {
            assert_eq!(at(there).create, None, "{there}");
        }
    }

    #[test]
    fn a_new_one_goes_beside_most_projects() {
        let (dir, folders) = home(&["Code/a", "Code/b", "work/c"]);
        let some = places(&dir, &["work/c", "Code/a", "Code/b"], &[]);
        let create = |typed: &str, places: &Places| folders.find(typed, places).create;
        assert_eq!(create("my idea", &some).as_deref(), Some("~/Code/my-idea"));
        assert_eq!(create("a", &some), None);
        assert_eq!(create("..", &some), None);
        assert_eq!(create("idea", &places(&dir, &[], &[])).as_deref(), Some("~/idea"));
    }

    #[test]
    fn folders_are_read_anew_when_the_user_starts() {
        let (dir, folders) = home(&["Code/a*"]);
        let places = places(&dir, &["Code/a"], &[]);
        assert_eq!(shown(&folders.find("later", &places)), Vec::<&str>::new());
        fs::create_dir(dir.path().join("Code/later")).unwrap();
        folders.find("", &places);
        assert_eq!(shown(&folders.find("later", &places)), ["~/Code/later"]);
    }
}
