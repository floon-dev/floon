//! The file browser: the folders of the active tab's terminals as a tree,
//! like in editors. A click unfolds a folder; a double click or Enter types
//! a file's path into the terminal. While it has the keyboard, the arrows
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

use screen::ScrollPosition;

use super::{
    ViewContext,
    file_icons::{self, Tint},
    fill_rounded, put,
};
use crate::{
    hit::{Hit, HitMap},
    widgets::scrollbar,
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
    /// First row shown.
    pub scroll: usize,
    /// Rows shown at once in the last frame, for paging.
    page: usize,
    /// Whether the selection moved and is to be scrolled into view.
    reveal: bool,
    /// Whether keys go to the browser instead of the terminal.
    pub focused: bool,
    /// Where the scrollbar was drawn in the last frame.
    pub track: Rect,
}

/// What a key or click asks for, beyond moving the selection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    None,
    /// Unfold (`true`) or fold a folder.
    Expand(PathBuf, bool),
    /// Type the path into the terminal.
    Insert(PathBuf),
    /// Give the keyboard back to the terminal.
    Leave,
}

impl FileBrowser {
    /// Rebuilds the tree; returns the folders to watch if they changed.
    pub fn rebuild(
        &mut self,
        roots: &[PathBuf],
        expanded: impl Fn(&Path, bool) -> bool,
    ) -> Option<Vec<PathBuf>> {
        // Repositories of other tabs are dropped.
        self.changes.retain(|work_tree, _| {
            roots.iter().any(|root| root.starts_with(work_tree) || work_tree.starts_with(root))
        });
        self.tree = Tree::build(roots, &self.listings, &self.changes, expanded);
        // The selection stays on its entry, or is gone with it.
        if let Some(selected) = &self.selected
            && self.tree.position(selected).is_none()
        {
            self.selected = None;
        }
        if self.tree.folders == self.watching {
            return None;
        }
        self.watching.clone_from(&self.tree.folders);
        // A folded folder keeps its listing, so that it unfolds at once;
        // the engine lists it again then. Folders of other tabs are dropped.
        self.listings.retain(|folder, _| roots.iter().any(|root| folder.starts_with(root)));
        Some(self.watching.clone())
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
            self.reveal = true;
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
            Outcome::Insert(row.path)
        } else {
            Outcome::None
        }
    }

    /// What a key does while the browser has the keyboard.
    pub fn key(&mut self, code: KeyCode) -> Outcome {
        let page = self.page.max(1).cast_signed();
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
                Some((_, row)) => return Outcome::Insert(row.path),
                None => self.step(1),
            },
            _ => {}
        }
        Outcome::None
    }

    /// How far the tree is scrolled, for its scrollbar.
    #[must_use]
    pub fn scroll_position(&self) -> ScrollPosition {
        let as_rows = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
        ScrollPosition {
            total: as_rows(self.tree.rows.len()),
            offset: as_rows(self.scroll),
            visible: as_rows(self.page),
        }
    }

    /// Scrolls so that the scrollbar's thumb starts `top` rows into its
    /// track.
    pub fn scroll_to_thumb(&mut self, top: i32) {
        let offset = scrollbar::offset_at(self.track.height, self.scroll_position(), top);
        self.scroll = usize::try_from(offset).unwrap_or(usize::MAX);
    }

    /// Scrolls by `delta` rows; the next frame keeps it in range.
    pub fn scroll_by(&mut self, delta: isize) {
        self.scroll = self.scroll.saturating_add_signed(delta);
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

/// Draws the tree in `area`, and its scrollbar in `track` while it does
/// not fit.
pub fn render(
    browser: &mut FileBrowser,
    area: Rect,
    track: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let height = usize::from(area.height);
    browser.page = height;
    if browser.tree.rows.is_empty() {
        put(buf, area.x + 1, area.y, "No folder to show", ctx.theme.muted, area.right());
        return;
    }
    let total = browser.tree.rows.len();
    if browser.reveal {
        browser.reveal = false;
        if let Some(index) = browser.selected_index() {
            if index < browser.scroll {
                browser.scroll = index;
            } else if index >= browser.scroll + height {
                browser.scroll = index + 1 - height;
            }
        }
    }
    browser.scroll = browser.scroll.min(total.saturating_sub(height));
    let selected = browser.selected_index();
    let outside = ctx.theme.bar_color();
    let rows = browser.tree.rows.iter().enumerate().skip(browser.scroll);
    for (y, (index, row)) in (area.y..area.bottom()).zip(rows) {
        let line = Rect::new(area.x, y, area.width, 1);
        let hit = Hit::FileRow(index);
        if row.is_entry() {
            if selected == Some(index) {
                let fill = if browser.focused { ctx.theme.active } else { ctx.theme.group };
                fill_rounded(buf, line, fill, outside);
            } else if ctx.hovered(hit) {
                fill_rounded(buf, line, ctx.theme.hover, outside);
            }
        }
        draw_row(row, line, buf, ctx);
        hits.add(line, hit);
    }
    browser.track = track;
    if let Some(thumb) = scrollbar::thumb(track.height, browser.scroll_position()) {
        let style = if ctx.hovered(Hit::FileScrollbar) {
            ctx.theme.border_active
        } else {
            ctx.theme.border
        };
        for y in track.y + thumb.start..track.y + thumb.start + thumb.len {
            buf[(track.x, y)].set_symbol("┃").set_style(style);
        }
        hits.add(track, Hit::FileScrollbar);
    }
}

fn draw_row(row: &TreeRow, line: Rect, buf: &mut Buffer, ctx: &ViewContext<'_>) {
    let depth = u16::try_from(row.depth).unwrap_or(u16::MAX);
    let right = line.right().saturating_sub(1);
    // A guide below each folder this row is in, under its arrow.
    for level in 0..depth {
        let x = line.x + 1 + level * INDENT;
        put(buf, x, line.y, "│", ctx.theme.border, right);
    }
    // The arrow of folders, then the icon, then the name; names line up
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
        let style = match tint {
            _ if row.ignored => ctx.theme.ignored,
            Tint::Plain => ctx.theme.secondary,
            Tint::Quiet => ctx.theme.muted,
            Tint::Color(color) => Style::new().fg(ctx.theme.project_color(color)),
        };
        put(buf, x + INDENT, line.y, glyph, style, right);
    }
    put(buf, name_x, line.y, &row.name, name_style, right);
}

/// How a name shows what git says about it, in the colors editors use:
/// blue for changed, green for added, red for untracked, red and bold for
/// conflicts.
fn status_style(status: FileStatus, ctx: &ViewContext<'_>) -> Style {
    let color = |color| Style::new().fg(ctx.theme.project_color(color));
    match status {
        FileStatus::Modified | FileStatus::Renamed | FileStatus::Deleted => {
            color(ProjectColor::Blue)
        }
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
    let text = shown.to_string_lossy();
    let plain = |c: char| c.is_alphanumeric() || "_-./+:,@%=".contains(c);
    if text.chars().all(plain) && !text.is_empty() {
        format!("{text} ")
    } else {
        format!("'{}' ", text.replace('\'', r"'\''"))
    }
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
        assert_eq!(b.key(KeyCode::Enter), Outcome::Insert(PathBuf::from("/p/src/main.rs")));
        // Left goes up to the folder, then folds it.
        b.key(KeyCode::Left);
        assert_eq!(b.selected.as_deref(), Some(Path::new("/p/src")));
        assert_eq!(b.key(KeyCode::Left), Outcome::Expand(PathBuf::from("/p/src"), false));
        b.key(KeyCode::End);
        assert_eq!(b.selected.as_deref(), Some(Path::new("/p/a.txt")));
        assert_eq!(b.key(KeyCode::Esc), Outcome::Leave);
    }

    #[test]
    fn clicks_unfold_folders_and_double_clicks_insert_files() {
        let mut b = browser();
        rebuild(&mut b, &[]);
        assert_eq!(b.click(1, false), Outcome::Expand(PathBuf::from("/p/src"), true));
        assert!(b.focused);
        assert_eq!(b.click(2, false), Outcome::None);
        assert_eq!(b.click(2, true), Outcome::Insert(PathBuf::from("/p/a.txt")));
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
        b.page = 2;
        b.track = Rect::new(0, 0, 1, 2);
        b.scroll_to_thumb(1);
        assert_eq!(b.scroll, 2);
        b.scroll_to_thumb(-5);
        assert_eq!(b.scroll, 0);
    }

    #[test]
    fn paths_are_typed_relative_and_quoted() {
        let cwd = Path::new("/p");
        assert_eq!(shell_path(Path::new("/p/src/main.rs"), Some(cwd)), "src/main.rs ");
        assert_eq!(shell_path(Path::new("/q/it's here"), Some(cwd)), r"'/q/it'\''s here' ");
        assert_eq!(shell_path(Path::new("/p"), Some(cwd)), "/p ");
    }
}
