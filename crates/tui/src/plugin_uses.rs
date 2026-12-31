//! What a plugin can be used for: its pages, its panels and its commands.

use model::{PluginUse, PluginView};
use protocol::{Plugin, PluginCommand, PluginMenu, PluginPlace, PluginTarget, PluginViewInfo};

use crate::actions::Action;

/// Something of a plugin the user can open or run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PluginStart<'a> {
    View(&'a Plugin, &'a PluginViewInfo),
    Command(&'a Plugin, &'a PluginCommand),
}

impl<'a> PluginStart<'a> {
    #[must_use]
    pub fn plugin(self) -> &'a Plugin {
        match self {
            Self::View(plugin, _) | Self::Command(plugin, _) => plugin,
        }
    }

    /// What the user reads.
    #[must_use]
    pub fn title(self) -> String {
        match self {
            Self::View(_, info) => format!("Open {}", info.title),
            Self::Command(_, command) => command.title.clone(),
        }
    }

    /// Does it for `at`.
    #[must_use]
    pub fn action(self, at: &PluginTarget) -> Action {
        let id = self.plugin().id.clone();
        match self {
            Self::View(_, info) => Action::OpenPluginView {
                view: PluginView { plugin: id, view: info.id.clone() },
                project: at.project,
            },
            Self::Command(_, command) => {
                Action::RunPlugin { plugin: id, command: command.id.clone(), at: at.clone() }
            }
        }
    }

    /// Whether this is what was `used`.
    #[must_use]
    pub fn is(self, used: &PluginUse) -> bool {
        match (self, used) {
            (Self::View(of, info), PluginUse::View(view)) => {
                view.plugin == of.id && view.view == info.id
            }
            (Self::Command(of, known), PluginUse::Command { plugin, command }) => {
                of.id == *plugin && known.id == *command
            }
            _ => false,
        }
    }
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
#[must_use]
pub fn starts<'a>(plugin: &'a Plugin, at: &PluginTarget) -> Vec<PluginStart<'a>> {
    if !plugin.enabled || !plugin.state.is_usable() {
        return Vec::new();
    }
    let views = [PluginPlace::Tab, PluginPlace::Panel].into_iter().flat_map(|place| {
        let there = plugin.views.iter().filter(move |view| view.place == place);
        there.map(|view| PluginStart::View(plugin, view))
    });
    let views = views.filter(|_| at.file.is_none());
    let commands =
        plugin.commands.iter().filter(|command| command.is_for_menus() && fits(command, at));
    views.chain(commands.map(|command| PluginStart::Command(plugin, command))).collect()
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
            agents: true,
            takes: Vec::new(),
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
