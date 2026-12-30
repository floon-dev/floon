//! The file browser: the folders of the active tab's terminals as a tree,
//! like in editors. A click unfolds a folder; a double click or Enter opens
//! a file in the editor. While it has the keyboard, the arrows
//! move through it.

use std::path::{Path, PathBuf};

use crossterm::event::KeyCode;
use model::ProjectColor;
use protocol::{Changes, EntryKind, FileStatus, Listings, RowKind, Tree, TreeRow};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};

use super::{
    ViewContext, file_icons,
    file_search::{self, FileSearch},
    fill_rounded, lift_text, list_scrollbar, put,
};
use crate::{
    hit::{Hit, HitMap},
    panels::Tool,
    widgets::ListScroll,
};

/// Columns each level of the tree is indented by.
const INDENT: u16 = 2;

/// The file browser's state in this interface; which folders are unfolded
/// is part of the view, kept by the engine.
#[derive(Debug, Default)]
pub struct FileBrowser {
    /// The listings received, of the folders shown.
    pub listings: Listings,
    /// What git says about the repositories shown.
    pub changes: Changes,
    /// The tree as of the last change of its roots, listings or folding.
    pub tree: Tree,
    /// The folders last asked to be watched.
    watching: Vec<PathBuf>,
    pub selected: Option<PathBuf>,
    /// An entry to select once it shows up, such as one just created.
    pub pending: Option<PathBuf>,
    /// How the tree is scrolled.
    pub scroll: ListScroll,
    /// Whether keys go to the browser instead of the terminal.
    pub focused: bool,
    /// The folders at the top, as last built.
    pub roots: Vec<PathBuf>,
    /// Finding files by name; its matches show in place of the tree.
    pub search: FileSearch,
}

/// What a key or click asks for, beyond moving the selection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    None,
    /// Unfold (`true`) or fold a folder.
    Expand(PathBuf, bool),
    /// Open the file in the editor.
    Open(PathBuf),
    /// Give the keyboard back to the terminal.
    Leave,
    /// Ask for a new name of the entry.
    Rename(PathBuf),
    /// Ask whether to move the entry to the trash.
    Trash(PathBuf),
}

impl FileBrowser {
    /// Rebuilds the tree; returns the folders to watch if they changed.
    pub fn rebuild(
        &mut self,
        roots: &[PathBuf],
        expanded: impl Fn(&Path, bool) -> bool,
    ) -> Option<Vec<PathBuf>> {
        let before = self.selected_index().and_then(|index| Some((index, self.row(index)?.depth)));
        self.tree = Tree::build(roots, &self.listings, &self.changes, &expanded);
        // Only the repositories of the folders shown are followed, as the
        // engine follows them: one a root is in, or that has a folder
        // unfolded. Others, e.g. of the folder left for the one above it,
        // or of other tabs, would only show how they were.
        let folders = &self.tree.folders;
        let count = self.changes.len();
        self.changes.retain(|work_tree, _| {
            roots.iter().chain(folders).any(|folder| folder.starts_with(work_tree))
        });
        if self.changes.len() != count {
            self.tree = Tree::build(roots, &self.listings, &self.changes, &expanded);
        }
        roots.clone_into(&mut self.roots);
        self.follow_selection(before);
        if self.tree.folders == self.watching {
            return None;
        }
        self.watching.clone_from(&self.tree.folders);
        // A folded folder keeps its listing, so that it unfolds at once;
        // the engine lists it again then. Folders of other tabs are dropped.
        self.listings.retain(|folder, _| roots.iter().any(|root| folder.starts_with(root)));
        Some(self.watching.clone())
    }

    /// Keeps the selection on its entry after the tree changed, or moves
    /// it, like editors do: to an entry waited for once it shows up; from
    /// an entry folded away to its folder; from one gone from disk to the
    /// one that took its place. `before` is where it was, and how deep.
    fn follow_selection(&mut self, before: Option<(usize, usize)>) {
        if self.pending.as_ref().is_some_and(|pending| self.tree.position(pending).is_some()) {
            self.selected = self.pending.take();
            self.scroll.reveal();
            return;
        }
        let Some(selected) = self.selected.clone() else { return };
        if self.tree.position(&selected).is_some() {
            return;
        }
        let shown_folder =
            selected.ancestors().skip(1).find_map(|folder| self.tree.position(folder));
        let listed =
            selected.parent().and_then(|folder| self.listings.get(folder)).is_some_and(|listing| {
                listing.entries.iter().any(|e| Some(e.name.as_ref()) == selected.file_name())
            });
        self.selected = None;
        match (shown_folder, before) {
            // Gone: the next entry of its folder, or else the one above.
            (Some(_), Some((index, depth))) if !listed => {
                let next_in_folder = self.row(index).is_some_and(|row| row.depth == depth);
                self.select(if next_in_folder { index } else { index.saturating_sub(1) });
            }
            (Some(folder), _) if listed => self.select(folder),
            _ => {}
        }
    }

    fn selected_index(&self) -> Option<usize> {
        self.selected.as_ref().and_then(|path| self.tree.position(path))
    }

    fn row(&self, index: usize) -> Option<&TreeRow> {
        self.tree.rows.get(index)
    }

    /// Selects the entry at `index`, or the nearest one before it.
    pub fn select(&mut self, index: usize) {
        let entry = self.tree.rows[..=index.min(self.tree.rows.len().saturating_sub(1))]
            .iter()
            .rposition(TreeRow::is_entry);
        if let Some(entry) = entry {
            self.selected = Some(self.tree.rows[entry].path.clone());
            self.scroll.reveal();
        }
    }

    /// Moves the selection by `delta` entries.
    fn step(&mut self, delta: isize) {
        let entries: Vec<usize> =
            (0..self.tree.rows.len()).filter(|i| self.tree.rows[*i].is_entry()).collect();
        if entries.is_empty() {
            return;
        }
        let current = self
            .selected_index()
            .and_then(|index| entries.iter().position(|i| *i == index))
            .map_or(if delta > 0 { -1 } else { 0 }, usize::cast_signed);
        let last = entries.len() - 1;
        let target = (current + delta).clamp(0, last.cast_signed()).cast_unsigned();
        self.select(entries[target]);
    }

    /// What a click on the row at `index` does: it takes the keyboard and
    /// the selection; a folder unfolds or folds, a double click on a file
    /// types its path.
    pub fn click(&mut self, index: usize, double: bool) -> Outcome {
        self.focused = true;
        let Some(row) = self.row(index).filter(|row| row.is_entry()).cloned() else {
            return Outcome::None;
        };
        self.selected = Some(row.path.clone());
        if row.is_folder() {
            {
                let expanded = !row.expanded();
                Outcome::Expand(row.path, expanded)
            }
        } else if double {
            Outcome::Open(row.path)
        } else {
            Outcome::None
        }
    }

    /// What a key does while the browser has the keyboard.
    pub fn key(&mut self, code: KeyCode) -> Outcome {
        let page = self.scroll.page().cast_signed();
        let current =
            self.selected_index().and_then(|index| Some((index, self.row(index)?.clone())));
        match code {
            KeyCode::Up => self.step(-1),
            KeyCode::Down => self.step(1),
            KeyCode::PageUp => self.step(-page),
            KeyCode::PageDown => self.step(page),
            KeyCode::Home => self.step(isize::MIN / 2),
            KeyCode::End => self.step(isize::MAX / 2),
            KeyCode::Esc => return Outcome::Leave,
            // The folders at the top are where terminals are; they stay.
            KeyCode::F(2) | KeyCode::Delete => match current {
                Some((_, row)) if row.is_entry() && !matches!(row.kind, RowKind::Root { .. }) => {
                    return if code == KeyCode::Delete {
                        Outcome::Trash(row.path)
                    } else {
                        Outcome::Rename(row.path)
                    };
                }
                _ => {}
            },
            KeyCode::Right => match current {
                Some((_, row)) if row.is_folder() && !row.expanded() => {
                    return Outcome::Expand(row.path, true);
                }
                Some((index, row)) if row.expanded() => {
                    // Into the folder, to its first entry.
                    if self.row(index + 1).is_some_and(|child| child.depth > row.depth) {
                        self.select(index + 1);
                    }
                }
                Some(_) => {}
                None => self.step(1),
            },
            KeyCode::Left => match current {
                Some((_, row)) if row.expanded() => return Outcome::Expand(row.path, false),
                Some((index, _)) => {
                    if let Some(parent) = self.tree.parent(index) {
                        self.select(parent);
                    }
                }
                None => self.step(1),
            },
            KeyCode::Enter => match current {
                Some((_, row)) if row.is_folder() => {
                    return {
                        let expanded = !row.expanded();
                        Outcome::Expand(row.path, expanded)
                    };
                }
                Some((_, row)) => return Outcome::Open(row.path),
                None => self.step(1),
            },
            _ => {}
        }
        Outcome::None
    }

    /// The list shown, the matches while searching or else the tree: how
    /// it is scrolled, and how many rows it has.
    pub fn list(&mut self) -> (&mut ListScroll, usize) {
        if self.search.showing() {
            let total = self.search.matches().len();
            (&mut self.search.list, total)
        } else {
            (&mut self.scroll, self.tree.rows.len())
        }
    }

    /// The folder at the top that `path` is in; the innermost one.
    #[must_use]
    pub fn root_containing(&self, path: &Path) -> Option<&Path> {
        self.roots
            .iter()
            .filter(|root| path.starts_with(root))
            .max_by_key(|root| root.as_os_str().len())
            .map(PathBuf::as_path)
    }

    /// How people know `folder`: from the folder above its root, like
    /// `floon/src/views`.
    #[must_use]
    pub fn place(&self, folder: &Path) -> String {
        let root = self
            .tree
            .rows
            .iter()
            .filter(|row| row.depth == 0 && folder.starts_with(&row.path))
            .max_by_key(|row| row.path.as_os_str().len());
        root.and_then(|root| folder.strip_prefix(root.path.parent()?).ok())
            .filter(|place| !place.as_os_str().is_empty())
            .map_or_else(|| super::display_path(folder), |place| place.display().to_string())
    }

    /// What kind of entry `path` is, as far as the tree shows it.
    #[must_use]
    pub fn kind_of(&self, path: &Path) -> EntryKind {
        if let Some(found) = self.search.matches().iter().find(|found| found.path == path) {
            return found.kind;
        }
        let row = self.tree.position(path).and_then(|index| self.row(index));
        if row.is_some_and(TreeRow::is_folder) { EntryKind::Folder } else { EntryKind::File }
    }

    /// Whether git lists the file at `path` as changed, so that its
    /// diff can be shown: not a file of an untracked folder, which git
    /// lists as the folder.
    #[must_use]
    pub fn has_diff(&self, path: &Path) -> bool {
        self.changes.values().any(|status| status.files.contains_key(path))
    }

    /// The root folder the row at `index` is in.
    #[must_use]
    pub fn root_of(&self, index: usize) -> Option<&Path> {
        let mut index = index;
        while let Some(parent) = self.tree.parent(index) {
            index = parent;
        }
        self.row(index).map(|row| row.path.as_path())
    }
}

/// Draws the search field at the top of `area` and below it the tree, or
/// the matches while searching; their scrollbar in `track` while they do
/// not fit.
pub fn render(
    browser: &mut FileBrowser,
    area: Rect,
    track: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    if area.height < 2 {
        return;
    }
    let field = Rect { height: 1, ..area };
    file_search::render_field(&mut browser.search, field, browser.focused, buf, ctx, hits);
    let area = Rect { y: area.y + 1, height: area.height - 1, ..area };
    let track = Rect { y: track.y + 1, height: track.height.saturating_sub(1), ..track };
    if browser.search.showing() {
        file_search::render_matches(
            &mut browser.search,
            area,
            track,
            browser.focused,
            buf,
            ctx,
            hits,
        );
    } else {
        render_tree(browser, area, track, buf, ctx, hits);
    }
    let (list, total) = browser.list();
    list_scrollbar(list, total, Hit::ToolScrollbar(Tool::Files), buf, ctx, hits);
}

fn render_tree(
    browser: &mut FileBrowser,
    area: Rect,
    track: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let selected = browser.selected_index();
    let first = browser.scroll.layout(area.height, track, browser.tree.rows.len(), selected);
    if browser.tree.rows.is_empty() {
        put(buf, area.x + 1, area.y, "No folder to show", ctx.theme.muted, area.right());
        return;
    }
    let outside = ctx.theme.bar_color();
    hits.add(area, Hit::FileTree);
    let rows = browser.tree.rows.iter().enumerate().skip(first);
    for (y, (index, row)) in (area.y..area.bottom()).zip(rows) {
        let line = Rect::new(area.x, y, area.width, 1);
        let hit = Hit::FileRow(index);
        if row.is_entry() {
            if selected == Some(index) {
                let fill =
                    if browser.focused { ctx.theme.highlight } else { ctx.theme.highlight_dim };
                fill_rounded(buf, line, fill, outside);
            } else if ctx.hovered(hit) {
                fill_rounded(buf, line, ctx.theme.hover, outside);
            }
        }
        draw_row(row, line, buf, ctx);
        if browser.focused && row.is_entry() && selected == Some(index) {
            lift_text(buf, line, ctx.theme.highlight);
        }
        hits.add(line, hit);
    }
}

fn draw_row(row: &TreeRow, line: Rect, buf: &mut Buffer, ctx: &ViewContext<'_>) {
    let depth = u16::try_from(row.depth).unwrap_or(u16::MAX);
    let right = line.right().saturating_sub(1);
    // Indented by its depth alone, without guide lines, like the trees of
    // JetBrains IDEs. The arrow of folders, then the icon, then the name; names line up
    // whatever the entry is.
    let x = line.x + 1 + depth * INDENT;
    let icons = ctx.theme.icons.file_kinds;
    let name_x = x + if icons { 2 * INDENT } else { INDENT };
    let mut name_style = match row.status {
        Some(status) => status_style(status, ctx),
        None if row.ignored => ctx.theme.ignored,
        None => Style::new(),
    };
    if row.link {
        name_style = name_style.add_modifier(Modifier::ITALIC);
    }
    let kind = match &row.kind {
        RowKind::Root { expanded } | RowKind::Folder { expanded } => {
            let arrow =
                if *expanded { ctx.theme.icons.expanded } else { ctx.theme.icons.collapsed };
            put(buf, x, line.y, arrow, ctx.theme.muted, right);
            if matches!(row.kind, RowKind::Root { .. }) {
                name_style = name_style.add_modifier(Modifier::BOLD);
            }
            EntryKind::Folder
        }
        RowKind::File => EntryKind::File,
        RowKind::Loading => {
            put(buf, name_x, line.y, "Loading…", ctx.theme.muted, right);
            return;
        }
        RowKind::Unreadable(error) => {
            let text = format!("Cannot open: {error}");
            put(buf, name_x, line.y, &text, Style::new().fg(ctx.theme.danger), right);
            return;
        }
    };
    if icons {
        let (glyph, tint) = file_icons::icon(&row.name, kind, row.link);
        // Like in editors, an ignored entry's name says so; its icon stays.
        let style = tint.style(&ctx.theme);
        put(buf, x + INDENT, line.y, glyph, style, right);
    }
    let name = put(buf, name_x, line.y, &row.name, name_style, right);
    // A folder at the top says where it is, since two may share a name.
    if matches!(row.kind, RowKind::Root { .. }) {
        let place = super::display_path(&row.path);
        put(buf, name.right() + 1, line.y, &place, ctx.theme.muted, right);
    }
}

/// How a name shows what git says about it, in the colors editors use:
/// blue for changed, green for added, red for untracked, red and bold for
/// conflicts.
pub(crate) fn status_style(status: FileStatus, ctx: &ViewContext<'_>) -> Style {
    let color = |color| Style::new().fg(ctx.theme.project_color(color));
    match status {
        FileStatus::Modified | FileStatus::Renamed => color(ProjectColor::Blue),
        // Grey, like in JetBrains IDEs: gone, so not to stand out.
        FileStatus::Deleted => ctx.theme.muted,
        FileStatus::Added => color(ProjectColor::Green),
        FileStatus::Untracked => color(ProjectColor::Red),
        FileStatus::Conflicted => Style::new().fg(ctx.theme.danger).add_modifier(Modifier::BOLD),
    }
}

/// How a path is typed into a shell: relative to `cwd` where it is below
/// it, quoted where the shell would split or expand it, and followed by a
/// space to type on.
#[must_use]
pub fn shell_path(path: &Path, cwd: Option<&Path>) -> String {
    let shown = cwd
        .and_then(|cwd| path.strip_prefix(cwd).ok())
        .filter(|relative| !relative.as_os_str().is_empty())
        .unwrap_or(path);
    format!("{} ", protocol::shell::quote(&shown.to_string_lossy()))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use protocol::{EntryKind, Folder, FolderEntry};

    use super::*;

    fn browser() -> FileBrowser {
        let mut browser = FileBrowser::default();
        let entry =
            |name: &str, kind| FolderEntry { name: name.into(), kind, ignored: false, link: false };
        browser.listings.insert(
            PathBuf::from("/p"),
            Arc::new(Folder {
                entries: vec![entry("src", EntryKind::Folder), entry("a.txt", EntryKind::File)],
                error: None,
            }),
        );
        browser.listings.insert(
            PathBuf::from("/p/src"),
            Arc::new(Folder { entries: vec![entry("main.rs", EntryKind::File)], error: None }),
        );
        browser
    }

    fn rebuild(browser: &mut FileBrowser, open: &[&str]) {
        let open: Vec<PathBuf> = open.iter().map(PathBuf::from).collect();
        browser.rebuild(&[PathBuf::from("/p")], |path, default| {
            default || open.iter().any(|o| o == path)
        });
    }

    #[test]
    fn keys_move_like_in_editors() {
        let mut b = browser();
        rebuild(&mut b, &[]);
        assert_eq!(b.key(KeyCode::Down), Outcome::None);
        assert_eq!(b.selected.as_deref(), Some(Path::new("/p")));
        b.key(KeyCode::Down);
        // Right unfolds a folded folder…
        assert_eq!(b.key(KeyCode::Right), Outcome::Expand(PathBuf::from("/p/src"), true));
        rebuild(&mut b, &["/p/src"]);
        // …and moves into an unfolded one.
        b.key(KeyCode::Right);
        assert_eq!(b.selected.as_deref(), Some(Path::new("/p/src/main.rs")));
        assert_eq!(b.key(KeyCode::Enter), Outcome::Open(PathBuf::from("/p/src/main.rs")));
        // Left goes up to the folder, then folds it.
        b.key(KeyCode::Left);
        assert_eq!(b.selected.as_deref(), Some(Path::new("/p/src")));
        assert_eq!(b.key(KeyCode::Left), Outcome::Expand(PathBuf::from("/p/src"), false));
        b.key(KeyCode::End);
        assert_eq!(b.selected.as_deref(), Some(Path::new("/p/a.txt")));
        assert_eq!(b.key(KeyCode::Esc), Outcome::Leave);
    }

    #[test]
    fn selection_follows_changes_on_disk() {
        let mut b = browser();
        rebuild(&mut b, &["/p/src"]);
        // A renamed or created entry is selected once it shows up.
        b.selected = Some(PathBuf::from("/p/src/main.rs"));
        b.pending = Some(PathBuf::from("/p/src/lib.rs"));
        let entry = |name: &str| FolderEntry {
            name: name.into(),
            kind: EntryKind::File,
            ignored: false,
            link: false,
        };
        let src = |entries| Arc::new(Folder { entries, error: None });
        b.listings.insert(PathBuf::from("/p/src"), src(vec![entry("lib.rs")]));
        rebuild(&mut b, &["/p/src"]);
        assert_eq!(b.selected.as_deref(), Some(Path::new("/p/src/lib.rs")));
        assert_eq!(b.pending, None);
        // A deleted entry hands the selection to the one after it…
        b.listings.insert(PathBuf::from("/p/src"), src(vec![entry("a.rs"), entry("b.rs")]));
        rebuild(&mut b, &["/p/src"]);
        b.selected = Some(PathBuf::from("/p/src/a.rs"));
        b.listings.insert(PathBuf::from("/p/src"), src(vec![entry("b.rs")]));
        rebuild(&mut b, &["/p/src"]);
        assert_eq!(b.selected.as_deref(), Some(Path::new("/p/src/b.rs")));
        // …or, the last one gone, to the one above.
        b.listings.insert(PathBuf::from("/p/src"), src(vec![]));
        rebuild(&mut b, &["/p/src"]);
        assert_eq!(b.selected.as_deref(), Some(Path::new("/p/src")));
        // An entry folded away hands it to its folder.
        b.listings.insert(PathBuf::from("/p/src"), src(vec![entry("c.rs")]));
        rebuild(&mut b, &["/p/src"]);
        b.selected = Some(PathBuf::from("/p/src/c.rs"));
        rebuild(&mut b, &[]);
        assert_eq!(b.selected.as_deref(), Some(Path::new("/p/src")));
    }

    #[test]
    fn only_repositories_of_the_folders_shown_stay() {
        let mut b = browser();
        let status = Arc::new(protocol::GitStatus::default());
        for repository in ["/p", "/p/src", "/elsewhere"] {
            b.changes.insert(PathBuf::from(repository), Arc::clone(&status));
        }
        // The root's repository stays; one in a folded folder below it,
        // which is not followed, and another tab's go.
        rebuild(&mut b, &[]);
        let mut kept: Vec<&Path> = b.changes.keys().map(PathBuf::as_path).collect();
        kept.sort();
        assert_eq!(kept, [Path::new("/p")]);
        // Unfolded, a repository below is followed, and stays.
        b.changes.insert(PathBuf::from("/p/src"), status);
        rebuild(&mut b, &["/p/src"]);
        assert!(b.changes.contains_key(Path::new("/p/src")));
    }

    #[test]
    fn roots_are_not_renamed_or_deleted() {
        let mut b = browser();
        rebuild(&mut b, &[]);
        b.selected = Some(PathBuf::from("/p"));
        assert_eq!(b.key(KeyCode::F(2)), Outcome::None);
        assert_eq!(b.key(KeyCode::Delete), Outcome::None);
        b.selected = Some(PathBuf::from("/p/a.txt"));
        assert_eq!(b.key(KeyCode::F(2)), Outcome::Rename(PathBuf::from("/p/a.txt")));
        assert_eq!(b.key(KeyCode::Delete), Outcome::Trash(PathBuf::from("/p/a.txt")));
        assert_eq!(b.place(Path::new("/p/src")), "p/src");
    }

    #[test]
    fn clicks_unfold_folders_and_double_clicks_open_files() {
        let mut b = browser();
        rebuild(&mut b, &[]);
        assert_eq!(b.click(1, false), Outcome::Expand(PathBuf::from("/p/src"), true));
        assert!(b.focused);
        assert_eq!(b.click(2, false), Outcome::None);
        assert_eq!(b.click(2, true), Outcome::Open(PathBuf::from("/p/a.txt")));
        assert_eq!(b.root_of(2), Some(Path::new("/p")));
    }

    #[test]
    fn only_changed_folders_are_watched_and_gone_selections_dropped() {
        let mut b = browser();
        assert_eq!(b.rebuild(&[PathBuf::from("/p")], |_, d| d), Some(vec![PathBuf::from("/p")]));
        assert_eq!(b.rebuild(&[PathBuf::from("/p")], |_, d| d), None);
        b.selected = Some(PathBuf::from("/p/gone"));
        rebuild(&mut b, &["/p/src"]);
        assert_eq!(b.selected, None);
        // Folded folders keep their listings; other tabs' folders do not.
        rebuild(&mut b, &[]);
        assert!(b.listings.contains_key(Path::new("/p/src")));
        b.rebuild(&[PathBuf::from("/q")], |_, d| d);
        assert!(b.listings.is_empty());
    }

    #[test]
    fn the_scrollbar_thumb_scrolls_the_tree() {
        let mut b = browser();
        rebuild(&mut b, &["/p/src"]);
        // Four rows, two shown, on a track of two rows.
        b.scroll.layout(2, Rect::new(0, 0, 1, 2), 4, None);
        let (list, total) = b.list();
        list.thumb_to(1, total);
        assert_eq!(list.offset, 2);
        list.thumb_to(-5, total);
        assert_eq!(list.offset, 0);
    }

    #[test]
    fn paths_are_typed_relative_and_quoted() {
        let cwd = Path::new("/p");
        assert_eq!(shell_path(Path::new("/p/src/main.rs"), Some(cwd)), "src/main.rs ");
        assert_eq!(shell_path(Path::new("/q/it's here"), Some(cwd)), r"'/q/it'\''s here' ");
        assert_eq!(shell_path(Path::new("/p"), Some(cwd)), "/p ");
    }
}
