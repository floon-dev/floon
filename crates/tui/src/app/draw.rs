//! Drawing a frame: the views in order, overlays and their animations,
//! and what the outer terminal learns from it (pane sizes, cursor shape).

use std::{
    borrow::Cow,
    io::stdout,
    time::{Duration, Instant},
};

use crossterm::{cursor::SetCursorStyle, execute};
use model::SidebarSide;
use protocol::{Command, GitStatus, PaneInput, Snapshot, Status};
use ratatui::layout::Rect;
use screen::{CursorShape, GridSize};

use super::{App, Drag, Hint, SPINNER_FRAME, Shown};
use crate::{
    Result,
    animation::Anim,
    geometry::ScreenLayout,
    hit::{GitCount, Hit, HitMap, PluginHit, PluginSpot, ShellButton},
    screen_guard::ScreenGuard,
    sheets::SheetView,
    views::{self, ViewContext, diff_view::DiffViewer, empty::Starters},
};

/// How long the pointer rests on an element before its tooltip shows.
const TOOLTIP_DELAY: Duration = Duration::from_millis(600);

impl App {
    /// Whether any agent works, so the spinner needs frames.
    pub(super) fn agent_working(&self) -> bool {
        !self.snapshot().panes_with(Status::Working).is_empty()
    }

    /// When the tooltip of the hovered element shows, if it has one. Over
    /// overlays too: the element hovered is the topmost, and an overlay's
    /// backdrop has no tooltip.
    pub(super) fn tooltip_due(&self) -> Option<Instant> {
        if self.drag.is_some() {
            return None;
        }
        self.hover_text()?;
        match self.hint {
            Hint::Since(since) => Some(since + TOOLTIP_DELAY),
            Hint::None | Hint::AfterMove => None,
        }
    }

    /// What the pointer lights up: nothing while the keyboard moves through
    /// a list.
    pub(super) fn pointer_hover(&self) -> Option<Hit> {
        self.hover.filter(|_| !self.keys_lead)
    }

    /// The line being dragged; it stays lit while the mouse moves off it.
    pub(super) fn resizing(&self) -> Option<Hit> {
        match &self.drag {
            Some(Drag::Divider { divider, .. }) => self
                .layout
                .dividers
                .iter()
                .position(|d| d.tab == divider.tab && d.path == divider.path)
                .map(Hit::Divider),
            Some(Drag::SidebarEdge(sidebar)) => Some(Hit::SidebarEdge(sidebar.side)),
            Some(Drag::AreaEdge { area, .. }) => Some(Hit::AreaEdge(*area)),
            Some(Drag::Panel { panel, .. }) => self.tab_of(panel),
            Some(Drag::DiffSplit) => Some(Hit::DiffSplit),
            Some(Drag::Tab { tab, moved: true, .. }) => Some(Hit::Tab(*tab)),
            Some(Drag::SidebarTab { tab, moved: true, .. }) => Some(Hit::SidebarTab(*tab)),
            Some(Drag::Project { project, moved: true, .. }) => Some(Hit::Project(*project)),
            _ => None,
        }
    }

    /// Whether an overlay takes the input.
    pub(super) fn modal(&self) -> bool {
        self.dialog.is_some()
            || self.connect.is_some()
            || self.share.is_some()
            || self.join_shown()
            || self.pairing_shown()
            || self.menu.is_some()
            || self.picker.is_some()
            || self.commits.is_some()
            || self.diff.is_some()
            || self.connection_dialog.is_some()
            || self.question.is_some()
            || self.plugins_dialog.is_some()
    }

    /// What the engine published last.
    pub(super) fn snapshot(&self) -> Snapshot<'_> {
        Snapshot {
            workspace: &self.workspace,
            view: &self.view,
            activity: &self.activity,
            sessions: &self.agent_sessions,
        }
    }

    pub(super) fn view_context(&self) -> ViewContext<'_> {
        ViewContext {
            state: self.snapshot(),
            screens: self.screens.as_ref(),
            theme: self.theme,
            hover: self.resizing().or(self.pointer_hover()),
            selection: self.selection.as_ref(),
            modal: self.modal(),
            spinner: spinner_frame(self.started.elapsed()),
            glow: glow(self.started.elapsed()),
            now: views::unix_now(),
            sharing: &self.sharing,
            guest: &self.guest.state,
            visiting: self.guest.visiting.as_ref().map(|visit| visit.pane),
            sync: &self.sync,
            plugins: &self.plugins,
            plugin_keys: &self.plugin_keys,
        }
    }

    /// The hint to show by the pointer, once it rested long enough.
    pub(super) fn tooltip(&self) -> Option<Cow<'static, str>> {
        self.tooltip_due().filter(|due| *due <= Instant::now()).and_then(|_| self.hover_text())
    }

    /// What the picker's row at `index` says of itself, if anything.
    fn picker_hint(&self, index: usize) -> Option<&'static str> {
        self.picker.as_ref()?.hint(index, &self.view_context())
    }

    /// What the hovered element says of itself, if anything.
    fn hover_text(&self) -> Option<Cow<'static, str>> {
        self.hover.and_then(|hit| {
            match hit {
                // The quit button's shortcut, if there is one.
                Hit::Shell(ShellButton::Quit) => {
                    let key = &self.options.config.keys.quit;
                    (!key.is_empty())
                        .then(|| Cow::Owned(format!("Quit · {}", crate::keys::label(key))))
                }
                Hit::Shell(ShellButton::ToggleSidebar(side)) => {
                    let text = match (side, self.panels().is_open(side)) {
                        (SidebarSide::Left, true) => "Hide the left sidebar",
                        (SidebarSide::Left, false) => "Show the left sidebar",
                        (SidebarSide::Right, true) => "Hide the right sidebar",
                        (SidebarSide::Right, false) => "Show the right sidebar",
                    };
                    // With the shortcut of its side, if there is one.
                    let keys = &self.options.config.keys;
                    let key = match side {
                        SidebarSide::Left => keys.toggle_left.as_str(),
                        SidebarSide::Right => keys.toggle_right.as_str(),
                    };
                    Some(if key.is_empty() {
                        Cow::Borrowed(text)
                    } else {
                        Cow::Owned(format!("{text} · {}", crate::keys::label(key)))
                    })
                }
                Hit::PanelTab(area, _) if self.is_alone_in(area) => {
                    Some(Cow::Borrowed("All panels · drag to move"))
                }
                Hit::Shell(ShellButton::Plugins) => {
                    let text = hit.hint().unwrap_or_default();
                    let key = self.plugin_keys.list.as_ref();
                    let key = key.filter(|_| !self.plugins.plugins.is_empty());
                    Some(key.map_or(Cow::Borrowed(text), |key| format!("{text} · {key}").into()))
                }
                Hit::Shell(ShellButton::Screenshots) => {
                    let text =
                        if self.shelf.shown() { "Hide screenshots" } else { "Show screenshots" };
                    let key = &self.options.config.keys.screenshots;
                    Some(if key.is_empty() {
                        Cow::Borrowed(text)
                    } else {
                        Cow::Owned(format!("{text} · {}", crate::keys::label(key)))
                    })
                }
                // A column's type, and what it refers to.
                Hit::Sheet(crate::hit::SheetHit::Header(index)) => {
                    let tab = self.shown_sheet_tab()?;
                    self.sheets.get(tab)?.view.column_hint(index).map(Cow::Owned)
                }
                Hit::Sessions(project)
                    if self.sync.versions(project).iter().any(|version| version.newer) =>
                {
                    Some(Cow::Borrowed("Sessions went on on another computer: continue them here"))
                }
                Hit::PaneButton(pane, crate::hit::PaneButton::Sync) => {
                    views::sync::pane_sync(&self.snapshot(), &self.sync, pane)
                        .map(|session| Cow::Owned(views::sync::status(session)))
                }
                Hit::ShowHidden => {
                    let key = &self.options.config.keys.hide_projects;
                    let text = "Show hidden projects";
                    Some(if key.is_empty() {
                        Cow::Borrowed(text)
                    } else {
                        Cow::Owned(format!("{text} · {}", crate::keys::label(key)))
                    })
                }
                // A project's folder, which nothing else shows, and where
                // it leads if it is a link.
                Hit::Project(project) => {
                    let root = &self.workspace.project(project)?.root;
                    let shown = views::display_path(root);
                    Some(Cow::Owned(match self.activity.links.get(&project) {
                        Some(real) => format!("{shown} → {}", views::display_path(real)),
                        None => shown,
                    }))
                }
                Hit::GitCount(count, index) => {
                    let changes = &self.tools.changes;
                    let (repository, _) = changes.list.repositories.get(index)?;
                    let status = changes.status(repository)?;
                    Some(Cow::Owned(count_hint(count, status)?))
                }
                Hit::PluginMark(mark) => self.mark_hint(mark).map(Cow::Owned),
                Hit::Plugin(spot, PluginHit::Stop(stop)) => {
                    let title = self.tools.plugins.shown(spot)?.cut_title(stop)?;
                    Some(Cow::Owned(title.to_owned()))
                }
                Hit::Plugin(spot, PluginHit::Point(block, point)) => {
                    self.tools.plugins.shown(spot)?.point_hint(block, point).map(Cow::Owned)
                }
                Hit::PickerRow(index) => self.picker_hint(index).map(Cow::Borrowed),
                _ => hit.hint().map(Cow::Borrowed),
            }
        })
    }

    #[expect(clippy::too_many_lines, reason = "draws each layer of the screen in turn")]
    pub(super) fn draw(&mut self, guard: &mut ScreenGuard) -> Result<()> {
        let size = guard.size()?;
        let screen = Rect::new(0, 0, size.width, size.height);
        let layout = ScreenLayout::compute(screen, self.panels(), self.waiting());
        self.free_unseen_keys(&layout);
        let mut hits = HitMap::default();
        let mut cursor = None;
        let tooltip = self.tooltip();
        if self.menu.is_none() {
            self.tools.plugins.unmark();
        }
        // Moved out while drawing, as the view context borrows the whole app.
        let mut animations = std::mem::take(&mut self.animations);
        let mut tab_strip = self.tab_strip;
        let mut tools = std::mem::take(&mut self.tools);
        let mut push = self.commits.take();
        let mut diff = self.diff.take();
        let mut plugins_dialog = self.plugins_dialog.take();
        let mut sheets = std::mem::take(&mut self.sheets);
        // The table or console shown in place of the terminals, if one is.
        let sheet = self.snapshot().active_tab().and_then(|tab| Some((tab.id, tab.sheet()?)));
        let sheet = sheet.map(|(tab, sheet)| (tab, sheet.clone()));
        // Or a plugin's view, and why there may be none.
        let page = self.snapshot().active_tab().and_then(|tab| tab.page());
        let page = page.map(|page| {
            views::tools::waits(self.plugins.view(&page.view).map(|(plugin, _)| plugin))
        });
        let mut shown = Shown::default();
        let previous = std::mem::take(&mut self.shown);
        // Whether the window changed its size after the layout was made:
        // drawing then would write outside the screen.
        let mut resized = false;
        {
            let ctx = self.view_context();
            guard.draw(|frame| {
                if frame.area() != screen {
                    resized = true;
                    return;
                }
                let buf = frame.buffer_mut();
                buf.set_style(screen, ctx.theme.bar);
                views::panels::render(&layout, &mut tools, buf, &ctx, &mut hits);
                // While the file browser has the keys, the terminal's
                // cursor does not blink as if it had them.
                cursor = views::panes::render(&layout, buf, &ctx, &mut hits);
                // A table or a console in place of the terminals, under
                // the tabs; until its database is known, what it waits for.
                let table_shown = sheet.is_some() || page.is_some();
                if let Some(waits) = &page {
                    let focused = !tools.focused();
                    let viewer = tools.plugins.viewer(PluginSpot::Page);
                    let card = layout.tab_card;
                    views::plugin_view::page(
                        viewer,
                        card,
                        focused,
                        waits.as_deref(),
                        buf,
                        &ctx,
                        &mut hits,
                    );
                    cursor = tools.plugins.cursor(PluginSpot::Page);
                }
                if let Some((tab, sheet)) = &sheet {
                    let card = layout.tab_card;
                    let project = ctx.state.active_project().map(|project| project.id);
                    cursor = match sheets.get_mut(*tab).map(|tab| &mut tab.view) {
                        Some(SheetView::Table(viewer)) => {
                            views::table_view::render(viewer, card, buf, &ctx, &mut hits)
                        }
                        Some(SheetView::Console(console)) => {
                            views::console_view::render(console, card, buf, &ctx, &mut hits)
                        }
                        None => {
                            let known = project.is_some_and(|project| sheets.knows(project));
                            let message = if known {
                                format!("“{}” is no longer listed.", sheet.database)
                            } else {
                                "Connecting…".to_owned()
                            };
                            views::sheet::waiting_sheet(card, &message, buf, &ctx, &mut hits);
                            None
                        }
                    };
                }
                cursor = cursor.filter(|_| !tools.focused()).or_else(|| tools.cursor());
                // A table's card is lit whole, as a terminal's is around
                // the focused pane.
                let lit = if table_shown {
                    Some(layout.tab_card.x..layout.tab_card.right())
                } else {
                    views::panes::lit_top(&layout, &ctx)
                };
                views::top_bar::render(
                    layout.top_bar,
                    layout.tab_card,
                    lit.as_ref(),
                    &mut tab_strip,
                    buf,
                    &ctx,
                    &mut hits,
                );
                views::status_bar::render(
                    layout.status_bar,
                    &self.updates,
                    self.update_answered.is_some_and(|until| until > Instant::now()),
                    self.on_quit == super::OnQuit::LeaveFloon,
                    &self.shelf,
                    self.devices.devices.iter().any(|device| device.connected),
                    buf,
                    &ctx,
                    &mut hits,
                );
                // A session shared with the user shows in place of the tab,
                // its card closed to the tabs above.
                if let Some((floon, session)) = self.visited() {
                    let screen = self.visited_screens.screen(session.pane);
                    let view =
                        views::visit::VisitView { floon, session, screen: screen.as_deref() };
                    cursor = views::visit::render(&view, layout.tab_card, buf, &ctx, &mut hits);
                } else if layout.panes.is_empty() && !table_shown {
                    let starters = Starters::new(layout.main, &ctx);
                    views::empty::render(&starters, layout.main, buf, &ctx, &mut hits);
                }
                // What floats above the terminals hides their cursor beneath.
                let mut covered = Vec::new();
                let shelf_area =
                    views::screenshots::render(&self.shelf, layout.main, buf, &ctx, &mut hits);
                covered.extend(shelf_area);
                // Toasts float above the cards' bottom border, and above
                // the screenshots.
                let bottom =
                    shelf_area.map_or(layout.status_bar.y.saturating_sub(1), |area| area.y);
                let above_bottom = Rect { height: bottom, ..screen };
                let toasts = views::toast::render(&self.toasts, above_bottom, buf, &ctx, &mut hits);
                for (id, area) in toasts {
                    covered.push(area);
                    if previous.toast.is_none_or(|last| id > last) {
                        animations.appear(Anim::Toast(id), area);
                    }
                    shown.toast = shown.toast.max(Some(id));
                }
                shown.toast = shown.toast.max(previous.toast);
                if let Some(Drag::Panel { panel, moved: true, .. }) = &self.drag {
                    views::panels::drag::render(panel, self.pointer_at, &layout, buf, &ctx, &hits);
                    cursor = None;
                }
                if cursor.is_some_and(|at| covered.iter().any(|area| area.contains(at))) {
                    cursor = None;
                }
                if let Some(picker) = &self.picker {
                    cursor = views::picker::render(picker, screen, buf, &ctx, &mut hits);
                    shown.picker = Some(picker.area(screen));
                }
                if let Some(switcher) = &self.switcher {
                    let key = crate::keys::label(&self.options.config.keys.switch_tab);
                    views::tab_switcher::render(switcher, &key, screen, buf, &ctx, &mut hits);
                    cursor = None;
                }
                if let Some(menu) = &self.menu {
                    views::menu::render(menu, screen, buf, &ctx, &mut hits);
                    shown.menu = Some(menu.area(screen));
                }
                // Overlays without a text field hide the cursor beneath.
                if push.is_some() || diff.is_some() {
                    cursor = None;
                }
                if let Some(push) = &mut push {
                    views::commits_dialog::render(push, screen, buf, &ctx, &mut hits);
                    shown.commits = Some(push.area(screen));
                }
                if let Some(viewer) = &mut diff {
                    views::diff_view::render(viewer, screen, buf, &ctx, &mut hits);
                    shown.diff = Some(DiffViewer::area(screen));
                }
                if let Some(dialog) = &self.connection_dialog {
                    cursor = views::connection_dialog::render(dialog, screen, buf, &ctx, &mut hits);
                    shown.connection = Some(dialog.area(screen));
                }
                if let Some(dialog) = &mut plugins_dialog {
                    cursor = views::plugins_dialog::render(dialog, screen, buf, &ctx, &mut hits);
                    shown.plugins = Some(dialog.area());
                }
                if let Some(question) = &self.question {
                    cursor = views::question_dialog::render(question, screen, buf, &ctx, &mut hits);
                    shown.question = Some(question.area(screen));
                }
                if let Some(dialog) = &self.connect {
                    let (area, typing) =
                        views::connect::render(dialog, &self.devices, screen, buf, &ctx, &mut hits);
                    shown.connect = Some(area);
                    cursor = typing;
                }
                if let Some(dialog) = &self.share {
                    let view = views::share::ShareView {
                        dialog,
                        sharing: &self.sharing,
                        relay: self.devices.relay,
                        relay_url: &self.devices.address,
                        problem: self.devices.problem.as_deref(),
                    };
                    shown.share = Some(views::share::render(&view, screen, buf, &ctx, &mut hits));
                    cursor = None;
                }
                if let Some(joining) =
                    self.guest.state.joining.as_ref().filter(|_| self.guest.joining)
                {
                    shown.join = Some(views::join::render(joining, screen, buf, &ctx, &mut hits));
                    cursor = None;
                }
                if let Some(pairing) =
                    self.guest.state.pairing.as_ref().filter(|_| self.guest.pairing)
                {
                    let area = views::join::render_pairing(pairing, screen, buf, &ctx, &mut hits);
                    shown.join = Some(area);
                    cursor = None;
                }
                if let Some(dialog) = &self.dialog {
                    cursor = views::dialog::render(dialog, screen, buf, &ctx, &mut hits);
                    shown.dialog = Some(dialog.area(screen));
                }
                // Above everything, also overlays.
                if let Some(hint) = tooltip {
                    let area = views::tooltip::render(&hint, self.pointer_at, screen, buf, &ctx);
                    if cursor.is_some_and(|at| area.contains(at)) {
                        cursor = None;
                    }
                }
                shown.see_panels(&layout);
                animate_new(&mut animations, &shown, &previous, &layout, ctx.theme.frame_color());
                animations.apply(buf, screen);
                ctx.theme.paint(buf);
                if let Some(position) = cursor {
                    frame.set_cursor_position(position);
                }
            })?;
        }
        self.tools = tools;
        self.commits = push;
        self.diff = diff;
        self.plugins_dialog = plugins_dialog;
        self.sheets = sheets;
        self.animations = animations;
        self.tab_strip = tab_strip;
        self.shown = shown;
        self.layout = layout;
        self.hits = hits;
        self.screen = screen;
        // The rows the table viewer shows now, laid out.
        self.request_rows();
        if resized {
            return self.draw(guard);
        }
        self.refresh_hover();
        self.report_pane_sizes();
        if self.dialog.is_none()
            && self.picker.is_none()
            && let Some(cursor) = self
                .snapshot()
                .focused_pane()
                .and_then(|p| self.screens.screen(p))
                .and_then(|s| s.cursor())
        {
            self.apply_cursor_shape(cursor.shape, cursor.blinking)?;
        }
        Ok(())
    }

    /// What is under the pointer in the frame just drawn: elements move
    /// under a resting pointer, e.g. when a menu opens or a tab closes.
    pub(super) fn refresh_hover(&mut self) {
        let hover = self.hits.at(self.pointer_at.x, self.pointer_at.y);
        if hover != self.hover {
            self.hover = hover;
            // What comes to lie under a resting pointer, e.g. after a click,
            // was not pointed at: its hint would only be in the way.
            self.hint = Hint::AfterMove;
        }
        self.update_pointer();
    }

    /// Tells the engine the size each visible pane is drawn at, if it changed.
    pub(super) fn report_pane_sizes(&mut self) {
        let cell = cell_pixels();
        for area in &self.layout.panes {
            let size = GridSize {
                cell_width_px: cell.0,
                cell_height_px: cell.1,
                ..GridSize::new(area.body.width, area.body.height)
            };
            if self.pane_sizes.insert(area.pane, size) != Some(size) {
                self.engine.tell(Command::Pane { pane: area.pane, input: PaneInput::Resize(size) });
            }
        }
    }

    pub(super) fn apply_cursor_shape(&mut self, shape: CursorShape, blinking: bool) -> Result<()> {
        if self.cursor_shape == Some(shape) {
            return Ok(());
        }
        let style = match (shape, blinking) {
            (CursorShape::Block, true) => SetCursorStyle::BlinkingBlock,
            (CursorShape::Block, false) => SetCursorStyle::SteadyBlock,
            (CursorShape::Bar, true) => SetCursorStyle::BlinkingBar,
            (CursorShape::Bar, false) => SetCursorStyle::SteadyBar,
            (CursorShape::Underline, true) => SetCursorStyle::BlinkingUnderScore,
            (CursorShape::Underline, false) => SetCursorStyle::SteadyUnderScore,
        };
        execute!(stdout(), style)?;
        self.cursor_shape = Some(shape);
        Ok(())
    }
}

fn spinner_frame(elapsed: Duration) -> &'static str {
    let frames = crate::theme::symbols::SPINNER;
    let index = elapsed.as_millis() / SPINNER_FRAME.as_millis();
    frames[usize::try_from(index % frames.len() as u128).unwrap_or(0)]
}

/// How bright what breathes is after `elapsed`, from 0 to 1.
fn glow(elapsed: Duration) -> f32 {
    /// From one breath to the next, in seconds.
    const BREATH: f32 = 2.4;
    let through = elapsed.as_secs_f32() % BREATH / BREATH;
    (1.0 - (through * std::f32::consts::TAU).cos()) / 2.0
}

/// Pixel size of one cell, if the outer terminal reports it.
fn cell_pixels() -> (u16, u16) {
    match crossterm::terminal::window_size() {
        Ok(window) if window.columns > 0 && window.rows > 0 => {
            (window.width / window.columns, window.height / window.rows)
        }
        _ => (0, 0),
    }
}

/// Animates what this frame shows and the one before did not: overlays
/// appear, panels slide in. Nothing moves in the first frame.
pub(super) fn animate_new(
    animations: &mut crate::animation::Animations,
    shown: &Shown,
    previous: &Shown,
    layout: &ScreenLayout,
    frame: ratatui::style::Color,
) {
    for (key, now, before) in [
        (Anim::Menu, shown.menu, previous.menu),
        (Anim::Dialog, shown.dialog, previous.dialog),
        (Anim::Dialog, shown.picker, previous.picker),
        (Anim::Dialog, shown.connect, previous.connect),
        (Anim::Dialog, shown.share, previous.share),
        (Anim::Dialog, shown.commits, previous.commits),
        (Anim::Dialog, shown.diff, previous.diff),
        (Anim::Dialog, shown.connection, previous.connection),
        (Anim::Dialog, shown.question, previous.question),
        (Anim::Dialog, shown.plugins, previous.plugins),
    ] {
        if let Some(area) = now.filter(|_| now != before) {
            animations.appear(key, area);
        }
    }
    if previous.drawn {
        for area in layout.areas() {
            // Only a new area: in one that was there, another tab shows at once.
            if !area.tabs.iter().any(|panel| previous.panels.contains(panel)) {
                animations.slide_in(area.id, area.card, frame);
            }
        }
    }
}

/// What a count beside a branch stands for, e.g. "2 commits to push to
/// origin/main".
fn count_hint(count: GitCount, status: &GitStatus) -> Option<String> {
    if let Some(unpublished) = &status.unpublished {
        let commits = protocol::count(unpublished.commits, "commit");
        let branch = status.branch.as_deref().unwrap_or_default();
        let remote = &unpublished.remote;
        return Some(format!("{commits} to push to {remote}/{branch} · click to see them"));
    }
    let upstream = status.upstream.as_ref()?;
    let name = &upstream.name;
    Some(match count {
        GitCount::Behind => {
            let commits = protocol::count(upstream.behind, "incoming commit");
            format!("{commits} from {name} · click to see them")
        }
        GitCount::Ahead => {
            let commits = protocol::count(upstream.ahead, "commit");
            format!("{commits} to push to {name} · click to see them")
        }
        GitCount::Gone => format!("{name} was deleted on the remote"),
    })
}
