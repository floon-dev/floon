//! A picker over the terminals: for a new tab of a project, a terminal, a
//! coding agent or one of its saved sessions to continue; or a branch of a
//! repository to switch to, look through or delete, or a new one to make; or
//! a command of a plugin to run.
//! A search narrows long lists; the wheel scrolls.

use std::{iter, path::PathBuf};

use model::{PluginView, ProjectId};
use protocol::{
    AgentSession, Branch, BranchPlace, Branches, Command, GitRequest, Plugin, PluginCommand,
    PluginMenu, PluginPlace, PluginTarget, PluginViewInfo, SyncedVersion,
};
use ratatui::{
    buffer::Buffer,
    layout::{Margin, Position, Rect},
    style::{Modifier, Style},
};
use screen::ScrollPosition;

use super::{
    Align, Row, ViewContext, ago, branches, centered, dialog::Dialog, file_size, fill_rounded,
    fill_row, floating_card, lift_text, new_tab::NewTab, placement::Offset,
    plugin_view::plugin_tile, put, round_ends, text_width, truncate,
};
use crate::{
    actions::Action,
    hit::{Hit, HitMap, Movable},
    widgets::{TextInput, scrollbar},
};

/// Widest the picker gets.
const MAX_WIDTH: u16 = 112;
/// Most rows of the list shown at once.
const MAX_ROWS: u16 = 14;
/// Columns of the list of plugins' commands, and its fewest rows.
const COMMANDS_WIDTH: u16 = 76;
const MIN_ROWS: u16 = 5;
/// Rows besides the list: frame, search, blank, blank, footer.
const CHROME: u16 = 6;
/// Columns between the frame and the content.
const PAD_X: u16 = 2;

/// What a picker chooses.
#[derive(Debug, Clone, PartialEq)]
pub enum Choice {
    /// How to start a new tab of the project.
    NewTab(ProjectId),
    /// A branch of the repository to switch to.
    Branch(BranchChoice),
    /// A command of a plugin to run, for this.
    PluginCommand(PluginTarget),
}

/// The branches a picker offers, as the engine listed them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BranchChoice {
    pub repository: PathBuf,
    /// `None` until the engine listed them.
    pub branches: Option<Branches>,
    /// The remotes are being fetched.
    pub fetching: bool,
}

/// What opens the Plugins dialog.
const MANAGE: &str = "Manage plugins…";

/// A row of a picker.
#[derive(Debug, Clone, Copy)]
pub enum Entry<'a> {
    NewTab(NewTab<'a>),
    /// A version synced to the project's remote, from another computer
    /// or newer there: continued after the Continue dialog.
    Synced(&'a SyncedVersion),
    Branch(BranchPlace, &'a Branch),
    /// Makes a branch: named like the search, where one is typed.
    NewBranch(&'a str),
    PluginCommand(&'a Plugin, &'a PluginCommand),
    /// Shows a view of a plugin's.
    PluginView(&'a Plugin, &'a PluginViewInfo),
    /// Opens the Plugins dialog.
    ManagePlugins,
}

impl Entry<'_> {
    /// What choosing it does, where it does not say so itself: the branch
    /// checked out does nothing.
    #[must_use]
    pub fn hint(&self) -> Option<&'static str> {
        match self {
            Self::Branch(BranchPlace::Current, _)
            | Self::NewTab(_)
            | Self::NewBranch(_)
            | Self::PluginCommand(..)
            | Self::PluginView(..)
            | Self::ManagePlugins => None,
            Self::Synced(_) => Some("Continue it here"),
            Self::Branch(_, branch) if branch.remote.is_some() => {
                Some("Check out as a local branch")
            }
            Self::Branch(..) => Some("Switch to this branch"),
        }
    }
}

/// An open picker.
#[derive(Debug, Clone, PartialEq)]
pub struct Picker {
    pub of: Choice,
    pub query: TextInput,
    /// First row of the list shown.
    pub scroll: usize,
    /// Row chosen with the keyboard.
    pub selected: usize,
    /// How far it was dragged from the middle of the screen.
    pub offset: Offset,
    /// Its columns, and most rows of the list shown at once.
    size: (u16, u16),
}

impl Picker {
    #[must_use]
    pub fn new(of: Choice) -> Self {
        Self {
            of,
            query: TextInput::new(""),
            scroll: 0,
            selected: 0,
            offset: Offset::default(),
            size: (MAX_WIDTH, MAX_ROWS),
        }
    }

    /// The picker of a new tab of `project`.
    #[must_use]
    pub fn new_tab(project: ProjectId) -> Self {
        Self::new(Choice::NewTab(project))
    }

    /// The branches of `repository`, while the engine lists them.
    #[must_use]
    pub fn branches(repository: PathBuf) -> Self {
        Self::new(Choice::Branch(BranchChoice { repository, ..BranchChoice::default() }))
    }

    /// The commands of the user's plugins, to run one for `at`; as large as
    /// they need.
    #[must_use]
    pub fn plugin_commands(at: PluginTarget, ctx: &ViewContext<'_>) -> Self {
        let mut picker = Self::new(Choice::PluginCommand(at));
        let rows = u16::try_from(picker.entries(ctx).len()).unwrap_or(MAX_ROWS);
        picker.size = (COMMANDS_WIDTH, rows.clamp(MIN_ROWS, MAX_ROWS));
        picker
    }

    /// The branches it offers, if it offers branches.
    #[must_use]
    pub fn branch_choice(&mut self) -> Option<&mut BranchChoice> {
        match &mut self.of {
            Choice::Branch(choice) => Some(choice),
            Choice::NewTab(_) | Choice::PluginCommand(_) => None,
        }
    }

    /// The rows for the current search. For a new tab: a terminal and new
    /// sessions first (while not searching), then the versions synced
    /// elsewhere and the saved sessions that match. For branches: a new one first (while not searching), the
    /// current, recent, local and remote ones that match, and a new one
    /// named like the search, unless a branch has that name.
    #[must_use]
    pub fn entries<'a>(&'a self, ctx: &ViewContext<'a>) -> Vec<Entry<'a>> {
        let query = self.query.value();
        match &self.of {
            Choice::NewTab(project) => {
                let starts =
                    if query.trim().is_empty() { NewTab::starts(&ctx.state) } else { Vec::new() };
                let synced = synced(ctx.sync.versions(*project), query).map(Entry::Synced);
                let found = ctx.state.search(*project, query).map(NewTab::Resume);
                let starts = starts.into_iter().map(Entry::NewTab);
                let pages = plugin_views(ctx, Some(PluginPlace::Tab), query);
                starts.chain(pages).chain(synced).chain(found.map(Entry::NewTab)).collect()
            }
            Choice::Branch(choice) => {
                choice.branches.as_ref().map_or_else(Vec::new, |b| branch_entries(b, query))
            }
            Choice::PluginCommand(at) => {
                let manage = matches_all(MANAGE, query).then_some(Entry::ManagePlugins);
                let views = plugin_views(ctx, None, query);
                views.chain(plugin_commands(ctx, at, query)).chain(manage).collect()
            }
        }
    }

    /// The branch at `index`, if a branch is there.
    #[must_use]
    pub fn branch_at(&self, index: usize, ctx: &ViewContext<'_>) -> Option<(BranchPlace, Branch)> {
        match self.entries(ctx).get(index)? {
            Entry::Branch(place, branch) => Some((*place, (*branch).clone())),
            _ => None,
        }
    }

    /// The synced version at `index`, if one is there, with the project
    /// it goes to.
    #[must_use]
    pub fn synced_at(&self, index: usize, ctx: &ViewContext<'_>) -> Option<(ProjectId, String)> {
        match (self.entries(ctx).get(index)?, &self.of) {
            (Entry::Synced(version), Choice::NewTab(project)) => {
                Some((*project, version.version.clone()))
            }
            _ => None,
        }
    }

    /// Running the plugin's command, showing its view or managing plugins at
    /// `index`, if one is there.
    #[must_use]
    pub fn plugin_action(&self, index: usize, ctx: &ViewContext<'_>) -> Option<Action> {
        match (self.entries(ctx).get(index)?, &self.of) {
            (Entry::PluginCommand(plugin, command), Choice::PluginCommand(at)) => {
                Some(Action::RunPlugin {
                    plugin: plugin.id.clone(),
                    command: command.id.clone(),
                    at: at.clone(),
                })
            }
            (Entry::PluginView(plugin, info), of) => {
                let project = match of {
                    Choice::NewTab(project) => Some(*project),
                    Choice::PluginCommand(at) => at.project,
                    Choice::Branch(_) => None,
                };
                let view = PluginView { plugin: plugin.id.clone(), view: info.id.clone() };
                Some(Action::OpenPluginView { view, project })
            }
            (Entry::ManagePlugins, _) => Some(Action::ManagePlugins),
            _ => None,
        }
    }

    /// The dialog naming a new branch, where the row at `index` makes
    /// one.
    #[must_use]
    pub fn new_branch_dialog(&self, index: usize, ctx: &ViewContext<'_>) -> Option<Dialog> {
        let entries = self.entries(ctx);
        let (Entry::NewBranch(name), Choice::Branch(choice)) = (entries.get(index)?, &self.of)
        else {
            return None;
        };
        let branches = choice.branches.clone()?;
        Some(Dialog::new_branch(&choice.repository, branches, &branches::suggested_name(name)))
    }

    /// What choosing the row at `index` does, said while hovering it,
    /// where the row does not say so itself.
    #[must_use]
    pub fn hint(&self, index: usize, ctx: &ViewContext<'_>) -> Option<&'static str> {
        self.entries(ctx).get(index)?.hint()
    }

    /// What choosing the row at `index` does: nothing for the branch
    /// checked out.
    #[must_use]
    pub fn command(&self, index: usize, ctx: &ViewContext<'_>) -> Option<Command> {
        match (self.entries(ctx).get(index)?, &self.of) {
            (Entry::NewTab(entry), Choice::NewTab(project)) => Some(entry.command(*project)),
            (Entry::Branch(BranchPlace::Current, _) | Entry::NewBranch(_), _) => None,
            (Entry::Branch(_, branch), Choice::Branch(choice)) => {
                Some(Command::Git(GitRequest::CheckSwitch {
                    repository: choice.repository.clone(),
                    branch: branch.name.clone(),
                    remote: branch.remote.is_some(),
                }))
            }
            _ => None,
        }
    }

    /// The picker's area on `screen`: in the middle, or where it was
    /// dragged.
    #[must_use]
    pub fn area(&self, screen: Rect) -> Rect {
        self.offset.place(self.base_area(screen), screen)
    }

    /// The picker's area on `screen` unless dragged.
    #[must_use]
    pub fn base_area(&self, screen: Rect) -> Rect {
        let (width, rows) = self.size;
        let width = width.min(screen.width.saturating_sub(8));
        let height = (rows + CHROME).min(screen.height.saturating_sub(4));
        centered(screen, width, height)
    }

    /// How many rows of the list show at once.
    #[must_use]
    pub fn rows(&self, screen: Rect) -> usize {
        usize::from(self.base_area(screen).height.saturating_sub(CHROME))
    }

    /// Scrolls the list by `delta` rows, within its `total`; the
    /// keyboard's row stays among the rows shown.
    pub fn scroll_by(&mut self, delta: isize, total: usize, rows: usize) {
        self.scroll = self.scroll.saturating_add_signed(delta).min(total.saturating_sub(rows));
        let last_shown = (self.scroll + rows).min(total).saturating_sub(1);
        self.selected = self.selected.clamp(self.scroll, last_shown.max(self.scroll));
    }

    /// Keeps the scroll position and the keyboard's row within a list that
    /// may have shrunk, e.g. after sessions were removed.
    pub fn clamp(&mut self, total: usize, rows: usize) {
        self.scroll = self.scroll.min(total.saturating_sub(rows));
        self.selected = self.selected.min(total.saturating_sub(1));
    }

    /// Moves the keyboard's row by `delta`, scrolling it into view.
    pub fn move_selection(&mut self, delta: isize, total: usize, rows: usize) {
        if total == 0 {
            return;
        }
        self.selected = self.selected.saturating_add_signed(delta).min(total - 1);
        if self.selected < self.scroll {
            self.scroll = self.selected;
        } else if self.selected >= self.scroll + rows {
            self.scroll = self.selected + 1 - rows;
        }
    }

    /// The row that is lit, and that Enter chooses: the one under the
    /// pointer, else the keyboard's.
    #[must_use]
    pub fn lit(&self, hover: Option<Hit>) -> usize {
        match hover {
            Some(Hit::PickerRow(index) | Hit::BranchHistory(index) | Hit::BranchDelete(index)) => {
                index
            }
            _ => self.selected,
        }
    }

    /// Where the list's scrollbar runs on `screen`: beside its rows, in
    /// the frame's margin.
    #[must_use]
    pub fn track(&self, screen: Rect) -> Rect {
        let area = self.area(screen);
        let inner = area.inner(Margin::new(PAD_X, 1));
        let height = inner.height.saturating_sub(4);
        Rect::new(area.right().saturating_sub(2), inner.y + 2, 1, height)
    }

    /// How far the list of `total` rows is scrolled, `rows` of them shown.
    fn position(&self, total: usize, rows: usize) -> ScrollPosition {
        let as_rows = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
        ScrollPosition {
            total: as_rows(total),
            offset: as_rows(self.scroll),
            visible: as_rows(rows),
        }
    }

    /// A press on the scrollbar at screen row `row`: grabs the thumb where
    /// pressed, or jumps it there by its middle. Returns how far below the
    /// thumb's top it is held, for dragging; `None` without a thumb.
    pub fn grab(&mut self, row: u16, total: usize, screen: Rect) -> Option<u16> {
        let track = self.track(screen);
        let rows = usize::from(track.height);
        let thumb = scrollbar::thumb(track.height, self.position(total, rows))?;
        let at = row.saturating_sub(track.y);
        let grab = if thumb.contains(at) { at - thumb.start } else { thumb.len / 2 };
        self.drag(row, grab, total, screen);
        Some(grab)
    }

    /// Drags the thumb, held `grab` rows below its top, to screen row `row`.
    pub fn drag(&mut self, row: u16, grab: u16, total: usize, screen: Rect) {
        let track = self.track(screen);
        let rows = usize::from(track.height);
        let top = i32::from(row) - i32::from(track.y) - i32::from(grab);
        let offset = scrollbar::offset_at(track.height, self.position(total, rows), top);
        let offset = usize::try_from(offset).unwrap_or(usize::MAX);
        let delta = isize::try_from(offset).unwrap_or(isize::MAX)
            - isize::try_from(self.scroll).unwrap_or(isize::MAX);
        self.scroll_by(delta, total, rows);
    }

    /// Starts over at the top, e.g. after the search changed.
    pub fn reset(&mut self) {
        self.scroll = 0;
        self.selected = 0;
    }
}

/// Draws the picker; returns where the search field's cursor is.
pub fn render(
    picker: &Picker,
    screen: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Position> {
    hits.add(screen, Hit::Backdrop);
    let area = picker.area(screen);
    let inner = area.inner(Margin::new(PAD_X, 1));
    let title = match &picker.of {
        Choice::NewTab(project) => {
            let name = ctx.state.workspace.project(*project).map_or("", |p| p.name.as_str());
            format!("New tab · {name}")
        }
        Choice::Branch(choice) => branches::title(choice),
        Choice::PluginCommand(_) => "Plugin commands".to_owned(),
    };
    let title_style = Style::new().add_modifier(Modifier::BOLD);
    let border = ctx.theme.float_border;
    floating_card(buf, area, (&title, inner.x, title_style), border, ctx.theme.surface);
    hits.add(area, Hit::Overlay);
    hits.add(Rect { height: 1, ..area }, Hit::MoveHandle(Movable::Picker));
    if let Choice::Branch(choice) = &picker.of {
        branches::fetch_button(choice, area, buf, ctx, hits);
    }
    if inner.height < 4 {
        return None;
    }
    let cursor = search_field(picker, Rect { height: 1, ..inner }, buf, ctx);

    let entries = picker.entries(ctx);
    let list = Rect { y: inner.y + 2, height: inner.height.saturating_sub(4), ..inner };
    if entries.is_empty() {
        let text = match &picker.of {
            // Only a search finds nothing: a terminal is always offered.
            Choice::NewTab(_) => "No sessions match the search",
            Choice::Branch(BranchChoice { branches: None, .. }) => "Listing branches…",
            Choice::Branch(_) => "No branches match the search",
            Choice::PluginCommand(_) => "No commands match the search",
        };
        put(buf, list.x + 2, list.y, text, ctx.theme.muted, list.right());
        return Some(cursor);
    }
    let columns = match &picker.of {
        Choice::NewTab(project) => {
            Columns::of(ctx.state.sessions.of(*project), ctx.sync.versions(*project))
        }
        Choice::Branch(_) | Choice::PluginCommand(_) => Columns { agent: 0, branch: 0 },
    };
    let outside = ctx.theme.surface_color();
    let highlighted = picker.lit(ctx.hover);
    let visible = entries.iter().enumerate().skip(picker.scroll).take(usize::from(list.height));
    for (row_y, (index, entry)) in (list.y..).zip(visible) {
        let row = Rect::new(list.x, row_y, list.width, 1);
        if index == highlighted {
            fill_rounded(buf, row, ctx.theme.highlight, outside);
        }
        match entry {
            Entry::NewTab(NewTab::Resume(session)) => {
                session_row(row, session, columns, buf, ctx);
            }
            Entry::Synced(version) => synced_row(row, version, columns, buf, ctx),
            Entry::NewTab(entry) => {
                let (icon, label) = entry.label(ctx.theme.icons);
                start_row(row, icon, &label, buf, ctx);
            }
            Entry::Branch(place, branch) => branches::row(row, *place, branch, buf, ctx),
            Entry::PluginCommand(plugin, command) => {
                let key = ctx.plugin_keys.label_of(&plugin.id, &command.id);
                command_row(row, plugin, &command.title, key, buf, ctx);
            }
            Entry::PluginView(_, info) if matches!(picker.of, Choice::NewTab(_)) => {
                start_row(row, ctx.theme.icons.plugin, &info.title, buf, ctx);
            }
            Entry::PluginView(plugin, info) => {
                command_row(row, plugin, &format!("Open {}", info.title), None, buf, ctx);
            }
            Entry::ManagePlugins => {
                let x = row.x + 1 + COMMAND_TILE;
                put(buf, row.x + 2, row.y, ctx.theme.icons.plugin, ctx.theme.muted, row.right());
                put(buf, x, row.y, MANAGE, ctx.theme.secondary, row.right());
            }
            Entry::NewBranch(name) => {
                let current = match &picker.of {
                    Choice::Branch(choice) => choice.branches.as_ref(),
                    Choice::NewTab(_) | Choice::PluginCommand(_) => None,
                };
                let current = current.and_then(|branches| branches.current.as_deref());
                branches::new_branch_row(row, name, current, buf, ctx);
            }
        }
        if index == highlighted {
            lift_text(buf, row, ctx.theme.highlight);
        }
        hits.add(row, Hit::PickerRow(index));
        // The lit branch's own buttons, over its row's end.
        if index == highlighted
            && let Entry::Branch(place, _) = entry
        {
            branches::row_buttons(row, index, *place, buf, ctx, hits);
        }
    }

    list_track(picker, (entries.len(), usize::from(list.height)), screen, buf, ctx, hits);

    let footer = footer(picker, &entries, usize::from(list.height));
    put(buf, inner.x + 2, inner.bottom() - 1, &footer, ctx.theme.muted, inner.right());
    Some(cursor)
}

/// The scrollbar, where not all `total` rows fit.
fn list_track(
    picker: &Picker,
    (total, rows): (usize, usize),
    screen: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let track = picker.track(screen);
    let position = picker.position(total, rows);
    if let Some(thumb) = scrollbar::thumb(track.height, position) {
        let hovered = ctx.hovered(Hit::PickerScrollbar);
        let style = if hovered { ctx.theme.border_active } else { ctx.theme.border };
        for y in track.y + thumb.start..track.y + thumb.start + thumb.len {
            put(buf, track.x, y, "┃", style, track.right());
        }
        hits.add(track, Hit::PickerScrollbar);
    }
}

/// What can be opened anew: its icon and its name.
fn start_row(row: Rect, icon: &str, label: &str, buf: &mut Buffer, ctx: &ViewContext<'_>) {
    let style = Style::new().fg(ctx.theme.accent);
    put(buf, row.x + 2, row.y, icon, style, row.right());
    put(buf, row.x + 5, row.y, label, style, row.right());
}

/// The versions among `versions` that match `query`, by their title,
/// computer, branch and agent.
fn synced<'a>(
    versions: &'a [SyncedVersion],
    query: &str,
) -> impl Iterator<Item = &'a SyncedVersion> + use<'a> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    versions.iter().filter(move |version| {
        let text = format!(
            "{} {} {} {}",
            super::sync::title(version),
            version.computer,
            version.branch.as_deref().unwrap_or_default(),
            version.agent.name()
        )
        .to_lowercase();
        words.iter().all(|word| text.contains(word.as_str()))
    })
}

/// Whether `text` has every word of `query`.
fn matches_all(text: &str, query: &str) -> bool {
    let text = text.to_lowercase();
    query.split_whitespace().all(|word| text.contains(&word.to_lowercase()))
}

/// The commands of plugins that match `query`, by their title and plugin. One
/// for files alone needs a file, which only its menu knows.
fn plugin_commands<'a>(
    ctx: &ViewContext<'a>,
    at: &PluginTarget,
    query: &str,
) -> impl Iterator<Item = Entry<'a>> + use<'a> {
    let has_file = at.file.is_some();
    let query = query.to_owned();
    ctx.plugins.commands().filter_map(move |(plugin, command)| {
        let listed = (has_file || command.menus != [PluginMenu::File])
            && matches_all(&format!("{} {}", command.title, plugin.about.name), &query);
        listed.then_some(Entry::PluginCommand(plugin, command))
    })
}

/// The views of plugins that match `query`: those shown in `place`, or all.
fn plugin_views<'a>(
    ctx: &ViewContext<'a>,
    place: Option<PluginPlace>,
    query: &str,
) -> impl Iterator<Item = Entry<'a>> + use<'a> {
    let query = query.to_owned();
    let plugins = ctx.plugins;
    let places = [PluginPlace::Panel, PluginPlace::Tab].into_iter();
    let places = places.filter(move |one| place.is_none_or(|place| place == *one));
    places.flat_map(move |place| plugins.views(place)).filter_map(move |(plugin, info)| {
        let listed = matches_all(&format!("Open {} {}", info.title, plugin.about.name), &query);
        listed.then_some(Entry::PluginView(plugin, info))
    })
}

/// The rows of the branches matching `query`: making a new one first
/// while not searching; else last, named like the search, unless a local
/// branch has that name.
fn branch_entries<'a>(branches: &'a Branches, query: &'a str) -> Vec<Entry<'a>> {
    let listed = branches.listed(query).into_iter();
    let listed = listed.map(|(place, branch)| Entry::Branch(place, branch));
    let name = query.trim();
    if name.is_empty() {
        iter::once(Entry::NewBranch("")).chain(listed).collect()
    } else if branches.local.iter().any(|branch| branch.name == name) {
        listed.collect()
    } else {
        listed.chain(iter::once(Entry::NewBranch(name))).collect()
    }
}

/// How much there is, and how to get at the rest, or what keys do: below
/// the list, which shows `rows` of the `entries` at once.
fn footer(picker: &Picker, entries: &[Entry<'_>], rows: usize) -> String {
    let (counted, one, many) = match &picker.of {
        Choice::NewTab(_) => {
            let sessions = entries
                .iter()
                .filter(|e| matches!(e, Entry::NewTab(NewTab::Resume(_)) | Entry::Synced(_)));
            (sessions.count(), "session", "sessions")
        }
        Choice::Branch(_) => {
            let branches = entries.iter().filter(|e| matches!(e, Entry::Branch(..)));
            (branches.count(), "branch", "branches")
        }
        Choice::PluginCommand(_) => {
            let commands = entries.iter().filter(|e| !matches!(e, Entry::ManagePlugins));
            (commands.count(), "command", "commands")
        }
    };
    let counted = format!("{counted} {}", if counted == 1 { one } else { many });
    match &picker.of {
        Choice::Branch(_) => format!("{counted} · Ctrl+L history · Del delete"),
        Choice::NewTab(_) if entries.len() > rows => {
            format!("{counted} · scroll for more, or type to search")
        }
        Choice::NewTab(_) | Choice::PluginCommand(_) => counted,
    }
}

/// The search field, like a row of the list so its text lines up; returns
/// where its cursor is.
fn search_field(picker: &Picker, row: Rect, buf: &mut Buffer, ctx: &ViewContext<'_>) -> Position {
    let field = Style::new().bg(ctx.theme.active.bg.unwrap_or_default());
    fill_row(buf, row, field);
    round_ends(buf, row, ctx.theme.surface_color());
    put(buf, row.x + 2, row.y, ctx.theme.icons.search, ctx.theme.muted, row.right());
    let text = Rect { x: row.x + 5, width: row.width.saturating_sub(7), ..row };
    if picker.query.value().is_empty() {
        let hint = match picker.of {
            Choice::NewTab(_) => "Search sessions",
            Choice::Branch(_) => "Search branches",
            Choice::PluginCommand(_) => "Search commands",
        };
        put(buf, text.x, text.y, hint, ctx.theme.muted, text.right());
        Position::new(text.x, text.y)
    } else {
        picker.query.render(text, buf, field)
    }
}

/// Widest a branch name gets in the list.
const BRANCH_WIDTH: usize = 24;
/// Columns of the time ("59 min ago") and of the size ("1023.9KB").
const WHEN_WIDTH: u16 = 10;
const SIZE_WIDTH: u16 = 8;
/// Columns the title keeps before the agent and branch columns give way.
const MIN_TITLE: u16 = 16;

/// Widths of the detail columns, so they line up from row to row.
#[derive(Debug, Clone, Copy)]
struct Columns {
    /// Zero where all sessions are of one agent, which then goes unnamed.
    agent: u16,
    branch: u16,
}

impl Columns {
    /// Of the rows of `sessions` and of the `synced` versions.
    fn of(sessions: &[AgentSession], synced: &[SyncedVersion]) -> Self {
        let rows = || {
            let saved = sessions.iter().map(|s| (s.agent, s.branch.as_deref()));
            saved.chain(synced.iter().map(|v| (v.agent, v.branch.as_deref())))
        };
        let first = rows().next().map(|(agent, _)| agent);
        let mixed = rows().any(|(agent, _)| Some(agent) != first);
        let agent = rows().map(|(agent, _)| text_width(agent.name())).max().filter(|_| mixed);
        let branch = rows()
            .filter_map(|(_, branch)| branch)
            .map(|branch| text_width(&truncate(branch, BRANCH_WIDTH)) + 2)
            .max();
        Self { agent: agent.unwrap_or(0), branch: branch.unwrap_or(0) }
    }
}

/// A saved session: its title on the left; when it was last active (or
/// that it is open), its size, branch and agent in columns on the right.
fn session_row(
    row: Rect,
    session: &AgentSession,
    columns: Columns,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    let mut text = Row::new(row, row.x + 2, row.right().saturating_sub(2)).min_label(MIN_TITLE);
    let muted = ctx.theme.muted;
    if ctx.state.pane_of(session).is_some() {
        let open = Style::new().fg(ctx.theme.accent);
        text.column(buf, WHEN_WIDTH, "open", open, Align::Right);
    } else {
        text.column(buf, WHEN_WIDTH, &ago(ctx.now, session.updated), muted, Align::Right);
    }
    // Agents that keep sessions in a database tell no size.
    let size = if session.size > 0 { file_size(session.size) } else { String::new() };
    text.column(buf, SIZE_WIDTH, &size, muted, Align::Right);
    if columns.branch > 0 {
        let branch = session
            .branch
            .as_deref()
            .map(|branch| ctx.branch_label(&truncate(branch, BRANCH_WIDTH)));
        text.column(buf, columns.branch, &branch.unwrap_or_default(), muted, Align::Left);
    }
    if columns.agent > 0 {
        text.column(buf, columns.agent, session.agent.name(), muted, Align::Left);
    }
    text.label(buf, &session.title, Style::new());
}

/// Columns of a command's key ("Ctrl+Shift+T").
const KEY_WIDTH: u16 = 12;
/// Columns of a plugin's tile and the space after it.
const COMMAND_TILE: u16 = 4;

/// A plugin's command: its title, then its plugin and its key in columns.
fn command_row(
    row: Rect,
    plugin: &Plugin,
    title: &str,
    key: Option<&str>,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    let (badge, style) = plugin_tile(&plugin.id, &plugin.about.name, ctx);
    put(buf, row.x + 1, row.y, &badge, style, row.right());
    let (x, right) = (row.x + 1 + COMMAND_TILE, row.right().saturating_sub(2));
    let mut text = Row::new(row, x, right).min_label(MIN_TITLE);
    text.column(buf, KEY_WIDTH, key.unwrap_or_default(), ctx.theme.muted, Align::Right);
    let names = ctx.plugins.plugins.iter().map(|plugin| text_width(&plugin.about.name));
    text.column(buf, names.max().unwrap_or(0), &plugin.about.name, ctx.theme.muted, Align::Left);
    text.label(buf, title, Style::new());
}

/// A version synced elsewhere, laid out like a saved session: the sync
/// icon and its title; when, and where it was synced, its branch and
/// agent in the columns. `newer` where it went on elsewhere.
fn synced_row(
    row: Rect,
    version: &SyncedVersion,
    columns: Columns,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    let accent = Style::new().fg(ctx.theme.accent);
    put(buf, row.x + 2, row.y, ctx.theme.icons.sync, accent, row.right());
    let mut text = Row::new(row, row.x + 5, row.right().saturating_sub(2)).min_label(MIN_TITLE);
    let muted = ctx.theme.muted;
    if version.newer {
        text.column(buf, WHEN_WIDTH, "newer", accent, Align::Right);
    } else {
        text.column(buf, WHEN_WIDTH, &ago(ctx.now, version.at), muted, Align::Right);
    }
    text.column(
        buf,
        SIZE_WIDTH,
        &truncate(&version.computer, usize::from(SIZE_WIDTH)),
        muted,
        Align::Right,
    );
    if columns.branch > 0 {
        let branch = version
            .branch
            .as_deref()
            .map(|branch| ctx.branch_label(&truncate(branch, BRANCH_WIDTH)));
        text.column(buf, columns.branch, &branch.unwrap_or_default(), muted, Align::Left);
    }
    if columns.agent > 0 {
        text.column(buf, columns.agent, version.agent.name(), muted, Align::Left);
    }
    text.label(buf, super::sync::title(version), Style::new());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_branch_is_offered_first_or_named_like_the_search() {
        let branch = |name: &str| Branch { name: name.into(), ..Branch::default() };
        let branches = Branches {
            current: Some("main".into()),
            local: vec![branch("main"), branch("dev")],
            ..Branches::default()
        };
        let rows = |query| -> Vec<String> {
            branch_entries(&branches, query)
                .iter()
                .map(|entry| match entry {
                    Entry::NewBranch(name) => format!("new {name}"),
                    Entry::Branch(_, branch) => branch.name.clone(),
                    _ => unreachable!(),
                })
                .collect()
        };
        assert_eq!(rows(""), ["new ", "main", "dev"]);
        // Enter takes the first match; making one named so comes last.
        assert_eq!(rows("de"), ["dev", "new de"]);
        assert_eq!(rows("dev"), ["dev"]);
        assert_eq!(super::branches::suggested_name("fix  login bug"), "fix-login-bug");
        let hints: Vec<_> = branch_entries(&branches, "").iter().map(Entry::hint).collect();
        assert_eq!(hints, [None, None, Some("Switch to this branch")]);
    }

    #[test]
    fn the_keyboard_row_stays_in_view() {
        let mut picker = Picker::new_tab(ProjectId::new());
        picker.move_selection(5, 20, 3);
        assert_eq!((picker.selected, picker.scroll), (5, 3));
        picker.move_selection(-5, 20, 3);
        assert_eq!((picker.selected, picker.scroll), (0, 0));
        picker.scroll_by(100, 20, 3);
        assert_eq!(picker.scroll, 17);
        // The wheel takes the keyboard's row along, so Enter never
        // chooses a row out of sight.
        assert_eq!(picker.selected, 17);
        assert_eq!(picker.lit(Some(Hit::PickerRow(18))), 18);
        picker.clamp(4, 3);
        assert_eq!((picker.selected, picker.scroll), (3, 1));
    }

    #[test]
    fn the_scrollbar_thumb_drags_the_list_along() {
        let screen = Rect::new(0, 0, 120, 40);
        let mut picker = Picker::new_tab(ProjectId::new());
        let track = picker.track(screen);
        let rows = usize::from(track.height);
        // Pressed at the bottom of the track: the end shows.
        let grab = picker.grab(track.bottom() - 1, 100, screen).unwrap();
        assert_eq!(picker.scroll, 100 - rows);
        assert!(picker.selected >= picker.scroll);
        // Dragged back to the top.
        picker.drag(track.y, grab, 100, screen);
        assert_eq!(picker.scroll, 0);
        // Nothing to scroll: no thumb to grab.
        assert_eq!(picker.grab(track.y, rows, screen), None);
    }
}
