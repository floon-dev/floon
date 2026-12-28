//! Searching the file browser: a field above the tree, and while it holds
//! a query, the best matches in place of the tree, like editors' "go to
//! file". Typing while the tree has the keys starts it, as speed search
//! does in editors; the engine finds the matches.

use std::{path::PathBuf, sync::Arc};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use protocol::{Command, FileMatch, Found, RequestId};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Color, Modifier, Style},
};

use super::{ViewContext, file_icons, fill_rounded, lift_text, put, text_width};
use crate::{
    hit::{Hit, HitMap},
    widgets::{ListScroll, TextInput},
};

#[derive(Debug, Default)]
pub struct FileSearch {
    input: TextInput,
    /// Whether keys go to the field.
    pub active: bool,
    /// The latest answer, and the query it answers.
    found: Arc<Found>,
    answered: String,
    /// The match Enter opens.
    pub selected: usize,
    /// How the matches are scrolled.
    pub list: ListScroll,
    /// The last query sent, and where.
    sent: Option<(Vec<PathBuf>, String)>,
    /// The request that went out as.
    request: Option<RequestId>,
    /// Where the field's cursor was drawn while it has the keys.
    pub cursor: Option<Position>,
}

/// What a key did to the search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchKey {
    /// The query changed.
    Edited,
    /// Taken, nothing else to do: the selection or the cursor moved.
    Taken,
    /// Open the selected match.
    Open,
    /// Close the search.
    Close,
    /// Not for the search: the tree's.
    Unhandled,
}

impl FileSearch {
    /// The query, without spaces around it.
    #[must_use]
    pub fn query(&self) -> &str {
        self.input.value().trim()
    }

    /// Whether matches show in place of the tree.
    #[must_use]
    pub fn showing(&self) -> bool {
        !self.query().is_empty()
    }

    #[must_use]
    pub fn matches(&self) -> &[FileMatch] {
        if self.showing() { &self.found.matches } else { &[] }
    }

    /// The match selected; none while the matches shown are still those
    /// of an earlier query, so that Enter never opens one of them.
    #[must_use]
    pub fn current(&self) -> Option<&FileMatch> {
        if self.answered != self.query() {
            return None;
        }
        self.matches().get(self.selected)
    }

    /// Ends the search, back to the tree.
    pub fn close(&mut self) {
        *self = Self::default();
    }

    /// The command that asks for the matches of the query in `roots`,
    /// unless it was asked for already.
    pub fn request(&mut self, roots: &[PathBuf]) -> Option<Command> {
        if !self.showing() {
            self.sent = None;
            return None;
        }
        let ask = (roots.to_vec(), self.query().to_owned());
        if self.sent.as_ref() == Some(&ask) {
            return None;
        }
        self.sent = Some(ask.clone());
        Some(Command::FindFiles { roots: ask.0, query: ask.1 })
    }

    /// The command of [`request`](Self::request) went out as `request`.
    pub fn asked_as(&mut self, request: RequestId) {
        self.request = Some(request);
    }

    /// Takes the answer to `request`, if it is the last one made.
    pub fn answered_by(&mut self, request: RequestId, found: Arc<Found>) -> bool {
        if self.request != Some(request) {
            return false;
        }
        let Some((roots, query)) = self.sent.clone() else { return false };
        self.answer(&roots, &query, found)
    }

    /// Makes the next [`request`](Self::request) ask again, e.g. after
    /// files changed.
    pub fn resend(&mut self) {
        self.sent = None;
    }

    /// Takes the engine's answer if it is for the current query; a new
    /// query starts at its best match.
    pub fn answer(&mut self, roots: &[PathBuf], query: &str, found: Arc<Found>) -> bool {
        if self.sent.as_ref().is_none_or(|(sent, asked)| sent != roots || asked != query) {
            return false;
        }
        if self.answered != query {
            query.clone_into(&mut self.answered);
            self.selected = 0;
            self.list.reset();
        }
        self.found = found;
        self.selected = self.selected.min(self.found.matches.len().saturating_sub(1));
        true
    }

    /// Selects the match at `index`.
    pub fn select(&mut self, index: usize) {
        if index < self.matches().len() {
            self.selected = index;
            self.list.reveal();
        }
    }

    fn step(&mut self, delta: isize) {
        let last = self.matches().len().saturating_sub(1);
        self.select(self.selected.saturating_add_signed(delta).min(last));
    }

    /// What a key does to the search. While no query is typed, moving
    /// keys stay the tree's; a typed letter starts a search.
    pub fn key(&mut self, key: KeyEvent) -> SearchKey {
        let typed = matches!(key.code, KeyCode::Char(_))
            && !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        if !self.active && !typed {
            return SearchKey::Unhandled;
        }
        let page = self.list.page().cast_signed();
        if self.showing() {
            match key.code {
                KeyCode::Up => self.step(-1),
                KeyCode::Down => self.step(1),
                KeyCode::PageUp => self.step(-page),
                KeyCode::PageDown => self.step(page),
                KeyCode::Enter => return SearchKey::Open,
                KeyCode::Esc => return SearchKey::Close,
                _ => return self.edit(key),
            }
            return SearchKey::Taken;
        }
        match key.code {
            KeyCode::Esc => SearchKey::Close,
            KeyCode::Char(_) | KeyCode::Backspace => self.edit(key),
            _ => SearchKey::Unhandled,
        }
    }

    fn edit(&mut self, key: KeyEvent) -> SearchKey {
        let before = self.input.value().to_owned();
        if !self.input.handle_key(key) {
            return SearchKey::Unhandled;
        }
        self.active = true;
        if self.input.value() == before { SearchKey::Taken } else { SearchKey::Edited }
    }

    /// Pastes text into the field.
    pub fn paste(&mut self, text: &str) {
        self.active = true;
        self.input.insert(text);
    }
}

/// The field: the search icon, then the query, or what it is for.
pub fn render_field(
    search: &mut FileSearch,
    row: Rect,
    focused: bool,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let typing = focused && search.active;
    let count = search.showing().then(|| count_label(search)).flatten();
    let field = SearchField {
        input: &search.input,
        hint: if typing { "Type to find files" } else { "Search files" },
        count: count.as_deref(),
        typing,
        hit: Hit::FileSearch,
        idle: None,
        outside: ctx.theme.bar_color(),
    };
    search.cursor = field.render(row, buf, ctx, hits);
}

/// A field that searches a tool's tree, on the tree's first row: lit
/// while it has the keys or holds a query.
pub struct SearchField<'a> {
    pub input: &'a TextInput,
    /// What it is for, while empty.
    pub hint: &'a str,
    /// How many match, on the right.
    pub count: Option<&'a str>,
    /// Whether it has the keys.
    pub typing: bool,
    pub hit: Hit,
    /// How it looks while empty; none for the ground it is on.
    pub idle: Option<Style>,
    /// The color of the ground.
    pub outside: Color,
}

impl SearchField<'_> {
    /// Draws it on `row`; returns where its cursor is while it has the
    /// keys.
    pub fn render(
        &self,
        row: Rect,
        buf: &mut Buffer,
        ctx: &ViewContext<'_>,
        hits: &mut HitMap,
    ) -> Option<Position> {
        if self.typing || !self.input.value().trim().is_empty() {
            fill_rounded(buf, row, ctx.theme.active, self.outside);
        } else if ctx.hovered(self.hit) {
            fill_rounded(buf, row, ctx.theme.hover, self.outside);
        } else if let Some(style) = self.idle {
            fill_rounded(buf, row, style, self.outside);
        }
        hits.add(row, self.hit);
        let right = row.right().saturating_sub(1);
        put(buf, row.x + 1, row.y, ctx.theme.icons.search, ctx.theme.muted, right);
        let text = Rect { x: row.x + 3, width: row.width.saturating_sub(4), ..row };
        let count_width = self.count.map_or(0, |count| text_width(count) + 1);
        if let Some(count) = self.count {
            let x = text.right().saturating_sub(text_width(count));
            put(buf, x, row.y, count, ctx.theme.muted, right);
        }
        let field = Rect { width: text.width.saturating_sub(count_width), ..text };
        if self.input.value().is_empty() {
            put(buf, field.x, field.y, self.hint, ctx.theme.muted, field.right());
            return self.typing.then(|| Position::new(field.x, field.y));
        }
        let cursor = self.input.render(field, buf, Style::new());
        self.typing.then_some(cursor)
    }
}

/// "12", "200 of 4,180", or "…" while the first answer is awaited.
fn count_label(search: &FileSearch) -> Option<String> {
    if search.answered != search.query() && search.found.matches.is_empty() {
        return Some("…".into());
    }
    let found = &search.found;
    if found.total == 0 {
        return None;
    }
    let total = thousands(found.total);
    let more = if found.indexing || found.truncated { "+" } else { "" };
    Some(if found.matches.len() < found.total {
        format!("{} of {total}{more}", found.matches.len())
    } else {
        format!("{total}{more}")
    })
}

fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// The matches, best first: icon and name, then the folder it is in,
/// with the letters that matched lit.
pub fn render_matches(
    search: &mut FileSearch,
    area: Rect,
    track: Rect,
    focused: bool,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let total = search.matches().len();
    let first = search.list.layout(area.height, track, total, Some(search.selected));
    if total == 0 {
        let message = if search.answered != search.query() {
            "Searching…"
        } else if search.found.indexing {
            "No files match yet, still reading folders…"
        } else {
            "No files match"
        };
        put(buf, area.x + 1, area.y, message, ctx.theme.muted, area.right());
        return;
    }
    let outside = ctx.theme.bar_color();
    let rows = search.matches().iter().enumerate().skip(first);
    for (y, (index, found)) in (area.y..area.bottom()).zip(rows) {
        let line = Rect::new(area.x, y, area.width, 1);
        let hit = Hit::FileMatch(index);
        if index == search.selected {
            let fill = if focused { ctx.theme.highlight } else { ctx.theme.highlight_dim };
            fill_rounded(buf, line, fill, outside);
        } else if ctx.hovered(hit) {
            fill_rounded(buf, line, ctx.theme.hover, outside);
        }
        draw_match(found, line, buf, ctx);
        if focused && index == search.selected {
            lift_text(buf, line, ctx.theme.highlight);
        }
        hits.add(line, hit);
    }
}

fn draw_match(found: &FileMatch, line: Rect, buf: &mut Buffer, ctx: &ViewContext<'_>) {
    let right = line.right().saturating_sub(1);
    let relative = found.relative();
    let name_start = relative.rfind('/').map_or(0, |slash| relative[..=slash].chars().count());
    let name: String = relative.chars().skip(name_start).collect();
    let mut x = line.x + 1;
    if ctx.theme.icons.file_kinds {
        let (glyph, tint) = file_icons::icon(&name, found.kind, false);
        let style = tint.style(&ctx.theme);
        put(buf, x, line.y, glyph, style, right);
        x += 2;
    }
    let lit = Style::new().fg(ctx.theme.accent).add_modifier(Modifier::BOLD);
    let positions = &found.positions;
    x = put_lit(buf, x, line.y, &name, name_start, positions, (Style::new(), lit), right);
    if name_start > 0 {
        let folder: String = relative.chars().take(name_start - 1).collect();
        let lit = Style::new().fg(ctx.theme.accent);
        put_lit(buf, x + 2, line.y, &folder, 0, positions, (ctx.theme.muted, lit), right);
    }
}

/// Draws `text`, whose first char is char `offset` of what was matched,
/// with the chars at `positions` in the second style; returns where it
/// ends.
#[allow(clippy::too_many_arguments)]
pub(super) fn put_lit(
    buf: &mut Buffer,
    x: u16,
    y: u16,
    text: &str,
    offset: usize,
    positions: &[u32],
    (plain, lit): (Style, Style),
    max_x: u16,
) -> u16 {
    let mut x = x;
    for (index, char) in text.chars().enumerate() {
        let at = u32::try_from(offset + index).unwrap_or(u32::MAX);
        let style = if positions.binary_search(&at).is_ok() { lit } else { plain };
        let drawn = put(buf, x, y, char.encode_utf8(&mut [0; 4]), style, max_x);
        if drawn.width == 0 {
            break;
        }
        x = drawn.right();
    }
    x
}

#[cfg(test)]
mod tests {
    use protocol::EntryKind;

    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn found(names: &[&str]) -> Arc<Found> {
        let matches = names
            .iter()
            .map(|name| FileMatch {
                path: PathBuf::from("/p").join(name),
                root: PathBuf::from("/p"),
                kind: EntryKind::File,
                positions: vec![],
            })
            .collect();
        Arc::new(Found { matches, total: names.len(), ..Found::default() })
    }

    #[test]
    fn typing_searches_and_only_the_latest_answer_counts() {
        let roots = [PathBuf::from("/p")];
        let mut search = FileSearch::default();
        // Moving keys stay the tree's until something is typed.
        assert_eq!(search.key(key(KeyCode::Down)), SearchKey::Unhandled);
        assert_eq!(search.key(key(KeyCode::Char('m'))), SearchKey::Edited);
        assert!(search.active);
        assert_eq!(
            search.request(&roots),
            Some(Command::FindFiles { roots: roots.to_vec(), query: "m".into() })
        );
        assert_eq!(search.request(&roots), None);
        search.key(key(KeyCode::Char('a')));
        search.request(&roots);
        // An answer to an older query is ignored.
        assert!(!search.answer(&roots, "m", found(&["m.rs"])));
        assert!(search.answer(&roots, "ma", found(&["main.rs", "map.rs"])));
        assert_eq!(search.key(key(KeyCode::Down)), SearchKey::Taken);
        assert_eq!(search.current().map(FileMatch::relative).as_deref(), Some("map.rs"));
        assert_eq!(search.key(key(KeyCode::Enter)), SearchKey::Open);
        assert_eq!(search.key(key(KeyCode::Esc)), SearchKey::Close);
    }

    #[test]
    fn counts_read_well() {
        assert_eq!(thousands(1_234_567), "1,234,567");
        assert_eq!(thousands(999), "999");
    }
}
