//! Keys: to the focused terminal, or to the open overlay.

use std::time::Instant;

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use protocol::{Command, PaneInput, ViewCommand};

use super::{App, Drag, TabKey};
use crate::{
    actions::Action,
    hit::PluginSpot,
    input,
    views::{
        empty::Starters,
        file_search::SearchKey,
        picker::{Choice, Entry, Picker},
        sidebar::ProjectOutcome,
        tab_switcher::TabSwitcher,
        toast::ToastKind,
    },
};

impl App {
    pub(super) fn on_key(&mut self, key: KeyEvent) -> bool {
        if key.kind == KeyEventKind::Release {
            return false;
        }
        if self.came_too_early(key) {
            return false;
        }
        if key.code == KeyCode::Esc && matches!(self.drag, Some(Drag::Panel { moved: true, .. })) {
            self.drag = None;
            return false;
        }
        if self.dialog.is_some() {
            return self.on_dialog_key(key);
        }
        // Wherever the keys go: a plugin's panel has them after a click there.
        if key.code == KeyCode::Esc
            && let Some(pane) = self.seeking_pane()
        {
            self.stop_seeking(pane);
            return false;
        }
        if self.question.is_some() {
            self.on_question_key(key);
            return false;
        }
        if self.on_database_overlay_key(key) {
            return false;
        }
        if self.plugins_dialog.is_some() {
            self.on_plugins_dialog_key(key);
            return false;
        }
        if self.connect.is_some() {
            self.on_connect_key(key);
            return false;
        }
        if self.share.is_some() {
            self.on_share_key(key);
            return false;
        }
        if self.join_shown() {
            if matches!(key.code, KeyCode::Esc | KeyCode::Enter) {
                self.close_join();
            }
            return false;
        }
        if self.pairing_shown() {
            if matches!(key.code, KeyCode::Esc | KeyCode::Enter) {
                self.close_pairing();
            }
            return false;
        }
        if self.diff.is_some() {
            self.on_diff_key(key);
            return false;
        }
        if self.commits.is_some() {
            self.on_commits_key(key);
            return false;
        }
        if self.picker.is_some() {
            self.on_picker_key(key);
            return false;
        }
        if self.switcher.is_some() && self.on_switcher_key(key) {
            return false;
        }
        if self.menu.is_some() {
            return self.on_menu_key(key);
        }
        if let Some(quit) = self.on_shortcut(key) {
            return quit;
        }
        if self.on_tool_key(key) || self.on_table_key(key) {
            return false;
        }
        // A table or console that waits for its database takes no keys.
        if self.shown_sheet_tab().is_some() {
            return false;
        }
        if self.shown_page_tab().is_some() && self.guest.visiting.is_none() {
            self.on_plugin_view_key(PluginSpot::Page, key);
            return false;
        }
        if self.layout.panes.is_empty() && self.guest.visiting.is_none() {
            return self.on_empty_key(key);
        }
        if let Some(key) = input::key_input(key) {
            self.selection = None;
            if self.guest.visiting.is_some() {
                self.send_to_visited(PaneInput::Key(key));
            } else {
                self.send_to_focused(PaneInput::Key(key));
            }
        }
        false
    }

    /// Keys while a menu is open; returns whether to quit.
    fn on_menu_key(&mut self, key: KeyEvent) -> bool {
        let hover = self.pointer_hover();
        let Some(menu) = &mut self.menu else { return false };
        let step = match key.code {
            KeyCode::Up | KeyCode::Left | KeyCode::BackTab => Some(-1),
            KeyCode::Down | KeyCode::Right | KeyCode::Tab => Some(1),
            _ => None,
        };
        if let Some(delta) = step {
            menu.navigate(hover, delta);
            self.keys_lead = true;
            return false;
        }
        match key.code {
            KeyCode::Enter => {
                let action = menu.lit(hover).and_then(|index| menu.action(index));
                self.menu = None;
                action.is_some_and(|action| self.perform(action))
            }
            KeyCode::Esc => {
                self.menu = None;
                false
            }
            _ => false,
        }
    }

    /// Whether `key` answers a dialog that just popped up on its own: the user
    /// may have been typing into a terminal, so that one waits a moment.
    fn came_too_early(&self, key: KeyEvent) -> bool {
        let answers = match key.code {
            KeyCode::Enter => {
                self.dialog.is_some()
                    || self.question.is_some()
                    || self.commits.is_some()
                    || self.connect.is_some()
                    || self.share.is_some()
            }
            KeyCode::Esc => self.question.is_some(),
            _ => false,
        };
        answers && self.popped_up.is_some_and(|at| at.elapsed() < super::POP_UP_GRACE)
    }

    /// The shortcuts that work anywhere: `None` if `key` is none of them,
    /// else whether to quit.
    fn on_shortcut(&mut self, key: KeyEvent) -> Option<bool> {
        if self.quit_key.is_some_and(|binding| binding.matches(&key)) {
            return Some(self.perform(Action::RequestQuit));
        }
        if self.switch_key.is_some_and(|binding| binding.matches(&key)) {
            self.open_switcher();
            return Some(false);
        }
        if let Some(tab_key) = self.tab_keys.of_key(&key) {
            let focused = self.snapshot().focused_pane();
            let action = match tab_key {
                // Like the "+" button: the list of what to open.
                TabKey::NewTab => match self.snapshot().active_project() {
                    Some(project) => Action::OpenSessions(project.id),
                    None => Action::NewProject,
                },
                // Like the terminal's ×: asks first if something still runs
                // in it; the last one closes its tab.
                // A table's, a console's or a plugin's closes its tab.
                TabKey::CloseTerminal => {
                    match (focused, self.shown_sheet_tab().or(self.shown_page_tab())) {
                        (Some(pane), _) => Action::ClosePane(pane),
                        (None, Some(tab)) => Action::CloseTab(tab),
                        (None, None) => return Some(false),
                    }
                }
                TabKey::Split(axis) => match focused {
                    Some(pane) => Action::Command(Command::SplitPane { pane, axis, launch: None }),
                    None => return Some(false),
                },
            };
            return Some(self.perform(action));
        }
        // Only where a terminal lies that way: else the key goes on to
        // the terminal, where Alt+arrows often jump between words.
        if let Some(side) = self.focus_keys.side(&key)
            && let Some(from) = self.snapshot().focused_pane()
            && let Some(pane) = crate::geometry::neighbor(&self.layout.panes, from, side)
        {
            return Some(self.perform(Action::Command(ViewCommand::FocusPane { pane }.into())));
        }
        if self.on_prompt_key(&key) {
            return Some(false);
        }
        if self.screenshots_key.is_some_and(|binding| binding.matches(&key)) {
            self.shelf.toggle();
            return Some(false);
        }
        if self.phone_key.is_some_and(|binding| binding.matches(&key)) {
            self.open_connect();
            return Some(false);
        }
        if self.hide_key.is_some_and(|binding| binding.matches(&key)) {
            self.toggle_hiding();
            return Some(false);
        }
        if let Some(sides) = self.panel_keys.sides(&key) {
            self.toggle_sidebars(sides);
            return Some(false);
        }
        // Last: floon's own shortcuts come first.
        self.on_plugin_key(&key).then_some(false)
    }

    /// Hides the projects marked to hide, or shows them again; says why
    /// not when none is marked, or when every one is.
    pub(super) fn toggle_hiding(&mut self) {
        let hides = self.view.hides(&self.workspace);
        let marked = self.workspace.projects.iter().filter(|p| p.hideable).count();
        if !hides && marked == 0 {
            self.toast(
                "No project is marked to hide · right-click one › Settings…",
                ToastKind::Info,
            );
        } else if !hides && marked == self.workspace.projects.len() {
            self.toast("Every project is marked to hide; one has to stay", ToastKind::Info);
        } else {
            let command = ViewCommand::SetHiding { hiding: !hides };
            self.perform(Action::Command(command.into()));
        }
    }

    /// Goes back to the tab shown before, and lists the others in case
    /// the key comes again.
    fn open_switcher(&mut self) {
        let Some(switcher) = TabSwitcher::open(&self.workspace, &self.view, Instant::now()) else {
            return;
        };
        self.selection = None;
        self.engine.send(ViewCommand::PreviewTab { tab: switcher.tab() }.into());
        self.switcher = Some(switcher);
    }

    /// Keys while the tab switcher is open: its key and the arrows go
    /// through the tabs, Enter chooses, Esc goes back to the first one.
    /// Any other key chooses the tab shown and goes on to it. Returns
    /// whether it took the key.
    fn on_switcher_key(&mut self, key: KeyEvent) -> bool {
        let Some(switcher) = &mut self.switcher else { return false };
        let now = Instant::now();
        let again = self.switch_key.is_some_and(|binding| binding.matches(&key));
        let step = match key.code {
            _ if again => Some(1),
            KeyCode::Down | KeyCode::Tab => Some(1),
            KeyCode::Up | KeyCode::BackTab => Some(-1),
            _ => None,
        };
        if let Some(delta) = step {
            if !again {
                // Once the arrows move, the user takes their time.
                switcher.until = None;
            }
            switcher.step(delta, now);
            let tab = switcher.tab();
            self.engine.send(ViewCommand::PreviewTab { tab }.into());
            return true;
        }
        match key.code {
            KeyCode::Enter => self.choose_switched_tab(),
            KeyCode::Esc => {
                let first = switcher.first();
                self.switcher = None;
                self.engine.send(ViewCommand::SelectTab { tab: first }.into());
            }
            _ => {
                self.choose_switched_tab();
                return false;
            }
        }
        true
    }

    /// Shows the tab the switcher is on for good, and closes it.
    pub(super) fn choose_switched_tab(&mut self) {
        if let Some(switcher) = self.switcher.take() {
            self.engine.send(ViewCommand::SelectTab { tab: switcher.tab() }.into());
        }
    }

    /// Keys for the tool that has them, if one does; returns whether it
    /// took the key.
    fn on_tool_key(&mut self, key: KeyEvent) -> bool {
        (self.tools.projects.focused && self.on_projects_key(key))
            || (self.tools.files.focused && self.on_files_key(key))
            || (self.tools.changes.focused && self.on_changes_key(key))
            || (self.tools.database.focused && self.on_database_key(key))
            || (self.tools.plugins.focused.is_some() && self.on_plugin_panel_key(key))
    }

    /// Keys for the projects while they have them: they move with the
    /// arrows, fold with Left and Right, go to a tab with Enter and give them
    /// back with Esc. Other keys go back to the terminal. Returns whether it
    /// took the key.
    fn on_projects_key(&mut self, key: KeyEvent) -> bool {
        if !is_list_key(key) {
            self.tools.focus(None);
            return false;
        }
        let command = match self.tools.projects.key(key.code, &self.view, &self.workspace) {
            ProjectOutcome::None => return true,
            ProjectOutcome::Expand(project, expanded) => {
                self.engine.send(ViewCommand::SetProjectExpanded { project, expanded }.into());
                return true;
            }
            ProjectOutcome::Leave => {
                self.tools.focus(None);
                return true;
            }
            ProjectOutcome::Tab(tab) => ViewCommand::SelectTab { tab },
            ProjectOutcome::Project(project) => ViewCommand::SelectProject { project },
        };
        // As with a click there, the keys are for what shows now.
        self.tools.focus(None);
        self.stop_visiting();
        self.engine.send(command.into());
        true
    }

    /// Keys for the file browser while it has them: it moves with the
    /// arrows, unfolds with Enter and gives them back with Esc; F2 (or
    /// Shift+F6, like in `JetBrains` editors) renames, Delete deletes. Other
    /// keys go back to the terminal; typing searches the files by name.
    /// Returns whether it took the key.
    pub(super) fn on_files_key(&mut self, mut key: KeyEvent) -> bool {
        if key.code == KeyCode::F(6) && key.modifiers == KeyModifiers::SHIFT {
            key = KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE);
        }
        match self.tools.files.search.key(key) {
            SearchKey::Edited => {
                self.send_file_query();
                return true;
            }
            SearchKey::Taken => return true,
            SearchKey::Open => {
                self.open_match();
                return true;
            }
            SearchKey::Close => {
                self.tools.files.search.close();
                return true;
            }
            SearchKey::Unhandled => {}
        }
        let browser_key = matches!(key.code, KeyCode::F(2) | KeyCode::Delete)
            && key.modifiers.difference(KeyModifiers::SHIFT).is_empty();
        // Over the matches, the tree's selection is hidden: renaming or
        // deleting it would act on a file the user does not see.
        if browser_key && self.tools.files.search.showing() {
            return true;
        }
        if !is_list_key(key) && !browser_key {
            self.tools.focus(None);
            return false;
        }
        let outcome = self.tools.files.key(key.code);
        self.on_files_outcome(outcome);
        true
    }

    /// Keys for the git panel while it has them: it moves with the arrows,
    /// folds with Left and Right, shows changes with Enter, ticks with
    /// Space, goes to the commit message with Tab and gives them back with
    /// Esc. Other keys go back to the terminal. Returns whether it took the
    /// key.
    pub(super) fn on_changes_key(&mut self, key: KeyEvent) -> bool {
        let Some(outcome) = self.tools.changes.key(key) else {
            self.tools.focus(None);
            return false;
        };
        self.on_changes_outcome(outcome);
        true
    }

    /// Keys where the project has no terminal choose what to open, like
    /// the buttons shown there.
    pub(super) fn on_empty_key(&mut self, key: KeyEvent) -> bool {
        let typed = match key.code {
            KeyCode::Enter => '\r',
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => c,
            _ => return false,
        };
        let command = {
            let ctx = self.view_context();
            Starters::new(self.layout.main, &ctx).command_for_key(typed)
        };
        command.is_some_and(|command| self.perform(Action::Command(command)))
    }

    pub(super) fn on_dialog_key(&mut self, key: KeyEvent) -> bool {
        if let Some(running) = self.dialog.as_mut().and_then(|dialog| dialog.running.as_mut()) {
            match (key.code, running.lit) {
                (KeyCode::Down | KeyCode::Tab, _) => running.step(true),
                (KeyCode::Up | KeyCode::BackTab, _) => running.step(false),
                (KeyCode::Enter, Some(pane)) => self.open_running(pane),
                (KeyCode::Enter, None) => return self.confirm_dialog(),
                (KeyCode::Esc, _) => self.dialog = None,
                _ => {}
            }
            return false;
        }
        if let Some(table) = self.dialog.as_mut().and_then(|dialog| dialog.table.as_mut()) {
            match key.code {
                KeyCode::Down | KeyCode::Up | KeyCode::Tab | KeyCode::BackTab => table.step(),
                KeyCode::Enter if table.lit => self.count_table(),
                KeyCode::Enter | KeyCode::Esc => self.dialog = None,
                _ => {}
            }
            return false;
        }
        match key.code {
            KeyCode::Esc => self.dialog = None,
            KeyCode::Enter => return self.confirm_dialog(),
            _ => {
                if let Some(dialog) = &mut self.dialog
                    && let Some(input) = &mut dialog.input
                    && input.handle_key(key)
                {
                    // What was wrong is typed over; a name is checked as
                    // it is typed.
                    dialog.check_typed();
                } else if let Some(dialog) = &mut self.dialog
                    && let Some(settings) = &mut dialog.settings
                    && settings.handle_key(key)
                {
                    dialog.error = None;
                }
            }
        }
        false
    }

    pub(super) fn on_picker_key(&mut self, key: KeyEvent) {
        let (total, rows) = self.picker_size();
        let hover = self.pointer_hover();
        let Some(picker) = &mut self.picker else { return };
        let page = isize::try_from(rows).unwrap_or(1);
        let step = match key.code {
            KeyCode::Up => Some(-1),
            KeyCode::Down => Some(1),
            KeyCode::PageUp => Some(-page),
            KeyCode::PageDown => Some(page),
            _ => None,
        };
        if let Some(delta) = step {
            picker.selected = picker.lit(hover);
            picker.move_selection(delta, total, rows);
            self.keys_lead = true;
            self.settle_picker(delta > 0);
            return;
        }
        let index = picker.lit(hover);
        let branches = matches!(picker.of, Choice::Branch(_));
        let unsearched = picker.query.value().is_empty();
        match key.code {
            KeyCode::Esc | KeyCode::Left | KeyCode::Backspace
                if picker.is_inside() && (unsearched || key.code == KeyCode::Esc) =>
            {
                self.leave_plugin();
            }
            KeyCode::Right if unsearched => {
                self.enter_plugin(index);
            }
            KeyCode::Tab if matches!(picker.of, Choice::Plugins(_)) => {
                self.picker = None;
                self.open_plugins();
            }
            KeyCode::Tab if matches!(picker.of, Choice::Folder(_)) => self.look_inside(index),
            // As its button says.
            KeyCode::Char('+') if matches!(picker.of, Choice::Panels(_)) => {
                self.add_listed_panel(index);
            }
            KeyCode::Esc => self.picker = None,
            KeyCode::Enter if picker.keeps_enter() => {}
            KeyCode::Enter => self.choose_in_picker(index),
            KeyCode::Char('l') if branches && key.modifiers == KeyModifiers::CONTROL => {
                self.branch_history(index);
            }
            _ => {
                let before = picker.query.value().to_owned();
                let typed = picker.query.handle_key(key);
                let searched = picker.query.value() != before;
                if searched {
                    picker.reset();
                }
                // Delete with nothing after the cursor to delete deletes
                // the branch.
                if !typed && key.code == KeyCode::Delete && branches {
                    self.delete_branch(index);
                }
                if searched {
                    // Other rows are under the pointer now: the first that
                    // was found is lit.
                    self.keys_lead = true;
                    self.settle_picker(true);
                    self.find_folders();
                }
            }
        }
    }

    /// Goes into the plugin at `index` of the list, for what it does; whether
    /// it does several things.
    fn enter_plugin(&mut self, index: usize) -> bool {
        let ctx = self.view_context();
        let Some(picker) = &self.picker else { return false };
        let one = picker.plugin_action(index, &ctx).is_some();
        let Some(plugin) = picker.plugin_at(index, &ctx).filter(|_| !one) else { return false };
        if let Some(picker) = &mut self.picker {
            picker.go_into(Some(plugin));
        }
        let (total, _) = self.picker_size();
        if let Some(picker) = &mut self.picker {
            picker.grow(total);
        }
        self.settle_picker(true);
        true
    }

    /// Back to the list of all plugins, on the one that was gone into.
    fn leave_plugin(&mut self) {
        let Some(plugin) = self.picker.as_mut().and_then(Picker::go_back) else { return };
        let (total, rows) = self.picker_size();
        let ctx = self.view_context();
        let Some(picker) = &self.picker else { return };
        let at = picker.row_of(&plugin, &ctx).and_then(|at| isize::try_from(at).ok());
        if let Some(picker) = &mut self.picker {
            picker.move_selection(at.unwrap_or(0), total, rows);
        }
        self.settle_picker(true);
    }

    /// Keeps the picker within its list, which may have changed.
    pub(super) fn clamp_picker(&mut self) {
        let (total, rows) = self.picker_size();
        if let Some(picker) = &mut self.picker {
            picker.clamp(total, rows);
        }
        self.settle_picker(true);
    }

    /// Takes the picker's row on from a heading.
    pub(super) fn settle_picker(&mut self, forward: bool) {
        let Some(picker) = &self.picker else { return };
        if !matches!(picker.of, Choice::Plugins(_)) {
            return;
        }
        let ctx = self.view_context();
        let choices: Vec<_> = picker.entries(&ctx).iter().map(Entry::is_choice).collect();
        if let Some(picker) = &mut self.picker {
            picker.settle(forward, &choices);
        }
    }

    /// How many entries the picker lists, and how many show at once.
    pub(super) fn picker_size(&self) -> (usize, usize) {
        let Some(picker) = &self.picker else { return (0, 0) };
        let total = picker.entries(&self.view_context()).len();
        (total, picker.rows(self.screen))
    }

    /// Carries out the picker's entry at `index`, and closes it; the
    /// branch checked out already leaves it open. A new branch is named
    /// first.
    pub(super) fn choose_in_picker(&mut self, index: usize) {
        let Some(picker) = &self.picker else { return };
        if let Some((project, version)) = picker.synced_at(index, &self.view_context()) {
            self.picker = None;
            self.open_continue(project, &version);
            return;
        }
        if self.enter_plugin(index) || self.choose_folder(index) {
            return;
        }
        let Some(picker) = &self.picker else { return };
        if let Some(action) = picker.plugin_action(index, &self.view_context()) {
            self.picker = None;
            self.perform(action);
            return;
        }
        if let Some(dialog) = picker.new_branch_dialog(index, &self.view_context()) {
            self.picker = None;
            self.dialog = Some(dialog);
            return;
        }
        match picker.command(index, &self.view_context()) {
            Some(Command::Git(request)) => {
                self.picker = None;
                self.send_git(request);
            }
            Some(command) => {
                self.picker = None;
                self.engine.send(command);
            }
            None => {}
        }
    }
}

/// Whether `key` moves through a list in a panel, opens or leaves it.
fn is_list_key(key: KeyEvent) -> bool {
    let moving = matches!(
        key.code,
        KeyCode::Up
            | KeyCode::Down
            | KeyCode::Left
            | KeyCode::Right
            | KeyCode::PageUp
            | KeyCode::PageDown
            | KeyCode::Home
            | KeyCode::End
            | KeyCode::Enter
            | KeyCode::Esc
    );
    moving && key.modifiers.difference(KeyModifiers::SHIFT).is_empty()
}
