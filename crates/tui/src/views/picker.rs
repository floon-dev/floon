//! A picker over the terminals: for a new tab of a project, a terminal, a
//! coding agent or one of its saved sessions to continue; or a branch of a
//! repository to switch to, look through or delete, or a new one to make;
//! something a plugin does; a panel of the sidebars; or the folder of a project.
//! A search narrows long lists; the wheel scrolls.

use std::{iter, path::PathBuf};

use model::{Panel, ProjectId};
use protocol::{
    AgentSession, Branch, BranchPlace, Branches, Command, FoundFolder, GitRequest, Plugin,
    PluginPlace, PluginTarget, PluginViewInfo, SyncedVersion,
};
use ratatui::{
    buffer::Buffer,
    layout::{Margin, Position, Rect},
    style::{Modifier, Style},
};
use screen::ScrollPosition;

use super::{
    Align, Row, ViewContext, ago, branches, centered,
    dialog::Dialog,
    file_size, fill_rounded, fill_row, floating_card,
    folder_list::FolderChoice,
    lift_text,
    new_tab::NewTab,
    panels::list::{self as panel_list, PanelChoice},
    placement::Offset,
    plugin_list::{self, PluginChoice},
    put, round_ends, text_width, truncate,
};
use crate::{
    actions::Action,
    hit::{Hit, HitMap, Movable},
    plugin_uses::PluginStart,
    widgets::{TextInput, scrollbar},
};

/// Widest the picker gets.
const MAX_WIDTH: u16 = 112;
/// Most rows of the list shown at once.
const MAX_ROWS: u16 = 14;
/// Columns of the list of plugins, and its fewest rows: a search finds more
/// than shows at first.
const PLUGINS_WIDTH: u16 = 84;
const MIN_ROWS: u16 = 8;
/// Columns and rows of the list of folders, which stays as large while
/// other folders are found.
const FOLDERS_SIZE: (u16, u16) = (84, 12);
/// Rows over the list: the search field and the blank or line below it.
const SEARCH: u16 = 2;
/// Rows of the footer, with the blank above it.
const FOOTER: u16 = 2;
/// Rows of the frame.
const FRAME: u16 = 2;
/// Rows of an entry below the list, with the line that sets it apart.
const BELOW: u16 = 2;
/// Columns between the frame and the content.
const PAD_X: u16 = 2;

/// What a picker chooses.
#[derive(Debug, Clone, PartialEq)]
pub enum Choice {
    /// How to start a new tab of the project.
    NewTab(ProjectId),
    /// A branch of the repository to switch to.
    Branch(BranchChoice),
    /// Something a plugin does.
    Plugins(PluginChoice),
    /// A panel to open, and where.
    Panels(PanelChoice),
    /// The folder of a project.
    Folder(FolderChoice),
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
    /// Opens or runs something of a plugin.
    PluginStart(PluginStart<'a>),
    /// A plugin: what it does, or the one thing it does.
    Plugin(&'a Plugin),
    /// Opens the Plugins dialog, for the plugin that needs the user.
    PluginNeeds(&'a Plugin),
    /// Opens the Plugins dialog.
    ManagePlugins,
    /// Lists what the plugins do for the project.
    AllPlugins,
    /// One of floon's own panels.
    Panel(&'static Panel),
    PluginPanel(&'a Plugin, &'a PluginViewInfo),
    /// Gives every project the panels that show.
    PanelsEverywhere,
    /// A folder, and the project that has it.
    Folder(&'a FoundFolder, Option<ProjectId>),
    /// Makes the folder that was typed.
    NewFolder(&'a str),
    /// Over the rows that follow.
    Heading(&'static str),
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
            | Self::PluginStart(_)
            | Self::Plugin(_)
            | Self::PluginNeeds(_)
            | Self::ManagePlugins
            | Self::AllPlugins
            | Self::Panel(_)
            | Self::PluginPanel(..)
            | Self::Folder(..)
            | Self::NewFolder(_)
            | Self::Heading(_) => None,
            Self::Synced(_) => Some("Continue it here"),
            Self::PanelsEverywhere => Some("Each can still change later"),
            Self::Branch(_, branch) if branch.remote.is_some() => {
                Some("Check out as a local branch")
            }
            Self::Branch(..) => Some("Switch to this branch"),
        }
    }

    /// Whether it can be chosen.
    #[must_use]
    pub fn is_choice(&self) -> bool {
        !matches!(self, Self::Heading(_))
    }

    /// The plugin it is of.
    pub(super) fn plugin(&self) -> Option<&Plugin> {
        match self {
            Self::PluginStart(start) => Some(start.plugin()),
            Self::PluginPanel(plugin, _) | Self::Plugin(plugin) | Self::PluginNeeds(plugin) => {
                Some(plugin)
            }
            _ => None,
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

    /// What the user's plugins do, to do it for `at`; as large as that needs.
    #[must_use]
    pub fn plugins(at: PluginTarget, ctx: &ViewContext<'_>) -> Self {
        let of = Choice::Plugins(PluginChoice { at, inside: None });
        Self::sized(of, PLUGINS_WIDTH, MIN_ROWS, ctx)
    }

    /// All panels, to open one as `choice` says.
    #[must_use]
    pub fn panels(choice: PanelChoice, width: u16, ctx: &ViewContext<'_>) -> Self {
        Self::sized(Choice::Panels(choice), width, 1, ctx)
    }

    /// The folders for a new project, or for `project` to move to.
    #[must_use]
    pub fn folders(project: Option<ProjectId>) -> Self {
        let of = Choice::Folder(FolderChoice::new(project));
        Self { size: FOLDERS_SIZE, ..Self::new(of) }
    }

    fn sized(of: Choice, width: u16, least: u16, ctx: &ViewContext<'_>) -> Self {
        let mut picker = Self::new(of);
        let choices: Vec<_> = picker.entries(ctx).iter().map(Entry::is_choice).collect();
        let listed = choices.len() - picker.below();
        let rows = u16::try_from(listed).unwrap_or(MAX_ROWS).saturating_add(picker.rows_below());
        picker.size = (width, rows.clamp(least, MAX_ROWS));
        picker.settle(true, &choices);
        picker
    }

    /// How many entries, the last ones, are not part of what scrolls: below
    /// it they are in sight however long the list is.
    fn below(&self) -> usize {
        match &self.of {
            Choice::Panels(choice) => usize::from(choice.offers_everywhere(self.query.value())),
            _ => 0,
        }
    }

    fn rows_below(&self) -> u16 {
        if self.below() == 0 { 0 } else { BELOW }
    }

    /// Whether it is a menu that hangs from a panel: its search field says
    /// what it lists, and its rows what they do, so it has no title and no
    /// footer.
    fn is_menu(&self) -> bool {
        matches!(self.of, Choice::Panels(_))
    }

    fn footer_rows(&self) -> u16 {
        if self.is_menu() { 0 } else { FOOTER }
    }

    /// Rows besides the list.
    fn chrome(&self) -> u16 {
        FRAME + SEARCH + self.rows_below() + self.footer_rows()
    }

    /// Goes on from a row that cannot be chosen to the next that can, or
    /// back where there is none.
    pub fn settle(&mut self, forward: bool, choices: &[bool]) {
        let can = |at: &usize| choices.get(*at).copied().unwrap_or(false);
        let after = || (self.selected..choices.len()).find(can);
        let before = || (0..=self.selected).rev().find(can);
        let to = if forward { after().or_else(before) } else { before().or_else(after) };
        let Some(to) = to else { return };
        self.selected = to;
        // With the heading over the first.
        if !choices[..to].contains(&true) && to < usize::from(self.size.1) {
            self.scroll = 0;
        }
    }

    /// Goes into `plugin`, for what it does.
    pub fn go_into(&mut self, plugin: Option<model::PluginId>) {
        if let Choice::Plugins(choice) = &mut self.of {
            choice.inside = plugin;
            self.query = TextInput::new("");
            self.reset();
        }
    }

    /// Makes room for `total` rows, as far as a list does.
    pub fn grow(&mut self, total: usize) {
        let rows = u16::try_from(total).unwrap_or(MAX_ROWS).min(MAX_ROWS);
        self.size.1 = self.size.1.max(rows);
    }

    /// Goes back to all plugins; gives the one it was in.
    pub fn go_back(&mut self) -> Option<model::PluginId> {
        let Choice::Plugins(choice) = &self.of else { return None };
        let inside = choice.inside.clone()?;
        self.go_into(None);
        Some(inside)
    }

    /// Whether a plugin was gone into, so Esc goes back.
    #[must_use]
    pub fn is_inside(&self) -> bool {
        matches!(&self.of, Choice::Plugins(choice) if choice.inside.is_some())
    }

    /// The row of `plugin` in the list of all.
    #[must_use]
    pub fn row_of(&self, plugin: &model::PluginId, ctx: &ViewContext<'_>) -> Option<usize> {
        let is_it = |entry: &Entry<'_>| matches!(entry, Entry::Plugin(one) if one.id == *plugin);
        self.entries(ctx).iter().position(is_it)
    }

    /// The plugin at `index` that has more behind it.
    #[must_use]
    pub fn plugin_at(&self, index: usize, ctx: &ViewContext<'_>) -> Option<model::PluginId> {
        match self.entries(ctx).get(index)? {
            Entry::Plugin(plugin) => Some(plugin.id.clone()),
            _ => None,
        }
    }

    /// The panel at `index`, if one is there.
    #[must_use]
    pub fn panel_at(&self, index: usize, ctx: &ViewContext<'_>) -> Option<Panel> {
        panel_list::panel_of(self.entries(ctx).get(index)?)
    }

    /// The branches it offers, if it offers branches.
    #[must_use]
    pub fn branch_choice(&mut self) -> Option<&mut BranchChoice> {
        match &mut self.of {
            Choice::Branch(choice) => Some(choice),
            _ => None,
        }
    }

    /// The folders it offers, if it offers folders.
    #[must_use]
    pub fn folder_choice(&mut self) -> Option<&mut FolderChoice> {
        match &mut self.of {
            Choice::Folder(choice) => Some(choice),
            _ => None,
        }
    }

    /// Whether Enter waits for what is typed to be answered: folders are
    /// listed for something typed before.
    pub fn keeps_enter(&mut self) -> bool {
        let Choice::Folder(choice) = &mut self.of else { return false };
        choice.enter = !choice.is_for(self.query.value().trim());
        choice.enter
    }

    /// The project it is about, if it is about one.
    #[must_use]
    pub fn project(&self) -> Option<ProjectId> {
        match &self.of {
            Choice::NewTab(project) => Some(*project),
            Choice::Folder(choice) => choice.project,
            Choice::Branch(_) | Choice::Plugins(_) | Choice::Panels(_) => None,
        }
    }

    /// The path of the folder at `index`, as the user would type it to look
    /// inside.
    #[must_use]
    pub fn path_inside(&self, index: usize, ctx: &ViewContext<'_>) -> Option<String> {
        match self.entries(ctx).get(index)? {
            Entry::Folder(folder, _) => Some(format!("{}/", folder.shown.trim_end_matches('/'))),
            _ => None,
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
                // One way to what plugins have, however many there are; a
                // search finds their pages here too.
                let searches = !query.trim().is_empty();
                let mut pages = plugin_pages(ctx, query).peekable();
                let all = (!searches && pages.peek().is_some()).then_some(Entry::AllPlugins);
                let pages = all.into_iter().chain(pages.filter(move |_| searches));
                starts.chain(pages).chain(synced).chain(found.map(Entry::NewTab)).collect()
            }
            Choice::Branch(choice) => {
                choice.branches.as_ref().map_or_else(Vec::new, |b| branch_entries(b, query))
            }
            Choice::Plugins(choice) => choice.entries(query, ctx),
            Choice::Panels(choice) => {
                let everywhere = choice.offers_everywhere(query);
                let mut entries = panel_list::entries(query, ctx);
                entries.extend(everywhere.then_some(Entry::PanelsEverywhere));
                entries
            }
            Choice::Folder(choice) => choice.entries(ctx),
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
        let entry = *self.entries(ctx).get(index)?;
        match &self.of {
            Choice::Plugins(choice) => choice.action(&entry),
            Choice::Panels(_) if matches!(entry, Entry::PanelsEverywhere) => {
                Some(Action::UsePanelsEverywhere)
            }
            Choice::Panels(choice) => panel_list::panel_of(&entry)
                .map(|panel| Action::OpenPanel { place: choice.place(&panel, ctx), panel }),
            Choice::NewTab(project) => match entry {
                Entry::PluginStart(start) => {
                    let project = Some(*project);
                    Some(start.action(&PluginTarget { project, ..PluginTarget::default() }))
                }
                Entry::AllPlugins => {
                    let project = Some(*project);
                    Some(Action::ListPlugins(PluginTarget { project, ..PluginTarget::default() }))
                }
                _ => None,
            },
            Choice::Branch(_) | Choice::Folder(_) => None,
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
        let height =
            (rows + FRAME + SEARCH + self.footer_rows()).min(screen.height.saturating_sub(4));
        match &self.of {
            Choice::Panels(PanelChoice { at, .. }) => {
                let x = at.x.min(screen.right().saturating_sub(width));
                let y = at.y.min(screen.bottom().saturating_sub(height));
                Rect::new(x, y, width, height)
            }
            _ => centered(screen, width, height),
        }
    }

    /// How many rows of the list show at once.
    #[must_use]
    pub fn rows(&self, screen: Rect) -> usize {
        usize::from(self.base_area(screen).height.saturating_sub(self.chrome()))
    }

    /// Scrolls the list by `delta` rows, within its `total`; the
    /// keyboard's row stays among the rows shown.
    pub fn scroll_by(&mut self, delta: isize, total: usize, rows: usize) {
        let total = total.saturating_sub(self.below());
        self.scroll = self.scroll.saturating_add_signed(delta).min(total.saturating_sub(rows));
        let last_shown = (self.scroll + rows).min(total).saturating_sub(1);
        self.selected = self.selected.clamp(self.scroll, last_shown.max(self.scroll));
    }

    /// Keeps the scroll position and the keyboard's row within a list that
    /// may have shrunk, e.g. after sessions were removed.
    pub fn clamp(&mut self, total: usize, rows: usize) {
        self.scroll = self.scroll.min((total - self.below().min(total)).saturating_sub(rows));
        self.selected = self.selected.min(total.saturating_sub(1));
    }

    /// Moves the keyboard's row by `delta`, scrolling it into view.
    pub fn move_selection(&mut self, delta: isize, total: usize, rows: usize) {
        if total == 0 {
            return;
        }
        self.selected = self.selected.saturating_add_signed(delta).min(total - 1);
        let listed = self.selected.min(total.saturating_sub(self.below() + 1));
        if listed < self.scroll {
            self.scroll = listed;
        } else if listed >= self.scroll + rows {
            self.scroll = listed + 1 - rows;
        }
    }

    /// The row that is lit, and that Enter chooses: the one under the
    /// pointer, else the keyboard's.
    #[must_use]
    pub fn lit(&self, hover: Option<Hit>) -> usize {
        match hover {
            Some(
                Hit::PickerRow(index)
                | Hit::PanelRowAdd(index)
                | Hit::BranchHistory(index)
                | Hit::BranchDelete(index)
                | Hit::LookInside(index),
            ) => index,
            _ => self.selected,
        }
    }

    /// Where the list's scrollbar runs on `screen`: beside its rows, in
    /// the frame's margin.
    #[must_use]
    pub fn track(&self, screen: Rect) -> Rect {
        let area = self.area(screen);
        let inner = area.inner(Margin::new(PAD_X, 1));
        let height = area.height.saturating_sub(self.chrome());
        Rect::new(area.right().saturating_sub(2), inner.y + SEARCH, 1, height)
    }

    /// How far the list of `total` rows is scrolled, `rows` of them shown.
    fn position(&self, total: usize, rows: usize) -> ScrollPosition {
        let as_rows = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
        ScrollPosition {
            total: as_rows(total.saturating_sub(self.below())),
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

/// Draws the picker; returns where the search field's cursor is, if it has
/// one.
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
    let title = title(picker, ctx);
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
    let field = Rect { height: 1, ..inner };
    let cursor = Some(search_field(picker, field, buf, ctx));

    if picker.is_menu() {
        rule(field, field.bottom(), buf, ctx);
    }

    let entries = picker.entries(ctx);
    let height = area.height.saturating_sub(picker.chrome());
    let list = Rect { y: inner.y + SEARCH, height, ..inner };
    if entries.is_empty() {
        let text = nothing(picker);
        let start = if picker.is_menu() { panel_list::TEXT } else { 2 };
        put(buf, list.x + start, list.y, text, ctx.theme.muted, list.right());
        // Below the plugins is the way to turn one on.
        if !matches!(picker.of, Choice::Plugins(_)) {
            return cursor;
        }
    }
    let columns = match &picker.of {
        Choice::NewTab(project) => {
            Columns::of(ctx.state.sessions.of(*project), ctx.sync.versions(*project))
        }
        _ => Columns { agent: 0, branch: 0 },
    };
    let outside = ctx.theme.surface_color();
    let highlighted = picker.lit(ctx.hover);
    let listed = entries.len() - picker.below();
    let rows = || entries.iter().enumerate();
    let visible = rows().take(listed).skip(picker.scroll).take(usize::from(list.height));
    let below = (list.bottom() + BELOW - 1..).zip(rows().skip(listed));
    let visible = (list.y..).zip(visible).chain(below);
    if picker.below() > 0 {
        rule(list, list.bottom(), buf, ctx);
    }
    for (row_y, (index, entry)) in visible {
        let row = Rect::new(list.x, row_y, list.width, 1);
        if index == highlighted {
            fill_rounded(buf, row, ctx.theme.highlight, outside);
        }
        entry_row(picker, row, (entry, index == highlighted), columns, buf, ctx);
        if index == highlighted {
            lift_text(buf, row, ctx.theme.highlight);
        }
        if entry.is_choice() {
            hits.add(row, Hit::PickerRow(index));
        }
        if index == highlighted {
            lit_buttons(picker, row, (index, entry), buf, ctx, hits);
        }
    }

    list_track(picker, (entries.len(), usize::from(list.height)), screen, buf, ctx, hits);

    if picker.is_menu() {
        return cursor;
    }
    let footer = footer(picker, &entries, usize::from(list.height), ctx);
    let line = Rect { y: inner.bottom() - 1, height: 1, ..inner };
    let end = match picker.of {
        Choice::Plugins(_) => PluginChoice::manage_button(line, buf, ctx, hits).saturating_sub(2),
        _ => line.right(),
    };
    put(buf, line.x + 2, line.y, &footer, ctx.theme.muted, end);
    cursor
}

/// A line at `y` between what is in `area`.
fn rule(area: Rect, y: u16, buf: &mut Buffer, ctx: &ViewContext<'_>) {
    let line = "─".repeat(usize::from(area.width));
    put(buf, area.x, y, &line, ctx.theme.border, area.right());
}

/// One row: what `entry` is, in the way this picker lists it.
fn entry_row(
    picker: &Picker,
    row: Rect,
    (entry, is_lit): (&Entry<'_>, bool),
    columns: Columns,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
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
        Entry::Folder(folder, of) => {
            if let Choice::Folder(choice) = &picker.of {
                choice.row(row, folder, *of, buf, ctx);
            }
        }
        Entry::NewFolder(shown) => FolderChoice::new_row(row, shown, buf, ctx),
        Entry::PluginStart(PluginStart::View(_, info))
            if matches!(picker.of, Choice::NewTab(_)) =>
        {
            start_row(row, ctx.theme.icons.plugin, &info.title, buf, ctx);
        }
        Entry::AllPlugins => {
            start_row(row, ctx.theme.icons.plugin, plugin_list::NAME, buf, ctx);
        }
        Entry::PanelsEverywhere => panel_list::everywhere_row(row, buf),
        _ if let Choice::Panels(choice) = &picker.of => {
            let choice = (choice, picker.query.value());
            panel_list::row(row, (entry, is_lit), choice, buf, ctx);
        }
        Entry::PluginStart(_)
        | Entry::Plugin(_)
        | Entry::PluginNeeds(_)
        | Entry::ManagePlugins
        | Entry::Panel(_)
        | Entry::PluginPanel(..)
        | Entry::Heading(_) => {
            if let Choice::Plugins(choice) = &picker.of {
                choice.row(row, entry, buf, ctx);
            }
        }
        Entry::NewBranch(name) => {
            let current = match &picker.of {
                Choice::Branch(choice) => choice.branches.as_ref(),
                _ => None,
            };
            let current = current.and_then(|branches| branches.current.as_deref());
            branches::new_branch_row(row, name, current, buf, ctx);
        }
    }
}

/// The lit row's own buttons, over its end.
fn lit_buttons(
    picker: &Picker,
    row: Rect,
    (index, entry): (usize, &Entry<'_>),
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    match entry {
        Entry::Branch(place, _) => branches::row_buttons(row, index, *place, buf, ctx, hits),
        Entry::Panel(_) | Entry::PluginPanel(..) => {
            if let Choice::Panels(choice) = &picker.of {
                panel_list::row_button(row, (index, entry), choice, buf, ctx, hits);
            }
        }
        Entry::Folder(..) => FolderChoice::row_button(row, index, buf, ctx, hits),
        _ => {}
    }
}

fn title(picker: &Picker, ctx: &ViewContext<'_>) -> String {
    match &picker.of {
        Choice::NewTab(project) => {
            let name = ctx.state.workspace.project(*project).map_or("", |p| p.name.as_str());
            format!("New tab · {name}")
        }
        Choice::Branch(choice) => branches::title(choice),
        Choice::Plugins(choice) => choice.title(ctx),
        Choice::Panels(_) => String::new(),
        Choice::Folder(choice) => choice.title(ctx),
    }
}

/// What an empty list says.
fn nothing(picker: &Picker) -> &'static str {
    match &picker.of {
        // Only a search finds nothing: a terminal is always offered.
        Choice::NewTab(_) => "No sessions match the search",
        Choice::Branch(BranchChoice { branches: None, .. }) => "Listing branches…",
        Choice::Branch(_) => "No branches match the search",
        Choice::Plugins(_) if picker.query.value().is_empty() => "None of your plugins is on",
        Choice::Plugins(_) => "Nothing found in your plugins",
        Choice::Panels(_) => "No panels match the search",
        Choice::Folder(choice) => choice.nothing(picker.query.value()),
    }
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
pub(super) fn matches_all(text: &str, query: &str) -> bool {
    let text = text.to_lowercase();
    query.split_whitespace().all(|word| text.contains(&word.to_lowercase()))
}

/// The pages of plugins that match `query`.
fn plugin_pages<'a>(
    ctx: &ViewContext<'a>,
    query: &str,
) -> impl Iterator<Item = Entry<'a>> + use<'a> {
    let query = query.to_owned();
    ctx.plugins.views(PluginPlace::Tab).filter_map(move |(plugin, info)| {
        let start = PluginStart::View(plugin, info);
        let text = format!("{} {}", start.title(), plugin.about.name);
        matches_all(&text, &query).then_some(Entry::PluginStart(start))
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
fn footer(picker: &Picker, entries: &[Entry<'_>], rows: usize, ctx: &ViewContext<'_>) -> String {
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
        Choice::Plugins(choice) => return choice.footer(picker.query.value(), entries),
        Choice::Panels(_) => return String::new(),
        Choice::Folder(choice) => {
            return choice.footer(entries.get(picker.lit(ctx.hover))).to_owned();
        }
    };
    let counted = format!("{counted} {}", if counted == 1 { one } else { many });
    match &picker.of {
        Choice::Branch(_) => format!("{counted} · Ctrl+L history · Del delete"),
        Choice::NewTab(_) if entries.len() > rows => {
            format!("{counted} · scroll for more, or type to search")
        }
        _ => counted,
    }
}

/// The search field, like a row of the list so its text lines up; returns
/// where its cursor is.
fn search_field(picker: &Picker, row: Rect, buf: &mut Buffer, ctx: &ViewContext<'_>) -> Position {
    let field = Style::new().bg(ctx.theme.active.bg.unwrap_or_default());
    // A menu has a line below it instead.
    let (field, sign, start) = if picker.is_menu() {
        (ctx.theme.surface, panel_list::SIGN, panel_list::TEXT)
    } else {
        fill_row(buf, row, field);
        round_ends(buf, row, ctx.theme.surface_color());
        (field, 2, 5)
    };
    put(buf, row.x + sign, row.y, ctx.theme.icons.search, ctx.theme.muted, row.right());
    let text = Rect { x: row.x + start, width: row.width.saturating_sub(start + 2), ..row };
    if picker.query.value().is_empty() {
        let hint = match &picker.of {
            Choice::NewTab(_) => "Search sessions",
            Choice::Branch(_) => "Search branches",
            Choice::Plugins(choice) if choice.inside.is_some() => "Search this plugin",
            Choice::Plugins(_) => "Search plugins and what they do",
            Choice::Panels(_) => "Search panels",
            Choice::Folder(_) => "Name or path of a folder",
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
        let agent = rows().map(|(agent, _)| text_width(agent.name())).max();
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
