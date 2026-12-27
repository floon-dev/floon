//! The Plugins dialog: the plugins the user has on the left; on the right
//! the one chosen, how it is, what it may do, its settings, and what can be
//! done about it.
//!
//! ```text
//! ╭─ Plugins ──────────────┬───────────────────────────────────────────╮
//! │                        │                                           │
//! │  P  Pull requests      │   T  Test runner  ▐ Running ▌   On ▒▒▒██  │
//! │     ● Running          │      1.0.0 · Ada · MIT                    │
//! │                        │                                           │
//! │  T  Test runner        │  Runs a project's tests.                  │
//! │     ● Running          │                                           │
//! │                        │  Permissions ───────────────────────────  │
//! │                        │  ✓ See your projects and tabs             │
//! │                        │                                           │
//! │                        │  Settings ──────────────────────────────  │
//! │                        │  Tests  ▐ npm test                 ▌      │
//! │  + Add a plugin        │  Restart  Log  Remove…             Close  │
//! ╰────────────────────────┴───────────────────────────────────────────╯
//! ```
//!
//! On its other side, Discover, the list on the left is what a search of the
//! public list finds, and the right says the same of a plugin found, with a
//! button that installs it.
//!
//! Adding and removing one are small cards over it; so is what to do while
//! there are none. What the user changes counts at once: a switch or a
//! choice as it is made, text with Enter or once they go on to something
//! else.

mod discover;
mod draw;

pub use draw::render;

use std::{borrow::Cow, time::Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use protocol::{
    Plugin, PluginId, PluginMenu, PluginPlace, PluginRequest, PluginSetting, PluginSettingKind,
    PluginSource, PluginState, PluginView, Plugins, PluginsFound,
};
use ratatui::layout::Rect;

use self::discover::Discover;
use super::form::Field;
use crate::{
    hit::{PluginsButton, PluginsHit},
    widgets::{ListScroll, TextInput},
};

/// What has the keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    List,
    /// What is searched in the public list, which goes through what was
    /// found too.
    Search,
    Field(usize),
    /// Takes a setting back to its default.
    Reset(usize),
    Button(PluginsButton),
}

/// Which plugins the list has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    /// The user's.
    Installed,
    /// Those of the public list.
    Discover,
}

/// What shows: a plugin, or a card over it.
#[derive(Debug)]
enum Page {
    Details,
    /// The end of its log, once it is here.
    Log(Option<String>),
    /// Whether to remove the plugin.
    Remove,
    /// Where the plugin to add is: a folder or an address.
    Add(TextInput),
    /// Whether the user's agents use the plugins.
    Agents,
}

/// A setting as it was told, and what the user makes of it.
#[derive(Debug)]
struct Setting {
    told: PluginSetting,
    field: Field,
    /// Changed, and not told floon yet.
    changed: bool,
}

/// What was pressed, and floon is not done with yet: the button says so.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Wait {
    button: PluginsButton,
    /// The plugin it is about; none for one that is only typed.
    plugin: Option<PluginId>,
}

/// What the user did in the dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginsOutcome {
    None,
    Close,
    /// Wants this done; what comes of it shows in the dialog.
    Ask(PluginRequest),
    Copy(String),
    /// Goes on in what a plugin shows, or with what its command does: the
    /// dialog is done.
    Start(Start),
}

/// Something of a plugin the user can open or run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Start {
    View(PluginView),
    Command { plugin: PluginId, command: String },
}

#[derive(Debug)]
pub struct PluginsDialog {
    side: Side,
    discover: Discover,
    chosen: Option<PluginId>,
    focus: Focus,
    page: Page,
    settings: Vec<Setting>,
    /// What went wrong with what the user wanted.
    error: Option<String>,
    /// What floon is at for the user, as long as that takes.
    waits: Option<Wait>,
    list: ListScroll,
    details: ListScroll,
    /// How many lines the details have.
    lines: usize,
    /// Where it was drawn.
    area: Rect,
    /// The scrollbar the pointer holds is the list's.
    holds_list: bool,
    /// When what the plugin asks for became something else: it is not
    /// allowed by a click meant for what stood there before.
    asks_since: Option<Instant>,
}

impl PluginsDialog {
    #[must_use]
    pub fn new(plugins: &Plugins) -> Self {
        // One that waits for the user comes first.
        let waits = plugins.plugins.iter().find(|plugin| plugin.state == PluginState::Asks);
        let mut dialog = Self {
            side: Side::Installed,
            discover: Discover::default(),
            chosen: waits.or(plugins.plugins.first()).map(|plugin| plugin.id.clone()),
            focus: Focus::List,
            page: Page::Details,
            settings: Vec::new(),
            error: None,
            waits: None,
            list: ListScroll::default(),
            details: ListScroll::default(),
            lines: 0,
            area: Rect::default(),
            holds_list: false,
            asks_since: None,
        };
        dialog.focus = dialog.home();
        dialog.take_settings(plugins);
        // Asked once there is something to tell, and nothing else to decide.
        let some = plugins.plugins.iter().any(Plugin::is_for_agents);
        let newer = plugins.plugins.iter().any(|plugin| plugin.update.is_some());
        if plugins.agents.is_none() && waits.is_none() && !newer && some {
            dialog.ask_agents();
        }
        dialog
    }

    fn ask_agents(&mut self) {
        self.page = Page::Agents;
        self.focus = Focus::Button(PluginsButton::TellAgents);
    }

    /// What has the keys at first: the list, or where there is none, how to
    /// make a plugin.
    fn home(&self) -> Focus {
        match self.side {
            Side::Discover => Focus::Search,
            Side::Installed if self.chosen.is_some() => Focus::List,
            Side::Installed => Focus::Button(PluginsButton::Discover),
        }
    }

    /// Shows the other side.
    fn turn_to(&mut self, side: Side) -> PluginsOutcome {
        self.side = side;
        self.page = Page::Details;
        self.focus = self.home();
        self.details = ListScroll::default();
        match side {
            Side::Installed => PluginsOutcome::None,
            Side::Discover => PluginsOutcome::Ask(self.discover.ask()),
        }
    }

    fn plugin<'a>(&self, plugins: &'a Plugins) -> Option<&'a Plugin> {
        let chosen = self.chosen.as_ref()?;
        plugins.plugins.iter().find(|plugin| plugin.id == *chosen)
    }

    /// Takes how the plugins are now; `before`, how they were. Searches
    /// again where the public list is another one.
    pub fn follow(&mut self, plugins: &Plugins, before: &Plugins) -> Option<PluginRequest> {
        self.follow_installed(plugins, before);
        let searches = self.side == Side::Discover && self.discover.found.is_some();
        (searches && plugins.list != before.list).then(|| self.discover.ask())
    }

    /// Takes what was found for `text`.
    pub fn take_found(&mut self, text: &str, found: PluginsFound) {
        if self.discover.take(text, found) {
            self.details = ListScroll::default();
            self.asks_since = Some(Instant::now());
        }
    }

    /// Takes why a search found nothing.
    pub fn search_failed(&mut self, why: String) {
        self.discover.failed = Some(why);
    }

    fn follow_installed(&mut self, plugins: &Plugins, before: &Plugins) {
        let (now, was) = (self.plugin(plugins), self.plugin(before));
        if now.map(|plugin| &plugin.access) != was.map(|plugin| &plugin.access) {
            self.asks_since = Some(Instant::now());
        }
        if now.is_none() {
            // Removed: the one after it, else the one before.
            let at = before.plugins.iter().position(|old| Some(&old.id) == self.chosen.as_ref());
            let next = plugins.plugins.get(at.unwrap_or(0)).or(plugins.plugins.last());
            let next = next.map(|plugin| plugin.id.clone());
            if matches!(self.page, Page::Add(_)) || self.side == Side::Discover {
                // Behind what is being typed.
                self.chosen = next;
                self.settings.clear();
                self.take_settings(plugins);
            } else {
                self.choose(next, plugins);
            }
            return;
        }
        self.take_settings(plugins);
        self.keep_focus(plugins);
    }

    /// Whether the plugin chosen asks for something else since a moment.
    #[must_use]
    pub fn asks_anew(&self, grace: std::time::Duration) -> bool {
        self.asks_since.is_some_and(|since| since.elapsed() < grace)
    }

    /// Takes the settings as they are told now, but for those the user is
    /// changing.
    fn take_settings(&mut self, plugins: &Plugins) {
        let told = self.plugin(plugins).map(|plugin| plugin.settings.as_slice());
        let told = told.unwrap_or_default();
        let mut before = std::mem::take(&mut self.settings);
        self.settings = told
            .iter()
            .map(|told| {
                let known = before.iter().position(|known| known.told.id == told.id);
                match known.map(|at| before.swap_remove(at)) {
                    Some(known) if known.changed && known.told.kind == told.kind => {
                        Setting { told: told.clone(), ..known }
                    }
                    Some(known) if known.told == *told => known,
                    _ => Setting::of(told),
                }
            })
            .collect();
    }

    /// Back to the list where what had the keys is gone; turning a plugin on
    /// and off is one place.
    fn keep_focus(&mut self, plugins: &Plugins) {
        self.focus = match (self.focus, self.plugin(plugins)) {
            (Focus::Button(PluginsButton::TurnOn), Some(plugin)) if plugin.enabled => {
                Focus::Button(PluginsButton::TurnOff)
            }
            (Focus::Button(PluginsButton::TurnOff), Some(plugin)) if !plugin.enabled => {
                Focus::Button(PluginsButton::TurnOn)
            }
            (Focus::Button(PluginsButton::AskAgents | PluginsButton::TellNoAgents), _)
                if !matches!(self.page, Page::Agents) =>
            {
                Focus::Button(Self::agents(plugins))
            }
            (focus, _) => focus,
        };
        if !self.stops(plugins).contains(&self.focus) {
            self.focus = self.home();
        }
    }

    fn choose(&mut self, plugin: Option<PluginId>, plugins: &Plugins) {
        if plugin == self.chosen && matches!(self.page, Page::Details) {
            return;
        }
        self.chosen = plugin;
        self.page = Page::Details;
        self.focus = self.home();
        self.error = None;
        self.settings.clear();
        self.details = ListScroll::default();
        self.list.reveal();
        self.take_settings(plugins);
    }

    /// Shows the plugin the user just added.
    pub fn added(&mut self, plugin: PluginId, plugins: &Plugins) {
        self.waits = None;
        self.show_installed(plugin, plugins);
    }

    fn show_installed(&mut self, plugin: PluginId, plugins: &Plugins) {
        // Also one that was chosen before is shown from its start.
        (self.side, self.chosen) = (Side::Installed, None);
        self.choose(Some(plugin), plugins);
    }

    /// Shows what went wrong.
    pub fn failed(&mut self, why: String) {
        self.waits = None;
        self.error = Some(why);
    }

    /// floon is at the plugin's newer version, since before this was opened.
    pub fn updating(&mut self, plugin: PluginId) {
        self.waits = Some(Wait { button: PluginsButton::Update, plugin: Some(plugin) });
    }

    /// Whether it waits for floon, so its spinner needs frames.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        self.waits.is_some()
    }

    /// What `button` says while floon is at what it does, for what shows.
    fn waits_for(&self, button: PluginsButton) -> Option<&'static str> {
        let wait = self.waits.as_ref().filter(|wait| wait.button == button)?;
        let found = || self.discover.plugin().map(|plugin| &plugin.id);
        let (shown, says) = match button {
            PluginsButton::Update => (self.chosen.as_ref(), "Updating…"),
            PluginsButton::Install => (found(), "Installing…"),
            _ => (None, "Fetching…"),
        };
        (wait.plugin.as_ref() == shown).then_some(says)
    }

    /// What the user wanted is done.
    pub fn done(&mut self) {
        self.waits = None;
    }

    /// The plugin whose log shows.
    #[must_use]
    pub fn log_of(&self) -> Option<&PluginId> {
        self.chosen.as_ref().filter(|_| matches!(self.page, Page::Log(_)))
    }

    /// Shows the end of the log of `plugin`, if it still shows.
    pub fn take_log(&mut self, plugin: &PluginId, text: String) {
        let at_end = self.details.offset.saturating_add(self.details.page()) >= self.lines;
        if self.chosen.as_ref() == Some(plugin)
            && let Page::Log(log) = &mut self.page
        {
            // It stays at the end, unless the user looks further up.
            if log.is_none() || at_end {
                self.details.offset = usize::MAX;
            }
            *log = Some(text);
        }
    }

    /// What `plugin` can be used for now, as the user reads it: its pages, its
    /// panels, and its commands but for those that need a file.
    fn starts(plugin: &Plugin) -> Vec<(Cow<'_, str>, Start)> {
        if !plugin.enabled || !plugin.state.is_usable() {
            return Vec::new();
        }
        let id = &plugin.id;
        let views = [PluginPlace::Tab, PluginPlace::Panel].into_iter().flat_map(|place| {
            plugin.views.iter().filter(move |view| view.place == place).map(|view| {
                let open = PluginView { plugin: id.clone(), view: view.id.clone() };
                (format!("Open {}", view.title).into(), Start::View(open))
            })
        });
        let commands = plugin.commands.iter().filter(|command| command.menus != [PluginMenu::File]);
        let commands = commands.map(|command| {
            let run = Start::Command { plugin: id.clone(), command: command.id.clone() };
            (command.title.as_str().into(), run)
        });
        views.chain(commands).collect()
    }

    /// What can be done about the plugin that shows.
    fn actions(&self, plugins: &Plugins) -> Vec<(PluginsButton, &'static str)> {
        use PluginsButton as B;
        match (&self.page, self.plugin(plugins)) {
            _ if self.side == Side::Discover => Vec::new(),
            (Page::Details, Some(plugin)) => {
                let runs = plugin.enabled && plugin.state != PluginState::Asks;
                let restart = runs.then_some((B::Restart, "Restart"));
                restart.into_iter().chain([(B::Log, "Log"), (B::AskRemove, "Remove…")]).collect()
            }
            _ => Vec::new(),
        }
    }

    /// The buttons that end what shows, and whether one is the one to press
    /// unless another has the keys.
    fn answers<'a>(&self, plugins: &'a Plugins) -> Vec<(PluginsButton, Cow<'a, str>, bool)> {
        use PluginsButton as B;
        let answers = match (&self.page, self.plugin(plugins)) {
            (Page::Add(_), _) => vec![(B::Back, "Cancel", false), (B::AddTyped, "Add", true)],
            (Page::Agents, _) => {
                vec![(B::TellNoAgents, "No", false), (B::TellAgents, "Yes", true)]
            }
            _ if self.side == Side::Discover => {
                let own = match self.discover.plugin() {
                    _ if self.discover.failed.is_some() => Some((B::TryAgain, "Try again", true)),
                    Some(found) if has(plugins, &found.id) => {
                        Some((B::ShowInstalled, "Show", false))
                    }
                    Some(_) => Some((B::Install, "Install", true)),
                    None => self.discover.found.is_some().then_some((B::CopyNew, "Copy", true)),
                };
                [(B::Close, "Close", false)].into_iter().chain(own).collect()
            }
            (Page::Remove, Some(_)) => {
                vec![(B::Back, "Keep", false), (B::Remove, "Remove", false)]
            }
            (Page::Log(_), Some(_)) => vec![(B::Back, "Back", false), (B::Close, "Close", false)],
            (Page::Details, Some(plugin)) if plugin.state == PluginState::Asks => {
                vec![(B::Close, "Close", false), (B::Allow, "Allow", true)]
            }
            (Page::Details, Some(plugin)) if plugin.update.is_some() => {
                vec![(B::Close, "Close", false), (B::Update, "Update", true)]
            }
            (Page::Details, Some(plugin)) => {
                let first = Self::starts(plugin).into_iter().next();
                let start = first.map(|(title, _)| (B::Use, title, true));
                return [(B::Close, "Close".into(), false)].into_iter().chain(start).collect();
            }
            _ => vec![(B::Close, "Close", false)],
        };
        let whole =
            |(button, label, primary): (_, &'static str, _)| (button, label.into(), primary);
        answers.into_iter().map(whole).collect()
    }

    /// What the switch below the list does: turning it on says first what
    /// that is.
    fn agents(plugins: &Plugins) -> PluginsButton {
        match plugins.agents {
            Some(true) => PluginsButton::TellNoAgents,
            _ => PluginsButton::AskAgents,
        }
    }

    /// All that can have the keys, in the order Tab goes through.
    fn stops(&self, plugins: &Plugins) -> Vec<Focus> {
        use PluginsButton as B;
        let mut stops = Vec::new();
        let details = matches!(self.page, Page::Details);
        let discovers = details && self.side == Side::Discover;
        let plugin = self.plugin(plugins).filter(|_| details && !discovers);
        if discovers {
            stops.push(Focus::Search);
        } else if let Some(plugin) = plugin {
            stops.push(Focus::List);
            stops.push(Focus::Button(if plugin.enabled { B::TurnOff } else { B::TurnOn }));
            stops.extend((0..Self::starts(plugin).len()).map(|at| Focus::Button(B::Start(at))));
            for (index, setting) in self.settings.iter().enumerate() {
                stops.push(Focus::Field(index));
                if setting.told.is_set {
                    stops.push(Focus::Reset(index));
                }
            }
        } else if details {
            stops.extend([B::Discover, B::CopyNew, B::Add].map(Focus::Button));
        }
        let actions = self.actions(plugins).into_iter().map(|(button, _)| button);
        let answers = self.answers(plugins).into_iter().map(|(button, ..)| button);
        stops.extend(actions.chain(answers).map(Focus::Button));
        if plugin.is_some() || discovers {
            stops.extend(
                [Self::agents(plugins), B::Add, B::Installed, B::Discover].map(Focus::Button),
            );
        }
        stops
    }

    fn go(&mut self, by: isize, plugins: &Plugins) {
        let stops = self.stops(plugins);
        let at = stops.iter().position(|stop| *stop == self.focus);
        let next = match at {
            Some(at) => (at.cast_signed() + by).rem_euclid(stops.len().cast_signed()),
            None => 0,
        };
        self.focus = stops[next.cast_unsigned()];
        self.details.reveal();
    }

    /// Chooses the plugin `by` further down the list.
    fn step(&mut self, by: isize, plugins: &Plugins) {
        let at = plugins.plugins.iter().position(|one| Some(&one.id) == self.chosen.as_ref());
        let last = plugins.plugins.len().saturating_sub(1);
        let next = at.unwrap_or(0).saturating_add_signed(by).min(last);
        self.choose(plugins.plugins.get(next).map(|plugin| plugin.id.clone()), plugins);
    }

    /// Tells floon what was typed into the setting that has the keys.
    fn commit(&mut self) -> PluginsOutcome {
        let Focus::Field(index) = self.focus else { return PluginsOutcome::None };
        let (Some(setting), Some(plugin)) = (self.settings.get_mut(index), &self.chosen) else {
            return PluginsOutcome::None;
        };
        if !setting.changed {
            return PluginsOutcome::None;
        }
        match setting.field.value() {
            Ok(value) => {
                setting.changed = false;
                self.error = None;
                if setting.told.kind == PluginSettingKind::Secret {
                    // Not kept here; and one that was only looked at, typed
                    // into and emptied, stays what it is.
                    *setting = Setting::of(&setting.told);
                    if value.is_none() {
                        return PluginsOutcome::None;
                    }
                }
                let (plugin, setting) = (plugin.clone(), setting.told.id.clone());
                PluginsOutcome::Ask(PluginRequest::Set { plugin, setting, value })
            }
            Err(wrong) => {
                self.error = Some(wrong);
                PluginsOutcome::None
            }
        }
    }

    /// As [`Self::commit`], for going on to something else: whether that
    /// can be, as nothing typed is wrong.
    fn leave(&mut self) -> Result<Option<PluginRequest>, ()> {
        match self.commit() {
            PluginsOutcome::Ask(request) => Ok(Some(request)),
            _ if self.is_changed() => Err(()),
            _ => Ok(None),
        }
    }

    fn is_changed(&self) -> bool {
        matches!(self.focus, Focus::Field(index)
            if self.settings.get(index).is_some_and(|setting| setting.changed))
    }

    /// Whether text is typed where the keys go.
    fn types(&self) -> bool {
        match (&self.page, self.focus) {
            (Page::Add(_), _) | (Page::Details, Focus::Search) => true,
            (Page::Details, Focus::Field(index)) => {
                self.settings.get(index).is_some_and(|setting| setting.field.is_text())
            }
            _ => false,
        }
    }

    /// A key; several things may come of it, in this order.
    pub fn key(&mut self, key: KeyEvent, plugins: &Plugins) -> Vec<PluginsOutcome> {
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let outcome = match key.code {
            KeyCode::Esc => return vec![self.back()],
            KeyCode::Tab | KeyCode::BackTab => {
                let by = if shift || key.code == KeyCode::BackTab { -1 } else { 1 };
                return self.leaving(|dialog| {
                    dialog.go(by, plugins);
                    PluginsOutcome::None
                });
            }
            KeyCode::Enter if matches!(self.page, Page::Add(_)) => match self.focus {
                Focus::Button(button) => self.press(button, plugins),
                _ => PluginsOutcome::None,
            },
            _ if matches!(self.page, Page::Log(_) | Page::Remove | Page::Agents) => {
                return vec![self.page_key(key, plugins)];
            }
            _ => match self.focus {
                _ if matches!(self.page, Page::Add(_)) => self.type_into(key),
                Focus::List => self.list_key(key, plugins),
                Focus::Search => self.search_key(key, plugins),
                Focus::Field(index) => match key.code {
                    KeyCode::Enter => self.commit(),
                    KeyCode::Up | KeyCode::Down => {
                        let by = if key.code == KeyCode::Up { -1 } else { 1 };
                        return self.leaving(|dialog| {
                            dialog.go(by, plugins);
                            PluginsOutcome::None
                        });
                    }
                    _ => self.type_into_setting(index, key),
                },
                Focus::Reset(index) => match key.code {
                    KeyCode::Enter | KeyCode::Char(' ') => self.reset(index),
                    _ => self.button_key(key, plugins),
                },
                Focus::Button(button) => match key.code {
                    KeyCode::Enter | KeyCode::Char(' ') => self.press(button, plugins),
                    _ => self.button_key(key, plugins),
                },
            },
        };
        vec![outcome]
    }

    /// Does `then` once what was typed is told floon; nothing while that is
    /// wrong.
    fn leaving(&mut self, then: impl FnOnce(&mut Self) -> PluginsOutcome) -> Vec<PluginsOutcome> {
        let Ok(typed) = self.leave() else { return Vec::new() };
        let mut outcomes: Vec<_> = typed.map(PluginsOutcome::Ask).into_iter().collect();
        outcomes.push(then(self));
        outcomes
    }

    /// Esc: undoes what was typed, else goes back a page, else closes.
    fn back(&mut self) -> PluginsOutcome {
        self.error = None;
        if let Focus::Field(index) = self.focus
            && let Some(setting) = self.settings.get_mut(index).filter(|setting| setting.changed)
        {
            *setting = Setting::of(&setting.told);
            return PluginsOutcome::None;
        }
        if matches!(self.page, Page::Details) {
            if self.side == Side::Discover {
                if !self.discover.search.value().is_empty() {
                    return self.search_for("");
                }
                if self.chosen.is_none() {
                    // To what it was opened from.
                    return self.turn_to(Side::Installed);
                }
            }
            return PluginsOutcome::Close;
        }
        self.page = Page::Details;
        self.focus = self.home();
        self.details = ListScroll::default();
        PluginsOutcome::None
    }

    /// Searches the public list for `text`.
    fn search_for(&mut self, text: &str) -> PluginsOutcome {
        self.discover.search = TextInput::new(text);
        self.focus = Focus::Search;
        PluginsOutcome::Ask(self.discover.ask())
    }

    fn search_key(&mut self, key: KeyEvent, plugins: &Plugins) -> PluginsOutcome {
        match key.code {
            KeyCode::Up | KeyCode::Down => {
                if self.discover.step(if key.code == KeyCode::Up { -1 } else { 1 }) {
                    self.details = ListScroll::default();
                }
            }
            KeyCode::PageUp | KeyCode::PageDown => self.scroll(key.code),
            // To the button first: what it may do is agreed to with it.
            KeyCode::Enter => {
                let own = self.answers(plugins).pop().map(|(button, ..)| button);
                if let Some(button) = own.filter(|button| *button != PluginsButton::Close) {
                    self.focus = Focus::Button(button);
                }
            }
            _ => {
                let before = self.discover.search.value().to_owned();
                self.discover.search.handle_key(key);
                if self.discover.search.value() != before {
                    self.error = None;
                    return PluginsOutcome::Ask(self.discover.ask());
                }
            }
        }
        PluginsOutcome::None
    }

    fn list_key(&mut self, key: KeyEvent, plugins: &Plugins) -> PluginsOutcome {
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.step(-1, plugins),
            KeyCode::Down | KeyCode::Char('j') => self.step(1, plugins),
            KeyCode::Enter | KeyCode::Right => {
                // Straight to what it waits for; else Enter goes to using it,
                // and → to its settings.
                let stops = self.stops(plugins);
                let [allow, update, uses] =
                    [PluginsButton::Allow, PluginsButton::Update, PluginsButton::Use]
                        .map(Focus::Button);
                let settings = Focus::Field(0);
                let to = match key.code {
                    KeyCode::Enter => [allow, update, uses, settings],
                    _ => [allow, update, settings, uses],
                };
                match to.into_iter().find(|to| stops.contains(to)) {
                    Some(to) => self.focus = to,
                    None => self.go(1, plugins),
                }
                self.details.reveal();
            }
            KeyCode::Char(' ') => {
                let on = self.plugin(plugins).is_some_and(|plugin| plugin.enabled);
                let button = if on { PluginsButton::TurnOff } else { PluginsButton::TurnOn };
                return self.press(button, plugins);
            }
            KeyCode::Delete | KeyCode::Backspace => {
                return self.press(PluginsButton::AskRemove, plugins);
            }
            KeyCode::PageUp | KeyCode::PageDown => self.scroll(key.code),
            KeyCode::Char('/') => return self.turn_to(Side::Discover),
            KeyCode::Char('q') => return PluginsOutcome::Close,
            _ => {}
        }
        PluginsOutcome::None
    }

    fn button_key(&mut self, key: KeyEvent, plugins: &Plugins) -> PluginsOutcome {
        match key.code {
            KeyCode::Left | KeyCode::Up => self.go(-1, plugins),
            KeyCode::Right | KeyCode::Down => self.go(1, plugins),
            KeyCode::PageUp | KeyCode::PageDown => self.scroll(key.code),
            _ => {}
        }
        PluginsOutcome::None
    }

    /// Keys of the pages with nothing to fill in.
    fn page_key(&mut self, key: KeyEvent, plugins: &Plugins) -> PluginsOutcome {
        let log = matches!(self.page, Page::Log(_));
        match (key.code, self.focus) {
            (KeyCode::Up | KeyCode::Char('k'), _) if log => self.details.by(-1),
            (KeyCode::Down | KeyCode::Char('j'), _) if log => self.details.by(1),
            (KeyCode::PageUp | KeyCode::PageDown, _) => self.scroll(key.code),
            (KeyCode::Home, _) => self.details.offset = 0,
            (KeyCode::End, _) => self.details.offset = usize::MAX,
            (KeyCode::Enter | KeyCode::Char(' '), Focus::Button(button)) => {
                return self.press(button, plugins);
            }
            _ => return self.button_key(key, plugins),
        }
        PluginsOutcome::None
    }

    fn scroll(&mut self, key: KeyCode) {
        let page = self.details.page().cast_signed();
        self.details.by(if key == KeyCode::PageUp { -page } else { page });
    }

    fn type_into(&mut self, key: KeyEvent) -> PluginsOutcome {
        if let Page::Add(folder) = &mut self.page
            && folder.handle_key(key)
        {
            self.error = None;
        }
        PluginsOutcome::None
    }

    fn type_into_setting(&mut self, index: usize, key: KeyEvent) -> PluginsOutcome {
        let Some(setting) = self.settings.get_mut(index) else { return PluginsOutcome::None };
        if !setting.field.key(key) {
            return PluginsOutcome::None;
        }
        self.setting_changed(index)
    }

    /// Something else is filled in: text waits until it is whole.
    fn setting_changed(&mut self, index: usize) -> PluginsOutcome {
        let Some(setting) = self.settings.get_mut(index) else { return PluginsOutcome::None };
        setting.changed = true;
        self.error = None;
        if setting.field.is_text() { PluginsOutcome::None } else { self.commit() }
    }

    fn reset(&mut self, index: usize) -> PluginsOutcome {
        let (Some(setting), Some(plugin)) = (self.settings.get_mut(index), &self.chosen) else {
            return PluginsOutcome::None;
        };
        setting.changed = false;
        self.focus = Focus::Field(index);
        self.error = None;
        let (plugin, setting) = (plugin.clone(), setting.told.id.clone());
        PluginsOutcome::Ask(PluginRequest::Set { plugin, setting, value: None })
    }

    pub fn paste(&mut self, text: &str) -> Vec<PluginsOutcome> {
        if let Page::Add(folder) = &mut self.page {
            folder.insert(text.trim());
            self.error = None;
        } else if self.focus == Focus::Search {
            self.discover.search.insert(text.trim());
            return vec![PluginsOutcome::Ask(self.discover.ask())];
        } else if let Focus::Field(index) = self.focus
            && self.types()
            && let Some(setting) = self.settings.get_mut(index)
        {
            setting.field.paste(text);
            setting.changed = true;
            self.error = None;
        }
        Vec::new()
    }

    /// A click; several things may come of it, in this order.
    pub fn click(&mut self, hit: PluginsHit, plugins: &Plugins) -> Vec<PluginsOutcome> {
        // Within the field that is typed into nothing is left.
        if hit == PluginsHit::Pane
            || matches!((hit, self.focus), (PluginsHit::Field(to), Focus::Field(from)) if to == from)
                && self.types()
        {
            return Vec::new();
        }
        self.leaving(|dialog| match hit {
            PluginsHit::Row(index) if dialog.side == Side::Discover => {
                if dialog.discover.choose(index) {
                    dialog.details = ListScroll::default();
                }
                dialog.focus = Focus::Search;
                PluginsOutcome::None
            }
            PluginsHit::Search => {
                dialog.focus = Focus::Search;
                PluginsOutcome::None
            }
            PluginsHit::Category(index) => {
                let plugin = dialog.discover.plugin();
                let category = plugin.and_then(|plugin| plugin.about.categories.get(index));
                match category.map(|category| category.for_people()) {
                    Some(category) => dialog.search_for(category),
                    None => PluginsOutcome::None,
                }
            }
            PluginsHit::Row(index) => {
                let plugin = plugins.plugins.get(index).map(|plugin| plugin.id.clone());
                dialog.choose(plugin, plugins);
                dialog.focus = Focus::List;
                PluginsOutcome::None
            }
            PluginsHit::Field(index) => {
                dialog.focus = Focus::Field(index);
                let setting = dialog.settings.get_mut(index);
                if setting.is_some_and(|setting| setting.field.click()) {
                    dialog.setting_changed(index)
                } else {
                    PluginsOutcome::None
                }
            }
            PluginsHit::Choice(index, option) => {
                dialog.focus = Focus::Field(index);
                let setting = dialog.settings.get_mut(index);
                if setting.is_some_and(|setting| setting.field.choose(option)) {
                    dialog.setting_changed(index)
                } else {
                    PluginsOutcome::None
                }
            }
            PluginsHit::Reset(index) => dialog.reset(index),
            PluginsHit::Button(button) => {
                dialog.focus = Focus::Button(button);
                dialog.press(button, plugins)
            }
            PluginsHit::Pane | PluginsHit::Scrollbar | PluginsHit::ListScrollbar => {
                PluginsOutcome::None
            }
        })
    }

    /// A click beside it: closes the card on top, or the dialog.
    pub fn close(&mut self) -> Vec<PluginsOutcome> {
        self.leaving(|dialog| match dialog.page {
            Page::Add(_) | Page::Remove | Page::Agents => dialog.back(),
            Page::Details | Page::Log(_) => PluginsOutcome::Close,
        })
    }

    /// Opens or runs what the plugin that shows has at `at`.
    fn start(&self, at: usize, plugins: &Plugins) -> PluginsOutcome {
        let start = self.plugin(plugins).and_then(|one| Self::starts(one).into_iter().nth(at));
        start.map_or(PluginsOutcome::None, |(_, start)| PluginsOutcome::Start(start))
    }

    /// Whether `button` has to wait: plugins are fetched one after the other.
    fn is_held_up(&mut self, button: PluginsButton) -> bool {
        use PluginsButton as B;
        let waits = self.waits.is_some() && matches!(button, B::AddTyped | B::Update | B::Install);
        if waits && self.waits_for(button).is_none() {
            self.error = Some("Another plugin is not ready yet. Try again in a moment.".into());
        }
        waits
    }

    fn press(&mut self, button: PluginsButton, plugins: &Plugins) -> PluginsOutcome {
        use PluginsButton as B;
        self.error = None;
        if self.is_held_up(button) {
            return PluginsOutcome::None;
        }
        match button {
            B::Close => return PluginsOutcome::Close,
            B::Use => return self.start(0, plugins),
            B::Start(at) => return self.start(at, plugins),
            B::Back => return self.back(),
            B::CopyNew => return PluginsOutcome::Copy(new_command()),
            B::Installed => return self.turn_to(Side::Installed),
            B::Discover => return self.turn_to(Side::Discover),
            B::TryAgain => {
                self.focus = Focus::Search;
                return PluginsOutcome::Ask(self.discover.ask());
            }
            B::Install => {
                let Some(install) = self.discover.install() else { return PluginsOutcome::None };
                let plugin = self.discover.plugin().map(|plugin| plugin.id.clone());
                self.waits = Some(Wait { button, plugin });
                return PluginsOutcome::Ask(install);
            }
            B::ShowInstalled => {
                let found = self.discover.plugin().map(|plugin| plugin.id.clone());
                if let Some(plugin) = found {
                    self.show_installed(plugin, plugins);
                }
                return PluginsOutcome::None;
            }
            B::Add => {
                self.page = Page::Add(TextInput::default());
                self.focus = Focus::Button(B::AddTyped);
                return PluginsOutcome::None;
            }
            B::AddTyped => {
                let Page::Add(typed) = &self.page else { return PluginsOutcome::None };
                if typed.value().trim().is_empty() {
                    self.error = Some("Enter an address or a folder".into());
                    return PluginsOutcome::None;
                }
                let source = PluginSource::typed(typed.value());
                if source.is_fetched() {
                    self.waits = Some(Wait { button, plugin: None });
                }
                return PluginsOutcome::Ask(PluginRequest::Add { source, allow: None });
            }
            B::AskAgents => {
                self.ask_agents();
                return PluginsOutcome::None;
            }
            B::TellAgents | B::TellNoAgents => {
                if matches!(self.page, Page::Agents) {
                    self.back();
                }
                let tell = button == B::TellAgents;
                return PluginsOutcome::Ask(PluginRequest::TellAgents { tell });
            }
            _ => {}
        }
        let Some(plugin) = self.plugin(plugins) else { return PluginsOutcome::None };
        let id = plugin.id.clone();
        PluginsOutcome::Ask(match button {
            B::Allow => PluginRequest::Allow { plugin: id, access: plugin.access.clone() },
            B::TurnOn => PluginRequest::Enable { plugin: id, enabled: true },
            B::TurnOff => PluginRequest::Enable { plugin: id, enabled: false },
            B::Restart => PluginRequest::Restart { plugin: id },
            B::Update => {
                self.updating(id.clone());
                PluginRequest::Update { plugin: id }
            }
            B::Remove => PluginRequest::Remove { plugin: id },
            B::Log => {
                self.page = Page::Log(None);
                self.focus = Focus::Button(B::Back);
                self.details = ListScroll::default();
                PluginRequest::ReadLog { plugin: id }
            }
            B::AskRemove => {
                self.page = Page::Remove;
                self.focus = Focus::Button(B::Back);
                self.details = ListScroll::default();
                return PluginsOutcome::None;
            }
            B::Close
            | B::Back
            | B::CopyNew
            | B::Add
            | B::AddTyped
            | B::Installed
            | B::Discover
            | B::Install
            | B::ShowInstalled
            | B::AskAgents
            | B::TellAgents
            | B::TellNoAgents
            | B::Use
            | B::Start(_)
            | B::TryAgain => return PluginsOutcome::None,
        })
    }

    /// Where it was drawn last.
    #[must_use]
    pub fn area(&self) -> Rect {
        self.area
    }

    /// Scrolls the side the pointer is on.
    pub fn wheel(&mut self, column: u16, by: isize) {
        // The list's scrollbar is on the line between the two.
        let list = self.shown_list();
        if column <= list.track.x { list.by(by * 3) } else { self.details.by(by * 3) }
    }

    /// Where the list on the left is scrolled to.
    fn shown_list(&mut self) -> &mut ListScroll {
        match self.side {
            Side::Installed => &mut self.list,
            Side::Discover => &mut self.discover.list,
        }
    }

    /// Where the one that shows is in the list on the left.
    fn chosen_at(&self, plugins: &Plugins) -> Option<usize> {
        match self.side {
            Side::Installed => {
                let mut all = plugins.plugins.iter();
                all.position(|plugin| Some(&plugin.id) == self.chosen.as_ref())
            }
            Side::Discover => self.discover.at(),
        }
    }

    /// Rows of the list on the left.
    fn list_lines(&self, plugins: &Plugins) -> usize {
        draw::list_lines(match self.side {
            Side::Installed => plugins.plugins.len(),
            Side::Discover => self.discover.plugins().len(),
        })
    }

    /// Takes hold of a scrollbar: the list's, or that of the right side.
    pub fn grab(&mut self, list: bool, row: u16, plugins: &Plugins) -> Option<u16> {
        self.holds_list = list;
        if list {
            let lines = self.list_lines(plugins);
            self.shown_list().grab(row, lines)
        } else {
            self.details.grab(row, self.lines)
        }
    }

    pub fn drag(&mut self, row: u16, grab: u16, plugins: &Plugins) {
        if self.holds_list {
            let lines = self.list_lines(plugins);
            self.shown_list().drag(row, grab, lines);
        } else {
            self.details.drag(row, grab, self.lines);
        }
    }
}

/// Whether the user has the plugin `id`.
fn has(plugins: &Plugins, id: &PluginId) -> bool {
    plugins.plugins.iter().any(|plugin| plugin.id == *id)
}

/// The command that makes a plugin.
fn new_command() -> String {
    format!("{} plugin new my-plugin", meta::APP_NAME)
}

impl Setting {
    fn of(told: &PluginSetting) -> Self {
        let field = Field::new(&told.title, told.kind, &told.options, told.value.as_ref());
        Self { told: told.clone(), field, changed: false }
    }

    /// What an empty field says.
    fn hint(&self) -> Option<&'static str> {
        match self.told.kind {
            PluginSettingKind::Secret if self.told.is_set => Some("Set. Type to replace it"),
            PluginSettingKind::Text | PluginSettingKind::Secret | PluginSettingKind::Number => {
                Some("Not set")
            }
            PluginSettingKind::Switch | PluginSettingKind::Choice => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use protocol::{PluginAbout, PluginAccess, PluginValue, Right};

    use super::*;

    fn setting(id: &str, kind: PluginSettingKind, value: Option<PluginValue>) -> PluginSetting {
        PluginSetting {
            id: id.into(),
            title: id.to_uppercase(),
            description: None,
            kind,
            options: vec!["low".into(), "high".into()],
            is_set: value.is_some() || kind == PluginSettingKind::Secret,
            value,
        }
    }

    fn plugin(id: &str, state: PluginState) -> Plugin {
        Plugin {
            id: PluginId(id.into()),
            about: PluginAbout { name: id.to_uppercase(), ..PluginAbout::default() },
            source: PluginSource::Folder(format!("/plugins/{id}").into()),
            update: None,
            access: PluginAccess { rights: vec![Right::AgentsRead], ..PluginAccess::default() },
            full_access: false,
            enabled: state != PluginState::Off,
            state,
            commands: Vec::new(),
            settings: vec![
                setting("host", PluginSettingKind::Text, Some(PluginValue::Text("a".into()))),
                setting("often", PluginSettingKind::Number, None),
                setting("loud", PluginSettingKind::Switch, None),
                setting("token", PluginSettingKind::Secret, None),
            ],
            views: Vec::new(),
            marks: Vec::new(),
        }
    }

    fn plugins(all: Vec<Plugin>) -> Plugins {
        Plugins { served: true, plugins: all, ..Plugins::default() }
    }

    fn asked(outcomes: Vec<PluginsOutcome>) -> Vec<PluginRequest> {
        let asked = outcomes.into_iter().filter_map(|outcome| match outcome {
            PluginsOutcome::Ask(request) => Some(request),
            _ => None,
        });
        asked.collect()
    }

    fn set(setting: &str, value: Option<PluginValue>) -> Vec<PluginRequest> {
        vec![PluginRequest::Set { plugin: PluginId("a".into()), setting: setting.into(), value }]
    }

    #[test]
    fn a_change_counts_once_it_is_whole() {
        let all = plugins(vec![plugin("a", PluginState::Running)]);
        let mut dialog = PluginsDialog::new(&all);
        let mut key = |code: KeyCode| asked(dialog.key(code.into(), &all));
        key(KeyCode::Enter);
        // Text with Enter, or by going on.
        assert_eq!(key(KeyCode::Char('b')), []);
        let text = |text: &str| Some(PluginValue::Text(text.into()));
        assert_eq!(key(KeyCode::Enter), set("host", text("ab")));
        assert_eq!(key(KeyCode::Enter), [], "told once");
        key(KeyCode::Char('c'));
        assert_eq!(key(KeyCode::Tab), set("host", text("abc")));
        // Its reset, and then the number, which is not left while wrong.
        assert_eq!(key(KeyCode::Enter), set("host", None));
        key(KeyCode::Down);
        key(KeyCode::Down);
        key(KeyCode::Char('x'));
        assert_eq!(key(KeyCode::Tab), []);
        key(KeyCode::Backspace);
        key(KeyCode::Char('7'));
        assert_eq!(key(KeyCode::Tab), set("often", Some(PluginValue::Number(7))));
        // A switch at once.
        assert_eq!(key(KeyCode::Char(' ')), set("loud", Some(PluginValue::Switch(true))));
        // Emptied, it is not set.
        key(KeyCode::Up);
        key(KeyCode::Backspace);
        assert_eq!(key(KeyCode::Enter), set("often", None));
    }

    #[test]
    fn a_secret_is_replaced_and_not_emptied_by_accident() {
        let all = plugins(vec![plugin("a", PluginState::Running)]);
        let mut dialog = PluginsDialog::new(&all);
        dialog.click(PluginsHit::Field(3), &all);
        let mut key = |code: KeyCode| asked(dialog.key(code.into(), &all));
        key(KeyCode::Char('x'));
        key(KeyCode::Backspace);
        assert_eq!(key(KeyCode::Enter), []);
        for told in ["one", "two"] {
            told.chars().for_each(|c| drop(key(KeyCode::Char(c))));
            let value = Some(PluginValue::Text(told.into()));
            assert_eq!(key(KeyCode::Enter), set("token", value), "nothing of the one before");
        }
        // Taken back on purpose.
        assert_eq!(asked(dialog.click(PluginsHit::Reset(3), &all)), set("token", None));
    }

    #[test]
    fn esc_undoes_what_was_typed_and_then_closes() {
        let all = plugins(vec![plugin("a", PluginState::Running)]);
        let mut dialog = PluginsDialog::new(&all);
        for code in [KeyCode::Enter, KeyCode::Char('b')] {
            dialog.key(code.into(), &all);
        }
        assert_eq!(dialog.key(KeyCode::Esc.into(), &all), [PluginsOutcome::None]);
        assert_eq!(asked(dialog.key(KeyCode::Enter.into(), &all)), []);
        assert_eq!(dialog.key(KeyCode::Esc.into(), &all), [PluginsOutcome::Close]);
        // A click beside it keeps what was typed.
        dialog.key(KeyCode::Char('b').into(), &all);
        assert_eq!(dialog.close().len(), 2);
    }

    #[test]
    fn what_is_typed_stays_while_the_plugin_changes() {
        let before = plugins(vec![plugin("a", PluginState::Running)]);
        let mut dialog = PluginsDialog::new(&before);
        for code in [KeyCode::Enter, KeyCode::Char('b')] {
            dialog.key(code.into(), &before);
        }
        let mut other = plugin("a", PluginState::Starting);
        other.settings[1].value = Some(PluginValue::Number(3));
        let now = plugins(vec![other]);
        dialog.follow(&now, &before);
        let value = |index: usize| dialog.settings[index].field.value().unwrap();
        assert_eq!(value(0), Some(PluginValue::Text("ab".into())));
        assert_eq!(value(1), Some(PluginValue::Number(3)));
        assert_eq!(dialog.focus, Focus::Field(0));
    }

    #[test]
    fn one_that_asks_comes_first_and_is_not_allowed_by_accident() {
        let asks = plugin("b", PluginState::Asks);
        let before = plugins(vec![plugin("a", PluginState::Running), asks.clone()]);
        let mut dialog = PluginsDialog::new(&before);
        assert_eq!(dialog.chosen, Some(asks.id.clone()));
        let grace = std::time::Duration::from_secs(5);
        assert!(!dialog.asks_anew(grace));
        dialog.key(KeyCode::Enter.into(), &before);
        let allow = PluginRequest::Allow { plugin: asks.id.clone(), access: asks.access.clone() };
        assert_eq!(asked(dialog.key(KeyCode::Enter.into(), &before)), [allow]);
        // It wants more by now.
        let mut more = asks;
        more.access.rights.push(Right::Terminals);
        let now = plugins(vec![plugin("a", PluginState::Running), more]);
        dialog.follow(&now, &before);
        assert!(dialog.asks_anew(grace));
    }

    #[test]
    fn removing_asks_first_and_goes_on_with_the_next() {
        let all = plugins(vec![plugin("a", PluginState::Off), plugin("b", PluginState::Running)]);
        let mut dialog = PluginsDialog::new(&all);
        assert_eq!(asked(dialog.key(KeyCode::Delete.into(), &all)), []);
        // Enter keeps it; the other button removes it.
        dialog.key(KeyCode::Enter.into(), &all);
        assert!(matches!(dialog.page, Page::Details));
        dialog.key(KeyCode::Delete.into(), &all);
        dialog.key(KeyCode::Right.into(), &all);
        let removes = PluginRequest::Remove { plugin: PluginId("a".into()) };
        assert_eq!(asked(dialog.key(KeyCode::Enter.into(), &all)), [removes]);
        let left = plugins(vec![all.plugins[1].clone()]);
        dialog.follow(&left, &all);
        assert_eq!(dialog.chosen, Some(PluginId("b".into())));
        assert!(matches!(dialog.page, Page::Details));
        dialog.follow(&plugins(Vec::new()), &left);
        assert_eq!(dialog.chosen, None);
        dialog.key(KeyCode::Down.into(), &plugins(Vec::new()));
    }

    #[test]
    fn a_log_stays_at_its_end_unless_looked_through() {
        let all = plugins(vec![plugin("a", PluginState::Running)]);
        let mut dialog = PluginsDialog::new(&all);
        let reads = PluginRequest::ReadLog { plugin: PluginId("a".into()) };
        let log = PluginsHit::Button(PluginsButton::Log);
        assert_eq!(asked(dialog.click(log, &all)), [reads]);
        let id = PluginId("a".into());
        let told = |dialog: &mut PluginsDialog, lines: usize| {
            dialog.take_log(&id, "line\n".repeat(lines));
            // Twice, with nothing drawn between.
            dialog.take_log(&id, "line\n".repeat(lines));
            dialog.lines = lines;
            dialog.details.layout_lines(10, Rect::default(), lines, None)
        };
        assert_eq!(told(&mut dialog, 30), 20);
        assert_eq!(told(&mut dialog, 35), 25);
        dialog.key(KeyCode::Up.into(), &all);
        assert_eq!(told(&mut dialog, 40), 24);
        // One of another plugin does not show.
        dialog.take_log(&PluginId("b".into()), "other".into());
        assert!(matches!(&dialog.page, Page::Log(Some(text)) if text.starts_with("line")));
    }

    #[test]
    fn without_plugins_it_says_how_to_get_one() {
        let none = plugins(Vec::new());
        let mut dialog = PluginsDialog::new(&none);
        dialog.key(KeyCode::Down.into(), &none);
        let copies = PluginsOutcome::Copy(new_command());
        assert_eq!(dialog.key(KeyCode::Enter.into(), &none), [copies]);
        dialog.key(KeyCode::Down.into(), &none);
        dialog.key(KeyCode::Enter.into(), &none);
        assert!(matches!(dialog.page, Page::Add(_)));
        // A click beside a card closes the card alone.
        assert_eq!(dialog.close(), [PluginsOutcome::None]);
        assert!(matches!(dialog.page, Page::Details));
        assert_eq!(dialog.close(), [PluginsOutcome::Close]);
        // The one that was made meanwhile shows.
        let all = plugins(vec![plugin("a", PluginState::Asks)]);
        dialog.follow(&all, &none);
        assert_eq!((dialog.focus, dialog.settings.len()), (Focus::List, 4));
    }

    #[test]
    fn a_newer_version_is_one_key_away() {
        let mut one = plugin("a", PluginState::Running);
        one.update = Some("1.1.0".into());
        let all = plugins(vec![one]);
        let mut dialog = PluginsDialog::new(&all);
        dialog.key(KeyCode::Enter.into(), &all);
        let updates = PluginRequest::Update { plugin: PluginId("a".into()) };
        assert_eq!(asked(dialog.key(KeyCode::Enter.into(), &all)), [updates]);
        // The button says so meanwhile, and does it once.
        assert_eq!(dialog.waits_for(PluginsButton::Update), Some("Updating…"));
        assert!(dialog.is_busy());
        assert_eq!(asked(dialog.key(KeyCode::Enter.into(), &all)), []);
        let now = plugins(vec![plugin("a", PluginState::Starting)]);
        dialog.follow(&now, &all);
        dialog.done();
        assert_eq!((dialog.focus, dialog.waits), (Focus::List, None));
    }

    #[test]
    fn what_a_plugin_has_is_opened_and_run_from_here() {
        use protocol::{PluginCommand, PluginViewInfo};
        let command = |id: &str, menus| PluginCommand { id: id.into(), title: id.into(), menus };
        let view = |id: &str, place| PluginViewInfo { id: id.into(), title: id.into(), place };
        let mut one = plugin("a", PluginState::Waiting);
        one.commands = vec![command("format", vec![PluginMenu::File]), command("run", vec![])];
        let mut all = Plugins { agents: Some(true), ..plugins(vec![one]) };
        let run = Start::Command { plugin: PluginId("a".into()), command: "run".into() };
        let run = PluginsOutcome::Start(run);
        // Enter goes to the button, and only the next one presses it; → goes
        // to the settings.
        let mut dialog = PluginsDialog::new(&all);
        assert_eq!(dialog.key(KeyCode::Enter.into(), &all), [PluginsOutcome::None]);
        assert_eq!(dialog.key(KeyCode::Enter.into(), &all), std::slice::from_ref(&run));
        let mut dialog = PluginsDialog::new(&all);
        dialog.key(KeyCode::Right.into(), &all);
        assert_eq!(dialog.focus, Focus::Field(0));
        // Its pages come first, then its panels.
        all.plugins[0].views = vec![view("p", PluginPlace::Panel), view("t", PluginPlace::Tab)];
        let titles = |all: &Plugins| -> Vec<String> {
            let starts = PluginsDialog::starts(&all.plugins[0]);
            starts.into_iter().map(|(title, _)| title.into_owned()).collect()
        };
        assert_eq!(titles(&all), ["Open t", "Open p", "run"]);
        let last = PluginsHit::Button(PluginsButton::Start(2));
        assert!(dialog.click(last, &all).contains(&run));
        // Nothing of one that is off or waits for the user.
        for state in [PluginState::Off, PluginState::Asks] {
            all.plugins[0].enabled = state != PluginState::Off;
            all.plugins[0].state = state;
            assert_eq!(titles(&all), Vec::<String>::new());
            assert!(!dialog.click(last, &all).contains(&run));
        }
    }

    #[test]
    fn it_asks_once_whether_agents_are_told_of_the_plugins() {
        let mut all = plugins(vec![plugin("a", PluginState::Running)]);
        let command = protocol::PluginCommand { id: "x".into(), title: "X".into(), menus: vec![] };
        all.plugins[0].commands = vec![command];
        let tell = |tell| PluginRequest::TellAgents { tell };
        let mut dialog = PluginsDialog::new(&all);
        assert!(matches!(dialog.page, Page::Agents));
        // Put off, it is asked again; decided, it is not.
        assert_eq!(dialog.key(KeyCode::Esc.into(), &all), [PluginsOutcome::None]);
        assert!(matches!(dialog.page, Page::Details));
        let mut dialog = PluginsDialog::new(&all);
        assert_eq!(asked(dialog.key(KeyCode::Enter.into(), &all)), [tell(true)]);
        let told = Plugins { agents: Some(true), ..all.clone() };
        dialog.follow(&told, &all);
        assert_eq!((dialog.focus, matches!(dialog.page, Page::Details)), (Focus::List, true));
        // The switch: off at once, on after it said what that is.
        let mut dialog = PluginsDialog::new(&told);
        let off = PluginsHit::Button(PluginsButton::TellNoAgents);
        assert_eq!(asked(dialog.click(off, &told)), [tell(false)]);
        let quiet = Plugins { agents: Some(false), ..all.clone() };
        dialog.follow(&quiet, &told);
        assert_eq!(dialog.focus, Focus::Button(PluginsButton::AskAgents));
        assert_eq!(asked(dialog.key(KeyCode::Enter.into(), &quiet)), []);
        assert_eq!(asked(dialog.key(KeyCode::Enter.into(), &quiet)), [tell(true)]);
        // An update, and one that needs the user, come first.
        all.plugins[0].update = Some("2.0.0".into());
        assert!(matches!(PluginsDialog::new(&all).page, Page::Details));
        all.plugins[0].update = None;
        all.plugins.push(plugin("b", PluginState::Asks));
        assert!(matches!(PluginsDialog::new(&all).page, Page::Details));
    }

    #[test]
    fn a_folder_is_added() {
        let none = plugins(Vec::new());
        let mut dialog = PluginsDialog::new(&none);
        let add = PluginsHit::Button(PluginsButton::Add);
        dialog.click(add, &none);
        assert_eq!(asked(dialog.key(KeyCode::Enter.into(), &none)), []);
        assert!(dialog.error.is_some());
        dialog.paste("~/one\n");
        // What changes meanwhile does not take the folder away.
        dialog.follow(&none, &none);
        let source = PluginSource::Folder("~/one".into());
        let adds = PluginRequest::Add { source, allow: None };
        assert_eq!(asked(dialog.key(KeyCode::Enter.into(), &none)), [adds]);
        let all = plugins(vec![plugin("a", PluginState::Asks)]);
        dialog.follow(&all, &none);
        dialog.added(PluginId("a".into()), &all);
        assert!(matches!(dialog.page, Page::Details) && dialog.settings.len() == 4);
        // One from elsewhere takes a while, and is asked for once.
        dialog.click(add, &all);
        dialog.paste("github.com/me/two");
        let adds = [PluginRequest::Add {
            source: PluginSource::typed("https://github.com/me/two"),
            allow: None,
        }];
        assert_eq!(asked(dialog.key(KeyCode::Enter.into(), &all)), adds);
        assert_eq!(asked(dialog.key(KeyCode::Enter.into(), &all)), []);
        dialog.failed("No connection".into());
        assert_eq!(asked(dialog.key(KeyCode::Enter.into(), &all)), adds);
        dialog.done();
        dialog.key(KeyCode::Esc.into(), &all);
        // Cancel is a button like the others.
        dialog.click(add, &all);
        dialog.key(KeyCode::Tab.into(), &all);
        assert_eq!(asked(dialog.key(KeyCode::Enter.into(), &all)), []);
        assert!(matches!(dialog.page, Page::Details) && dialog.error.is_none());
    }

    fn found(ids: &[&str]) -> PluginsFound {
        let plugin = |id: &&str| {
            let of = plugin(id, PluginState::Running);
            protocol::PluginFound {
                id: of.id,
                repository: format!("https://github.com/a/{id}"),
                about: PluginAbout { categories: vec![protocol::PluginCategory::Git], ..of.about },
                access: of.access,
                full_access: false,
            }
        };
        PluginsFound { plugins: ids.iter().map(plugin).collect(), total: ids.len() }
    }

    fn search(text: &str) -> PluginRequest {
        PluginRequest::Search { text: text.into() }
    }

    #[test]
    fn what_is_found_is_installed_with_what_was_shown() {
        let none = plugins(Vec::new());
        let mut dialog = PluginsDialog::new(&none);
        // The first of the ways to begin.
        assert_eq!(asked(dialog.key(KeyCode::Enter.into(), &none)), [search("")]);
        dialog.take_found("", found(&["a", "b", "c"]));
        assert_eq!(asked(dialog.key(KeyCode::Char('b').into(), &none)), [search("b")]);
        // Too late, as something else is typed by now.
        dialog.take_found("", found(&["a"]));
        assert_eq!(dialog.discover.plugins().len(), 3);
        dialog.take_found("b", found(&["b", "c"]));
        dialog.key(KeyCode::Down.into(), &none);
        // The button is reached before it is pressed.
        assert_eq!(asked(dialog.key(KeyCode::Enter.into(), &none)), []);
        let shown = found(&["c"]).plugins.remove(0);
        let source = PluginSource::Listed(shown.id.clone());
        let install = PluginRequest::Add { source, allow: Some(shown.access) };
        assert_eq!(asked(dialog.key(KeyCode::Enter.into(), &none)), [install]);
        assert_eq!(asked(dialog.key(KeyCode::Enter.into(), &none)), [], "once");
        // Then it shows among the user's.
        let now = plugins(vec![plugin("c", PluginState::Starting)]);
        dialog.follow(&now, &none);
        dialog.added(shown.id.clone(), &now);
        assert_eq!((dialog.side, dialog.chosen.clone()), (Side::Installed, Some(shown.id)));
    }

    #[test]
    fn one_the_user_has_is_shown_and_not_installed_again() {
        let all = plugins(vec![plugin("a", PluginState::Running), plugin("b", PluginState::Off)]);
        let mut dialog = PluginsDialog::new(&all);
        assert_eq!(asked(dialog.key(KeyCode::Char('/').into(), &all)), [search("")]);
        dialog.take_found("", found(&["b", "c"]));
        dialog.key(KeyCode::Enter.into(), &all);
        assert_eq!(asked(dialog.key(KeyCode::Enter.into(), &all)), []);
        assert_eq!((dialog.side, dialog.chosen), (Side::Installed, Some(PluginId("b".into()))));
    }

    #[test]
    fn a_category_finds_others_and_esc_goes_back_step_by_step() {
        let none = plugins(Vec::new());
        let mut dialog = PluginsDialog::new(&none);
        dialog.click(PluginsHit::Button(PluginsButton::Discover), &none);
        dialog.take_found("", found(&["a"]));
        let git = protocol::PluginCategory::Git.for_people();
        assert_eq!(asked(dialog.click(PluginsHit::Category(0), &none)), [search(git)]);
        assert_eq!(asked(dialog.key(KeyCode::Esc.into(), &none)), [search("")]);
        assert_eq!(dialog.key(KeyCode::Esc.into(), &none), [PluginsOutcome::None]);
        assert_eq!(dialog.side, Side::Installed);
        assert_eq!(dialog.key(KeyCode::Esc.into(), &none), [PluginsOutcome::Close]);
        // Another list is searched again, only while it shows.
        let newer = Plugins { list: Some("b".into()), ..none.clone() };
        assert_eq!(dialog.follow(&newer, &none), None);
        dialog.click(PluginsHit::Button(PluginsButton::Discover), &none);
        assert_eq!(dialog.follow(&newer, &none), Some(search("")));
    }
}
