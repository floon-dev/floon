//! The mouse: clicks on the interface's elements, drags of lines and
//! selections, and what the programs in the terminals asked for.

use std::{
    path::Path,
    time::{Duration, Instant},
};

use crossterm::event::{KeyModifiers, MouseButton as CtButton, MouseEvent, MouseEventKind};
use model::{Axis, PaneId, Panel, ProjectId, TabId, Target};
use protocol::{
    ChangeRowKind, Command, EntryKind, FileStatus, PaneInput, PluginMarkAt, RowKind, ViewCommand,
};
use ratatui::layout::{Position, Rect};
use screen::{MouseAction, MouseButton, MouseInput, Scroll};

use super::{App, Drag, Hint, disk::FileMenu};
use crate::{
    actions::{self, Action, MenuEntry},
    hit::{
        DialogButton, GitCount, Hit, Movable, PaneButton, PluginHit, PluginSpot, PluginsHit,
        SheetHit, ShellButton,
    },
    input::{modifiers, mouse_button},
    keys::label,
    panels::Tool,
    pointer::Pointer,
    selection::Selection,
    sheets::SheetDrag,
    views::{
        changes::Part, commits_dialog::CommitsDialog, empty::Starters, menu::Menu,
        placement::Offset, plugin_view::PluginViewer,
    },
    widgets::scrollbar,
};

/// Two clicks on the same element within this time are a double click.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

/// Columns the pointer goes before a pressed tab starts moving.
const TAB_DRAG_START: u16 = 2;

impl App {
    pub(super) fn on_mouse(&mut self, mouse: MouseEvent) -> bool {
        let hit = self.hits.at(mouse.column, mouse.row);
        self.pointer_at = Position::new(mouse.column, mouse.row);
        if !matches!(mouse.kind, MouseEventKind::Moved) {
            self.hint = Hint::None;
        }
        match mouse.kind {
            MouseEventKind::Moved => {
                self.keys_lead = false;
                if hit != self.hover || self.hint == Hint::AfterMove {
                    self.hint = Hint::Since(Instant::now());
                }
                self.hover = hit;
                if let Some(Hit::PaneBody(pane)) = hit {
                    self.forward_mouse(pane, MouseAction::Move, mouse);
                }
                false
            }
            MouseEventKind::Down(button) => self.on_press(button, hit, mouse),
            MouseEventKind::Drag(button) => {
                self.on_drag(button, mouse);
                false
            }
            MouseEventKind::Up(button) => {
                self.on_release(button, mouse);
                false
            }
            // Shift turns the wheel sideways, as in browsers.
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown
                if mouse.modifiers.contains(KeyModifiers::SHIFT)
                    && (self.diff.is_some() || matches!(hit, Some(Hit::Sheet(_)))) =>
            {
                let up = mouse.kind == MouseEventKind::ScrollUp;
                self.on_sideways_wheel(if up { -1 } else { 1 }, hit);
                false
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let up = mouse.kind == MouseEventKind::ScrollUp;
                self.on_wheel(if up { -1 } else { 1 }, hit, mouse);
                false
            }
            MouseEventKind::ScrollLeft | MouseEventKind::ScrollRight => {
                let left = mouse.kind == MouseEventKind::ScrollLeft;
                self.on_sideways_wheel(if left { -1 } else { 1 }, hit);
                false
            }
        }
    }

    /// A wheel turned sideways scrolls the diff viewer's lines, or the
    /// columns of the table under the pointer.
    fn on_sideways_wheel(&mut self, delta: isize, hit: Option<Hit>) {
        if self.dialog.is_some() || self.connection_dialog.is_some() {
            return;
        }
        if let Some(viewer) = &mut self.diff {
            viewer.scroll_sideways(delta * 6);
        } else if matches!(hit, Some(Hit::Sheet(_)))
            && let Some(tab) = self.shown_sheet()
        {
            tab.view.wheel_sideways(delta);
        }
    }

    /// The wheel scrolls what is under the pointer: the picker's list, the
    /// tabs on the title bar, the projects, or a terminal. Under other
    /// overlays nothing scrolls.
    fn on_wheel(&mut self, delta: isize, hit: Option<Hit>, mouse: MouseEvent) {
        if let Some(running) = self.dialog.as_mut().and_then(|dialog| dialog.running.as_mut()) {
            running.scroll(delta);
            return;
        }
        if self.dialog.is_none() && self.connection_dialog.is_none() {
            if let Some(viewer) = &mut self.diff {
                viewer.wheel(mouse.column, delta * 3);
                return;
            }
            if let Some(push) = &mut self.commits {
                push.scroll(Position::new(mouse.column, mouse.row), delta);
                return;
            }
            if let Some(Hit::Sheet(part)) = hit {
                if let Some(tab) = self.shown_sheet() {
                    tab.view.wheel(part, delta);
                    self.request_rows();
                }
                return;
            }
        }
        if let Some(dialog) = &mut self.plugins_dialog {
            if self.dialog.is_none() && self.question.is_none() {
                dialog.wheel(mouse.column, delta);
            }
            return;
        }
        if self.picker.is_some() {
            let (total, rows) = self.picker_size();
            if let Some(picker) = &mut self.picker {
                picker.scroll_by(delta, total, rows);
            }
            self.settle_picker(delta >= 0);
            return;
        }
        if self.modal() {
            return;
        }
        let at = Position::new(mouse.column, mouse.row);
        if self.shelf.area(self.layout.main).is_some_and(|area| area.contains(at)) {
            self.shelf.scroll(delta, self.layout.main);
        } else if self.layout.top_bar.contains(at) {
            self.tab_strip.scroll(delta);
        } else if self.layout.inbox.is_some_and(|area| area.contains(at)) {
            self.tools.inbox.scroll.by(delta);
        } else if let Some(area) = self.layout.areas().find(|area| area.card.contains(at)) {
            match &area.panel {
                Panel::Projects => self.tools.projects.scroll(delta),
                Panel::Plugin(_) => {
                    if let Some(viewer) = self.tools.plugins.viewer(PluginSpot::Panel(area.id)) {
                        viewer.list().0.by(delta * 3);
                    }
                }
                own => {
                    if let Some(tool) = Tool::of(own) {
                        self.tools.list(tool).0.by(delta * 3);
                    }
                }
            }
        } else if let Some(Hit::Plugin(spot, _)) = hit {
            if let Some(viewer) = self.tools.plugins.viewer(spot) {
                viewer.list().0.by(delta * 3);
            }
        } else if let Some(Hit::PaneBody(pane)) = hit
            && let Some((x, y)) = self.pane_cell(pane, mouse)
        {
            let action = if delta < 0 { MouseAction::ScrollUp } else { MouseAction::ScrollDown };
            let input = MouseInput { action, x, y, modifiers: modifiers(mouse.modifiers) };
            // A selection marks cells of the screen, not lines of text:
            // scrolled, it would mark other text.
            if self.selection.is_some_and(|selection| selection.pane == pane) {
                self.selection = None;
            }
            self.engine.tell(Command::Pane { pane, input: PaneInput::Mouse(input) });
        }
    }

    /// A click while the tab switcher is open: on a tab it chooses that
    /// one; elsewhere it chooses the tab shown and goes on. Returns whether
    /// it took the click.
    fn on_switcher_press(&mut self, button: CtButton, hit: Option<Hit>) -> bool {
        match hit {
            Some(Hit::SwitcherRow(index)) if button == CtButton::Left => {
                if let Some(switcher) = &mut self.switcher {
                    switcher.select(index);
                }
                self.choose_switched_tab();
                true
            }
            Some(Hit::Overlay | Hit::SwitcherRow(_)) => true,
            _ => {
                self.choose_switched_tab();
                false
            }
        }
    }

    #[expect(clippy::too_many_lines, reason = "each overlay takes the click first")]
    pub(super) fn on_press(
        &mut self,
        button: CtButton,
        hit: Option<Hit>,
        mouse: MouseEvent,
    ) -> bool {
        let at = Position::new(mouse.column, mouse.row);
        if self.switcher.is_some() && self.on_switcher_press(button, hit) {
            return false;
        }
        if let Some(Hit::Toast(id)) = hit {
            if button == CtButton::Left {
                self.press_toast(id);
            }
            return false;
        }
        if let Some(Hit::MoveHandle(which)) = hit
            && button == CtButton::Left
            && let Some(start) = self.offset_of(which)
        {
            self.drag = Some(Drag::Move { which, from: at, start });
            return false;
        }
        if self.dialog.is_some() {
            return match hit {
                Some(Hit::DialogButton(DialogButton::Confirm)) => self.confirm_dialog(),
                Some(Hit::DialogButton(_)) => {
                    self.dialog = None;
                    false
                }
                Some(Hit::Running(pane)) => {
                    self.open_running(pane);
                    false
                }
                Some(Hit::CountTable) => {
                    self.count_table();
                    false
                }
                Some(hit @ (Hit::SettingsField(_) | Hit::SettingsColor(_))) => {
                    if let Some(dialog) = &mut self.dialog
                        && let Some(settings) = &mut dialog.settings
                    {
                        settings.click(hit);
                        dialog.error = None;
                    }
                    false
                }
                _ => false,
            };
        }
        if self.question.is_some() {
            self.on_question_press(hit);
            return false;
        }
        if self.connection_dialog.is_some() {
            self.on_connection_press(hit);
            return false;
        }
        if self.plugins_dialog.is_some() {
            self.on_plugins_dialog_press(hit, mouse.row);
            return false;
        }
        // A press beside the sheet shown closes the value it shows whole.
        if !matches!(hit, Some(Hit::Sheet(_)))
            && let Some(tab) = self.shown_sheet()
        {
            tab.view.close_value();
        }
        if self.connect.is_some() {
            self.on_connect_press(hit);
            return false;
        }
        if self.share.is_some() {
            self.on_share_press(hit);
            return false;
        }
        if self.join_shown() {
            if matches!(hit, Some(Hit::JoinClose | Hit::Backdrop)) {
                self.close_join();
            }
            return false;
        }
        if self.pairing_shown() {
            if matches!(hit, Some(Hit::PairClose | Hit::Backdrop)) {
                self.close_pairing();
            }
            return false;
        }
        if self.diff.is_some() {
            if let Some(Hit::DiffScrollbar(pane)) = hit
                && let Some(viewer) = &mut self.diff
            {
                self.drag = viewer
                    .grab(pane, Position::new(mouse.column, mouse.row))
                    .map(|grab| Drag::DiffScrollbar { pane, grab });
                return false;
            }
            if hit == Some(Hit::DiffSplit) {
                self.drag = Some(Drag::DiffSplit);
                return false;
            }
            let double = self.double_click(hit);
            self.on_diff_press(hit, double);
            return false;
        }
        if self.commits.is_some() {
            if let Some(Hit::CommitsScrollbar(list)) = hit
                && let Some(push) = &mut self.commits
            {
                self.drag =
                    push.grab(list, mouse.row).map(|grab| Drag::CommitsScrollbar { list, grab });
                return false;
            }
            let double = self.double_click(hit);
            self.on_commits_press(hit, double);
            return false;
        }
        if self.picker.is_some() {
            match hit {
                Some(Hit::PickerRow(index)) if button == CtButton::Left => {
                    self.choose_in_picker(index);
                }
                Some(Hit::PanelRowAdd(index)) if button == CtButton::Left => {
                    self.add_listed_panel(index);
                }
                Some(Hit::ManagePlugins) => {
                    self.picker = None;
                    self.open_plugins();
                }
                Some(Hit::FetchBranches) => self.fetch_branches(),
                Some(Hit::BranchHistory(index)) => self.branch_history(index),
                Some(Hit::BranchDelete(index)) => self.delete_branch(index),
                Some(Hit::LookInside(index)) => self.look_inside(index),
                Some(Hit::PickerScrollbar) => {
                    let (total, _) = self.picker_size();
                    let screen = self.screen;
                    if let Some(picker) = &mut self.picker {
                        self.drag = picker
                            .grab(mouse.row, total, screen)
                            .map(|grab| Drag::PickerScrollbar { grab });
                    }
                }
                Some(Hit::Overlay | Hit::PickerRow(_) | Hit::PanelRowAdd(_)) => {}
                _ => self.picker = None,
            }
            return false;
        }
        if let Some(menu) = self.menu.take() {
            return match hit {
                Some(Hit::MenuItem(index)) => match menu.action(index) {
                    Some(action) => self.perform(action),
                    None => false,
                },
                Some(Hit::Overlay) => {
                    self.menu = Some(menu);
                    false
                }
                _ => false,
            };
        }
        let Some(hit) = hit else { return false };
        // A program that handles the mouse gets presses in its pane; their
        // release follows.
        if button != CtButton::Left
            && let Hit::PaneBody(pane) = hit
        {
            let pressed = mouse_button(button);
            if self.forward_mouse(pane, MouseAction::Press(pressed), mouse) {
                self.drag = Some(Drag::Forward(pane, pressed));
                return false;
            }
        }
        match button {
            CtButton::Left => self.on_left_press(hit, mouse),
            CtButton::Right => {
                self.open_context_menu(hit, at);
                false
            }
            CtButton::Middle => match hit {
                // Like in a browser, the middle button closes a tab.
                Hit::Tab(tab) | Hit::SidebarTab(tab) | Hit::CloseTab(tab) => {
                    self.perform(Action::CloseTab(tab))
                }
                Hit::PanelTab(area, index) => {
                    self.close_panel_tab(area, index);
                    false
                }
                // And "+" opens a terminal right away, without the picker.
                Hit::NewTab => match self.snapshot().active_project() {
                    Some(project) => self.perform(Action::Command(Command::CreateTab {
                        project: project.id,
                        launch: None,
                        cwd: None,
                    })),
                    None => false,
                },
                Hit::PaneBody(pane) => self.perform(Action::Paste(pane)),
                _ => false,
            },
        }
    }

    /// Whether a press on `hit` repeats the last one quickly enough to be
    /// a double click; a third press starts over.
    fn double_click(&mut self, hit: Option<Hit>) -> bool {
        let now = Instant::now();
        let double = hit.is_some_and(|hit| {
            self.last_click.is_some_and(|(last, at)| last == hit && now - at < DOUBLE_CLICK)
        });
        self.last_click = if double { None } else { hit.map(|hit| (hit, now)) };
        double
    }

    #[expect(clippy::too_many_lines, reason = "an arm for each element there is to click")]
    pub(super) fn on_left_press(&mut self, hit: Hit, mouse: MouseEvent) -> bool {
        let double = self.double_click(Some(hit));
        // The file browser keeps the keys only while clicked in.
        self.focus_tools_on_press(hit);
        let action = match hit {
            Hit::PaneBody(pane) => {
                self.press_in_pane(pane, mouse);
                return false;
            }
            Hit::PaneHeader(pane) if double => Action::Rename(Target::Pane(pane)),
            Hit::PaneHeader(pane) | Hit::PaneNewer(pane) => {
                Action::Command(ViewCommand::FocusPane { pane }.into())
            }
            Hit::StopSeeking(pane) => Action::StopSeeking(pane),
            Hit::Inbox(pane) => Action::Command(ViewCommand::RevealPane { pane }.into()),
            Hit::PaneButton(pane, PaneButton::Split) => {
                self.open_menu_below(hit, 0, actions::split_menu(pane));
                return false;
            }
            Hit::PaneButton(pane, PaneButton::Close) => Action::ClosePane(pane),
            Hit::PaneButton(pane, PaneButton::Sync) => {
                self.on_sync_button(pane);
                return false;
            }
            Hit::PaneButton(pane, PaneButton::Share) => {
                self.open_share(pane);
                return false;
            }
            Hit::ToolScrollbar(tool) => {
                self.press_tool_scrollbar(tool, mouse.row);
                return false;
            }
            Hit::InboxScrollbar => {
                let inbox = &mut self.tools.inbox;
                let grab = inbox.scroll.grab(mouse.row, inbox.total);
                self.drag = grab.map(|grab| Drag::InboxScrollbar { grab });
                return false;
            }
            Hit::Scrollbar(pane) => {
                self.press_scrollbar(pane, mouse.row);
                return false;
            }
            Hit::Divider(index) => {
                self.drag = self.layout.dividers.get(index).and_then(|divider| {
                    let (_, tab) = self.workspace.find_tab(divider.tab)?;
                    let panes = tab.layout()?.panes();
                    Some(Drag::Divider { divider: divider.clone(), panes })
                });
                return false;
            }
            Hit::SidebarEdge(side) => {
                self.drag = self.layout.sidebar(side).cloned().map(Drag::SidebarEdge);
                return false;
            }
            Hit::AreaEdge(area) => {
                self.press_area_edge(area, mouse.row);
                return false;
            }
            Hit::Tab(tab) => {
                self.stop_visiting();
                self.drag = Some(Drag::Tab { tab, from: mouse.column, moved: false });
                Action::Command(ViewCommand::SelectTab { tab }.into())
            }
            Hit::SidebarTab(tab) => {
                self.stop_visiting();
                self.drag = Some(Drag::SidebarTab { tab, from: mouse.row, moved: false });
                Action::Command(ViewCommand::SelectTab { tab }.into())
            }
            Hit::Visit(pane) => {
                self.visit_pane(pane);
                return false;
            }
            Hit::Visiting(button) => {
                self.on_visit_button(button);
                return false;
            }
            Hit::CloseTab(tab) => Action::CloseTab(tab),
            Hit::NewTab => match self.snapshot().active_project() {
                Some(project) => Action::OpenSessions(project.id),
                None => Action::NewProject,
            },
            Hit::Starter(index) => {
                let ctx = self.view_context();
                let Some(command) = Starters::new(self.layout.main, &ctx).command(index) else {
                    return false;
                };
                Action::Command(command)
            }
            // A project's row expands or collapses it once let go without
            // moving it; its tabs' rows switch to them. Without tabs, it
            // switches to the project, which then offers to open one.
            Hit::Project(project) => {
                self.drag = Some(Drag::Project { project, from: mouse.row, moved: false });
                match self.workspace.project(project) {
                    Some(found) if found.tabs.is_empty() => {
                        Action::Command(ViewCommand::SelectProject { project }.into())
                    }
                    _ => {
                        self.tools.focus_projects(Some(project));
                        return false;
                    }
                }
            }
            Hit::ProjectsArea => {
                self.tools.focus_projects(None);
                return false;
            }
            Hit::NewProject => Action::NewProject,
            Hit::ShowHidden => {
                self.toggle_hiding();
                return false;
            }
            Hit::UpdateStatus => {
                self.check_for_updates();
                return false;
            }
            Hit::ExpandProjects(expanded) => {
                Action::Command(ViewCommand::SetAllExpanded { expanded }.into())
            }
            Hit::Sessions(project) => Action::OpenSessions(project),
            Hit::MissingFolder(project) => Action::ChangeFolder(project),
            Hit::Screenshot(index) => match self.shelf.get(index) {
                Some(shot) => Action::PasteScreenshot { path: shot.path.clone(), pane: None },
                None => return false,
            },
            Hit::ClearScreenshots => Action::Command(Command::ClearScreenshots),
            Hit::ScrollScreenshots(older) => {
                self.shelf.scroll(if older { 1 } else { -1 }, self.layout.main);
                return false;
            }
            Hit::Shell(button) => return self.on_shell_button(button),
            Hit::PanelTab(area, index) => {
                self.press_panel_tab(area, index);
                return false;
            }
            Hit::PanelList(area) => {
                self.list_panels_in(area);
                return false;
            }
            Hit::ClosePanel(area) => {
                self.close_panel_in(area);
                return false;
            }
            Hit::OpenPanel(side) => {
                self.list_panels_for(side);
                return false;
            }
            Hit::Plugin(spot, part) => {
                self.on_plugin_view_press(spot, part, mouse, double);
                return false;
            }
            Hit::ResetFolders => Action::Command(ViewCommand::ResetFolders.into()),
            Hit::Branch(index) => {
                self.open_branches(index);
                return false;
            }
            Hit::PluginMark(mark) => {
                self.open_mark(mark);
                return false;
            }
            Hit::FileRow(_)
            | Hit::FileTree
            | Hit::FileSearch
            | Hit::FileMatch(_)
            | Hit::ChangeRow(_)
            | Hit::ChangesArea
            | Hit::ChangeCheck(_)
            | Hit::CommitMessage
            | Hit::GitButton(_)
            | Hit::GitCount(..)
            | Hit::ExpandChanges(_)
            | Hit::GroupChanges(_) => {
                self.on_tools_press(hit, double);
                return false;
            }
            Hit::Database(_) => {
                self.on_database_press(hit, double);
                return false;
            }
            Hit::Sheet(part) => {
                self.drag = self.on_sheet_press(part, double, mouse).map(Drag::Sheet);
                return false;
            }
            Hit::MenuItem(_)
            | Hit::PickerRow(_)
            | Hit::PanelRowAdd(_)
            | Hit::Toast(_)
            | Hit::ManagePlugins
            | Hit::PickerScrollbar
            | Hit::FetchBranches
            | Hit::BranchHistory(_)
            | Hit::BranchDelete(_)
            | Hit::LookInside(_)
            | Hit::SwitcherRow(_)
            | Hit::Backdrop
            | Hit::Overlay
            | Hit::MoveHandle(_)
            | Hit::DialogButton(_)
            | Hit::Running(_)
            | Hit::CountTable
            | Hit::SettingsField(_)
            | Hit::SettingsColor(_)
            | Hit::CommitsRow(_)
            | Hit::CommitsFile(_)
            | Hit::CommitsScrollbar(_)
            | Hit::CommitsButton(_)
            | Hit::DiffFile(_)
            | Hit::DiffFolder(_)
            | Hit::DiffSplit
            | Hit::DiffClose
            | Hit::DiffFold(..)
            | Hit::DiffScrollbar(_)
            | Hit::Connect(_)
            | Hit::Share(_)
            | Hit::PluginsDialog(_)
            | Hit::JoinClose
            | Hit::PairClose
            | Hit::Connection(_)
            | Hit::Question(_) => {
                return false;
            }
        };
        self.perform(action)
    }

    /// A press in a sidebar's tools.
    fn on_tools_press(&mut self, hit: Hit, double: bool) {
        match hit {
            Hit::FileRow(_) | Hit::FileTree | Hit::FileSearch | Hit::FileMatch(_) => {
                self.on_files_press(hit, double);
            }
            Hit::GitButton(button) => self.on_git_button(button),
            Hit::GitCount(GitCount::Behind, index) => self.show_incoming(index),
            Hit::GitCount(GitCount::Ahead, index) => self.show_outgoing(index),
            Hit::ExpandChanges(expanded) => self.tools.changes.set_all_expanded(expanded),
            Hit::GroupChanges(by_folder) => self.group_changes_by_folder(by_folder),
            _ => self.on_changes_press(hit, double),
        }
    }

    /// The file browser keeps the keys only while clicked in, and its
    /// search field while it or a match is.
    fn focus_tools_on_press(&mut self, hit: Hit) {
        let in_tools = matches!(
            hit,
            Hit::FileRow(_)
                | Hit::FileTree
                | Hit::FileSearch
                | Hit::FileMatch(_)
                | Hit::ChangeRow(_)
                | Hit::ChangesArea
                | Hit::ChangeCheck(_)
                | Hit::CommitMessage
                | Hit::GitButton(_)
                | Hit::GitCount(..)
                | Hit::PluginMark(_)
                | Hit::Branch(_)
                | Hit::ExpandChanges(_)
                | Hit::GroupChanges(_)
                | Hit::ToolScrollbar(_)
                | Hit::InboxScrollbar
                | Hit::ResetFolders
                | Hit::ExpandProjects(_)
                | Hit::Database(_)
                | Hit::Plugin(PluginSpot::Panel(_), _)
                | Hit::PanelTab(..)
                | Hit::PanelList(_)
                | Hit::ClosePanel(_)
                | Hit::AreaEdge(_)
                | Hit::SidebarEdge(_)
        );
        if !in_tools {
            self.tools.focus(None);
        }
        if !matches!(hit, Hit::FileSearch | Hit::FileMatch(_) | Hit::ToolScrollbar(_)) {
            self.tools.files.search.active = false;
        }
        if hit != Hit::Database(crate::hit::DatabaseHit::Filter) {
            self.tools.database.filtering = false;
        }
    }

    /// A press in the file browser: on an entry of the tree, below it, in
    /// the search field or on a match.
    fn on_files_press(&mut self, hit: Hit, double: bool) {
        self.tools.focus(Some(Tool::Files));
        match hit {
            Hit::FileRow(index) => {
                let outcome = self.tools.files.click(index, double);
                self.on_files_outcome(outcome);
            }
            Hit::FileSearch => self.tools.files.search.active = true,
            Hit::FileMatch(index) => {
                self.tools.files.search.active = true;
                self.tools.files.search.select(index);
                if double {
                    self.open_match();
                }
            }
            _ => {}
        }
    }

    /// A press in the git panel: on a row or its box, below the rows, or
    /// in the commit message.
    fn on_changes_press(&mut self, hit: Hit, double: bool) {
        self.tools.focus(Some(Tool::Git));
        let changes = &mut self.tools.changes;
        match hit {
            Hit::ChangeRow(index) => {
                let outcome = changes.click(index, double);
                self.on_changes_outcome(outcome);
            }
            Hit::ChangeCheck(index) => {
                changes.part = Part::List;
                changes.select(index);
                changes.toggle(index);
            }
            Hit::CommitMessage => changes.part = Part::Message,
            _ => changes.part = Part::List,
        }
    }

    /// The buttons of the title bar.
    fn on_shell_button(&mut self, button: ShellButton) -> bool {
        let action = match button {
            ShellButton::ToggleSidebar(side) => {
                self.toggle_sidebars(&[side]);
                return false;
            }
            ShellButton::Quit => Action::RequestQuit,
            ShellButton::TabsBack | ShellButton::TabsForward => {
                self.tab_strip.scroll(if button == ShellButton::TabsBack { -1 } else { 1 });
                return false;
            }
            ShellButton::Shortcuts => {
                let lines =
                    crate::views::shortcuts::lines(&self.options.config.keys, &self.plugins);
                self.dialog =
                    Some(crate::views::dialog::Dialog::table("Keyboard shortcuts", lines));
                return false;
            }
            ShellButton::TabList => {
                self.open_tab_list();
                return false;
            }
            ShellButton::Screenshots => {
                self.shelf.toggle();
                return false;
            }
            ShellButton::Connect => {
                self.open_connect();
                return false;
            }
            // Without any, there are only those to install.
            ShellButton::Plugins if self.plugins.plugins.is_empty() => Action::ManagePlugins,
            ShellButton::Plugins => Action::ListPlugins(self.here()),
        };
        self.perform(action)
    }

    pub(super) fn press_in_pane(&mut self, pane: PaneId, mouse: MouseEvent) {
        if self.snapshot().focused_pane() != Some(pane) {
            self.engine.send(ViewCommand::FocusPane { pane }.into());
            self.selection = None;
            return;
        }
        if self.forward_mouse(pane, MouseAction::Press(MouseButton::Left), mouse) {
            self.drag = Some(Drag::Forward(pane, MouseButton::Left));
        } else if let Some(at) = self.pane_cell(pane, mouse) {
            self.selection = Some(Selection::new(pane, at));
            self.drag = Some(Drag::Select);
        }
    }

    pub(super) fn on_drag(&mut self, button: CtButton, mouse: MouseEvent) {
        if let Some(Drag::Forward(pane, held)) = self.drag {
            self.forward_mouse(pane, MouseAction::Drag(held), mouse);
            return;
        }
        if button != CtButton::Left {
            return;
        }
        if let Some(Drag::Panel { from, moved, .. }) = &mut self.drag {
            *moved |= from.x.abs_diff(mouse.column) >= TAB_DRAG_START || from.y != mouse.row;
        }
        match self.drag.clone() {
            Some(Drag::Divider { divider, .. }) => {
                let ratio = divider.ratio_at(mouse.column, mouse.row);
                self.engine.send(Command::ResizeSplit {
                    tab: divider.tab,
                    path: divider.path,
                    ratio,
                });
            }
            Some(Drag::SidebarEdge(sidebar)) => self.drag_sidebar_edge(&sidebar, mouse.column),
            Some(Drag::AreaEdge { sidebar, area, below }) => {
                self.drag_area_edge(&sidebar, area, mouse.row.saturating_sub(below));
            }
            Some(Drag::Select) => {
                if let Some(selection) = self.selection
                    && let Some(at) = self.pane_cell(selection.pane, mouse)
                {
                    self.selection = Some(Selection { head: at, ..selection });
                }
            }
            Some(Drag::Scrollbar { pane, grab }) => self.scroll_to(pane, mouse.row, grab),
            Some(Drag::ToolScrollbar { tool, grab }) => {
                let (list, total) = self.tools.list(tool);
                list.drag(mouse.row, grab, total);
            }
            Some(Drag::InboxScrollbar { grab }) => {
                let inbox = &mut self.tools.inbox;
                inbox.scroll.drag(mouse.row, grab, inbox.total);
            }
            Some(Drag::PluginText(spot)) => {
                if let Some(text) = self.tools.plugins.viewer(spot).and_then(PluginViewer::editor) {
                    text.drag(mouse.column, mouse.row);
                }
            }
            Some(Drag::PluginScrollbar { spot, grab }) => {
                if let Some(viewer) = self.tools.plugins.viewer(spot) {
                    let (list, total) = viewer.list();
                    list.drag(mouse.row, grab, total);
                }
            }
            Some(Drag::PluginsScrollbar { grab }) => {
                if let Some(dialog) = &mut self.plugins_dialog {
                    dialog.drag(mouse.row, grab, &self.plugins);
                }
            }
            Some(Drag::Move { which, from, start }) => {
                let by = (
                    i32::from(mouse.column) - i32::from(from.x),
                    i32::from(mouse.row) - i32::from(from.y),
                );
                self.move_dialog(which, start, by);
            }
            Some(Drag::CommitsScrollbar { list, grab }) => {
                if let Some(push) = &mut self.commits {
                    push.drag(list, mouse.row, grab);
                }
            }
            Some(Drag::PickerScrollbar { grab }) => {
                let (total, _) = self.picker_size();
                let screen = self.screen;
                if let Some(picker) = &mut self.picker {
                    picker.drag(mouse.row, grab, total, screen);
                }
            }
            Some(Drag::DiffScrollbar { pane, grab }) => {
                if let Some(viewer) = &mut self.diff {
                    viewer.drag(pane, Position::new(mouse.column, mouse.row), grab);
                }
            }
            Some(Drag::Sheet(drag)) => {
                if let Some(tab) = self.shown_sheet() {
                    tab.view.drag(drag, Position::new(mouse.column, mouse.row));
                    self.request_rows();
                }
            }
            Some(Drag::DiffSplit) => {
                if let Some(viewer) = &mut self.diff {
                    viewer.resize_files(mouse.column);
                    self.diff_files_width = viewer.files_width();
                }
            }
            Some(Drag::Tab { tab, from, moved }) => self.drag_tab(tab, from, moved, mouse.column),
            Some(Drag::SidebarTab { tab, from, moved }) => {
                self.drag_sidebar_tab(tab, from, moved, mouse.row);
            }
            Some(Drag::Project { project, from, moved }) => {
                self.drag_project(project, from, moved, mouse.row);
            }
            // Where a panel goes is drawn, until it is let go.
            Some(Drag::Panel { .. } | Drag::Forward(..)) | None => {}
        }
    }

    /// Moves the dragged tab to where the pointer is among the others, as
    /// the pointer goes: past the middle of a neighbour, it swaps places.
    fn drag_tab(&mut self, tab: TabId, from: u16, moved: bool, x: u16) {
        if !moved && x.abs_diff(from) < TAB_DRAG_START {
            return;
        }
        self.drag = Some(Drag::Tab { tab, from, moved: true });
        let Some((project, _)) = self.workspace.find_tab(tab) else { return };
        let Some(current) = project.tabs.iter().position(|t| t.id == tab) else { return };
        let others = project.tabs.iter().map(|t| t.id).filter(|id| *id != tab);
        // Tabs scrolled out of the strip have no place on screen: the tab
        // goes among those shown.
        let mut index = None;
        for (position, other) in others.enumerate() {
            let Some(area) = self.hits.area_of(Hit::Tab(other)) else { continue };
            if x < area.x + area.width / 2 {
                index = Some(position);
                break;
            }
            index = Some(position + 1);
        }
        if let Some(index) = index
            && index != current
        {
            self.engine.send(Command::MoveTab { tab, index });
        }
    }

    /// Moves the dragged tab up or down among its project's tabs in the
    /// projects panel, as the pointer goes over their rows.
    fn drag_sidebar_tab(&mut self, tab: TabId, from: u16, moved: bool, y: u16) {
        if !moved && y == from {
            return;
        }
        self.drag = Some(Drag::SidebarTab { tab, from, moved: true });
        let Some((project, _)) = self.workspace.find_tab(tab) else { return };
        let Some(current) = project.tabs.iter().position(|t| t.id == tab) else { return };
        let rows =
            project.tabs.iter().filter(|t| t.id != tab).map(|other| {
                self.hits.area_of(Hit::SidebarTab(other.id)).map(|area| (area.y, area.y))
            });
        if let Some(index) = drop_index(y, current, rows)
            && index != current
        {
            self.engine.send(Command::MoveTab { tab, index });
        }
    }

    /// Moves the dragged project, with its tabs, up or down among the
    /// projects, as the pointer goes over theirs.
    fn drag_project(&mut self, project: ProjectId, from: u16, moved: bool, y: u16) {
        if !moved && y == from {
            return;
        }
        self.drag = Some(Drag::Project { project, from, moved: true });
        let projects = &self.workspace.projects;
        let Some(current) = projects.iter().position(|p| p.id == project) else { return };
        // A project's rows: its own, then its tabs' while unfolded.
        let rows = projects.iter().filter(|p| p.id != project).map(|other| {
            let top = self.hits.area_of(Hit::Project(other.id))?.y;
            let bottom = other
                .tabs
                .iter()
                .filter_map(|tab| self.hits.area_of(Hit::SidebarTab(tab.id)))
                .map(|area| area.y)
                .fold(top, u16::max);
            Some((top, bottom))
        });
        if let Some(index) = drop_index(y, current, rows)
            && index != current
        {
            self.engine.send(Command::MoveProject { project, index });
        }
    }

    /// Ends a drag. A program gets only the releases of presses it got.
    pub(super) fn on_release(&mut self, button: CtButton, mouse: MouseEvent) {
        match self.drag.take() {
            Some(Drag::Select) => match self.selection {
                Some(selection) if !selection.is_empty() => self.perform_copy(),
                _ => self.selection = None,
            },
            Some(Drag::Forward(pane, held)) if held == mouse_button(button) => {
                self.forward_mouse(pane, MouseAction::Release(held), mouse);
            }
            // Another button let go while one is held: the drag goes on.
            drag @ Some(Drag::Forward(..)) => self.drag = drag,
            Some(Drag::Panel { panel, area, moved, .. }) if button == CtButton::Left => {
                if moved {
                    self.drop_panel(panel);
                } else if self.is_alone_in(area) {
                    self.list_panels_in(area);
                }
            }
            // A project clicked, not moved: it folds or unfolds.
            Some(Drag::Project { project, moved: false, .. })
                if button == CtButton::Left
                    && self.workspace.project(project).is_some_and(|p| !p.tabs.is_empty()) =>
            {
                let expanded = !self.view.is_expanded(project);
                let command = ViewCommand::SetProjectExpanded { project, expanded };
                self.perform(Action::Command(command.into()));
            }
            _ => {}
        }
    }

    /// Sends a mouse event to the program in a focused pane if it asked for
    /// mouse events and Shift is not held. Returns whether it was sent.
    pub(super) fn forward_mouse(
        &self,
        pane: PaneId,
        action: MouseAction,
        mouse: MouseEvent,
    ) -> bool {
        let wants_mouse = self.wants_mouse(pane) && !mouse.modifiers.contains(KeyModifiers::SHIFT);
        let Some((x, y)) = self.pane_cell(pane, mouse).filter(|_| wants_mouse) else {
            return false;
        };
        let input = MouseInput { action, x, y, modifiers: modifiers(mouse.modifiers) };
        self.engine.tell(Command::Pane { pane, input: PaneInput::Mouse(input) });
        true
    }

    /// The scrollbar track of a pane and the scroll position of its terminal.
    pub(super) fn scroll_track(&self, pane: PaneId) -> Option<(Rect, screen::ScrollPosition)> {
        let track = self.layout.pane(pane)?.scrollbar;
        let screen = self.screens.screen(pane)?;
        Some((track, screen.info().scroll))
    }

    /// Grabs the thumb, or jumps to where the track was clicked.
    pub(super) fn press_scrollbar(&mut self, pane: PaneId, row: u16) {
        let Some((track, position)) = self.scroll_track(pane) else { return };
        let Some(thumb) = scrollbar::thumb(track.height, position) else { return };
        let at = row.saturating_sub(track.y);
        let grab = if thumb.contains(at) { at - thumb.start } else { thumb.len / 2 };
        self.drag = Some(Drag::Scrollbar { pane, grab });
        self.scroll_to(pane, row, grab);
    }

    /// Grabs the thumb of a tool's list, or jumps to where its track was
    /// clicked.
    pub(super) fn press_tool_scrollbar(&mut self, tool: Tool, row: u16) {
        let (list, total) = self.tools.list(tool);
        if let Some(grab) = list.grab(row, total) {
            self.drag = Some(Drag::ToolScrollbar { tool, grab });
        }
    }

    /// Scrolls so the thumb's top lies `grab` rows above `row`.
    pub(super) fn scroll_to(&self, pane: PaneId, row: u16, grab: u16) {
        let Some((track, position)) = self.scroll_track(pane) else { return };
        let top = i32::from(row) - i32::from(track.y) - i32::from(grab);
        let offset = scrollbar::offset_at(track.height, position, top);
        let max_offset = position.total.saturating_sub(position.visible);
        let scroll = if offset >= max_offset { Scroll::Bottom } else { Scroll::To(offset) };
        self.engine.tell(Command::Pane { pane, input: PaneInput::Scroll(scroll) });
    }

    /// Whether the program in a focused pane handles the mouse itself.
    pub(super) fn wants_mouse(&self, pane: PaneId) -> bool {
        self.snapshot().focused_pane() == Some(pane)
            && self.screens.screen(pane).is_some_and(|s| s.info().mouse_tracking)
    }

    /// Where a dialog was dragged to, if it is open.
    fn offset_of(&self, which: Movable) -> Option<Offset> {
        match which {
            Movable::Dialog => self.dialog.as_ref().map(|dialog| dialog.offset),
            Movable::Commits => self.commits.as_ref().map(|push| push.offset),
            Movable::Picker => self.picker.as_ref().map(|picker| picker.offset),
        }
    }

    /// Moves a dialog by `by` cells from where its drag began, `start`.
    fn move_dialog(&mut self, which: Movable, start: Offset, by: (i32, i32)) {
        let screen = self.screen;
        match which {
            Movable::Dialog => {
                if let Some(dialog) = &mut self.dialog {
                    dialog.offset = start.moved(by, dialog.base_area(screen), screen);
                }
            }
            Movable::Commits => {
                if let Some(push) = &mut self.commits {
                    push.offset = start.moved(by, CommitsDialog::base_area(screen), screen);
                }
            }
            Movable::Picker => {
                if let Some(picker) = &mut self.picker {
                    picker.offset = start.moved(by, picker.base_area(screen), screen);
                }
            }
        }
    }

    /// Shows the pointer shape that fits what is under the mouse.
    pub(super) fn update_pointer(&mut self) {
        let axis = |axis: Axis| match axis {
            Axis::Horizontal => Pointer::ResizeColumns,
            Axis::Vertical => Pointer::ResizeRows,
        };
        let pointer = match (&self.drag, self.hover) {
            (Some(Drag::Divider { divider, .. }), _) => axis(divider.axis),
            (Some(Drag::DiffSplit | Drag::SidebarEdge(_)), _)
            | (None, Some(Hit::DiffSplit | Hit::SidebarEdge(_))) => Pointer::ResizeColumns,
            (Some(Drag::Select | Drag::Sheet(SheetDrag::Text) | Drag::PluginText(_)), _)
            | (
                None,
                Some(
                    Hit::Sheet(SheetHit::Editor)
                    | Hit::Plugin(_, PluginHit::Text | PluginHit::Link(..)),
                ),
            ) => Pointer::Text,
            (Some(Drag::Sheet(SheetDrag::Split) | Drag::AreaEdge { .. }), _)
            | (None, Some(Hit::Sheet(SheetHit::Split) | Hit::AreaEdge(_))) => Pointer::ResizeRows,
            (
                Some(
                    Drag::Move { .. }
                    | Drag::Tab { moved: true, .. }
                    | Drag::Panel { moved: true, .. }
                    | Drag::SidebarTab { moved: true, .. }
                    | Drag::Project { moved: true, .. },
                ),
                _,
            )
            | (None, Some(Hit::MoveHandle(_))) => Pointer::Move,
            (
                Some(
                    Drag::Forward(..)
                    | Drag::Tab { moved: false, .. }
                    | Drag::Panel { moved: false, .. }
                    | Drag::SidebarTab { moved: false, .. }
                    | Drag::Project { moved: false, .. }
                    | Drag::Scrollbar { .. }
                    | Drag::ToolScrollbar { .. }
                    | Drag::InboxScrollbar { .. }
                    | Drag::PluginScrollbar { .. }
                    | Drag::PluginsScrollbar { .. }
                    | Drag::DiffScrollbar { .. }
                    | Drag::Sheet(
                        SheetDrag::Scrollbar(_) | SheetDrag::Sideways(_) | SheetDrag::Output(_),
                    )
                    | Drag::CommitsScrollbar { .. }
                    | Drag::PickerScrollbar { .. },
                ),
                _,
            )
            | (
                None,
                None
                | Some(
                    Hit::Backdrop
                    | Hit::Overlay
                    | Hit::Scrollbar(_)
                    | Hit::ToolScrollbar(_)
                    | Hit::InboxScrollbar
                    | Hit::DiffScrollbar(_)
                    | Hit::Plugin(_, PluginHit::Area | PluginHit::Scrollbar)
                    | Hit::PluginsDialog(
                        PluginsHit::Pane | PluginsHit::Scrollbar | PluginsHit::ListScrollbar,
                    )
                    | Hit::CommitsScrollbar(_),
                ),
            ) => Pointer::Default,
            (None, Some(Hit::Plugin(spot, PluginHit::Point(block, point))))
                if self
                    .tools
                    .plugins
                    .shown(spot)
                    .is_none_or(|viewer| viewer.point_action(block, point).is_none()) =>
            {
                Pointer::Default
            }
            (None, Some(Hit::Divider(index))) => {
                self.layout.dividers.get(index).map_or(Pointer::Default, |d| axis(d.axis))
            }
            (None, Some(Hit::PaneBody(pane))) => {
                if self.wants_mouse(pane) {
                    Pointer::Default
                } else {
                    Pointer::Text
                }
            }
            (None, Some(_)) => Pointer::Hand,
        };
        if pointer != self.pointer {
            if let Err(err) = pointer.apply() {
                tracing::debug!(%err, "pointer shape not set");
            }
            self.pointer = pointer;
        }
    }

    /// Mouse position in cells relative to a pane's terminal, clamped to it.
    pub(super) fn pane_cell(&self, pane: PaneId, mouse: MouseEvent) -> Option<(u16, u16)> {
        let body = self.layout.pane(pane)?.body;
        if body.is_empty() {
            return None;
        }
        let x = mouse.column.clamp(body.x, body.right() - 1) - body.x;
        let y = mouse.row.clamp(body.y, body.bottom() - 1) - body.y;
        Some((x, y))
    }

    /// The row a mark is part of, for what is not the mark's own.
    fn row_of_mark(&self, hit: Hit) -> Hit {
        let Hit::PluginMark(mark) = hit else { return hit };
        match self.plugins.every_mark().nth(mark).and_then(|(_, mark)| mark.at.as_ref()) {
            Some(PluginMarkAt::Project(project)) => Hit::Project(*project),
            Some(PluginMarkAt::Tab(tab)) => Hit::SidebarTab(*tab),
            _ => hit,
        }
    }

    pub(super) fn open_context_menu(&mut self, hit: Hit, at: Position) {
        let hit = self.row_of_mark(hit);
        let entries = match hit {
            Hit::Project(project) => match self.project_menu(project) {
                Some(entries) => entries,
                None => return,
            },
            Hit::Tab(tab) | Hit::SidebarTab(tab) | Hit::CloseTab(tab) => {
                self.tab_menu(tab, self.only_pane(tab))
            }
            // The buttons of a tab's only terminal are on the tab.
            Hit::PaneButton(pane, _) if let Some(tab) = self.alone(pane) => {
                self.tab_menu(tab, Some(pane))
            }
            Hit::PaneBody(pane)
            | Hit::PaneHeader(pane)
            | Hit::PaneButton(pane, _)
            | Hit::Scrollbar(pane)
            | Hit::Inbox(pane) => self.pane_menu(pane),
            Hit::Screenshot(index) => match self.shelf.get(index) {
                Some(shot) => actions::screenshot_menu(&shot.path),
                None => return,
            },
            Hit::FileRow(index) => {
                // Right-click selects, like in editors, and leaves folding.
                let _ = self.tools.files.click(index, false);
                let Some(row) = self.tools.files.tree.rows.get(index).filter(|r| r.is_entry())
                else {
                    return;
                };
                let root = self.tools.files.root_of(index);
                if !row.is_folder() {
                    let (file, root) = (row.path.clone(), root.map(Path::to_owned));
                    return self.ask_file_menu(FileMenu { file, root, at });
                }
                let entry = actions::FileEntry {
                    path: &row.path,
                    kind: EntryKind::Folder,
                    root: matches!(row.kind, RowKind::Root { .. }),
                    text: false,
                    changed: self.tools.files.has_diff(&row.path),
                };
                self.file_menu(entry, root)
            }
            Hit::FileMatch(index) => {
                self.tools.focus(Some(Tool::Files));
                self.tools.files.search.select(index);
                let Some(found) = self.tools.files.search.current() else { return };
                if found.kind == EntryKind::File {
                    let (file, root) = (found.path.clone(), Some(found.root.clone()));
                    return self.ask_file_menu(FileMenu { file, root, at });
                }
                let entry = actions::FileEntry {
                    path: &found.path,
                    kind: found.kind,
                    root: false,
                    text: false,
                    changed: self.tools.files.has_diff(&found.path),
                };
                self.file_menu(entry, Some(&found.root))
            }
            Hit::ChangeRow(index) | Hit::ChangeCheck(index) => {
                self.tools.focus(Some(Tool::Git));
                let _ = self.tools.changes.click(index, false);
                let Some(row) = self.tools.changes.list.rows.get(index) else { return };
                let ChangeRowKind::File { path, status, .. } = &row.kind else { return };
                let cwd = self.tools.files.root_containing(path).or(Some(&row.repository));
                let entries = actions::change_menu(path, *status == FileStatus::Deleted, cwd);
                actions::with_plugins(entries, self.file_plugin_entry(path))
            }
            Hit::Sheet(crate::hit::SheetHit::Cell(row, column)) => {
                let Some(shown) = self.shown_sheet() else { return };
                let tab = shown.id;
                let Some(choices) = shown.view.cell_choices(row, column) else { return };
                actions::cell_menu(tab, choices.follows.as_deref(), choices.edit, choices.null)
            }
            Hit::Database(crate::hit::DatabaseHit::Row(index)) => {
                let Some(entries) = self.database_menu(index) else { return };
                entries
            }
            Hit::Plugin(spot, part) => self.plugin_menu(spot, part),
            // Below the entries: new ones go into the first folder.
            Hit::FileTree => {
                self.tools.focus(Some(Tool::Files));
                let Some(root) = self.tools.files.tree.rows.first() else { return };
                actions::new_entry_menu(&root.path)
            }
            _ => return,
        };
        if !entries.is_empty() {
            self.menu = Some(Menu::new(at, entries));
        }
    }

    fn project_menu(&self, project: ProjectId) -> Option<Vec<MenuEntry>> {
        let root = &self.workspace.project(project)?.root;
        // The shortcut is for the project shown.
        let shown = self.snapshot().active_project().is_some_and(|shown| shown.id == project);
        let key = Some(self.options.config.keys.new_tab.trim());
        let key = key.filter(|key| shown && !key.is_empty()).map(label);
        let entries = actions::project_menu(project, root, key);
        Some(actions::with_plugins(entries, self.project_plugin_entry(project)))
    }

    /// `only` is the terminal of a tab with one.
    fn tab_menu(&self, tab: TabId, only: Option<PaneId>) -> Vec<MenuEntry> {
        let entries = actions::tab_menu(tab, only.map(|pane| (pane, self.offers(pane))));
        actions::with_plugins(entries, only.and_then(|pane| self.pane_plugin_entry(pane)))
    }

    fn pane_menu(&self, pane: PaneId) -> Vec<MenuEntry> {
        let selected = self.selection.is_some_and(|s| s.pane == pane && !s.is_empty());
        let entries = actions::pane_menu(pane, selected, self.alone(pane), self.offers(pane));
        actions::with_plugins(entries, self.pane_plugin_entry(pane))
    }
}

/// Where an item dragged up or down goes among the others: before the first
/// one the pointer is above the middle of. `current` is its index now;
/// `others` gives the first and last row of each other item in order, or
/// `None` where it is out of sight. On a middle row, an item above goes
/// below, and one below goes above, so the dragged item follows the
/// pointer onto the row it reaches. `None` with no other item in sight.
fn drop_index(
    y: u16,
    current: usize,
    others: impl Iterator<Item = Option<(u16, u16)>>,
) -> Option<usize> {
    let mut index = None;
    for (position, rows) in others.enumerate() {
        let Some((top, bottom)) = rows else { continue };
        let middle = top + (bottom - top) / 2;
        if y < middle || (y == middle && position < current) {
            return Some(position);
        }
        index = Some(position + 1);
    }
    index
}

#[cfg(test)]
mod tests {
    use super::drop_index;

    #[test]
    fn a_dragged_row_follows_the_pointer() {
        // Rows 0, 1, 2: the dragged one is on row 1.
        let others = || [Some((0, 0)), Some((2, 2))].into_iter();
        assert_eq!(drop_index(1, 1, others()), Some(1));
        assert_eq!(drop_index(0, 1, others()), Some(0));
        assert_eq!(drop_index(2, 1, others()), Some(2));
        // A taller item is passed at its middle.
        let tall = || [Some((1, 5)), Some((6, 6))].into_iter();
        assert_eq!(drop_index(2, 0, tall()), Some(0));
        assert_eq!(drop_index(3, 0, tall()), Some(1));
        assert_eq!(drop_index(9, 0, tall()), Some(2));
        assert_eq!(drop_index(0, 0, [None].into_iter()), None);
    }
}
