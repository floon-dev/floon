//! The tabs of the sidebars: which show, which has the keys, and how the
//! user moves them.

use model::{PanelKind, PanelTab, PluginUse};
use protocol::ViewCommand;

use super::{App, Drag};
use crate::{
    actions::{Action, MenuEntry, PanelAction},
    geometry::ScreenLayout,
    hit::Hit,
    sidebars::SeenTabs,
    views::{
        picker::Picker,
        tab_drag::{self, Landing},
        tools,
    },
};

impl App {
    pub(super) fn seen_tabs(&self) -> SeenTabs<'_> {
        SeenTabs { view: &self.view, plugins: &self.plugins }
    }

    /// Whether a sidebar shows something: it has tabs and is not hidden.
    pub(super) fn shows_panel(&self, panel: PanelKind) -> bool {
        self.view.panel(panel).is_some_and(|panel| panel.visible)
            && self.view.sidebars().shown_in(panel).is_some()
    }

    /// The tab that shows in a sidebar, unless that is hidden.
    pub(super) fn visible_tab(&self, panel: PanelKind) -> Option<PanelTab> {
        self.seen_tabs().shown(panel).filter(|_| self.shows_panel(panel))
    }

    /// Whether a sidebar shows `tab`.
    pub(super) fn shows_tab(&self, tab: &PanelTab) -> bool {
        PanelKind::ALL.into_iter().any(|panel| self.visible_tab(panel).as_ref() == Some(tab))
    }

    /// Carries out an action on the tabs of the sidebars.
    pub(super) fn perform_on_panels(&mut self, action: PanelAction) {
        match action {
            PanelAction::Show { tab, panel } => {
                if let Some(view) = tab.plugin() {
                    self.remember_use(PluginUse::View(view.clone()));
                }
                self.show_tab_in(tab, panel);
            }
            PanelAction::Move { tab, to } => self.move_tab(&tab, to, None),
            PanelAction::Hide(tab) => self.hide_tab(tab),
            PanelAction::List(panel) => self.list_panels(panel),
        }
    }

    /// Shows `tab` in its sidebar and gives it the keys.
    pub(super) fn show_tab(&mut self, tab: PanelTab) {
        let panel = self.view.sidebars().opens_in(&tab);
        self.show_tab_in(tab, panel);
    }

    /// Shows `tab` and gives it the keys. Without a tab, it gets one in
    /// `panel`; and a `panel` without any gets it from the other one.
    pub(super) fn show_tab_in(&mut self, tab: PanelTab, panel: PanelKind) {
        let tabs = self.view.sidebars();
        let has = tabs.sidebar_of(&tab).filter(|_| !tabs.tabs_in(panel).is_empty());
        match &tab {
            PanelTab::Plugin(_) => self.tools.focus_plugin(has.unwrap_or(panel)),
            own => self.tools.focus(own.tool()),
        }
        let widen = if has.is_none() { self.room_for(&tab, panel) } else { None };
        let command = match has {
            Some(_) => ViewCommand::ShowPanelTab { tab },
            None => ViewCommand::MovePanelTab { tab, panel, before: None },
        };
        self.showing = Some(self.engine.send(command.into()));
        self.widen(widen);
    }

    /// Takes the keys from a tool that is not on the screen laid out as
    /// `layout`, however that came: another tab shows, its sidebar is hidden
    /// or has no room. One that was asked for keeps them until it is there.
    pub(super) fn free_unseen_keys(&mut self, layout: &ScreenLayout) {
        if self.showing.is_some() {
            return;
        }
        let is_seen = |panel: PanelKind| layout.panel(panel).is_some();
        let seen = match (self.tools.plugins.focused, self.tools.focused_tab()) {
            (Some(panel), _) => {
                is_seen(panel) && matches!(self.visible_tab(panel), Some(PanelTab::Plugin(_)))
            }
            (None, Some(tab)) => PanelKind::ALL
                .into_iter()
                .any(|panel| is_seen(panel) && self.visible_tab(panel).as_ref() == Some(&tab)),
            (None, None) => return,
        };
        if !seen {
            self.tools.focus(None);
        }
    }

    /// A press on the tab at `index` of a sidebar: shows it, and holds it to
    /// be dragged elsewhere.
    pub(super) fn press_panel_tab(&mut self, panel: PanelKind, index: usize) {
        let Some(tab) = self.seen_tabs().of(panel).into_iter().nth(index) else { return };
        self.drag = Some(Drag::PanelTab { tab: tab.clone(), from: self.pointer_at, moved: false });
        self.show_tab(tab);
    }

    /// Lets go of a tab dragged to where the pointer is.
    pub(super) fn drop_panel_tab(&mut self, tab: &PanelTab) {
        let at = self.pointer_at;
        let drop = tab_drag::drop_at(at, tab, &self.layout, &self.hits, self.seen_tabs());
        if let Some(Landing { panel, before, .. }) = drop {
            self.move_tab(tab, panel, before);
        }
    }

    /// Whether the tab the user drags is still there.
    pub(super) fn has_dragged_tab(&self, tab: &PanelTab) -> bool {
        PanelKind::ALL.into_iter().any(|panel| self.seen_tabs().of(panel).contains(tab))
    }

    /// Moves `tab` to a sidebar, before another one there or behind all.
    pub(super) fn move_tab(&mut self, tab: &PanelTab, panel: PanelKind, before: Option<PanelTab>) {
        let from = self.view.sidebars().sidebar_of(tab);
        let leaves = from != Some(panel);
        let has_keys = self.tools.plugins.focused.is_some_and(|focused| {
            from == Some(focused) && self.visible_tab(focused).as_ref() == Some(tab)
        });
        let widen = leaves.then(|| self.room_for(tab, panel)).flatten();
        let command = ViewCommand::MovePanelTab { tab: tab.clone(), panel, before };
        let request = self.engine.send(command.into());
        // The keys of a plugin's panel go with it.
        if leaves && has_keys {
            self.tools.focus_plugin(panel);
            self.showing = Some(request);
        }
        self.widen(widen);
    }

    /// Only once a tab is in its new place: what follows it finds it there.
    fn widen(&mut self, command: Option<ViewCommand>) {
        if let Some(command) = command {
            self.engine.send(command.into());
        }
    }

    /// Widens a sidebar a little where `tab` has no room beside the others.
    fn room_for(&self, tab: &PanelTab, panel: PanelKind) -> Option<ViewCommand> {
        let size = tools::width_with(self.seen_tabs(), panel, tab).min(self.screen.width / 3);
        let narrow = self.view.panel(panel).is_some_and(|panel| panel.size < size);
        narrow.then_some(ViewCommand::UpdatePanel { kind: panel, visible: None, size: Some(size) })
    }

    /// The menu of the tab at `index` of a sidebar.
    pub(super) fn panel_tab_menu(&self, panel: PanelKind, index: usize) -> Vec<MenuEntry> {
        let seen = self.seen_tabs();
        let Some(tab) = seen.of(panel).into_iter().nth(index) else { return Vec::new() };
        let to = panel.other();
        let label = match to {
            PanelKind::Left => "Move to the left sidebar",
            PanelKind::Right => "Move to the right sidebar",
        };
        let moves = seen.has_room(&tab, to, self.screen).then(|| {
            MenuEntry::new(label, Action::Panel(PanelAction::Move { tab: tab.clone(), to }))
        });
        let hides = MenuEntry::new("Hide this tab", Action::Panel(PanelAction::Hide(tab)));
        moves.into_iter().chain([hides]).collect()
    }

    /// Lists what the sidebars can show, below the tabs of `panel`: what is
    /// opened from there comes to that one.
    pub(super) fn list_panels(&mut self, panel: PanelKind) {
        // As far left as it takes to end with the panel.
        let below = self.below(Hit::Panels(panel), 0);
        self.picker = Some(Picker::panels(below, panel, &self.view_context()));
        self.clamp_picker();
    }

    /// Hides the tab of the row at `index` of that list, which stays open.
    pub(super) fn hide_listed_tab(&mut self, index: usize) {
        let ctx = self.view_context();
        let tab = self.picker.as_ref().and_then(|picker| picker.panel_at(index, &ctx));
        if let Some(tab) = tab.filter(|tab| self.view.sidebars().sidebar_of(tab).is_some()) {
            // The next one is lit then, not the first.
            if let Some(picker) = &mut self.picker {
                picker.selected = index;
            }
            self.hide_tab(tab);
        }
    }

    pub(super) fn hide_tab(&mut self, tab: PanelTab) {
        self.engine.send(ViewCommand::HidePanelTab { tab }.into());
    }
}
