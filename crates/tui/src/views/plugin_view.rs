//! What a plugin shows, in the tools panel or in a tab of its own: the
//! blocks it is made of, laid out below each other for the width there is.
//!
//! ```text
//! OPEN
//! ✓ Faster start                      #12
//! ✗ Fix the login                     #14
//!   checks failed
//!
//!  Show more   Refresh
//! ```
//!
//! Rows and buttons are what the user can choose: with a click, or with the
//! arrows and Enter. What else a row can do is its menu: a right click, or
//! Space.

use std::{ops::Range, sync::Arc};

use crossterm::event::KeyCode;
use model::ProjectColor;
use protocol::{Plugin, PluginAction, PluginBlock, PluginContent, PluginId, PluginRow, PluginTone};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};

use super::{
    Align, Button, Row, ViewContext, fill_rounded, letter_tile, lift_text, list_scrollbar, put,
    sheet::tab_sheet, text_width, truncate, wrap,
};
use crate::{
    hit::{Hit, HitMap, PluginHit, PluginSpot},
    theme::symbols,
    widgets::ListScroll,
};

/// Columns before a line's text: a gap where a running action shows, the
/// sign of a row and another gap.
const SIGN: u16 = 1;
const TEXT: u16 = 3;
/// Columns between a table's columns, and the fewest one shrinks to.
const GAP: u16 = 2;
const MIN_COLUMN: u16 = 6;
/// Columns the bar of something under way gets at least beside its title.
const MIN_BAR: u16 = 12;
/// Widest a tab's content gets: further apart, a row's ends no longer read
/// as one.
const MAX_PAGE: u16 = 120;

/// Something the user can choose.
#[derive(Debug, Clone, PartialEq)]
struct Stop {
    /// Its lines, among all.
    lines: Range<usize>,
    /// What it is called, to find it again once the content changed.
    title: String,
    action: Option<String>,
    /// What else it does: its menu.
    more: Vec<PluginAction>,
}

/// A line of the content, by what it shows. Blocks, rows and stops are by
/// their index.
#[derive(Debug, Clone, PartialEq)]
enum Line {
    Blank,
    Heading {
        block: usize,
    },
    Text {
        text: String,
        tone: PluginTone,
    },
    /// A row of a list; `stacked`, its detail has the next line.
    Row {
        block: usize,
        row: usize,
        stop: usize,
        stacked: bool,
    },
    Detail {
        block: usize,
        row: usize,
        stop: usize,
    },
    Columns {
        block: usize,
    },
    Cells {
        block: usize,
        row: usize,
        stop: usize,
    },
    /// Buttons, each with its stop and where it starts.
    Buttons(Vec<(usize, u16)>),
    /// The title over a bar that has no room beside it.
    Title {
        block: usize,
    },
    Bar {
        block: usize,
        titled: bool,
    },
}

/// What a key asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginOutcome {
    None,
    /// To do this, as the plugin named it.
    Act(String),
    /// To open the menu of this stop.
    Menu(usize),
    /// Not a key for a view.
    Leave,
}

/// A plugin's view as this window shows it.
#[derive(Debug, Default)]
pub struct PluginViewer {
    /// What the plugin last said it shows.
    content: Option<Arc<PluginContent>>,
    lines: Vec<Line>,
    stops: Vec<Stop>,
    /// The widths of each table's columns, by its block.
    columns: Vec<Vec<u16>>,
    /// The width it is laid out for.
    width: Option<u16>,
    selected: Option<usize>,
    pub scroll: ListScroll,
    /// What was chosen and is not done yet, by its stop.
    acting: Option<usize>,
    /// Whether something in it moves: a sign of something under way.
    moves: bool,
}

impl PluginViewer {
    /// Shows `content` in place of what showed; the selection stays on what
    /// is called the same.
    pub fn show(&mut self, content: Arc<PluginContent>) {
        self.moves = moves(&content);
        self.content = Some(content);
        self.width = None;
    }

    /// Whether it needs frames for its spinners.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        self.moves || self.acting.is_some()
    }

    /// The list, for the wheel and its scrollbar, with how many lines it has.
    pub fn list(&mut self) -> (&mut ListScroll, usize) {
        (&mut self.scroll, self.lines.len())
    }

    /// What was chosen, the stop selected or from its menu, is on its way.
    pub fn acts(&mut self) {
        self.acting = self.selected;
    }

    /// What was chosen is done.
    pub fn acted(&mut self) {
        self.acting = None;
    }

    /// Chooses `stop`; what it does, if it does something.
    pub fn choose(&mut self, stop: usize) -> PluginOutcome {
        let Some(chosen) = self.stops.get(stop) else { return PluginOutcome::None };
        self.selected = Some(stop);
        match &chosen.action {
            Some(action) => PluginOutcome::Act(action.clone()),
            None if chosen.more.is_empty() => PluginOutcome::None,
            None => PluginOutcome::Menu(stop),
        }
    }

    /// The menu of `stop`, which is selected.
    pub fn menu(&mut self, stop: usize) -> &[PluginAction] {
        let Some(chosen) = self.stops.get(stop) else { return &[] };
        self.selected = Some(stop);
        &chosen.more
    }

    pub fn key(&mut self, key: KeyCode) -> PluginOutcome {
        let page = self.scroll.page();
        match key {
            KeyCode::Down => self.step(1),
            KeyCode::Up => self.step(-1),
            KeyCode::Right => self.beside(1),
            KeyCode::Left => self.beside(-1),
            KeyCode::PageDown => self.jump(|line| line + page),
            KeyCode::PageUp => self.jump(|line| line.saturating_sub(page)),
            KeyCode::Home => self.jump(|_| 0),
            KeyCode::End => self.jump(|_| usize::MAX),
            KeyCode::Enter => {
                return self.selected.map_or(PluginOutcome::None, |stop| self.choose(stop));
            }
            KeyCode::Char(' ') => {
                let more = |stop: &usize| self.stops.get(*stop).is_some_and(|s| !s.more.is_empty());
                return self.selected.filter(more).map_or(PluginOutcome::None, PluginOutcome::Menu);
            }
            _ => return PluginOutcome::Leave,
        }
        PluginOutcome::None
    }

    /// Selects the next stop on another line, or the one before; without
    /// one, the content scrolls.
    fn step(&mut self, by: isize) {
        let line = |stop: usize| self.stops.get(stop).map(|stop| stop.lines.start);
        let next = match self.selected {
            None => (!self.stops.is_empty()).then_some(0),
            Some(at) if by > 0 => (at + 1..self.stops.len()).find(|stop| line(*stop) != line(at)),
            // The first one of the line before.
            Some(at) => (0..at).rev().find(|stop| line(*stop) != line(at)).map(|above| {
                (0..above)
                    .rev()
                    .take_while(|stop| line(*stop) == line(above))
                    .last()
                    .unwrap_or(above)
            }),
        };
        match next {
            Some(stop) => self.select(stop),
            None => self.scroll.by(by),
        }
    }

    /// Selects the button before or after the one selected, also where that
    /// is on another line.
    fn beside(&mut self, by: isize) {
        let Some(at) = self.selected else { return };
        let next = at.saturating_add_signed(by);
        let button = |stop: usize| {
            let line = self.stops.get(stop).and_then(|stop| self.lines.get(stop.lines.start));
            matches!(line, Some(Line::Buttons(_)))
        };
        if next != at && button(at) && button(next) {
            self.select(next);
        }
    }

    /// Selects the stop closest to the line `to` gives for the one selected.
    fn jump(&mut self, to: impl Fn(usize) -> usize) {
        let from = self.selected.and_then(|stop| self.stops.get(stop));
        let line = to(from.map_or(self.scroll.offset, |stop| stop.lines.start));
        let after = self.stops.iter().position(|stop| stop.lines.start >= line);
        match after.or(self.stops.len().checked_sub(1)) {
            Some(stop) => self.select(stop),
            None => self.scroll.offset = line.min(self.lines.len()),
        }
    }

    fn select(&mut self, stop: usize) {
        self.selected = Some(stop);
        if stop == 0 {
            // With what stands above it, such as a heading.
            self.scroll.offset = 0;
        }
        self.scroll.reveal();
    }

    /// Lays the content out for `width`, unless it is.
    fn lay_out(&mut self, width: u16) {
        if self.width == Some(width) {
            return;
        }
        let before = self.selected.and_then(|stop| self.stops.get(stop));
        // What the user looks at stays in view, whatever comes above it.
        let seen = self.scroll.offset..self.scroll.offset + self.scroll.page();
        if before.is_some_and(|stop| seen.contains(&stop.lines.start)) {
            self.scroll.reveal();
        }
        let before = before.map(|stop| (stop.title.clone(), self.selected.unwrap_or(0)));
        self.width = Some(width);
        self.acting = None;
        (self.lines, self.stops, self.columns) = match self.content.as_deref() {
            Some(PluginContent::Blocks(blocks)) => Layout::of(blocks, width).done(),
            Some(PluginContent::Failed(_)) | None => Default::default(),
        };
        self.selected = before.and_then(|(title, at)| {
            // The one of that name nearest to where it was.
            let same = self.stops.iter().enumerate().filter(|(_, stop)| stop.title == title);
            let same = same.min_by_key(|(index, _)| index.abs_diff(at)).map(|(index, _)| index);
            same.or(self.stops.len().checked_sub(1).map(|last| at.min(last)))
        });
    }

    fn block(&self, index: usize) -> Option<&PluginBlock> {
        match self.content.as_deref() {
            Some(PluginContent::Blocks(blocks)) => blocks.get(index),
            _ => None,
        }
    }

    fn row(&self, block: usize, row: usize) -> Option<&PluginRow> {
        match self.block(block)? {
            PluginBlock::List { rows, .. } => rows.get(row),
            _ => None,
        }
    }
}

fn moves(content: &PluginContent) -> bool {
    let PluginContent::Blocks(blocks) = content else { return false };
    blocks.iter().any(|block| match block {
        PluginBlock::List { rows, .. } => {
            rows.iter().any(|row| row.status == Some(PluginTone::Busy))
        }
        PluginBlock::Progress { done, .. } => done.is_none(),
        _ => false,
    })
}

/// Laying blocks out.
struct Layout {
    width: u16,
    lines: Vec<Line>,
    stops: Vec<Stop>,
    columns: Vec<Vec<u16>>,
}

impl Layout {
    fn of(blocks: &[PluginBlock], width: u16) -> Self {
        let mut layout = Self { width, lines: Vec::new(), stops: Vec::new(), columns: Vec::new() };
        for (index, block) in blocks.iter().enumerate() {
            // Blocks stand apart, but for a heading and what it names.
            let headed = index > 0 && matches!(blocks[index - 1], PluginBlock::Heading { .. });
            if index > 0 && !headed {
                layout.lines.push(Line::Blank);
            }
            layout.columns.push(Vec::new());
            layout.add(index, block);
        }
        layout
    }

    fn done(self) -> (Vec<Line>, Vec<Stop>, Vec<Vec<u16>>) {
        (self.lines, self.stops, self.columns)
    }

    fn add(&mut self, index: usize, block: &PluginBlock) {
        match block {
            PluginBlock::Heading { .. } => self.lines.push(Line::Heading { block: index }),
            PluginBlock::Text { text, tone } => self.text(text, *tone),
            PluginBlock::List { rows, empty } => {
                if rows.is_empty() {
                    self.text(empty.as_deref().unwrap_or("Nothing here"), PluginTone::Quiet);
                }
                // Details line up: below the titles of all rows as soon as
                // one has no room for its own beside it.
                let stacked = rows.iter().any(|row| {
                    let detail = row.detail.as_deref().map_or(0, |detail| text_width(detail) + GAP);
                    detail > 0 && TEXT + text_width(&row.title) + detail > self.width
                });
                for (at, row) in rows.iter().enumerate() {
                    let detail = stacked && row.detail.is_some();
                    let stop = self.stop(&row.title, row.action.as_ref(), &row.actions, detail);
                    self.lines.push(Line::Row { block: index, row: at, stop, stacked });
                    if detail {
                        self.lines.push(Line::Detail { block: index, row: at, stop });
                    }
                }
            }
            PluginBlock::Table { columns, rows } => {
                let room = self.width.saturating_sub(2 * SIGN);
                let mut widths: Vec<u16> =
                    columns.iter().map(|column| text_width(&column.title)).collect();
                for row in rows {
                    for (width, cell) in widths.iter_mut().zip(&row.cells) {
                        *width = text_width(cell).max(*width);
                    }
                }
                self.columns[index] = shrunk(widths, room);
                self.lines.push(Line::Columns { block: index });
                for (at, row) in rows.iter().enumerate() {
                    let title = row.cells.first().map_or("", String::as_str);
                    let stop = self.stop(title, row.action.as_ref(), &row.actions, false);
                    self.lines.push(Line::Cells { block: index, row: at, stop });
                }
            }
            PluginBlock::Progress { title, .. } => {
                let title = title.as_deref().map_or(0, text_width);
                let beside = title > 0 && TEXT + title + GAP + MIN_BAR <= self.width;
                if title > 0 && !beside {
                    self.lines.push(Line::Title { block: index });
                }
                self.lines.push(Line::Bar { block: index, titled: beside });
            }
            PluginBlock::Buttons { buttons } => self.buttons(buttons),
        }
    }

    fn text(&mut self, text: &str, tone: PluginTone) {
        let room = usize::from(self.width.saturating_sub(2 * SIGN));
        let lines = wrap(text, room).into_iter();
        self.lines.extend(lines.map(|text| Line::Text { text, tone }));
    }

    /// Buttons beside each other, on as many lines as they need.
    fn buttons(&mut self, buttons: &[PluginAction]) {
        let mut line = Vec::new();
        let mut x = 0;
        for button in buttons {
            let width = text_width(&button.title).saturating_add(2);
            if !line.is_empty() && x + width > self.width {
                self.lines.push(Line::Buttons(std::mem::take(&mut line)));
                x = 0;
            }
            line.push((self.stop(&button.title, Some(&button.action), &[], false), x));
            x += width + 1;
        }
        if !line.is_empty() {
            self.lines.push(Line::Buttons(line));
        }
    }

    /// A stop on the next line, or the next two.
    fn stop(
        &mut self,
        title: &str,
        action: Option<&String>,
        more: &[PluginAction],
        two: bool,
    ) -> usize {
        let start = self.lines.len();
        self.stops.push(Stop {
            lines: start..start + 1 + usize::from(two),
            title: title.to_owned(),
            action: action.cloned(),
            more: more.to_vec(),
        });
        self.stops.len() - 1
    }
}

/// `widths` of columns made to fit `room` with the gaps between them: the
/// widest give way first. Those without room at the end are left out.
fn shrunk(mut widths: Vec<u16>, room: u16) -> Vec<u16> {
    let gaps = |count: usize| GAP * u16::try_from(count.saturating_sub(1)).unwrap_or(u16::MAX);
    let least = |widths: &[u16]| {
        let least = widths.iter().map(|width| u32::from(*width.min(&MIN_COLUMN))).sum::<u32>();
        least + u32::from(gaps(widths.len()))
    };
    while widths.len() > 1 && least(&widths) > u32::from(room) {
        widths.pop();
    }
    let room = u32::from(room.saturating_sub(gaps(widths.len())));
    let used = |widest: u16| widths.iter().map(|width| u32::from(*width.min(&widest))).sum::<u32>();
    // The width that cutting the wider ones to makes all fit.
    let (mut fits, mut over) = (0, widths.iter().copied().max().unwrap_or(0).saturating_add(1));
    while over - fits > 1 {
        let middle = fits + (over - fits) / 2;
        if used(middle) <= room { fits = middle } else { over = middle }
    }
    widths.iter().map(|width| *width.min(&fits)).collect()
}

/// The color that says `tone`; the text's own for a plain one.
#[must_use]
pub fn tone_style(tone: PluginTone, ctx: &ViewContext<'_>) -> Style {
    match tone {
        PluginTone::Plain => Style::new(),
        PluginTone::Quiet => ctx.theme.muted,
        PluginTone::Good => Style::new().fg(ctx.theme.busy),
        PluginTone::Warning => Style::new().fg(ctx.theme.attention),
        PluginTone::Bad => Style::new().fg(ctx.theme.danger),
        PluginTone::Busy => Style::new().fg(ctx.theme.accent),
    }
}

/// The color a plugin has wherever it shows, by its id.
fn plugin_color(plugin: &PluginId) -> ProjectColor {
    // FNV-1a, so that ids that are alike still differ.
    let hash = plugin
        .0
        .bytes()
        .fold(0x811c_9dc5_u32, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193));
    ProjectColor::ALL[(hash >> 16) as usize % ProjectColor::ALL.len()]
}

/// The tile that stands for a plugin.
#[must_use]
pub fn plugin_tile(plugin: &Plugin, ctx: &ViewContext<'_>) -> (String, Style) {
    let color = ctx.theme.project_color(plugin_color(&plugin.id));
    letter_tile(&plugin.about.name, color, ctx)
}

/// The sign that says `tone` before a row.
fn sign(tone: PluginTone, ctx: &ViewContext<'_>) -> &'static str {
    match tone {
        PluginTone::Plain => symbols::DOT,
        PluginTone::Quiet => "○",
        PluginTone::Good => "✓",
        PluginTone::Warning => "!",
        PluginTone::Bad => "✗",
        PluginTone::Busy => ctx.spinner,
    }
}

/// Where a view is drawn.
#[derive(Debug, Clone, Copy)]
pub struct PluginArea {
    pub spot: PluginSpot,
    pub area: Rect,
    /// Of its scrollbar.
    pub track: Rect,
    /// Whether it has the keys.
    pub focused: bool,
}

/// Draws a plugin's tab in place of the terminals, in `card`.
pub fn page(
    viewer: Option<&mut PluginViewer>,
    card: Rect,
    focused: bool,
    waits: Option<&str>,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let Some(main) = tab_sheet(card, buf, ctx, hits) else { return };
    let Some(viewer) = viewer else { return };
    let track = Rect { x: main.right().saturating_sub(1), width: 1, ..main };
    let width = main.width.saturating_sub(2).min(MAX_PAGE);
    let area = Rect { x: main.x + 1, y: main.y + 1, width, height: main.height - 1 };
    render(
        viewer,
        PluginArea { spot: PluginSpot::Page, area, track, focused },
        waits,
        buf,
        ctx,
        hits,
    );
}

/// Draws `viewer`; `waits` says why there is nothing to show yet.
pub fn render(
    viewer: &mut PluginViewer,
    at: PluginArea,
    waits: Option<&str>,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let PluginArea { spot, area, track, .. } = at;
    hits.add(area, Hit::Plugin(spot, PluginHit::Area));
    viewer.lay_out(area.width);
    // What failed, or is still to come, in place of the content.
    let failed = match viewer.content.as_deref() {
        Some(PluginContent::Failed(why)) => Some((why.as_str(), Style::new().fg(ctx.theme.danger))),
        Some(PluginContent::Blocks(_)) if waits.is_none() => None,
        _ => Some((waits.unwrap_or("Loading…"), ctx.theme.muted)),
    };
    if let Some((why, style)) = failed {
        let lines = wrap(why, usize::from(area.width.saturating_sub(2 * SIGN)));
        for (y, line) in (area.y..area.bottom()).zip(&lines) {
            put(buf, area.x + SIGN, y, line, style, area.right());
        }
        return;
    }
    let selected = viewer.selected.and_then(|stop| viewer.stops.get(stop));
    let selected = selected.map(|stop| stop.lines.clone());
    let first = viewer.scroll.layout_lines(area.height, track, viewer.lines.len(), selected);
    let rows = (area.y..area.bottom()).map(|y| Rect::new(area.x, y, area.width, 1));
    for (row, line) in rows.zip(viewer.lines.iter().skip(first)) {
        draw_line(viewer, line, row, at, buf, ctx, hits);
    }
    let scrollbar = match spot {
        PluginSpot::Panel => Hit::ToolScrollbar,
        PluginSpot::Page => Hit::Plugin(spot, PluginHit::Scrollbar),
    };
    list_scrollbar(&viewer.scroll, viewer.lines.len(), scrollbar, buf, ctx, hits);
}

fn draw_line(
    viewer: &PluginViewer,
    line: &Line,
    row: Rect,
    at: PluginArea,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let right = row.right().saturating_sub(SIGN);
    match line {
        Line::Blank => {}
        Line::Heading { block } => {
            if let Some(PluginBlock::Heading { text }) = viewer.block(*block) {
                let room = usize::from(row.width.saturating_sub(2 * SIGN));
                let text = truncate(&text.to_uppercase(), room);
                put(buf, row.x + SIGN, row.y, &text, ctx.theme.heading, right);
            }
        }
        Line::Text { text, tone } => {
            put(buf, row.x + SIGN, row.y, text, tone_style(*tone, ctx), right);
        }
        Line::Row { block, row: index, stop, stacked } => {
            let Some(shown) = viewer.row(*block, *index) else { return };
            let lit = highlight(viewer, *stop, row, at, buf, ctx, hits);
            if let Some(tone) = shown.status {
                let style = tone_style(tone, ctx);
                put(buf, row.x + SIGN, row.y, sign(tone, ctx), style, right);
            }
            let start = row.x + if shown.status.is_some() { TEXT } else { SIGN };
            let mut text = Row::new(row, start, right).min_label(0);
            more_button(viewer, *stop, &mut text, at, buf, ctx, hits);
            if let Some(detail) = shown.detail.as_deref().filter(|_| !stacked) {
                text.detail(buf, detail, ctx.theme.muted);
            }
            text.label(buf, &shown.title, Style::new());
            finish(viewer, *stop, row, lit, buf, ctx);
        }
        Line::Detail { block, row: index, stop } => {
            let Some(shown) = viewer.row(*block, *index) else { return };
            let lit = highlight(viewer, *stop, row, at, buf, ctx, hits);
            let start = row.x + if shown.status.is_some() { TEXT } else { SIGN };
            let detail = shown.detail.as_deref().unwrap_or_default();
            Row::new(row, start, right).label(buf, detail, ctx.theme.muted);
            if let Some(style) = lit {
                lift_text(buf, row, style);
            }
        }
        Line::Columns { block } => {
            if let Some(PluginBlock::Table { columns, .. }) = viewer.block(*block) {
                let titles = columns.iter().map(|column| (column.title.as_str(), column.number));
                cells(viewer, *block, titles, row, ctx.theme.heading, buf);
            }
        }
        Line::Cells { block, row: index, stop } => {
            let Some(PluginBlock::Table { columns, rows }) = viewer.block(*block) else { return };
            let Some(shown) = rows.get(*index) else { return };
            let lit = highlight(viewer, *stop, row, at, buf, ctx, hits);
            let texts = shown.cells.iter().map(String::as_str);
            let texts = texts.zip(columns.iter().map(|column| column.number));
            cells(viewer, *block, texts, row, Style::new(), buf);
            let mut text = Row::new(row, row.x + SIGN, right).min_label(0);
            more_button(viewer, *stop, &mut text, at, buf, ctx, hits);
            finish(viewer, *stop, row, lit, buf, ctx);
        }
        Line::Buttons(buttons) => {
            for (stop, x) in buttons {
                let Some(button) = viewer.stops.get(*stop) else { continue };
                let hit = Hit::Plugin(at.spot, PluginHit::Stop(*stop));
                let chosen = at.focused && viewer.selected == Some(*stop);
                let style = if chosen { ctx.theme.highlight } else { ctx.theme.button };
                let title = truncate(&button.title, usize::from(row.width.saturating_sub(2)));
                let drawn = Button::new(&title, hit, ctx).idle(style);
                drawn.draw(buf, row.x + x, row.y, ctx, hits);
                if viewer.acting == Some(*stop) {
                    put(buf, row.x + x, row.y, ctx.spinner, style, row.right());
                }
            }
        }
        Line::Title { block } => {
            if let Some(PluginBlock::Progress { title: Some(title), .. }) = viewer.block(*block) {
                Row::new(row, row.x + SIGN, right).label(buf, title, Style::new());
            }
        }
        Line::Bar { block, titled } => {
            if let Some(PluginBlock::Progress { title, done }) = viewer.block(*block) {
                let title = title.as_deref().filter(|_| *titled);
                bar(title, *done, row, buf, ctx);
            }
        }
    }
}

/// Fills the row of `stop` where it is selected or pointed at, and has it
/// take clicks. Gives the highlight, for the text on it.
fn highlight(
    viewer: &PluginViewer,
    stop: usize,
    row: Rect,
    at: PluginArea,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Style> {
    let hit = Hit::Plugin(at.spot, PluginHit::Stop(stop));
    let does = viewer.stops.get(stop).is_some_and(|s| s.action.is_some() || !s.more.is_empty());
    let pointed = ctx.hovered(hit) || ctx.hovered(Hit::Plugin(at.spot, PluginHit::More(stop)));
    let outside = match at.spot {
        PluginSpot::Panel => ctx.theme.bar_color(),
        PluginSpot::Page => ctx.theme.background().unwrap_or_default(),
    };
    if does {
        hits.add(row, hit);
    }
    let style = if viewer.selected == Some(stop) {
        if at.focused { ctx.theme.highlight } else { ctx.theme.highlight_dim }
    } else if pointed {
        fill_rounded(buf, row, ctx.theme.hover, outside);
        return None;
    } else {
        return None;
    };
    fill_rounded(buf, row, style, outside);
    Some(style)
}

/// The button of a row's menu, while the row is selected or pointed at.
fn more_button(
    viewer: &PluginViewer,
    stop: usize,
    text: &mut Row,
    at: PluginArea,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    if viewer.stops.get(stop).is_none_or(|stop| stop.more.is_empty()) {
        return;
    }
    let hit = Hit::Plugin(at.spot, PluginHit::More(stop));
    let pointed = ctx.hovered(hit) || ctx.hovered(Hit::Plugin(at.spot, PluginHit::Stop(stop)));
    if (pointed || viewer.selected == Some(stop))
        && let Some(x) = text.reserve(super::ICON_BUTTON)
    {
        Button::new("…", hit, ctx).draw(buf, x, text.area.y, ctx, hits);
    }
}

/// What lies over a row's text: the highlight's colour, and the spinner
/// while what it does runs.
fn finish(
    viewer: &PluginViewer,
    stop: usize,
    row: Rect,
    lit: Option<Style>,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    if let Some(style) = lit {
        lift_text(buf, row, style);
    }
    if viewer.acting == Some(stop) {
        let x = row.right().saturating_sub(2);
        put(buf, x, row.y, ctx.spinner, tone_style(PluginTone::Busy, ctx), row.right());
    }
}

/// The cells of a table's line, each with whether it is a number.
fn cells<'a>(
    viewer: &PluginViewer,
    block: usize,
    texts: impl Iterator<Item = (&'a str, bool)>,
    row: Rect,
    style: Style,
    buf: &mut Buffer,
) {
    let mut x = row.x + SIGN;
    for (width, (text, number)) in viewer.columns[block].iter().zip(texts) {
        let text = truncate(text, usize::from(*width));
        let before = if number { width.saturating_sub(text_width(&text)) } else { 0 };
        put(buf, x + before, row.y, &text, style, row.right());
        x += width + GAP;
    }
}

/// How far something is: its title, a bar and how much of it is done.
fn bar(title: Option<&str>, done: Option<f32>, row: Rect, buf: &mut Buffer, ctx: &ViewContext<'_>) {
    let right = row.right().saturating_sub(SIGN);
    let mut x = row.x + SIGN;
    if let Some(title) = title {
        x = put(buf, x, row.y, title, Style::new(), right).right() + GAP;
    }
    let accent = Style::new().fg(ctx.theme.accent);
    let Some(done) = done else {
        let spinner = put(buf, x, row.y, ctx.spinner, accent, right);
        put(buf, spinner.right() + 1, row.y, "Under way", ctx.theme.muted, right);
        return;
    };
    let done = done.clamp(0.0, 1.0);
    let mut text = Row::new(row, x, right).min_label(0);
    text.column(buf, 4, &format!("{:.0}%", done * 100.0), ctx.theme.muted, Align::Right);
    let room = text.label_end().saturating_sub(x);
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "from 0 to 1")]
    let filled = (f32::from(room) * done).round() as u16;
    put(buf, x, row.y, &"━".repeat(usize::from(filled)), accent, x + filled);
    let rest = "─".repeat(usize::from(room - filled));
    put(buf, x + filled, row.y, &rest, ctx.theme.border.remove_modifier(Modifier::BOLD), x + room);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(title: &str, detail: Option<&str>) -> PluginRow {
        PluginRow {
            title: title.into(),
            detail: detail.map(Into::into),
            action: Some(title.to_lowercase()),
            ..PluginRow::default()
        }
    }

    fn button(title: &str) -> PluginAction {
        PluginAction { title: title.into(), action: title.to_lowercase() }
    }

    fn viewer(blocks: Vec<PluginBlock>, width: u16) -> PluginViewer {
        let mut viewer = PluginViewer::default();
        viewer.show(Arc::new(PluginContent::Blocks(blocks)));
        viewer.lay_out(width);
        viewer
    }

    fn list(rows: Vec<PluginRow>) -> PluginBlock {
        PluginBlock::List { rows, empty: None }
    }

    #[test]
    fn details_go_below_the_titles_where_one_has_no_room() {
        let rows = || vec![row("One", Some("a")), row("A longer title", Some("detail"))];
        assert_eq!(viewer(vec![list(rows())], 40).lines.len(), 2);
        let narrow = viewer(vec![list(rows())], 20);
        assert_eq!(narrow.lines.len(), 4);
        assert_eq!(narrow.stops[1].lines, 2..4);
    }

    #[test]
    fn keys_go_through_rows_and_buttons() {
        let buttons = PluginBlock::Buttons { buttons: vec![button("More"), button("Refresh")] };
        let mut viewer = viewer(vec![list(vec![row("A", None), row("B", None)]), buttons], 40);
        assert_eq!(viewer.key(KeyCode::Enter), PluginOutcome::None, "nothing selected yet");
        viewer.key(KeyCode::Down);
        assert_eq!(viewer.key(KeyCode::Enter), PluginOutcome::Act("a".into()));
        viewer.key(KeyCode::Down);
        viewer.key(KeyCode::Down);
        assert_eq!(viewer.key(KeyCode::Enter), PluginOutcome::Act("more".into()));
        viewer.key(KeyCode::Right);
        assert_eq!(viewer.key(KeyCode::Enter), PluginOutcome::Act("refresh".into()));
        viewer.key(KeyCode::Up);
        assert_eq!(viewer.key(KeyCode::Enter), PluginOutcome::Act("b".into()));
        viewer.key(KeyCode::Right);
        assert_eq!(viewer.key(KeyCode::Enter), PluginOutcome::Act("b".into()));
        viewer.key(KeyCode::End);
        viewer.key(KeyCode::Home);
        assert_eq!(viewer.key(KeyCode::Enter), PluginOutcome::Act("a".into()));
        assert_eq!(viewer.key(KeyCode::Char('x')), PluginOutcome::Leave);
    }

    #[test]
    fn keys_go_on_where_buttons_break_the_line() {
        let buttons =
            PluginBlock::Buttons { buttons: vec![button("Show more"), button("Refresh")] };
        let mut viewer = viewer(vec![buttons], 12);
        assert_eq!(viewer.lines.len(), 2);
        viewer.key(KeyCode::End);
        viewer.key(KeyCode::Left);
        assert_eq!(viewer.key(KeyCode::Enter), PluginOutcome::Act("show more".into()));
    }

    #[test]
    fn the_selection_stays_on_its_row_when_others_come() {
        let mut viewer = viewer(vec![list(vec![row("A", None), row("B", None)])], 40);
        viewer.key(KeyCode::Down);
        viewer.key(KeyCode::Down);
        let rows = vec![row("New", None), row("A", None), row("B", None)];
        viewer.show(Arc::new(PluginContent::Blocks(vec![list(rows)])));
        viewer.lay_out(40);
        assert_eq!(viewer.key(KeyCode::Enter), PluginOutcome::Act("b".into()));
        // Gone, it goes to what took its place.
        viewer.show(Arc::new(PluginContent::Blocks(vec![list(vec![row("C", None)])])));
        viewer.lay_out(40);
        assert_eq!(viewer.key(KeyCode::Enter), PluginOutcome::Act("c".into()));
    }

    #[test]
    fn the_selection_stays_in_view_when_more_comes_above_it() {
        let rows = |count: usize| (0..count).map(|n| row(&format!("{n}"), None)).collect();
        let last = || row("Last", None);
        let mut viewer = viewer(vec![list(vec![last()])], 40);
        let draws = |viewer: &mut PluginViewer| {
            viewer.lay_out(40);
            let stop = viewer.stops[viewer.selected.unwrap()].lines.clone();
            let first = viewer.scroll.layout_lines(
                5,
                Rect::default(),
                viewer.lines.len(),
                Some(stop.clone()),
            );
            (first..first + 5).contains(&stop.start)
        };
        viewer.key(KeyCode::Down);
        assert!(draws(&mut viewer));
        let content = |mut before: Vec<PluginRow>| {
            before.push(last());
            Arc::new(PluginContent::Blocks(vec![list(before)]))
        };
        viewer.show(content(rows(20)));
        assert!(draws(&mut viewer));
        // Not where the user looks elsewhere.
        viewer.scroll.by(-20);
        assert!(!draws(&mut viewer));
        viewer.show(content(rows(30)));
        assert!(!draws(&mut viewer));
    }

    #[test]
    fn a_row_without_an_action_opens_its_menu() {
        let more = PluginRow { action: None, actions: vec![button("Close")], ..row("A", None) };
        let mut viewer = viewer(vec![list(vec![more, row("B", None)])], 40);
        viewer.key(KeyCode::Down);
        assert_eq!(viewer.key(KeyCode::Enter), PluginOutcome::Menu(0));
        assert_eq!(viewer.key(KeyCode::Char(' ')), PluginOutcome::Menu(0));
        assert_eq!(viewer.menu(0), [button("Close")]);
        viewer.key(KeyCode::Down);
        assert_eq!(viewer.key(KeyCode::Char(' ')), PluginOutcome::None);
    }

    #[test]
    fn wide_columns_give_way_first_and_the_last_are_left_out() {
        assert_eq!(shrunk(vec![5, 10], 40), [5, 10]);
        assert_eq!(shrunk(vec![5, 40, 30], 45), [5, 18, 18]);
        assert_eq!(shrunk(vec![20, 20, 20], 15), [6, 6]);
        assert_eq!(shrunk(vec![50], 10), [10]);
        assert_eq!(shrunk(Vec::new(), 10), Vec::<u16>::new());
    }
}
