//! The mouse: clicks on the interface's elements, drags of lines and
//! selections, and what the programs in the terminals asked for.

use std::time::{Duration, Instant};

use crossterm::event::{KeyModifiers, MouseButton as CtButton, MouseEvent, MouseEventKind};
use model::{Axis, PaneId, PanelKind, Side, Target, Tool};
use protocol::{ChangeRowKind, Command, EntryKind, FileStatus, PaneInput, RowKind, ViewCommand};
use ratatui::layout::{Position, Rect};
use screen::{MouseAction, MouseButton, MouseInput, Scroll};

use super::{App, Drag};
use crate::{
    actions::{self, Action},
    hit::{DialogButton, Hit, Movable, PaneButton, ShellButton},
    input::{modifiers, mouse_button},
    pointer::Pointer,
    selection::Selection,
    views::{
        changes::Part, empty::Starters, menu::Menu, placement::Offset, push_dialog::PushDialog,
        sessions::SessionPicker,
    },
    widgets::{ListScroll, scrollbar},
};

/// Two clicks on the same element within this time are a double click.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

impl App {
    pub(super) fn on_mouse(&mut self, mouse: MouseEvent) -> bool {
        let hit = self.hits.at(mouse.column, mouse.row);
        self.pointer_at = Position::new(mouse.column, mouse.row);
        if !matches!(mouse.kind, MouseEventKind::Moved) {
            self.hover_since = None;
        }
        match mouse.kind {
            MouseEventKind::Moved => {
                self.keys_lead = false;
                if hit != self.hover {
                    self.hover_since = Some(Instant::now());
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
                if mouse.modifiers.contains(KeyModifiers::SHIFT) && self.diff.is_some() =>
            {
                let up = mouse.kind == MouseEventKind::ScrollUp;
                self.on_sideways_wheel(if up { -1 } else { 1 });
                false
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let up = mouse.kind == MouseEventKind::ScrollUp;
                self.on_wheel(if up { -1 } else { 1 }, hit, mouse);
                false
            }
            MouseEventKind::ScrollLeft | MouseEventKind::ScrollRight => {
                let left = mouse.kind == MouseEventKind::ScrollLeft;
                self.on_sideways_wheel(if left { -1 } else { 1 });
                false
            }
        }
    }

    /// A wheel turned sideways scrolls the diff viewer's lines.
    fn on_sideways_wheel(&mut self, delta: isize) {
        if self.dialog.is_none()
            && let Some(viewer) = &mut self.diff
        {
            viewer.scroll_sideways(delta * 6);
        }
    }

    /// The wheel scrolls what is under the pointer: the picker's list, the
    /// tabs on the title bar, the projects, or a terminal. Under other
    /// overlays nothing scrolls.
    fn on_wheel(&mut self, delta: isize, hit: Option<Hit>, mouse: MouseEvent) {
        if self.dialog.is_none() {
            if let Some(viewer) = &mut self.diff {
                viewer.wheel(mouse.column, delta * 3);
                return;
            }
            if let Some(push) = &mut self.push {
                push.scroll(Position::new(mouse.column, mouse.row), delta);
                return;
            }
        }
        if self.picker.is_some() {
            let (total, rows) = self.picker_size();
            if let Some(picker) = &mut self.picker {
                picker.scroll_by(delta, total, rows);
            }
            return;
        }
        if self.modal() {
            return;
        }
        let at = Position::new(mouse.column, mouse.row);
        if self.layout.top_bar.contains(at) {
            self.tab_strip.scroll(delta);
        } else if self.layout.panel(PanelKind::Projects).is_some_and(|p| p.card.contains(at)) {
            self.project_list.scroll(delta);
        } else if self.layout.panel(PanelKind::Tools).is_some_and(|p| p.card.contains(at)) {
            self.tool_list().0.by(delta * 3);
        } else if let Some(Hit::PaneBody(pane)) = hit
            && let Some((x, y)) = self.pane_cell(pane, mouse)
        {
            let action = if delta < 0 { MouseAction::ScrollUp } else { MouseAction::ScrollDown };
            let input = MouseInput { action, x, y, modifiers: modifiers(mouse.modifiers) };
            self.engine.send(Command::Pane { pane, input: PaneInput::Mouse(input) });
        }
    }

    pub(super) fn on_press(
        &mut self,
        button: CtButton,
        hit: Option<Hit>,
        mouse: MouseEvent,
    ) -> bool {
        let at = Position::new(mouse.column, mouse.row);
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
                _ => false,
            };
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
            let double = self.double_click(hit);
            self.on_diff_press(hit, double);
            return false;
        }
        if self.push.is_some() {
            if let Some(Hit::PushScrollbar(list)) = hit
                && let Some(push) = &mut self.push
            {
                self.drag =
                    push.grab(list, mouse.row).map(|grab| Drag::PushScrollbar { list, grab });
                return false;
            }
            let double = self.double_click(hit);
            self.on_push_press(hit, double);
            return false;
        }
        if self.picker.is_some() {
            match hit {
                Some(Hit::PickerRow(index)) if button == CtButton::Left => {
                    self.choose_session(index);
                }
                Some(Hit::Overlay | Hit::PickerRow(_)) => {}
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
            Hit::PaneHeader(pane) => Action::Command(ViewCommand::FocusPane { pane }.into()),
            Hit::Inbox(pane) => Action::Command(ViewCommand::RevealPane { pane }.into()),
            Hit::PaneButton(pane, PaneButton::Split) => {
                self.open_menu_below(hit, 0, actions::split_menu(pane));
                return false;
            }
            Hit::PaneButton(pane, PaneButton::Close) => Action::ClosePane(pane),
            Hit::ToolScrollbar => {
                self.press_tool_scrollbar(mouse.row);
                return false;
            }
            Hit::Scrollbar(pane) => {
                self.press_scrollbar(pane, mouse.row);
                return false;
            }
            Hit::Divider(index) => {
                self.drag = self.layout.dividers.get(index).and_then(|divider| {
                    let (_, tab) = self.workspace.find_tab(divider.tab)?;
                    Some(Drag::Divider { divider: divider.clone(), panes: tab.layout.panes() })
                });
                return false;
            }
            Hit::PanelEdge(kind) => {
                self.drag = self.layout.panel(kind).copied().map(Drag::Panel);
                return false;
            }
            Hit::Tab(tab) | Hit::SidebarTab(tab) => {
                Action::Command(ViewCommand::SelectTab { tab }.into())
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
            // A project's row expands or collapses it; its tabs' rows switch
            // to them. Without tabs, it switches to the project, which then
            // offers to open one.
            Hit::Project(project) => match self.workspace.project(project) {
                Some(found) if found.tabs.is_empty() => {
                    Action::Command(ViewCommand::SelectProject { project }.into())
                }
                Some(_) => {
                    let expanded = !self.view.is_expanded(project);
                    Action::Command(ViewCommand::SetProjectExpanded { project, expanded }.into())
                }
                None => return false,
            },
            Hit::NewProject => Action::NewProject,
            Hit::ExpandProjects(expanded) => {
                Action::Command(ViewCommand::SetAllExpanded { expanded }.into())
            }
            Hit::Sessions(project) => Action::OpenSessions(project),
            Hit::Shell(button) => return self.on_shell_button(button),
            Hit::Tool(tool) => {
                self.tools.focus(Some(tool));
                Action::Command(ViewCommand::SelectTool { tool }.into())
            }
            Hit::ResetFolders => Action::Command(ViewCommand::ResetFolders.into()),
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
            | Hit::ExpandChanges(_) => {
                self.on_tools_press(hit, double);
                return false;
            }
            Hit::MenuItem(_)
            | Hit::PickerRow(_)
            | Hit::Backdrop
            | Hit::Overlay
            | Hit::MoveHandle(_)
            | Hit::DialogButton(_)
            | Hit::PushCommit(_)
            | Hit::PushFile(_)
            | Hit::PushScrollbar(_)
            | Hit::PushButton(_)
            | Hit::DiffFile(_)
            | Hit::DiffClose
            | Hit::DiffFold(..)
            | Hit::DiffScrollbar(_) => {
                return false;
            }
        };
        self.perform(action)
    }

    /// A press in the tools panel's views.
    fn on_tools_press(&mut self, hit: Hit, double: bool) {
        match hit {
            Hit::FileRow(_) | Hit::FileTree | Hit::FileSearch | Hit::FileMatch(_) => {
                self.on_files_press(hit, double);
            }
            Hit::GitButton(button) => self.on_git_button(button),
            Hit::ExpandChanges(expanded) => self.tools.changes.set_all_expanded(expanded),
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
                | Hit::ExpandChanges(_)
                | Hit::ToolScrollbar
                | Hit::ResetFolders
                | Hit::Tool(_)
        );
        if !in_tools {
            self.tools.focus(None);
        }
        if !matches!(hit, Hit::FileSearch | Hit::FileMatch(_) | Hit::ToolScrollbar) {
            self.tools.files.search.active = false;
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
            ShellButton::TogglePanel(kind) => {
                let visible = self.view.panel(kind).is_some_and(|p| p.visible);
                let toggle = ViewCommand::UpdatePanel { kind, visible: Some(!visible), size: None };
                Action::Command(toggle.into())
            }
            ShellButton::Quit => Action::RequestQuit,
            ShellButton::TabsBack | ShellButton::TabsForward => {
                self.tab_strip.scroll(if button == ShellButton::TabsBack { -1 } else { 1 });
                return false;
            }
            ShellButton::TabList => {
                self.open_tab_list();
                return false;
            }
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
        match self.drag.clone() {
            Some(Drag::Divider { divider, .. }) => {
                let ratio = divider.ratio_at(mouse.column, mouse.row);
                self.engine.send(Command::ResizeSplit {
                    tab: divider.tab,
                    path: divider.path,
                    ratio,
                });
            }
            Some(Drag::Panel(panel)) => {
                let size = match panel.side {
                    Side::Left => mouse.column.saturating_sub(panel.card.x),
                    Side::Right => panel.card.right().saturating_sub(mouse.column + 1),
                    Side::Top => mouse.row.saturating_sub(panel.card.y),
                    Side::Bottom => panel.card.bottom().saturating_sub(mouse.row + 1),
                };
                let resize =
                    ViewCommand::UpdatePanel { kind: panel.kind, visible: None, size: Some(size) };
                self.engine.send(resize.into());
            }
            Some(Drag::Select) => {
                if let Some(selection) = self.selection
                    && let Some(at) = self.pane_cell(selection.pane, mouse)
                {
                    self.selection = Some(Selection { head: at, ..selection });
                }
            }
            Some(Drag::Scrollbar { pane, grab }) => self.scroll_to(pane, mouse.row, grab),
            Some(Drag::ToolScrollbar { grab }) => {
                let (list, total) = self.tool_list();
                list.drag(mouse.row, grab, total);
            }
            Some(Drag::Move { which, from, start }) => {
                let by = (
                    i32::from(mouse.column) - i32::from(from.x),
                    i32::from(mouse.row) - i32::from(from.y),
                );
                self.move_dialog(which, start, by);
            }
            Some(Drag::PushScrollbar { list, grab }) => {
                if let Some(push) = &mut self.push {
                    push.drag(list, mouse.row, grab);
                }
            }
            Some(Drag::DiffScrollbar { pane, grab }) => {
                if let Some(viewer) = &mut self.diff {
                    viewer.drag(pane, Position::new(mouse.column, mouse.row), grab);
                }
            }
            Some(Drag::Forward(..)) | None => {}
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
        self.engine.send(Command::Pane { pane, input: PaneInput::Mouse(input) });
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

    /// Grabs the thumb of the tools panel's list, or jumps to where its
    /// track was clicked.
    pub(super) fn press_tool_scrollbar(&mut self, row: u16) {
        let (list, total) = self.tool_list();
        if let Some(grab) = list.grab(row, total) {
            self.drag = Some(Drag::ToolScrollbar { grab });
        }
    }

    /// The list the tools panel shows, how it is scrolled and how many
    /// rows it has.
    pub(super) fn tool_list(&mut self) -> (&mut ListScroll, usize) {
        self.tools.list(self.view.tool())
    }

    /// Scrolls so the thumb's top lies `grab` rows above `row`.
    pub(super) fn scroll_to(&self, pane: PaneId, row: u16, grab: u16) {
        let Some((track, position)) = self.scroll_track(pane) else { return };
        let top = i32::from(row) - i32::from(track.y) - i32::from(grab);
        let offset = scrollbar::offset_at(track.height, position, top);
        let max_offset = position.total.saturating_sub(position.visible);
        let scroll = if offset >= max_offset { Scroll::Bottom } else { Scroll::To(offset) };
        self.engine.send(Command::Pane { pane, input: PaneInput::Scroll(scroll) });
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
            Movable::Push => self.push.as_ref().map(|push| push.offset),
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
            Movable::Push => {
                if let Some(push) = &mut self.push {
                    push.offset = start.moved(by, PushDialog::base_area(screen), screen);
                }
            }
            Movable::Picker => {
                if let Some(picker) = &mut self.picker {
                    picker.offset = start.moved(by, SessionPicker::base_area(screen), screen);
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
        let side = |side: Side| match side {
            Side::Left | Side::Right => Pointer::ResizeColumns,
            Side::Top | Side::Bottom => Pointer::ResizeRows,
        };
        let pointer = match (&self.drag, self.hover) {
            (Some(Drag::Divider { divider, .. }), _) => axis(divider.axis),
            (Some(Drag::Panel(panel)), _) => side(panel.side),
            (Some(Drag::Select), _) => Pointer::Text,
            (Some(Drag::Move { .. }), _) | (None, Some(Hit::MoveHandle(_))) => Pointer::Move,
            (
                Some(
                    Drag::Forward(..)
                    | Drag::Scrollbar { .. }
                    | Drag::ToolScrollbar { .. }
                    | Drag::DiffScrollbar { .. }
                    | Drag::PushScrollbar { .. },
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
                    | Hit::ToolScrollbar
                    | Hit::DiffScrollbar(_)
                    | Hit::PushScrollbar(_),
                ),
            ) => Pointer::Default,
            (None, Some(Hit::Divider(index))) => {
                self.layout.dividers.get(index).map_or(Pointer::Default, |d| axis(d.axis))
            }
            (None, Some(Hit::PanelEdge(kind))) => {
                self.layout.panel(kind).map_or(Pointer::Default, |p| side(p.side))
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

    pub(super) fn open_context_menu(&mut self, hit: Hit, at: Position) {
        let entries = match hit {
            Hit::Project(project) => actions::project_menu(project),
            Hit::Tab(tab) | Hit::SidebarTab(tab) | Hit::CloseTab(tab) => actions::tab_menu(tab),
            Hit::PaneBody(pane)
            | Hit::PaneHeader(pane)
            | Hit::PaneButton(pane, _)
            | Hit::Scrollbar(pane)
            | Hit::Inbox(pane) => {
                let has_selection = self.selection.is_some_and(|s| s.pane == pane && !s.is_empty());
                actions::pane_menu(pane, has_selection)
            }
            Hit::FileRow(index) => {
                // Right-click selects, like in editors, and leaves folding.
                let _ = self.tools.files.click(index, false);
                let Some(row) = self.tools.files.tree.rows.get(index).filter(|r| r.is_entry())
                else {
                    return;
                };
                let entry = actions::FileEntry {
                    path: &row.path,
                    folder: row.is_folder(),
                    root: matches!(row.kind, RowKind::Root { .. }),
                };
                let root = self.tools.files.root_of(index);
                let project = self.snapshot().active_project().map(|p| p.id);
                actions::file_menu(entry, root, project)
            }
            Hit::FileMatch(index) => {
                self.tools.focus(Some(Tool::Files));
                self.tools.files.search.select(index);
                let Some(found) = self.tools.files.search.current() else { return };
                let entry = actions::FileEntry {
                    path: &found.path,
                    folder: found.kind == EntryKind::Folder,
                    root: false,
                };
                let project = self.snapshot().active_project().map(|p| p.id);
                actions::file_menu(entry, Some(&found.root), project)
            }
            Hit::ChangeRow(index) | Hit::ChangeCheck(index) => {
                self.tools.focus(Some(Tool::Git));
                let _ = self.tools.changes.click(index, false);
                let Some(row) = self.tools.changes.list.rows.get(index) else { return };
                let ChangeRowKind::File { path, status, .. } = &row.kind else { return };
                let cwd = self.tools.files.root_containing(path).or(Some(&row.repository));
                actions::change_menu(path, *status == FileStatus::Deleted, cwd)
            }
            // Below the entries: new ones go into the first folder.
            Hit::FileTree => {
                self.tools.focus(Some(Tool::Files));
                let Some(root) = self.tools.files.tree.rows.first() else { return };
                actions::new_entry_menu(&root.path)
            }
            _ => return,
        };
        self.menu = Some(Menu::new(at, entries));
    }
}
