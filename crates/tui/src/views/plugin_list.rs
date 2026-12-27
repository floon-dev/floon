//! The list of what the user's plugins do: the one way to all of them, from
//! the status bar, by its key, and from the menus of projects, terminals and
//! files, for which it has what goes with them. A plugin is one row, however
//! much it has, and what was used last comes first: so it stays as easy to
//! use with thirty plugins as with three. A search goes through everything.

use model::{PluginId, PluginUse, PluginView};
use protocol::{Plugin, PluginCommand, PluginMenu, PluginPlace, PluginState, PluginTarget};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};

use super::{
    Align, Row, ViewContext,
    form::section,
    picker::{Entry, matches_all},
    plugin_view::{plugin_tile, tone_style},
    put,
    status_bar::by_weight,
    text_width, truncate,
};
use crate::{
    actions::Action,
    hit::{Hit, HitMap},
    theme::symbols,
};

/// How many of the things used last are listed.
const RECENT: usize = 4;
/// Columns of a command's key ("Ctrl+Shift+T").
const KEY_WIDTH: u16 = 12;
/// Columns of a plugin's tile and the space after it.
const TILE: u16 = 4;
/// Widest the plugins' names get before what they are about.
const MAX_NAME: u16 = 24;
/// What leads here from the menus.
pub const NAME: &str = "Plugins…";
/// What opens the Plugins dialog.
const MANAGE: &str = "Manage plugins…";

/// What the list is for, and whose things it shows.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginChoice {
    /// What is chosen is done for this.
    pub at: PluginTarget,
    /// The one plugin that was gone into.
    pub inside: Option<PluginId>,
}

/// Whether `command` goes with `at`: one for files needs a file, and one for
/// terminals a terminal; one that is in no menu goes with all but files.
fn fits(command: &PluginCommand, at: &PluginTarget) -> bool {
    if at.file.is_some() {
        return command.menus.contains(&PluginMenu::File);
    }
    command.menus.is_empty()
        || command.menus.iter().any(|menu| match menu {
            PluginMenu::Project => at.project.is_some(),
            PluginMenu::Terminal => at.pane.is_some(),
            PluginMenu::File => false,
        })
}

/// What `plugin` can do for `at`: its pages, its panels, its commands.
fn starts<'a>(plugin: &'a Plugin, at: &PluginTarget) -> Vec<Entry<'a>> {
    if !plugin.enabled || !plugin.state.is_usable() {
        return Vec::new();
    }
    let views = [PluginPlace::Tab, PluginPlace::Panel].into_iter().flat_map(|place| {
        let shown = plugin.views.iter().filter(move |view| view.place == place);
        shown.map(|view| Entry::PluginView(plugin, view))
    });
    let views = views.filter(|_| at.file.is_none());
    let commands = plugin.commands.iter().filter(|command| fits(command, at));
    views.chain(commands.map(|command| Entry::PluginCommand(plugin, command))).collect()
}

/// Whether any plugin can do something for `at`.
#[must_use]
pub fn has_some(plugins: &protocol::Plugins, at: &PluginTarget) -> bool {
    plugins.plugins.iter().any(|plugin| !starts(plugin, at).is_empty())
}

/// Whether the plugin waits for the user, or does not run.
fn needs_user(plugin: &Plugin) -> bool {
    matches!(plugin.state, PluginState::Asks | PluginState::Failed { .. })
}

fn title_of(entry: &Entry<'_>) -> String {
    match entry {
        Entry::PluginView(_, info) => format!("Open {}", info.title),
        Entry::PluginCommand(_, command) => command.title.clone(),
        _ => String::new(),
    }
}

fn is_use(entry: &Entry<'_>, used: &PluginUse) -> bool {
    match (entry, used) {
        (Entry::PluginView(plugin, info), PluginUse::View(view)) => {
            view.plugin == plugin.id && view.view == info.id
        }
        (Entry::PluginCommand(of, known), PluginUse::Command { plugin, command }) => {
            of.id == *plugin && known.id == *command
        }
        _ => false,
    }
}

impl PluginChoice {
    /// The rows while `query` is searched.
    pub(super) fn entries<'a>(&self, query: &str, ctx: &ViewContext<'a>) -> Vec<Entry<'a>> {
        let plugins = &ctx.plugins.plugins;
        let all = plugins.iter().flat_map(|plugin| starts(plugin, &self.at));
        let matches = |entry: &Entry<'_>| {
            let name = entry.plugin().map_or("", |plugin| plugin.about.name.as_str());
            matches_all(&format!("{} {name}", title_of(entry)), query)
        };
        if let Some(inside) = &self.inside {
            let of = |entry: &Entry<'_>| entry.plugin().is_some_and(|one| one.id == *inside);
            return all.filter(|entry| of(entry) && matches(entry)).collect();
        }
        if !query.trim().is_empty() {
            let manage = matches_all(MANAGE, query).then_some(Entry::ManagePlugins);
            return all.filter(matches).chain(manage).collect();
        }
        let mut entries: Vec<_> = plugins
            .iter()
            .filter(|plugin| self.at.file.is_none() && needs_user(plugin))
            .map(Entry::PluginNeeds)
            .collect();
        let all: Vec<_> = all.collect();
        let uses = ctx.state.view.plugin_uses().iter();
        let recent = uses.filter_map(|used| all.iter().find(|entry| is_use(entry, used)).copied());
        let recent: Vec<_> = recent.take(RECENT).collect();
        if !recent.is_empty() {
            entries.push(Entry::Heading("Recent"));
            entries.extend(recent);
        }
        if !entries.is_empty() && !all.is_empty() {
            entries.push(Entry::Heading("All plugins"));
        }
        let some = plugins.iter().filter(|plugin| !starts(plugin, &self.at).is_empty());
        entries.extend(some.map(Entry::Plugin));
        entries
    }

    /// What choosing `entry` does, unless it is a plugin to go into.
    pub(super) fn action(&self, entry: &Entry<'_>) -> Option<Action> {
        match entry {
            Entry::PluginCommand(plugin, command) => Some(Action::RunPlugin {
                plugin: plugin.id.clone(),
                command: command.id.clone(),
                at: self.at.clone(),
            }),
            Entry::PluginView(plugin, info) => {
                let view = PluginView { plugin: plugin.id.clone(), view: info.id.clone() };
                Some(Action::OpenPluginView { view, project: self.at.project })
            }
            // One with a single thing does it.
            Entry::Plugin(plugin) => match starts(plugin, &self.at).as_slice() {
                [only] => self.action(only),
                _ => None,
            },
            Entry::ManagePlugins | Entry::PluginNeeds(_) => Some(Action::ManagePlugins),
            _ => None,
        }
    }

    pub(super) fn title(&self, ctx: &ViewContext<'_>) -> String {
        let inside = self.inside.as_ref();
        let inside = inside.and_then(|id| ctx.plugins.plugins.iter().find(|one| one.id == *id));
        let file = self.at.file.as_ref().and_then(|file| file.file_name());
        match (inside, file) {
            (Some(plugin), _) => format!("Plugins › {}", plugin.about.name),
            (None, Some(file)) => format!("Plugins · {}", file.to_string_lossy()),
            (None, None) => "Plugins".to_owned(),
        }
    }

    pub(super) fn footer(&self, query: &str, entries: &[Entry<'_>]) -> String {
        if self.inside.is_some() {
            return "Esc goes back".to_owned();
        }
        let count = |of: fn(&Entry<'_>) -> bool| entries.iter().filter(|entry| of(entry)).count();
        if query.trim().is_empty() {
            let plugins = count(|entry| matches!(entry, Entry::Plugin(_)));
            let s = if plugins == 1 { "" } else { "s" };
            return format!("{plugins} plugin{s} · type to search");
        }
        let found = count(|entry| !matches!(entry, Entry::ManagePlugins));
        format!("{found} found")
    }

    /// The way to the Plugins dialog, at the end of the footer's `line` and so
    /// always in sight, with how many updates wait there; returns where it
    /// starts.
    pub(super) fn manage_button(
        line: Rect,
        buf: &mut Buffer,
        ctx: &ViewContext<'_>,
        hits: &mut HitMap,
    ) -> u16 {
        let newer = ctx.plugins.plugins.iter().filter(|one| one.update.is_some()).count();
        let newer = match newer {
            0 => String::new(),
            1 => "1 update · ".to_owned(),
            many => format!("{many} updates · "),
        };
        let (label, key) = (format!("{newer}{MANAGE}"), "  Tab");
        let x = line.right().saturating_sub(text_width(&label) + text_width(key) + 2).max(line.x);
        let mut style = Style::new().fg(ctx.theme.accent);
        if ctx.hovered(Hit::ManagePlugins) {
            style = style.add_modifier(Modifier::BOLD);
        }
        let end = put(buf, x, line.y, &label, style, line.right()).right();
        let end = put(buf, end, line.y, key, ctx.theme.muted, line.right()).right();
        hits.add(Rect { x, width: end - x, ..line }, Hit::ManagePlugins);
        x
    }

    /// Draws `entry` in `row`.
    pub(super) fn row(
        &self,
        row: Rect,
        entry: &Entry<'_>,
        buf: &mut Buffer,
        ctx: &ViewContext<'_>,
    ) {
        let right = row.right().saturating_sub(2);
        let x = row.x + 1 + TILE;
        match entry {
            Entry::Heading(title) => {
                let line = Rect { x: row.x + 1, width: row.width.saturating_sub(2), ..row };
                section(line, None, title, "", buf, ctx);
            }
            Entry::PluginNeeds(plugin) => {
                let (tone, says) = match plugin.state {
                    PluginState::Asks => (protocol::PluginTone::Warning, "needs your OK"),
                    _ => (protocol::PluginTone::Bad, "does not run"),
                };
                let style = tone_style(tone, ctx);
                put(buf, row.x + 2, row.y, symbols::DOT, style, right);
                put(buf, x, row.y, &format!("{} {says}", plugin.about.name), style, right);
            }
            Entry::Plugin(plugin) => self.plugin_row(row, plugin, buf, ctx),
            Entry::PluginView(plugin, _) => self.start_row(row, plugin, entry, None, buf, ctx),
            Entry::PluginCommand(plugin, command) => {
                let key = ctx.plugin_keys.label_of(&plugin.id, &command.id);
                self.start_row(row, plugin, entry, key, buf, ctx);
            }
            Entry::ManagePlugins => {
                put(buf, row.x + 2, row.y, ctx.theme.icons.plugin, ctx.theme.muted, right);
                put(buf, x, row.y, MANAGE, Style::new(), right);
            }
            _ => {}
        }
    }

    /// A plugin: what it is called, then what it says or is about, and
    /// whether there is more behind it.
    fn plugin_row(&self, row: Rect, plugin: &Plugin, buf: &mut Buffer, ctx: &ViewContext<'_>) {
        let (badge, style) = plugin_tile(&plugin.id, &plugin.about.name, ctx);
        put(buf, row.x + 1, row.y, &badge, style, row.right());
        let right = row.right().saturating_sub(2);
        let starts = starts(plugin, &self.at);
        let (about, key) = match starts.as_slice() {
            [only @ Entry::PluginCommand(_, command)] => {
                (title_of(only), ctx.plugin_keys.label_of(&plugin.id, &command.id))
            }
            [only] => (title_of(only), None),
            _ => (plugin.about.description.clone(), None),
        };
        let end = if starts.len() > 1 { "›" } else { key.unwrap_or_default() };
        let at = right.saturating_sub(text_width(end));
        put(buf, at, row.y, end, ctx.theme.muted, right);
        let names = ctx.plugins.plugins.iter().map(|one| text_width(&one.about.name));
        let wide = names.max().unwrap_or(0).min(MAX_NAME);
        let x = row.x + 1 + TILE;
        put(buf, x, row.y, &truncate(&plugin.about.name, wide.into()), Style::new(), right);
        let says = plugin.marks.iter().filter(|mark| mark.at.is_none() && !mark.text.is_empty());
        let says = says.min_by_key(|mark| by_weight(mark.tone));
        let (about, style) = match says {
            Some(mark) => (&mark.text, tone_style(mark.tone, ctx)),
            None => (&about, ctx.theme.muted),
        };
        let x = x + wide + 2;
        let room = usize::from(at.saturating_sub(x + 2));
        if room >= 8 {
            put(buf, x, row.y, &truncate(about, room), style, at);
        }
    }

    /// Something a plugin does; whose it is, where that is not said above.
    fn start_row(
        &self,
        row: Rect,
        plugin: &Plugin,
        entry: &Entry<'_>,
        key: Option<&str>,
        buf: &mut Buffer,
        ctx: &ViewContext<'_>,
    ) {
        let right = row.right().saturating_sub(2);
        let mut text = Row::new(row, row.x + 1 + TILE, right).min_label(16);
        if self.inside.is_some() {
            let accent = Style::new().fg(ctx.theme.accent);
            put(buf, row.x + 2, row.y, ctx.theme.icons.collapsed, accent, right);
            text.detail(buf, key.unwrap_or_default(), ctx.theme.muted);
        } else {
            let (badge, style) = plugin_tile(&plugin.id, &plugin.about.name, ctx);
            put(buf, row.x + 1, row.y, &badge, style, row.right());
            text.column(buf, KEY_WIDTH, key.unwrap_or_default(), ctx.theme.muted, Align::Right);
            let names = ctx.plugins.plugins.iter().map(|one| text_width(&one.about.name));
            let wide = names.max().unwrap_or(0).min(MAX_NAME);
            let name = truncate(&plugin.about.name, wide.into());
            text.column(buf, wide, &name, ctx.theme.muted, Align::Left);
        }
        text.label(buf, &title_of(entry), Style::new());
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn a_command_is_offered_where_it_can_be_used() {
        let command = |menus: &[PluginMenu]| PluginCommand {
            id: "c".into(),
            title: "C".into(),
            menus: menus.to_vec(),
        };
        let project = PluginTarget { project: Some(model::ProjectId::new()), ..Default::default() };
        let pane = PluginTarget { pane: Some(model::PaneId::new()), ..project.clone() };
        let file = PluginTarget { file: Some(PathBuf::from("/a")), ..project.clone() };
        let fits = |menus: &[PluginMenu]| {
            [&project, &pane, &file].map(|at| super::fits(&command(menus), at))
        };
        assert_eq!(fits(&[]), [true, true, false]);
        assert_eq!(fits(&[PluginMenu::File]), [false, false, true]);
        assert_eq!(fits(&[PluginMenu::Terminal]), [false, true, false]);
        assert_eq!(fits(&[PluginMenu::Project, PluginMenu::File]), [true, true, true]);
    }
}
