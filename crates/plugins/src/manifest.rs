//! A plugin's `plugin.toml`: what it is, how it runs, and what it asks for.

use std::{
    collections::BTreeSet,
    fmt::Write as _,
    io::Read,
    path::{Component, Path, PathBuf},
};

use protocol::{
    ListedPlugin, PluginAbout, PluginAccess, PluginCategory, PluginCommand, PluginId, PluginMenu,
    PluginPlace, PluginSetting, PluginSettingKind, PluginText, PluginValue, PluginViewInfo, Right,
    wire::PROTOCOL_VERSION,
};
use serde::Deserialize;

use crate::{access, accounts, proxy::Host, settings};

/// The manifest's name in a plugin's folder.
pub const MANIFEST: &str = "plugin.toml";

/// The most pictures a plugin shows of itself.
const MOST_IMAGES: usize = 8;
/// The most commands, settings and views.
const MOST_ENTRIES: usize = 30;
/// The most texts a command takes.
const MOST_TEXTS: usize = 8;
const ICON_BYTES: u64 = 512 * 1024;
pub(crate) const IMAGE_BYTES: u64 = 5 * 1024 * 1024;

/// In `read`, the folders of the user's projects.
const PROJECTS: &str = "projects";

/// A manifest, read and found right.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub id: PluginId,
    pub about: PluginAbout,
    /// What it asks for.
    pub access: PluginAccess,
    pub(crate) program: Program,
    pub(crate) starts: Starts,
    pub(crate) commands: Vec<PluginCommand>,
    /// Each at its default.
    pub(crate) settings: Vec<PluginSetting>,
    pub(crate) views: Vec<PluginViewInfo>,
}

/// When a plugin's program starts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Starts {
    /// With floon, and it goes on running.
    #[default]
    Always,
    /// For its commands and views, and it ends after them.
    WhenUsed,
}

/// What of a plugin runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Program {
    /// This file of its folder, TypeScript or JavaScript.
    Script(PathBuf),
    /// A program of the computer, and its arguments.
    Command(Vec<String>),
}

/// The file as it is written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    id: String,
    name: String,
    description: String,
    version: String,
    protocol: u32,
    main: Option<PathBuf>,
    run: Option<Vec<String>>,
    #[serde(default)]
    start: Starts,

    #[serde(default)]
    rights: Vec<Right>,
    #[serde(default)]
    net: Vec<String>,
    #[serde(default)]
    read: Vec<String>,
    #[serde(default)]
    write: Vec<String>,
    #[serde(default)]
    accounts: Vec<String>,
    access: Option<Access>,

    author: Option<String>,
    license: Option<String>,
    homepage: Option<String>,
    repository: Option<String>,
    #[serde(default)]
    categories: Vec<PluginCategory>,
    icon: Option<PathBuf>,
    #[serde(default)]
    images: Vec<PathBuf>,

    #[serde(default)]
    commands: Vec<WrittenCommand>,
    #[serde(default)]
    settings: Vec<WrittenSetting>,
    #[serde(default)]
    views: Vec<WrittenView>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WrittenView {
    id: String,
    title: String,
    place: PluginPlace,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WrittenCommand {
    id: String,
    title: String,
    #[serde(default)]
    menus: Vec<PluginMenu>,
    agents: Option<bool>,
    /// The names of the texts it takes; `?` at the end of one that may be
    /// left out.
    #[serde(default)]
    takes: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WrittenSetting {
    id: String,
    title: String,
    description: Option<String>,
    kind: PluginSettingKind,
    #[serde(default)]
    options: Vec<String>,
    default: Option<PluginValue>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Access {
    Full,
}

impl Manifest {
    /// Whether it has something to look at, and no command for agents.
    #[must_use]
    pub fn has_views_alone(&self) -> bool {
        !self.views.is_empty() && !self.commands.iter().any(|command| command.agents)
    }

    /// Whether it is run by Bun, with the module `floon` to import.
    pub(crate) fn is_script(&self) -> bool {
        matches!(self.program, Program::Script(_))
    }

    /// Reads the manifest in `folder`. The error says all that is wrong
    /// with it, for people.
    pub fn read(folder: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(folder.join(MANIFEST)).map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                format!("There is no {MANIFEST} in {}", folder.display())
            } else {
                format!("{MANIFEST} cannot be read: {err}")
            }
        })?;
        Self::parse(&text, folder, access::home().as_deref())
    }

    fn parse(text: &str, folder: &Path, home: Option<&Path>) -> Result<Self, String> {
        let written: Written = toml::from_str(text)
            .map_err(|err| format!("{MANIFEST}: {}", err.to_string().trim()))?;
        let mut wrong = Wrong::default();
        let about = PluginAbout {
            name: written.name,
            description: written.description,
            version: written.version,
            author: written.author,
            license: written.license,
            homepage: written.homepage,
            repository: written.repository,
            categories: written.categories,
            icon: written.icon,
            images: written.images,
        };
        wrong.texts(&written.id, &about);
        if written.protocol != PROTOCOL_VERSION {
            let why = format!("this floon speaks version {PROTOCOL_VERSION}");
            wrong.add("protocol", why);
        }
        let program = wrong.program(folder, written.main, written.run);
        let paths = |wrong: &mut Wrong, key, paths: Vec<String>| -> Vec<PathBuf> {
            paths.iter().filter_map(|path| wrong.path(key, path, home)).collect()
        };
        wrong.reach(&written.rights, &written.net, &written.accounts);
        let (projects, read): (Vec<_>, _) =
            written.read.into_iter().partition(|path| path == PROJECTS);
        let access = PluginAccess {
            rights: written.rights,
            net: written.net,
            read: paths(&mut wrong, "read", read),
            read_projects: !projects.is_empty(),
            write: paths(&mut wrong, "write", written.write),
            accounts: written.accounts,
            unlimited: matches!(written.access, Some(Access::Full)),
        };
        wrong.check_pictures(folder, about.icon.as_deref(), &about.images);
        let commands = wrong.commands(written.commands);
        let settings = wrong.settings(written.settings);
        let views = wrong.views(written.views);
        if written.start == Starts::WhenUsed && commands.is_empty() && views.is_empty() {
            wrong.add("start", "only a plugin with commands or views is used");
        }
        let Some(program) = program.filter(|_| wrong.0.is_empty()) else {
            return Err(wrong.0);
        };
        Ok(Self {
            id: PluginId(written.id),
            about,
            access,
            program,
            starts: written.start,
            commands,
            settings,
            views,
        })
    }
}

/// Checks what a list says of a plugin as its manifest is checked, as far as
/// it shows to people or is acted on.
pub(crate) fn check_listed(plugin: &ListedPlugin) -> Result<(), String> {
    let ListedPlugin { id, about, access, .. } = plugin;
    let mut wrong = Wrong::default();
    wrong.texts(&id.0, about);
    wrong.reach(&access.rights, &access.net, &access.accounts);
    for (key, paths) in [("read", &access.read), ("write", &access.write)] {
        for path in paths {
            wrong.path(key, &path.to_string_lossy(), Some(Path::new("/")));
        }
    }
    if wrong.0.is_empty() { Ok(()) } else { Err(wrong.0) }
}

/// What is wrong with a manifest, a line for each.
#[derive(Default)]
struct Wrong(String);

impl Wrong {
    fn add(&mut self, key: &str, why: impl std::fmt::Display) {
        if !self.0.is_empty() {
            self.0.push('\n');
        }
        let _ = write!(self.0, "{MANIFEST}: `{key}`: {why}");
    }

    /// Checks what names something, for programs.
    fn id(&mut self, key: &str, id: &str) {
        let letter = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        if !(2..=40).contains(&id.len())
            || !id.chars().all(letter)
            || !id.starts_with(|c: char| c.is_ascii_lowercase())
            || id.ends_with('-')
        {
            let why = "2 to 40 lowercase letters, digits and dashes, a letter first";
            self.add(key, format!("{why}, not {id:?}"));
        }
    }

    /// Checks one line of text for people.
    fn line(&mut self, key: &str, text: Option<&String>, most: usize) {
        let Some(text) = text else { return };
        if text.trim().is_empty() || text.chars().any(char::is_control) {
            self.add(key, "one line of text");
        } else if text.chars().count() > most {
            self.add(key, format!("at most {most} characters"));
        }
    }

    /// Checks that `ids` are ids, each there once.
    fn ids<'a>(&mut self, key: &str, ids: impl ExactSizeIterator<Item = &'a String>) {
        if ids.len() > MOST_ENTRIES {
            self.add(key, format!("at most {MOST_ENTRIES}"));
        }
        let mut seen = BTreeSet::new();
        for id in ids {
            self.id(key, id);
            if !seen.insert(id) {
                self.add(key, format!("{id} is there twice"));
            }
        }
    }

    fn commands(&mut self, written: Vec<WrittenCommand>) -> Vec<PluginCommand> {
        self.ids("commands", written.iter().map(|command| &command.id));
        let command = |WrittenCommand { id, title, menus, agents, takes }| {
            self.line("commands", Some(&title), 40);
            let takes: Vec<_> = takes.iter().map(|text| self.taken(text)).collect();
            if !menus.is_empty() && takes.iter().any(|text| !text.optional) {
                self.add("commands", format!("{id}: in a menu nobody gives it the text it takes"));
            }
            if takes.len() > MOST_TEXTS {
                self.add("commands", format!("{id}: takes at most {MOST_TEXTS} texts"));
            }
            PluginCommand { id, title, menus, agents: agents.unwrap_or(true), takes }
        };
        written.into_iter().map(command).collect()
    }

    fn taken(&mut self, text: &str) -> PluginText {
        let name = text.strip_suffix('?').unwrap_or(text);
        self.line("commands", Some(&name.to_owned()), 24);
        PluginText { name: name.to_owned(), optional: name.len() < text.len() }
    }

    fn views(&mut self, written: Vec<WrittenView>) -> Vec<PluginViewInfo> {
        self.ids("views", written.iter().map(|view| &view.id));
        let view = |WrittenView { id, title, place }| {
            self.line("views", Some(&title), 24);
            PluginViewInfo { id, title, place }
        };
        written.into_iter().map(view).collect()
    }

    fn settings(&mut self, written: Vec<WrittenSetting>) -> Vec<PluginSetting> {
        self.ids("settings", written.iter().map(|setting| &setting.id));
        let setting = |WrittenSetting { id, title, description, kind, options, default }| {
            self.line("settings", Some(&title), 40);
            self.line("settings", description.as_ref(), 160);
            for option in &options {
                self.line("settings", Some(option), 40);
            }
            if (kind == PluginSettingKind::Choice) == options.is_empty() {
                self.add("settings", format!("{id}: `options` are for a choice, which needs some"));
            }
            if kind == PluginSettingKind::Secret && default.is_some() {
                self.add("settings", format!("{id}: a secret has no default"));
            }
            // Always one or the other: there is no third to handle.
            let value = default.or_else(|| match kind {
                PluginSettingKind::Switch => Some(PluginValue::Switch(false)),
                PluginSettingKind::Choice => options.first().cloned().map(PluginValue::Text),
                _ => None,
            });
            let is_set = false;
            let setting = PluginSetting { id, title, description, kind, options, value, is_set };
            if let Some(Err(why)) =
                setting.value.as_ref().map(|value| settings::fits(kind, &setting.options, value))
            {
                self.add("settings", format!("{}: its default: {why}", setting.id));
            }
            setting
        };
        written.into_iter().map(setting).collect()
    }

    /// Checks what a plugin says of itself.
    fn texts(&mut self, id: &str, about: &PluginAbout) {
        self.id("id", id);
        self.line("name", Some(&about.name), 40);
        self.line("description", Some(&about.description), 160);
        self.line("author", about.author.as_ref(), 80);
        self.line("license", about.license.as_ref(), 80);
        if semver::Version::parse(&about.version).is_err() {
            self.add("version", "three numbers, such as 1.0.0");
        }
        for (key, link) in [("homepage", &about.homepage), ("repository", &about.repository)] {
            let is_web =
                |link: &String| url::Url::parse(link).is_ok_and(|url| url.scheme() == "https");
            if link.as_ref().is_some_and(|link| !is_web(link)) {
                self.add(key, "an address with https://");
            }
        }
        if about.categories.len() > 3 {
            self.add("categories", "at most 3");
        }
    }

    /// Checks what it wants to do in floon and which hosts it wants to reach.
    fn reach(&mut self, rights: &[Right], net: &[String], accounts: &[String]) {
        for right in rights.iter().filter(|right| !access::may_ask_for(**right)) {
            self.add("rights", format!("plugins may not have `{}`", right.name()));
        }
        for host in net {
            if let Err(why) = host.parse::<Host>() {
                self.add("net", why);
            }
        }
        for account in accounts {
            if let Err(why) = accounts::account(account) {
                self.add("accounts", why);
            }
        }
    }

    fn program(
        &mut self,
        folder: &Path,
        main: Option<PathBuf>,
        run: Option<Vec<String>>,
    ) -> Option<Program> {
        match (main, run) {
            (Some(main), None) => {
                self.file(folder, "main", &main)?;
                Some(Program::Script(main))
            }
            (None, Some(run)) if run.first().is_some_and(|program| !program.is_empty()) => {
                Some(Program::Command(run))
            }
            (None, Some(_)) => {
                self.add("run", "a program and its arguments");
                None
            }
            (None, None) => {
                self.add("main", "the file that runs, such as \"main.ts\"");
                None
            }
            (Some(_), Some(_)) => {
                self.add("run", "either `main` or `run`");
                None
            }
        }
    }

    /// The size of `file`, which has to be one inside `folder`.
    fn file(&mut self, folder: &Path, key: &str, file: &Path) -> Option<u64> {
        let inside = file.components().all(|part| matches!(part, Component::Normal(_)));
        // A link may lead out of the folder too.
        let real = folder.join(file).canonicalize().ok();
        let real = real.filter(|real| {
            inside && folder.canonicalize().is_ok_and(|folder| real.starts_with(folder))
        });
        let size = real.and_then(|real| real.metadata().ok()).filter(std::fs::Metadata::is_file);
        if size.is_none() {
            self.add(key, format!("there is no file {} in the plugin's folder", file.display()));
        }
        size.map(|file| file.len())
    }

    /// A folder or file on the computer, given in full or from `~`.
    fn path(&mut self, key: &str, path: &str, home: Option<&Path>) -> Option<PathBuf> {
        let full = match path.strip_prefix('~') {
            Some("") => home.map(Path::to_owned),
            Some(rest) => rest.strip_prefix('/').and_then(|rest| Some(home?.join(rest))),
            None => Some(PathBuf::from(path)),
        };
        let full = full.filter(|full| {
            full.is_absolute()
                && !full.components().any(|part| part == Component::ParentDir)
                // It is shown to the user who allows it.
                && !path.contains(char::is_control)
        });
        if full.is_none() {
            let projects = if key == "read" { ", or \"projects\"" } else { "" };
            self.add(key, format!("a path from / or ~/ without ..{projects}, not {path:?}"));
        }
        full
    }

    fn check_pictures(&mut self, folder: &Path, icon: Option<&Path>, images: &[PathBuf]) {
        if let Some(icon) = icon {
            self.picture(folder, "icon", icon, &["svg", "png"], ICON_BYTES);
        }
        if images.len() > MOST_IMAGES {
            self.add("images", format!("at most {MOST_IMAGES}"));
        }
        for image in images {
            self.picture(
                folder,
                "images",
                image,
                &["png", "jpg", "jpeg", "webp", "gif"],
                IMAGE_BYTES,
            );
        }
    }

    /// Checks that `file` is a picture of one of `kinds`, by its name and
    /// its first bytes.
    fn picture(&mut self, folder: &Path, key: &str, file: &Path, kinds: &[&str], most: u64) {
        let Some(size) = self.file(folder, key, file) else { return };
        if size > most {
            self.add(key, format!("{} is larger than {} KB", file.display(), most / 1024));
        }
        let kind = file.extension().and_then(|kind| kind.to_str()).unwrap_or_default();
        let kind = kind.to_ascii_lowercase();
        let mut start = Vec::new();
        if let Ok(opened) = std::fs::File::open(folder.join(file)) {
            let _ = opened.take(1024).read_to_end(&mut start);
        }
        let is_it = match &*kind {
            "svg" => String::from_utf8_lossy(&start).contains("<svg"),
            "png" => start.starts_with(b"\x89PNG"),
            "jpg" | "jpeg" => start.starts_with(b"\xff\xd8\xff"),
            "gif" => start.starts_with(b"GIF8"),
            "webp" => start.starts_with(b"RIFF") && start.get(8..12) == Some(b"WEBP"),
            _ => false,
        };
        if !kinds.contains(&&*kind) || !is_it {
            self.add(key, format!("{} is not a picture as {}", file.display(), kinds.join(", ")));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: &str = r#"
id = "ci-status"
name = "CI status"
description = "Checks of the branch"
version = "1.0.0"
protocol = 3
main = "main.ts"
"#;

    fn folder() -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("main.ts"), "").unwrap();
        folder
    }

    fn read(folder: &tempfile::TempDir, text: &str) -> Result<Manifest, String> {
        Manifest::parse(text, folder.path(), Some(Path::new("/home/me")))
    }

    #[test]
    fn a_small_manifest_asks_for_nothing() {
        let manifest = read(&folder(), SMALL).unwrap();
        assert_eq!(manifest.id.0, "ci-status");
        assert_eq!(manifest.access, PluginAccess::default());
        assert_eq!(manifest.program, Program::Script("main.ts".into()));
    }

    #[test]
    fn what_it_asks_for_and_shows_of_itself_is_read() {
        let folder = folder();
        std::fs::write(folder.path().join("icon.svg"), "<svg/>").unwrap();
        std::fs::write(folder.path().join("one.png"), b"\x89PNG....").unwrap();
        let text = SMALL.to_owned()
            + r#"
rights = ["workspace.read", "agents"]
net = ["api.github.com", "*.example.com", "localhost:8080"]
read = ["~/notes", "projects"]
write = ["/srv/out"]
author = "Someone"
license = "MIT"
repository = "https://github.com/someone/ci-status"
categories = ["git", "agents"]
icon = "icon.svg"
images = ["one.png"]
"#;
        let manifest = read(&folder, &text).unwrap();
        assert_eq!(manifest.access.rights, [Right::WorkspaceRead, Right::Agents]);
        assert_eq!(manifest.access.read, [PathBuf::from("/home/me/notes")]);
        assert!(manifest.access.read_projects);
        assert_eq!(manifest.about.categories, [PluginCategory::Git, PluginCategory::Agents]);
        assert_eq!(manifest.about.images, [PathBuf::from("one.png")]);
    }

    #[test]
    fn all_that_is_wrong_is_said_at_once() {
        let folder = folder();
        std::fs::write(folder.path().join("no.png"), "text").unwrap();
        let text = r#"
id = "CI"
name = ""
description = "x"
version = "1"
protocol = 2
main = "../main.ts"
rights = ["host"]
net = ["https://x.com/path"]
read = ["notes"]
homepage = "http://x.com"
icon = "no.png"
"#;
        let wrong = read(&folder, text).unwrap_err();
        for key in [
            "id", "name", "version", "protocol", "main", "rights", "net", "read", "homepage",
            "icon",
        ] {
            assert!(wrong.contains(&format!("`{key}`")), "{key} in {wrong}");
        }
        assert_eq!(wrong.lines().count(), 10, "{wrong}");
    }

    #[test]
    fn unknown_keys_and_rights_are_named() {
        let unknown = read(&folder(), &format!("{SMALL}right = []")).unwrap_err();
        assert!(unknown.contains("unknown field `right`"), "{unknown}");
        let unknown = read(&folder(), &format!("{SMALL}rights = [\"agent\"]")).unwrap_err();
        assert!(unknown.contains("agents.read"), "{unknown}");
    }

    #[test]
    fn a_program_runs_in_place_of_a_script_not_beside_it() {
        let both = format!("{SMALL}run = [\"php\", \"main.php\"]");
        assert!(read(&folder(), &both).unwrap_err().contains("either"));
        let php = both.replace("main = \"main.ts\"", "");
        let program = Program::Command(vec!["php".into(), "main.php".into()]);
        assert_eq!(read(&folder(), &php).unwrap().program, program);
    }

    #[test]
    fn commands_and_settings_are_read() {
        let text = SMALL.to_owned()
            + r#"
start = "when_used"
[[commands]]
id = "run"
title = "Run the tests"
menus = ["project", "terminal"]
[[settings]]
id = "token"
title = "Token"
kind = "secret"
[[settings]]
id = "often"
title = "How often"
kind = "choice"
options = ["always", "never"]
"#;
        let manifest = read(&folder(), &text).unwrap();
        assert_eq!(manifest.starts, Starts::WhenUsed);
        assert_eq!(manifest.commands[0].menus, [PluginMenu::Project, PluginMenu::Terminal]);
        assert!(manifest.commands[0].agents);
        let kept = text.replace("menus = [", "agents = false\nmenus = [");
        assert!(!read(&folder(), &kept).unwrap().commands[0].agents);
        assert_eq!(manifest.settings[0].value, None);
        assert_eq!(manifest.settings[1].value, Some(PluginValue::Text("always".into())));
    }

    #[test]
    fn commands_and_settings_that_cannot_be_are_named() {
        let text = SMALL.to_owned()
            + r#"
start = "when_used"
[[settings]]
id = "many"
title = "Many"
kind = "number"
default = "three"
[[settings]]
id = "many"
title = "Many"
kind = "choice"
[[settings]]
id = "Key"
title = "Key"
kind = "secret"
default = "x"
"#;
        let wrong = read(&folder(), &text).unwrap_err();
        for why in ["`start`", "twice", "\"Key\"", "many: its default", "needs some", "no default"]
        {
            assert!(wrong.contains(why), "{why} in {wrong}");
        }
        let takes = |more: &str| {
            let text = format!("{SMALL}[[commands]]\nid = \"add\"\ntitle = \"Add\"\n{more}");
            read(&folder(), &text)
        };
        let command = takes("takes = [\"note?\", \"text\"]").unwrap().commands.remove(0);
        assert_eq!((command.takes_from_to(), command.is_for_menus()), ((1, 2), false));
        assert_eq!((command.takes[0].name.as_str(), command.takes[0].optional), ("note", true));
        let wrong = takes("takes = [\"text\"]\nmenus = [\"project\"]").unwrap_err();
        assert!(wrong.contains("in a menu nobody gives it"), "{wrong}");
        let unknown = format!("{SMALL}[[commands]]\nid = \"run\"\ntitle = \"Run\"\nkey = \"x\"");
        assert!(read(&folder(), &unknown).unwrap_err().contains("unknown field `key`"));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_folder_is_no_file_of_it() {
        let folder = folder();
        std::os::unix::fs::symlink("/etc/hostname", folder.path().join("out.ts")).unwrap();
        let wrong = read(&folder, &SMALL.replace("main.ts", "out.ts")).unwrap_err();
        assert!(wrong.contains("no file out.ts"), "{wrong}");
    }
}
