//! Screenshots: image files that appear in the folder where the system
//! saves screenshots, or in the folders right inside it, while the engine
//! watches. GNOME names that folder in the user's language (e.g.
//! `~/Bilder/Bildschirmfotos`), so the pictures folder is watched with
//! the folders in it rather than a folder by name.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use protocol::{MAX_SCREENSHOTS, Screenshot};
use tokio::sync::mpsc::{self, UnboundedReceiver};

/// How long a file stays unchanged before it counts as written: tools
/// write a screenshot in several steps.
const SETTLE: Duration = Duration::from_millis(400);

/// How far a file's time may lag behind the clock: file systems take it
/// from a coarser clock, so a file written right after floon started can
/// seem older.
const CLOCK_SLACK: Duration = Duration::from_secs(1);

/// Kinds of images agents take.
const IMAGE_EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];

pub(crate) struct Screenshots {
    /// `None` where the system cannot watch.
    watcher: Option<RecommendedWatcher>,
    /// The folder watched, with the folders right inside it.
    root: Option<PathBuf>,
    watched: Vec<PathBuf>,
    /// Files written before are not listed: only screenshots taken while
    /// floon runs.
    since: SystemTime,
    /// Images written lately, and when last; listed once they settle.
    pending: HashMap<PathBuf, Instant>,
    list: Vec<Screenshot>,
}

impl Screenshots {
    /// The watcher, and where the paths it sees change arrive.
    pub(crate) fn new() -> (Self, UnboundedReceiver<PathBuf>) {
        let (changed_tx, changed) = mpsc::unbounded_channel();
        let watcher = crate::folders::watcher("screenshots", changed_tx);
        let screenshots = Self {
            watcher,
            root: None,
            watched: Vec::new(),
            since: SystemTime::now(),
            pending: HashMap::new(),
            list: Vec::new(),
        };
        (screenshots, changed)
    }

    /// Watches `folder`, or where the system saves screenshots, instead of
    /// the folder watched so far. The list stays.
    pub(crate) fn watch(&mut self, folder: Option<PathBuf>) {
        let root = folder.or_else(system_folder);
        if root == self.root {
            return;
        }
        if self.root.is_none() {
            self.since = SystemTime::now();
        }
        if let Some(watcher) = &mut self.watcher {
            for folder in self.watched.drain(..) {
                let _ = watcher.unwatch(&folder);
            }
        }
        self.root = root;
        let Some(root) = self.root.clone() else { return };
        tracing::debug!(folder = %root.display(), "watching for screenshots");
        self.watch_folder(root.clone());
        let inside = std::fs::read_dir(&root).into_iter().flatten().flatten();
        for entry in inside {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) && !is_hidden(&entry.path()) {
                self.watch_folder(entry.path());
            }
        }
    }

    /// Whether the screenshot at `path` is on the list.
    pub(crate) fn lists(&self, path: &Path) -> bool {
        self.list.iter().any(|shot| shot.path == path)
    }

    fn watch_folder(&mut self, folder: PathBuf) {
        if let Some(watcher) = &mut self.watcher {
            match watcher.watch(&folder, RecursiveMode::NonRecursive) {
                Ok(()) => self.watched.push(folder),
                Err(err) => tracing::debug!(%err, folder = %folder.display(), "not watched"),
            }
        }
    }

    /// Notes that `path` changed on disk. Returns the new list if a
    /// screenshot on it went away.
    pub(crate) fn changed(&mut self, path: PathBuf, now: Instant) -> Option<Arc<Vec<Screenshot>>> {
        // A folder made in the watched one, e.g. the first screenshot's.
        if path.parent() == self.root.as_deref()
            && !self.watched.contains(&path)
            && !is_hidden(&path)
            && path.is_dir()
        {
            self.watch_folder(path);
            return None;
        }
        if !is_image(&path) {
            return None;
        }
        if path.exists() {
            self.pending.insert(path, now);
            return None;
        }
        self.pending.remove(&path);
        let before = self.list.len();
        self.list.retain(|shot| shot.path != path);
        (self.list.len() != before).then(|| self.published())
    }

    /// Lists the images that stopped changing by `now`. Returns the new
    /// list if it changed.
    pub(crate) fn settle(&mut self, now: Instant) -> Option<Arc<Vec<Screenshot>>> {
        let settled: Vec<PathBuf> = self
            .pending
            .iter()
            .filter(|(_, at)| now.duration_since(**at) >= SETTLE)
            .map(|(path, _)| path.clone())
            .collect();
        let mut changed = false;
        for path in settled {
            self.pending.remove(&path);
            let Ok(meta) = std::fs::metadata(&path) else { continue };
            let Ok(taken) = meta.modified() else { continue };
            if !meta.is_file() || meta.len() == 0 || taken + CLOCK_SLACK < self.since {
                continue;
            }
            self.list.retain(|shot| shot.path != path);
            self.list.push(Screenshot { path, taken });
            changed = true;
        }
        if !changed {
            return None;
        }
        self.list.sort_by_key(|shot| std::cmp::Reverse(shot.taken));
        self.list.truncate(MAX_SCREENSHOTS);
        Some(self.published())
    }

    /// Takes a screenshot off the list. Returns the new list if it was on
    /// it.
    pub(crate) fn dismiss(&mut self, path: &Path) -> Option<Arc<Vec<Screenshot>>> {
        let before = self.list.len();
        self.list.retain(|shot| shot.path != path);
        (self.list.len() != before).then(|| self.published())
    }

    /// Empties the list. Returns the new list if it had any.
    pub(crate) fn clear(&mut self) -> Option<Arc<Vec<Screenshot>>> {
        let had = !self.list.is_empty();
        self.list.clear();
        had.then(|| self.published())
    }

    pub(crate) fn published(&self) -> Arc<Vec<Screenshot>> {
        Arc::new(self.list.clone())
    }
}

/// Where the system saves screenshots: on macOS the folder chosen in the
/// screenshot app, else the desktop; elsewhere the pictures folder, which
/// they are in or in a folder inside it.
fn system_folder() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    if cfg!(target_os = "macos") {
        let chosen = std::process::Command::new("defaults")
            .args(["read", "com.apple.screencapture", "location"])
            .output()
            .ok()
            .filter(|output| output.status.success())
            .and_then(|output| String::from_utf8(output.stdout).ok())
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty())
            .map(|text| match text.strip_prefix("~/") {
                Some(rest) => home.join(rest),
                None => PathBuf::from(text),
            });
        return Some(chosen.unwrap_or_else(|| home.join("Desktop")));
    }
    Some(xdg_pictures(&home).unwrap_or_else(|| home.join("Pictures")))
}

/// The pictures folder named in `user-dirs.dirs`, e.g. `~/Bilder`.
fn xdg_pictures(home: &Path) -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".config"));
    let text = std::fs::read_to_string(config.join("user-dirs.dirs")).ok()?;
    pictures_in(&text, home)
}

fn pictures_in(user_dirs: &str, home: &Path) -> Option<PathBuf> {
    let value = user_dirs.lines().find_map(|line| line.trim().strip_prefix("XDG_PICTURES_DIR="))?;
    let value = value.trim().trim_matches('"');
    let path = match value.strip_prefix("$HOME") {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None => PathBuf::from(value),
    };
    // The home folder itself means there is none.
    (path.is_absolute() && path != home).then_some(path)
}

fn is_image(path: &Path) -> bool {
    // One whose path is not UTF-8 could not be told.
    !is_hidden(path)
        && path.to_str().is_some()
        && path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| IMAGE_EXTENSIONS.iter().any(|known| ext.eq_ignore_ascii_case(known)))
}

/// Hidden files are written first and renamed once done (macOS), or are
/// not the user's.
fn is_hidden(path: &Path) -> bool {
    path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with('.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pictures_folder_is_read_from_user_dirs() {
        let home = Path::new("/home/u");
        let dirs = "# comment\nXDG_DESKTOP_DIR=\"$HOME/Schreibtisch\"\nXDG_PICTURES_DIR=\"$HOME/Bilder\"\n";
        assert_eq!(pictures_in(dirs, home), Some(PathBuf::from("/home/u/Bilder")));
        assert_eq!(pictures_in("XDG_PICTURES_DIR=\"/data/pics\"", home), Some("/data/pics".into()));
        assert_eq!(pictures_in("XDG_PICTURES_DIR=\"$HOME/\"", home), None);
        assert_eq!(pictures_in("", home), None);
    }

    #[test]
    fn clearing_empties_the_list_once() {
        let (mut shots, _changed) = Screenshots::new();
        shots.list.push(Screenshot { path: "/p/a.png".into(), taken: SystemTime::now() });
        assert_eq!(shots.clear().as_deref(), Some(&Vec::new()));
        assert_eq!(shots.clear(), None);
    }

    #[test]
    fn only_visible_images_count() {
        assert!(is_image(Path::new("/p/Bildschirmfoto vom 1.png")));
        assert!(is_image(Path::new("/p/shot.JPG")));
        assert!(!is_image(Path::new("/p/.Screenshot 1.png")));
        assert!(!is_image(Path::new("/p/notes.txt")));
    }

    #[test]
    fn images_written_in_a_folder_inside_are_listed_once_settled() {
        let root = tempfile::tempdir().unwrap();
        let (mut shots, _changed) = Screenshots::new();
        shots.watch(Some(root.path().to_owned()));
        // Folders made later, like GNOME's on the first screenshot, too.
        let folder = root.path().join("Bildschirmfotos");
        std::fs::create_dir(&folder).unwrap();
        let start = Instant::now();
        assert!(shots.changed(folder.clone(), start).is_none());
        assert!(shots.watched.contains(&folder));

        let first = folder.join("one.png");
        std::fs::write(&first, b"png").unwrap();
        std::fs::write(folder.join("notes.txt"), b"text").unwrap();
        assert!(shots.changed(first.clone(), start).is_none());
        assert!(shots.changed(folder.join("notes.txt"), start).is_none());
        assert!(shots.settle(start).is_none(), "still being written");
        let list = shots.settle(start + SETTLE).unwrap();
        assert_eq!(list.iter().map(|s| &s.path).collect::<Vec<_>>(), [&first]);

        std::fs::remove_file(&first).unwrap();
        assert!(shots.changed(first, start).unwrap().is_empty());
    }

    #[test]
    fn files_from_before_and_empty_ones_are_not_screenshots() {
        let root = tempfile::tempdir().unwrap();
        let old = root.path().join("old.png");
        std::fs::write(&old, b"png").unwrap();
        let (mut shots, _changed) = Screenshots::new();
        shots.watch(Some(root.path().to_owned()));
        shots.since = SystemTime::now() + Duration::from_secs(60);
        let empty = root.path().join("empty.png");
        std::fs::write(&empty, b"").unwrap();
        let start = Instant::now();
        shots.changed(old, start);
        shots.changed(empty, start);
        assert!(shots.settle(start + SETTLE).is_none());
    }

    #[test]
    fn the_latest_come_first_and_dismissed_ones_go() {
        let root = tempfile::tempdir().unwrap();
        let (mut shots, _changed) = Screenshots::new();
        shots.watch(Some(root.path().to_owned()));
        let start = Instant::now();
        let paths: Vec<PathBuf> = (0..3).map(|i| root.path().join(format!("{i}.png"))).collect();
        for (i, path) in paths.iter().enumerate() {
            std::fs::write(path, b"png").unwrap();
            let file = std::fs::File::options().write(true).open(path).unwrap();
            file.set_modified(SystemTime::now() + Duration::from_secs(i as u64)).unwrap();
            shots.changed(path.clone(), start);
        }
        let list = shots.settle(start + SETTLE).unwrap();
        assert_eq!(
            list.iter().map(|s| &s.path).collect::<Vec<_>>(),
            [&paths[2], &paths[1], &paths[0]]
        );
        let list = shots.dismiss(&paths[1]).unwrap();
        assert_eq!(list.len(), 2);
        assert!(shots.dismiss(&paths[1]).is_none());
    }
}
