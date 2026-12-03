//! The diff viewer: the changes of a set of files, one at a time, over the
//! whole screen. The files are listed on the left; the selected one's
//! lines show on the right (see `diff_lines`), where keys jump from change
//! to change and on to the next file.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use protocol::{ChangeGroup, DiffSource, FileDiff, FileStatus, GitRequest, change_place};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Modifier, Style},
};

use super::{
    ViewContext,
    diff_lines::{DiffLines, Jump},
    files::status_style,
    fill_rounded, floating_card,
    lines::rule,
    list_scrollbar, panel_title, put, text_width, truncate,
};
use crate::{
    hit::{DiffPane, Hit, HitMap},
    widgets::ListScroll,
};

/// A diff received, or why there is none.
type Received = Result<Arc<FileDiff>, String>;

#[derive(Debug)]
pub struct DiffViewer {
    title: String,
    /// The files, and how each changed.
    entries: Vec<(DiffSource, FileStatus)>,
    selected: usize,
    diffs: HashMap<DiffSource, Received>,
    /// Diffs asked for and not received yet.
    asked: HashSet<DiffSource>,
    /// Diffs of files that changed since they were asked for: shown until
    /// they come again, so that the view stays where it is.
    outdated: HashSet<DiffSource>,
    /// The selected file's lines.
    lines: DiffLines,
    files: ListScroll,
    /// Column of the line between the files and the diff in the last
    /// frame; 0 without the files.
    split: u16,
}

/// Columns a key scrolls the lines sideways.
const SIDEWAYS: isize = 8;

/// Where `at` lies along a scrollbar of `pane`: its row, or its column for
/// the one that runs across.
fn along(pane: DiffPane, at: Position) -> u16 {
    if pane == DiffPane::Columns { at.x } else { at.y }
}

/// A row of the list of files: a group's heading, while the files fall in
/// several groups, or the file at an index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileRow {
    /// Space between groups.
    Gap,
    Group(ChangeGroup, usize),
    File(usize),
}

/// What a key or click in the viewer asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffOutcome {
    None,
    Close,
    /// Opens a file in the editor.
    Open(PathBuf),
}

impl DiffViewer {
    /// The viewer of `entries`, at the one at `start`, which the list of
    /// files scrolls to.
    #[must_use]
    pub fn new(title: String, entries: Vec<(DiffSource, FileStatus)>, start: usize) -> Self {
        let mut files = ListScroll::default();
        files.reveal();
        let mut lines = DiffLines::default();
        lines.arrive(false);
        Self {
            title,
            selected: start.min(entries.len().saturating_sub(1)),
            entries,
            diffs: HashMap::new(),
            asked: HashSet::new(),
            outdated: HashSet::new(),
            lines,
            files,
            split: 0,
        }
    }

    fn source(&self) -> Option<&DiffSource> {
        self.entries.get(self.selected).map(|(source, _)| source)
    }

    /// The request for the selected file's diff, if it is not there yet
    /// or changed since; one at a time for each file.
    pub fn request(&mut self) -> Option<GitRequest> {
        let source = self.source()?.clone();
        let current = self.diffs.contains_key(&source) && !self.outdated.contains(&source);
        if current || !self.asked.insert(source.clone()) {
            return None;
        }
        self.outdated.remove(&source);
        Some(GitRequest::Diff { source })
    }

    /// Takes a diff received.
    pub fn answer(&mut self, source: DiffSource, diff: Result<FileDiff, String>) {
        if self.asked.remove(&source) {
            self.diffs.insert(source, diff.map(Arc::new));
        }
    }

    /// Marks the diffs of files on disk in `repository` outdated, as they
    /// changed, those on their way too: each is asked for again when
    /// shown, and kept on screen meanwhile.
    pub fn invalidate(&mut self, repository: &Path) {
        let stale = |source: &DiffSource| {
            matches!(source, DiffSource::WorkTree { .. }) && source.repository() == repository
        };
        let sources = self.diffs.keys().chain(&self.asked).filter(|source| stale(source));
        let sources: Vec<DiffSource> = sources.cloned().collect();
        self.outdated.extend(sources);
    }

    /// Shows the file at `index`, at its first change.
    fn select(&mut self, index: usize) {
        self.select_at(index, false);
    }

    /// Shows the file at `index`, at its first change or its `last`.
    fn select_at(&mut self, index: usize, last: bool) {
        if index < self.entries.len() && index != self.selected {
            self.selected = index;
            self.lines.arrive(last);
        }
        self.files.reveal();
    }

    /// Jumps to the next change, or the first of the next file.
    fn next_change(&mut self) {
        if self.lines.next_change() == Jump::Beyond && self.selected + 1 < self.entries.len() {
            self.select_at(self.selected + 1, false);
        }
    }

    /// Jumps to the previous change, or the last of the file before.
    fn previous_change(&mut self) {
        if self.lines.previous_change() == Jump::Beyond && self.selected > 0 {
            self.select_at(self.selected - 1, true);
        }
    }

    /// The selected file on disk, to open; not for files of a commit, or
    /// deleted ones.
    fn openable(&self) -> Option<PathBuf> {
        match self.entries.get(self.selected)? {
            (DiffSource::WorkTree { path, .. }, status) if *status != FileStatus::Deleted => {
                Some(path.clone())
            }
            _ => None,
        }
    }

    /// The rows of the list of files, headed by their groups when there
    /// are several, e.g. changes and unversioned files.
    fn rows(&self) -> Vec<FileRow> {
        let group = |index: usize| ChangeGroup::of(self.entries[index].1);
        let several = (1..self.entries.len()).any(|index| group(index) != group(0));
        let mut rows = Vec::with_capacity(self.entries.len() + 3);
        for index in 0..self.entries.len() {
            if several && (index == 0 || group(index) != group(index - 1)) {
                let files = (index..self.entries.len())
                    .take_while(|other| group(*other) == group(index))
                    .count();
                if index > 0 {
                    rows.push(FileRow::Gap);
                }
                rows.push(FileRow::Group(group(index), files));
            }
            rows.push(FileRow::File(index));
        }
        rows
    }

    pub fn scroll_by(&mut self, delta: isize) {
        self.lines.scroll.by(delta);
        self.lines.scrolled();
    }

    /// Scrolls the lines' text sideways by `delta` columns.
    pub fn scroll_sideways(&mut self, delta: isize) {
        self.lines.columns.by(delta);
    }

    /// The mouse wheel at `column`: scrolls the side under the pointer.
    pub fn wheel(&mut self, column: u16, delta: isize) {
        if column < self.split {
            self.files.by(delta);
        } else {
            self.scroll_by(delta);
        }
    }

    fn pane(&mut self, pane: DiffPane) -> (&mut ListScroll, usize) {
        match pane {
            DiffPane::Files => {
                let total = self.rows().len();
                (&mut self.files, total)
            }
            DiffPane::Lines => {
                self.lines.scrolled();
                let total = self.lines.total();
                (&mut self.lines.scroll, total)
            }
            DiffPane::Columns => {
                let widest = self.lines.widest();
                (&mut self.lines.columns, widest)
            }
        }
    }

    /// A press on a scrollbar at `at`; returns where its thumb is held,
    /// for dragging.
    pub fn grab(&mut self, pane: DiffPane, at: Position) -> Option<u16> {
        let along = along(pane, at);
        let (list, total) = self.pane(pane);
        list.grab(along, total)
    }

    pub fn drag(&mut self, pane: DiffPane, at: Position, grab: u16) {
        let along = along(pane, at);
        let (list, total) = self.pane(pane);
        list.drag(along, grab, total);
    }

    pub fn key(&mut self, key: KeyEvent) -> DiffOutcome {
        let page = self.lines.scroll.page().cast_signed();
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            KeyCode::F(7) if shift => self.previous_change(),
            KeyCode::F(7) => self.next_change(),
            KeyCode::Up if alt => self.previous_change(),
            KeyCode::Down if alt => self.next_change(),
            KeyCode::Char('a' | 'A') => self.lines.toggle_whole(),
            KeyCode::Esc | KeyCode::Char('q') => return DiffOutcome::Close,
            KeyCode::F(4) | KeyCode::Enter => {
                return self.openable().map_or(DiffOutcome::None, DiffOutcome::Open);
            }
            KeyCode::Up | KeyCode::Char('k') => self.scroll_by(-1),
            KeyCode::Down | KeyCode::Char('j') => self.scroll_by(1),
            KeyCode::PageUp => self.scroll_by(-page),
            KeyCode::PageDown | KeyCode::Char(' ') => self.scroll_by(page),
            KeyCode::Left | KeyCode::Right if shift => {
                let step = if key.code == KeyCode::Left { -SIDEWAYS } else { SIDEWAYS };
                self.scroll_sideways(step);
            }
            KeyCode::Char('h') => self.scroll_sideways(-SIDEWAYS),
            KeyCode::Char('l') => self.scroll_sideways(SIDEWAYS),
            KeyCode::Home | KeyCode::Char('g') => {
                self.lines.scroll.reset();
                self.lines.columns.reset();
                self.lines.scrolled();
            }
            KeyCode::End | KeyCode::Char('G') => self.scroll_by(isize::MAX / 2),
            KeyCode::Left | KeyCode::Char('p') | KeyCode::BackTab => {
                self.select(self.selected.saturating_sub(1));
            }
            KeyCode::Right | KeyCode::Char('n') | KeyCode::Tab => self.select(self.selected + 1),
            _ => {}
        }
        DiffOutcome::None
    }

    /// A click; `double` when it repeats the last one, which opens a file.
    pub fn click(&mut self, hit: Hit, double: bool) -> DiffOutcome {
        match hit {
            Hit::DiffFile(index) => {
                self.select(index);
                if double {
                    return self.openable().map_or(DiffOutcome::None, DiffOutcome::Open);
                }
            }
            Hit::DiffClose => return DiffOutcome::Close,
            Hit::DiffFold(first, how) => self.lines.unfold(first, how),
            _ => {}
        }
        DiffOutcome::None
    }

    /// The viewer covers the whole screen.
    #[must_use]
    pub fn area(screen: Rect) -> Rect {
        screen
    }
}

/// The frame, laid out like the main area's split panes:
///
/// ```text
/// ╭ CHANGES  repo ─────┬──────────────────────── × ╮
/// │ Files           12 │ src/main.rs  +3 −1        │
/// ├────────────────────┼───────────────────────────┤
/// │ main.rs  src       ┃  1  1   fn main() {       ┃
/// ├────────────────────┴───────────────────────────┤
/// │ ↑↓ scroll  ←→ file  F4 open  Esc close   1 of 12│
/// ╰────────────────────────────────────────────────╯
/// ```
pub fn render(
    viewer: &mut DiffViewer,
    screen: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let area = DiffViewer::area(screen);
    floating_card(buf, area, ("", area.x, Style::new()), ctx.theme.border, ctx.theme.surface);
    hits.add(area, Hit::Overlay);
    let (left, right) = (area.x, area.right().saturating_sub(1));
    let (top, bottom) = (area.y, area.bottom().saturating_sub(1));

    // The title, like a side panel's, and what is shown.
    let title_end = right.saturating_sub(5);
    let drawn = put(buf, left + 2, top, " CHANGES ", panel_title(ctx), title_end);
    put(buf, drawn.right(), top, &format!(" {} ", viewer.title), ctx.theme.secondary, title_end);
    let close = Rect::new(right.saturating_sub(4), top, 3, 1);
    // Its own colour: on the frame's line it would take the frame's grey.
    let close_style = if ctx.hovered(Hit::DiffClose) {
        Style::new().fg(ctx.theme.danger)
    } else {
        ctx.theme.secondary
    };
    put(buf, close.x + 1, top, ctx.theme.icons.close, close_style, close.right());
    hits.add(close, Hit::DiffClose);
    if area.height < 8 || area.width < 30 {
        return;
    }

    // Headers, a line, the content, a line, the footer.
    let header = top + 1;
    let footer = bottom - 1;
    let content = Rect::new(left + 1, header + 2, right - left - 1, footer - 1 - (header + 2));
    rule(buf, Position::new(left, header + 1), Position::new(right, header + 1), ctx.theme.border);
    rule(buf, Position::new(left, footer - 1), Position::new(right, footer - 1), ctx.theme.border);

    viewer.split = 0;
    let mut diff = content;
    if viewer.entries.len() > 1 && area.width >= 70 {
        let width = (area.width / 4).clamp(26, 56);
        let split = left + width;
        rule(buf, Position::new(split, top), Position::new(split, footer - 1), ctx.theme.border);
        viewer.split = split;
        let files = Rect { width: split - content.x, ..content };
        let heading = Rect { y: header, height: 1, ..files };
        render_files_header(viewer, heading, buf, ctx);
        render_files(viewer, files, buf, ctx, hits);
        diff = Rect { x: split + 1, width: right - split - 1, ..content };
    }
    render_diff(viewer, Rect { y: header, height: 1, ..diff }, diff, buf, ctx, hits);
    render_footer(viewer, Rect::new(left + 2, footer, right - left - 3, 1), buf, ctx);
}

fn render_files_header(viewer: &DiffViewer, area: Rect, buf: &mut Buffer, ctx: &ViewContext<'_>) {
    let right = area.right().saturating_sub(1);
    put(buf, area.x + 1, area.y, "Files", ctx.theme.heading, right);
    let count = viewer.entries.len().to_string();
    put(buf, right.saturating_sub(text_width(&count)), area.y, &count, ctx.theme.muted, right);
}

fn render_files(
    viewer: &mut DiffViewer,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    // The scrollbar runs on the line to the right of the list.
    let track = Rect { x: area.right(), width: 1, ..area };
    let rows = viewer.rows();
    let selected = rows.iter().position(|row| *row == FileRow::File(viewer.selected));
    let first = viewer.files.layout(area.height, track, rows.len(), selected);
    let outside = ctx.theme.surface_color();
    for (y, row) in (area.y..area.bottom()).zip(rows.iter().skip(first)) {
        let line = Rect::new(area.x, y, area.width, 1);
        let right = line.right().saturating_sub(1);
        let index = match *row {
            FileRow::Group(group, files) => {
                let name = put(buf, line.x + 1, y, group.name(), ctx.theme.heading, right);
                let files = files.to_string();
                put(buf, name.right() + 1, y, &files, ctx.theme.muted, right);
                continue;
            }
            FileRow::Gap => continue,
            FileRow::File(index) => index,
        };
        let (source, status) = &viewer.entries[index];
        let hit = Hit::DiffFile(index);
        let selected = index == viewer.selected;
        if selected {
            fill_rounded(buf, line, ctx.theme.highlight, outside);
        } else if ctx.hovered(hit) {
            fill_rounded(buf, line, ctx.theme.hover, outside);
        }
        hits.add(line, hit);
        let path = source.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let style = match (selected, status) {
            (true, _) => Style::new().add_modifier(Modifier::BOLD),
            (false, status) => status_style(*status, ctx),
        };
        // Long names and places end in an ellipsis rather than cut off.
        let x = line.x + 1;
        let name = truncate(&name, usize::from(right.saturating_sub(x)));
        let drawn = put(buf, x, y, &name, style, right);
        let x = drawn.right() + 1;
        if x + 3 < right {
            let place = change_place(source.repository(), path);
            let place = truncate(&place, usize::from(right - x));
            let place_style = if selected { Style::new() } else { ctx.theme.muted };
            put(buf, x, y, &place, place_style, right);
        }
    }
    let total = rows.len();
    list_scrollbar(&viewer.files, total, Hit::DiffScrollbar(DiffPane::Files), buf, ctx, hits);
}

/// The selected file's name and counts in `heading`, its lines in `area`.
fn render_diff(
    viewer: &mut DiffViewer,
    heading: Rect,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let Some((source, status)) = viewer.entries.get(viewer.selected).cloned() else { return };
    let right = heading.right().saturating_sub(1);
    let relative = source.path().strip_prefix(source.repository()).unwrap_or(source.path());
    let name = relative.file_name().unwrap_or_default().to_string_lossy();
    let mut x = heading.x + 1;
    if let Some(folder) = relative.parent().filter(|folder| !folder.as_os_str().is_empty()) {
        let folder = format!("{}/", folder.display());
        x = put(buf, x, heading.y, &folder, ctx.theme.muted, right).right();
    }
    let name_style = status_style(status, ctx).add_modifier(Modifier::BOLD);
    x = put(buf, x, heading.y, &name, name_style, right).right();

    // The lines scroll with a scrollbar on the frame's right line.
    let track = Rect { x: area.right(), width: 1, ..area };
    let message = |text: &str, style: Style, buf: &mut Buffer| {
        put(buf, area.x + 1, area.y, text, style, area.right().saturating_sub(1));
    };
    let diff = match viewer.diffs.get(&source) {
        None => {
            viewer.lines.scroll.layout(area.height, track, 0, None);
            message("Loading…", ctx.theme.muted, buf);
            return;
        }
        Some(Err(err)) => {
            viewer.lines.scroll.layout(area.height, track, 0, None);
            message(err, Style::new().fg(ctx.theme.danger), buf);
            return;
        }
        Some(Ok(diff)) => Arc::clone(diff),
    };
    if let Some(old) = &diff.old_path {
        let text = format!("← {}", old.display());
        x = put(buf, x + 2, heading.y, &text, ctx.theme.muted, right).right();
    }
    let (added, removed) = diff.counts();
    let added_text = format!("+{added}");
    let drawn = put(buf, x + 2, heading.y, &added_text, Style::new().fg(ctx.theme.busy), right);
    let removed_text = format!("−{removed}");
    put(buf, drawn.right() + 1, heading.y, &removed_text, Style::new().fg(ctx.theme.danger), right);
    let label = status_label(status);
    put(buf, right.saturating_sub(text_width(label)), heading.y, label, ctx.theme.muted, right);

    if diff.binary {
        viewer.lines.scroll.layout(area.height, track, 0, None);
        message("A binary file: no lines to show", ctx.theme.muted, buf);
        return;
    }
    if diff.hunks.iter().all(|hunk| hunk.lines.is_empty()) {
        viewer.lines.scroll.layout(area.height, track, 0, None);
        let text = match status {
            FileStatus::Added | FileStatus::Untracked => "An empty file",
            _ => "No changes in its lines",
        };
        message(text, ctx.theme.muted, buf);
        return;
    }
    viewer.lines.render(&diff, area, buf, ctx, hits);
}

fn status_label(status: FileStatus) -> &'static str {
    match status {
        FileStatus::Added => "Added",
        FileStatus::Deleted => "Deleted",
        FileStatus::Renamed => "Renamed",
        FileStatus::Untracked => "Unversioned",
        FileStatus::Conflicted => "Conflict",
        FileStatus::Modified => "Modified",
    }
}

/// The keys, each brighter than what it does, and which file of how many.
fn render_footer(viewer: &DiffViewer, area: Rect, buf: &mut Buffer, ctx: &ViewContext<'_>) {
    let file = format!("File {} of {}", viewer.selected + 1, viewer.entries.len());
    let position = match viewer.lines.position() {
        Some((change, changes)) => format!("Change {change} of {changes} · {file}"),
        None => file,
    };
    let position_x = area.right().saturating_sub(text_width(&position));
    put(buf, position_x, area.y, &position, ctx.theme.muted, area.right());
    let mut keys = vec![("↑↓", "scroll"), ("F7 ⇧F7", "change")];
    if viewer.entries.len() > 1 {
        keys.push(("←→", "file"));
    }
    keys.push(("A", if viewer.lines.is_whole() { "fold" } else { "all lines" }));
    if viewer.lines.columns.position(viewer.lines.widest()).scrollable() {
        keys.push(("⇧←→", "sideways"));
    }
    if viewer.openable().is_some() {
        keys.push(("F4", "open"));
    }
    keys.push(("Esc", "close"));
    let end = position_x.saturating_sub(2);
    let mut x = area.x;
    for (key, label) in keys {
        let width = text_width(key) + 1 + text_width(label);
        if x + width > end {
            break;
        }
        x = put(buf, x, area.y, key, Style::new().add_modifier(Modifier::BOLD), end).right() + 1;
        x = put(buf, x, area.y, label, ctx.theme.muted, end).right() + 3;
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn source(path: &str) -> DiffSource {
        DiffSource::WorkTree { repository: "/r".into(), path: PathBuf::from(path) }
    }

    #[test]
    fn diffs_are_asked_for_once_and_again_after_changes() {
        let entries =
            vec![(source("/r/a"), FileStatus::Modified), (source("/r/b"), FileStatus::Added)];
        let mut viewer = DiffViewer::new("Changes".into(), entries, 1);
        let request = viewer.request();
        assert_eq!(request, Some(GitRequest::Diff { source: source("/r/b") }));
        assert_eq!(viewer.request(), None);
        viewer.answer(source("/r/b"), Ok(FileDiff::default()));
        assert_eq!(viewer.request(), None);
        viewer.invalidate(Path::new("/r"));
        assert!(viewer.request().is_some());
        // Left goes to the previous file.
        viewer.key(KeyEvent::from(KeyCode::Left));
        assert_eq!(viewer.request(), Some(GitRequest::Diff { source: source("/r/a") }));
        // Files on disk open; deleted ones do not.
        assert_eq!(viewer.key(KeyEvent::from(KeyCode::F(4))), DiffOutcome::Open("/r/a".into()));
        assert_eq!(viewer.key(KeyEvent::from(KeyCode::Esc)), DiffOutcome::Close);
    }

    #[test]
    fn a_diff_on_its_way_while_its_file_changed_is_asked_for_again() {
        let mut viewer =
            DiffViewer::new("Changes".into(), vec![(source("/r/a"), FileStatus::Modified)], 0);
        assert!(viewer.request().is_some());
        viewer.invalidate(Path::new("/r"));
        // One at a time: the first comes back, then it is asked again.
        assert_eq!(viewer.request(), None);
        viewer.answer(source("/r/a"), Ok(FileDiff::default()));
        assert!(viewer.diffs.contains_key(&source("/r/a")));
        assert!(viewer.request().is_some());
        viewer.answer(source("/r/a"), Ok(FileDiff::default()));
        assert_eq!(viewer.request(), None);
    }
}
