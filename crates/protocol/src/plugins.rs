//! Plugins: programs beside floon that add to it, as clients with just the
//! rights the user allowed. What an interface asks about them, and all it
//! shows of them.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use model::{PaneId, PluginId, PluginView, ProjectId, Target};
use serde::{Deserialize, Serialize};

use crate::{PluginAsks, PluginMark, PluginMarkAt, PluginViewIn, Right};

/// What the user does about their plugins. What comes of it shows in
/// [`Plugins`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "method", content = "params")]
pub enum PluginRequest {
    /// Searches the public list of plugins. Without text, finds all. Where
    /// the list changed since, [`Plugins::list`] does, and a search finds
    /// what is new.
    #[serde(rename = "plugin.search")]
    Search { text: String },
    /// Adds a plugin. It runs once it is allowed what it asks for.
    #[serde(rename = "plugin.add")]
    Add {
        source: PluginSource,
        /// What the user was shown that it asks for, and agreed to: it is
        /// allowed right away, unless it asks for more.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        allow: Option<PluginAccess>,
    },
    /// Allows a plugin what it asks for: `access`, as it was shown to the
    /// user. Refused if it asks for something else by now.
    #[serde(rename = "plugin.allow")]
    Allow { plugin: PluginId, access: PluginAccess },
    /// Turns a plugin on or off.
    #[serde(rename = "plugin.enable")]
    Enable { plugin: PluginId, enabled: bool },
    /// Starts a plugin again, also one that failed.
    #[serde(rename = "plugin.restart")]
    Restart { plugin: PluginId },
    /// Fetches the newest version of a plugin that floon keeps a copy of,
    /// and has it run instead. Where it asks for more than it
    /// was allowed, it waits for the user.
    #[serde(rename = "plugin.update")]
    Update { plugin: PluginId },
    /// Looks whether there are newer versions of the plugins now, as floon
    /// does by itself once a day. Answered once it knows.
    #[serde(rename = "plugin.look_for_updates")]
    LookForUpdates,
    /// Removes a plugin and what it kept. The folder of one used in place
    /// stays as it is.
    #[serde(rename = "plugin.remove")]
    Remove { plugin: PluginId },
    /// Runs a command of a plugin's; one that starts when it is used starts
    /// for it. Answered once the plugin is done with it.
    #[serde(rename = "plugin.run")]
    Run {
        plugin: PluginId,
        /// Its id.
        command: String,
        #[serde(flatten)]
        at: PluginTarget,
        /// The texts it takes, in the order of its `takes`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        texts: Vec<String>,
    },
    /// Sets one of a plugin's settings; without a value, back to its
    /// default.
    #[serde(rename = "plugin.set")]
    Set {
        plugin: PluginId,
        /// Its id.
        setting: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<PluginValue>,
    },
    /// Reads the end of what a plugin printed, and what floon had to say
    /// of it.
    #[serde(rename = "plugin.read_log")]
    ReadLog { plugin: PluginId },
    /// Does something the user chose in one of a plugin's views. Answered
    /// once the plugin is done with it.
    #[serde(rename = "plugin.act")]
    Act {
        #[serde(flatten)]
        at: PluginViewIn,
        /// As the plugin named it.
        action: String,
        /// What the user typed, for a field; the lines that are chosen, for
        /// a key that is about them.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        /// For a change of an `editor`'s text, the one that was changed. The
        /// plugin does nothing if it has another by now, and says so with
        /// `stale`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<String>,
    },
    /// Answers what a plugin asks the user; without `values`, they
    /// cancelled. The first answer counts.
    #[serde(rename = "plugin.answer")]
    Answer {
        question: u64,
        /// What they filled in, by field.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        values: Option<BTreeMap<String, PluginValue>>,
    },
    /// Whether the user's coding agents are told how to use the plugins: by
    /// a skill, a small file where each agent looks for them.
    #[serde(rename = "plugin.tell_agents")]
    TellAgents { tell: bool },
}

/// What a command was chosen for, as far as it was for something.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginTarget {
    /// The project it was chosen in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    /// The terminal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pane: Option<PaneId>,
    /// The file or folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
}

/// What floon asks of a plugin: a request the other way round, which the
/// plugin answers with a result or an error, whose message the user is
/// shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "method", content = "params")]
pub enum PluginCall {
    /// Run a command of the plugin's, which the user chose.
    #[serde(rename = "command.run")]
    RunCommand {
        /// Its id.
        command: String,
        #[serde(flatten)]
        at: PluginTarget,
        /// The texts it takes, in the order of its `takes`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        texts: Vec<String>,
    },
    /// Do what the user chose in one of the plugin's views.
    #[serde(rename = "ui.act")]
    Act {
        /// Its id.
        view: String,
        project: ProjectId,
        /// As `ui.shown` told it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        apart: Option<String>,
        /// As the plugin named it.
        action: String,
        /// What the user typed, for a field; the lines that are chosen, for
        /// a key that is about them.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        /// For a change of an `editor`'s text, the one that was changed. If
        /// that is no longer what it says, nothing is to be done but to
        /// answer `stale`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<String>,
    },
}

/// What came of a command, or of something chosen in a view.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginRan {
    /// Said to the user, in one line; nothing where that shows by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Where the user goes on, such as a tab made for them: the interface
    /// they chose it in shows that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show: Option<Target>,
    /// An address on the web the user goes on to: the interface opens it
    /// in their browser.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<String>,
    /// Text for the user to paste elsewhere: the interface puts it on
    /// their clipboard.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<String>,
    /// Nothing was done, as the text that was changed says something else by
    /// now: what the view shows next is that, for the interface to bring both
    /// together and to tell it again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stale: bool,
}

/// Where a plugin comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PluginSource {
    /// A folder on floon's computer, used in place: the plugin starts again
    /// when its files change.
    Folder(PathBuf),
    /// A git repository with the plugin in it. floon keeps a copy of it.
    Repository(PluginRepository),
    /// The public list has a plugin of this id. floon keeps a copy of it, of
    /// the version that is listed.
    Listed(PluginId),
}

/// Where a plugin's code is for others.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginRepository {
    /// Its address as git takes it, over https or ssh.
    pub address: String,
    /// The tag, branch or commit to use, instead of the newest of its main
    /// branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

impl PluginSource {
    /// What someone typed: a folder, the id of a plugin in the public list,
    /// or the address of a repository, with `#` and a version after it or
    /// not. `https://` may be left out.
    #[must_use]
    pub fn typed(text: &str) -> Self {
        let text = text.trim();
        let (address, version) = match text.split_once('#') {
            Some((address, version)) => (address, Some(version.to_owned())),
            None => (text, None),
        };
        let repository = |address: String| {
            Self::Repository(PluginRepository { address, version: version.clone() })
        };
        // As in `git@github.com:me/plugin`.
        let ssh = address.split_once('@').and_then(|(_, rest)| rest.split_once(':'));
        if address.contains("://") || ssh.is_some_and(|(host, _)| !host.contains('/')) {
            return repository(address.to_owned());
        }
        // As in `github.com/me/plugin`: a folder starts with /, ~ or a dot.
        let host = address.split_once('/').map(|(host, _)| host);
        let is_host = |host: &str| {
            host.contains('.')
                && host.starts_with(|c: char| c.is_ascii_alphanumeric())
                && host.chars().all(|c| c.is_ascii_alphanumeric() || ".-:".contains(c))
        };
        if host.is_some_and(is_host) {
            return repository(format!("https://{}", address.trim_end_matches('/')));
        }
        let is_id = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        if !text.is_empty() && text.chars().all(is_id) {
            return Self::Listed(PluginId(text.to_owned()));
        }
        Self::Folder(text.into())
    }

    /// Whether floon fetches it and keeps a copy, which can be updated.
    #[must_use]
    pub fn is_fetched(&self) -> bool {
        !matches!(self, Self::Folder(_))
    }

    /// As people read it; `path` says how a path reads.
    pub fn for_people(&self, path: impl Fn(&Path) -> String) -> String {
        match self {
            Self::Folder(folder) => path(folder),
            Self::Listed(_) => "the plugin list".to_owned(),
            Self::Repository(PluginRepository { address, version }) => {
                let address = address.strip_prefix("https://").unwrap_or(address);
                match version {
                    Some(version) => format!("{address}#{version}"),
                    None => address.to_owned(),
                }
            }
        }
    }
}

#[test]
fn a_plugin_is_named_by_its_folder_or_its_address() {
    let path = |path: &Path| path.display().to_string();
    for folder in ["~/Code/one", "/srv/one", "./one", "../one", ".", "one/two", ".one/two"] {
        assert_eq!(PluginSource::typed(folder), PluginSource::Folder(folder.into()), "{folder}");
    }
    let listed = PluginSource::Listed(PluginId("ci-status".into()));
    assert_eq!(PluginSource::typed(" ci-status "), listed);
    for (typed, address, version, read) in [
        ("github.com/me/one", "https://github.com/me/one", None, "github.com/me/one"),
        (" https://a.b/c#v1 ", "https://a.b/c", Some("v1"), "a.b/c#v1"),
        ("git@github.com:me/one", "git@github.com:me/one", None, "git@github.com:me/one"),
        ("ssh://git@host/one", "ssh://git@host/one", None, "ssh://git@host/one"),
    ] {
        let source = PluginSource::typed(typed);
        assert_eq!(source.for_people(path), read);
        let version = version.map(str::to_owned);
        let repository = PluginRepository { address: address.to_owned(), version };
        assert_eq!(source, PluginSource::Repository(repository));
    }
}

/// What a plugin may do, beside its own folder and what it keeps.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginAccess {
    /// What it may do in floon.
    pub rights: Vec<Right>,
    /// The hosts it may reach, e.g. `api.github.com` or `*.example.com`.
    pub net: Vec<String>,
    /// Files and folders it may read.
    pub read: Vec<PathBuf>,
    /// It may read the files of the user's projects, whichever these are.
    #[serde(default)]
    pub read_projects: bool,
    /// Files and folders it may read and change.
    pub write: Vec<PathBuf>,
    /// The hosts where it may do things as the user, e.g. `github.com`, by
    /// `account.fetch`: with the sign-in git has there. floon asks the user
    /// before it changes something.
    #[serde(default)]
    pub accounts: Vec<String>,
    /// Its program is held to none of this: it may do all the user may, as
    /// it asks to, or as this computer cannot limit it.
    pub unlimited: bool,
}

impl PluginAccess {
    /// What it lets a plugin do, for people, a line for each; `path` says
    /// how a path reads.
    pub fn for_people(&self, path: impl Fn(&Path) -> String) -> Vec<String> {
        // Who may change something may read it: said once.
        let said = |right: &&Right| !self.rights.iter().any(|all| all.reading() == Some(**right));
        let mut lines: Vec<String> =
            self.rights.iter().filter(said).map(|right| right.for_people().to_owned()).collect();
        lines.extend(self.accounts.iter().map(|host| {
            format!("Read {host} with your sign-in, and ask you before changing something there")
        }));
        if self.unlimited {
            lines.push("Run any program, with all your files and the internet".into());
            return lines;
        }
        if !self.net.is_empty() {
            let any = self.net.iter().any(|host| host == "*");
            let hosts = if any { "any website".to_owned() } else { self.net.join(", ") };
            lines.push(format!("Reach {hosts}"));
        }
        if self.read_projects {
            lines.push("Read the files of your projects".into());
        }
        for (what, paths) in [("Read", &self.read), ("Read and change", &self.write)] {
            lines.extend(paths.iter().map(|at| format!("{what} {}", path(at))));
        }
        if lines.is_empty() {
            lines.push("Nothing but run".into());
        }
        lines
    }
}

/// The user's plugins, and how they are.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Plugins {
    /// Whether this floon runs plugins: of several windows on a computer,
    /// only the first does. Without, the rest is empty.
    pub served: bool,
    /// Why this computer cannot limit what a plugin's program does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cannot_limit: Option<String>,
    /// By name.
    pub plugins: Vec<Plugin>,
    /// Names the state of the public list that floon knows, once it does:
    /// where it is another one, a search may find something else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list: Option<String>,
    /// What plugins ask the user, the oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<PluginAsks>,
    /// Whether the user's coding agents are told how to use the plugins:
    /// they are, unless the user turned it off.
    #[serde(default)]
    pub agents: bool,
}

impl Plugin {
    /// Whether an agent can do something with it from the command line.
    #[must_use]
    pub fn is_for_agents(&self) -> bool {
        self.state.is_usable() && self.has_something_for_agents()
    }

    /// Whether there is something for an agent once it runs.
    #[must_use]
    pub fn has_something_for_agents(&self) -> bool {
        self.commands_for_agents().next().is_some() || !self.views.is_empty()
    }

    /// The commands agents are told of.
    pub fn commands_for_agents(&self) -> impl Iterator<Item = &PluginCommand> {
        self.commands.iter().filter(|command| command.agents)
    }
}

impl Plugins {
    /// The commands there are to choose from: those of plugins that run, or
    /// start when they are used.
    pub fn commands(&self) -> impl Iterator<Item = (&Plugin, &PluginCommand)> {
        let usable = self.plugins.iter().filter(|plugin| plugin.state.is_usable());
        usable.flat_map(|plugin| {
            let listed = plugin.commands.iter().filter(|command| command.is_for_menus());
            listed.map(move |command| (plugin, command))
        })
    }

    /// The views there are to show in `place`: also those of a plugin that
    /// crashed, which says so there.
    pub fn views(&self, place: PluginPlace) -> impl Iterator<Item = (&Plugin, &PluginViewInfo)> {
        let on = self.plugins.iter().filter(|plugin| plugin.enabled);
        let views = on.flat_map(|plugin| plugin.views.iter().map(move |view| (plugin, view)));
        views.filter(move |(_, view)| view.place == place)
    }

    /// The plugin `view` is of, and what it says of it.
    #[must_use]
    pub fn view(&self, view: &PluginView) -> Option<(&Plugin, &PluginViewInfo)> {
        let plugin = self.plugins.iter().find(|plugin| plugin.id == view.plugin)?;
        Some((plugin, plugin.views.iter().find(|known| known.id == view.view)?))
    }

    /// All marks, each with its plugin.
    pub fn every_mark(&self) -> impl Iterator<Item = (&Plugin, &PluginMark)> {
        self.plugins.iter().flat_map(|plugin| plugin.marks.iter().map(move |mark| (plugin, mark)))
    }

    /// The marks at `at`: of a project, tab or terminal, or those shown
    /// apart; each with its place in [`Self::every_mark`].
    pub fn marks(&self, at: Option<Target>) -> impl Iterator<Item = (usize, &PluginMark)> {
        let at = at.map(PluginMarkAt::from);
        self.numbered_marks().filter(move |(_, mark)| mark.at == at)
    }

    /// Those of a commit, by its full hash.
    pub fn commit_marks(&self, commit: &str) -> impl Iterator<Item = (usize, &PluginMark)> {
        self.numbered_marks().filter(
            move |(_, mark)| matches!(&mark.at, Some(PluginMarkAt::Commit(of)) if of == commit),
        )
    }

    /// Those of a plugin's panel in `project`.
    pub fn panel_marks<'a>(
        &'a self,
        panel: &'a PluginView,
        project: ProjectId,
    ) -> impl Iterator<Item = (usize, &'a PluginMark)> {
        self.every_mark().enumerate().filter_map(move |(index, (plugin, mark))| {
            let is_it = matches!(
                &mark.at,
                Some(PluginMarkAt::Panel { view, project: of })
                    if *view == panel.view && *of == project && plugin.id == panel.plugin
            );
            is_it.then_some((index, mark))
        })
    }

    fn numbered_marks(&self) -> impl Iterator<Item = (usize, &PluginMark)> {
        self.every_mark().map(|(_, mark)| mark).enumerate()
    }
}

/// A plugin the user added.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Plugin {
    pub id: PluginId,
    pub about: PluginAbout,
    pub source: PluginSource,
    /// A newer version there is, if floon found one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update: Option<String>,
    /// What it asks for.
    pub access: PluginAccess,
    /// Whether that lets it do all the user may, if only in a roundabout
    /// way: an agent it may prompt runs as the user.
    pub full_access: bool,
    /// Whether the user turned it on.
    pub enabled: bool,
    pub state: PluginState,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<PluginCommand>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<PluginSetting>,
    /// What it can show.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub views: Vec<PluginViewInfo>,
    /// What it says about projects, tabs and terminals.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<PluginMark>,
}

/// Something a plugin can show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginViewInfo {
    /// Names it within the plugin, e.g. `pulls`.
    pub id: String,
    /// As the user reads it, e.g. `Pull requests`.
    pub title: String,
    pub place: PluginPlace,
}

/// Where a view shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PluginPlace {
    /// Beside Files, Git and Database, for the project shown.
    Panel,
    /// In a tab of its own.
    Tab,
}

/// Something the user may have a plugin do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginCommand {
    /// Names it within the plugin, e.g. `run-tests`.
    pub id: String,
    /// As the user reads it, e.g. `Run the tests`.
    pub title: String,
    /// The menus it is in, beside the list of all commands.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub menus: Vec<PluginMenu>,
    /// Whether the user's coding agents are told of it. Not of what only
    /// the user has use for, such as a game.
    #[serde(default = "yes", skip_serializing_if = "Clone::clone")]
    pub agents: bool,
    /// The texts it takes, in this order: for scripts and coding agents, on
    /// the command line. An interface does not list it if it needs one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub takes: Vec<PluginText>,
}

impl PluginCommand {
    /// Whether it can be run without giving it a text.
    #[must_use]
    pub fn is_for_menus(&self) -> bool {
        self.takes.iter().all(|text| text.optional)
    }

    /// The least and the most texts it takes.
    #[must_use]
    pub fn takes_from_to(&self) -> (usize, usize) {
        let needed = self.takes.iter().filter(|text| !text.optional).count();
        (needed, self.takes.len())
    }
}

/// A text a command takes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginText {
    /// What it is, in a word or two, e.g. `note`.
    pub name: String,
    /// It may be left out, also where others follow.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
}

fn yes() -> bool {
    true
}

/// A menu a plugin's command may be in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PluginMenu {
    /// A project's.
    Project,
    /// A terminal's: its `pane` comes with it.
    Terminal,
    /// A file's or folder's: its `file` comes with it.
    File,
}

/// Something about a plugin the user may set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginSetting {
    /// Names it within the plugin, e.g. `token`.
    pub id: String,
    pub title: String,
    /// More about it, in a sentence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub kind: PluginSettingKind,
    /// What there is to choose from, for a choice.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// What counts now: what the user set, or its default. Never told of a
    /// secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<PluginValue>,
    /// Whether the user set it.
    pub is_set: bool,
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum PluginSettingKind {
    /// One line of text.
    #[default]
    Text,
    /// Text no one is shown again, such as a token.
    Secret,
    /// A whole number.
    Number,
    /// On or off.
    Switch,
    /// One of its options.
    Choice,
}

/// What a setting is set to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
pub enum PluginValue {
    Switch(bool),
    Number(i64),
    Text(String),
}

/// What a plugin says of itself, for a list or a page about it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginAbout {
    pub name: String,
    /// In one sentence.
    pub description: String,
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// As an SPDX identifier, e.g. `MIT`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    /// Its website.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    /// Where its code is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<PluginCategory>,
    /// Its logo, a file in its folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<PathBuf>,
    /// Pictures of it, files in its folder; the first stands for it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<PathBuf>,
}

/// What a plugin is for, to find it by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PluginCategory {
    Agents,
    Appearance,
    Databases,
    Files,
    Games,
    Git,
    Notifications,
    Productivity,
    Services,
    Testing,
    Other,
}

impl PluginCategory {
    /// As people read it.
    #[must_use]
    pub const fn for_people(self) -> &'static str {
        match self {
            Self::Agents => "Agents",
            Self::Appearance => "Appearance",
            Self::Databases => "Databases",
            Self::Files => "Files",
            Self::Games => "Games",
            Self::Git => "Git",
            Self::Notifications => "Notifications",
            Self::Productivity => "Productivity",
            Self::Services => "Services",
            Self::Testing => "Testing",
            Self::Other => "Other",
        }
    }
}

/// A plugin of the public list, as its file there says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListedPlugin {
    pub id: PluginId,
    /// The address of the git repository its code is in.
    pub repository: String,
    /// The commit that is listed, which is what floon installs.
    pub commit: String,
    pub about: PluginAbout,
    /// What it asks for.
    pub access: PluginAccess,
}

/// A plugin a search found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginFound {
    pub id: PluginId,
    /// The address of the git repository its code is in.
    pub repository: String,
    pub about: PluginAbout,
    /// What it asks for on this computer.
    pub access: PluginAccess,
    /// As in [`Plugin::full_access`].
    pub full_access: bool,
}

/// What a search of the public list found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginsFound {
    /// The best first; at most a hundred.
    pub plugins: Vec<PluginFound>,
    /// How many there are in all.
    pub total: usize,
}

/// How a plugin is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", tag = "is")]
pub enum PluginState {
    /// Turned off by the user.
    Off,
    /// It asks for more than the user allowed so far.
    Asks,
    /// It starts when it is used.
    Waiting,
    /// floon fetches what it needs to run.
    Preparing,
    Starting,
    Running,
    /// Its program ended by itself, without an error.
    Ended,
    /// It does not run; the message says why, for people. floon tries again
    /// once its files change, or when asked to.
    Failed {
        message: String,
    },
}

impl PluginState {
    /// Whether its commands can be run.
    #[must_use]
    pub fn is_usable(&self) -> bool {
        matches!(self, Self::Waiting | Self::Preparing | Self::Starting | Self::Running)
    }

    /// How it is, for people, in a few words.
    #[must_use]
    pub fn for_people(&self) -> &str {
        match self {
            Self::Off => "off",
            Self::Asks => "asks for your permission",
            Self::Waiting => "starts when used",
            Self::Preparing => "being prepared",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Ended => "ended",
            Self::Failed { message } => message.lines().next().unwrap_or("failed"),
        }
    }
}

/// What was added.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginAdded {
    pub plugin: PluginId,
}

/// The end of a plugin's log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginLog {
    /// Its last lines, the newest last; without control characters.
    pub text: String,
}

#[test]
fn what_a_plugin_may_do_is_said_once() {
    let path = |path: &Path| path.display().to_string();
    let rights = vec![Right::AgentsRead, Right::Agents, Right::GitRead];
    let write = vec!["/tmp/a".into()];
    let access = PluginAccess { rights, write, read_projects: true, ..PluginAccess::default() };
    let said = [
        Right::Agents.for_people(),
        Right::GitRead.for_people(),
        "Read the files of your projects",
        "Read and change /tmp/a",
    ];
    assert_eq!(access.for_people(path), said);
    assert_eq!(PluginAccess::default().for_people(path), ["Nothing but run"]);
}

#[test]
fn requests_travel_as_json_inside_a_command() {
    let plugin = PluginId("ci-status".into());
    let access = PluginAccess { rights: vec![Right::AgentsRead], ..PluginAccess::default() };
    for request in [
        PluginRequest::Add { source: PluginSource::Folder("/tmp/ci".into()), allow: None },
        PluginRequest::Allow { plugin: plugin.clone(), access },
        PluginRequest::Enable { plugin: plugin.clone(), enabled: false },
        PluginRequest::Restart { plugin: plugin.clone() },
        PluginRequest::Remove { plugin: plugin.clone() },
        PluginRequest::Add { source: PluginSource::typed("https://a.b/c#v1"), allow: None },
        PluginRequest::Update { plugin: plugin.clone() },
        PluginRequest::LookForUpdates,
        PluginRequest::ReadLog { plugin: plugin.clone() },
        PluginRequest::Run {
            plugin: plugin.clone(),
            command: "run".into(),
            at: PluginTarget { file: Some("/tmp/a".into()), ..PluginTarget::default() },
            texts: vec!["one".into()],
        },
        PluginRequest::Set {
            plugin: plugin.clone(),
            setting: "often".into(),
            value: Some(PluginValue::Number(3)),
        },
        PluginRequest::Set { plugin: plugin.clone(), setting: "often".into(), value: None },
        PluginRequest::Act {
            at: PluginViewIn {
                view: PluginView { plugin, view: "pulls".into() },
                project: ProjectId::new(),
                apart: Some("1".into()),
            },
            action: "3".into(),
            text: Some("login".into()),
            before: Some("log".into()),
        },
        PluginRequest::Answer { question: 7, values: None },
        PluginRequest::TellAgents { tell: true },
        PluginRequest::Answer { question: 7, values: Some(BTreeMap::new()) },
    ] {
        let command = crate::Command::Plugin(request);
        let json = serde_json::to_string(&command).unwrap();
        assert_eq!(serde_json::from_str::<crate::Command>(&json).unwrap(), command, "{json}");
    }
}
