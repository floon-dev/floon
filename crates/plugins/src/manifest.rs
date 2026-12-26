//! A plugin's `plugin.toml`: what it is, how it runs, and what it asks for.

use std::{
    fmt::Write as _,
    io::Read,
    path::{Component, Path, PathBuf},
};

use protocol::{
    PluginAbout, PluginAccess, PluginCategory, PluginId, Right, wire::PROTOCOL_VERSION,
};
use serde::Deserialize;

use crate::{access, proxy::Host};

/// The manifest's name in a plugin's folder.
pub const MANIFEST: &str = "plugin.toml";

/// The most pictures a plugin shows of itself.
const MOST_IMAGES: usize = 8;
const ICON_BYTES: u64 = 512 * 1024;
const IMAGE_BYTES: u64 = 5 * 1024 * 1024;

/// A manifest, read and found right.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub id: PluginId,
    pub about: PluginAbout,
    /// What it asks for.
    pub access: PluginAccess,
    pub(crate) program: Program,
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
    rights: Vec<Right>,
    #[serde(default)]
    net: Vec<String>,
    #[serde(default)]
    read: Vec<String>,
    #[serde(default)]
    write: Vec<String>,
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
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Access {
    Full,
}

impl Manifest {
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
        wrong.check_texts(&written);
        let program = wrong.program(folder, written.main, written.run);
        let paths = |wrong: &mut Wrong, key, paths: Vec<String>| -> Vec<PathBuf> {
            paths.iter().filter_map(|path| wrong.path(key, path, home)).collect()
        };
        for right in written.rights.iter().filter(|right| !access::may_ask_for(**right)) {
            wrong.add("rights", format!("plugins may not have `{}`", right.name()));
        }
        for host in &written.net {
            if let Err(why) = host.parse::<Host>() {
                wrong.add("net", why);
            }
        }
        let access = PluginAccess {
            rights: written.rights,
            net: written.net,
            read: paths(&mut wrong, "read", written.read),
            write: paths(&mut wrong, "write", written.write),
            unlimited: matches!(written.access, Some(Access::Full)),
        };
        wrong.check_pictures(folder, written.icon.as_deref(), &written.images);
        let Some(program) = program.filter(|_| wrong.0.is_empty()) else {
            return Err(wrong.0);
        };
        Ok(Self {
            id: PluginId(written.id),
            about: PluginAbout {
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
            },
            access,
            program,
        })
    }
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

    fn check_texts(&mut self, written: &Written) {
        let letter = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        let id = &written.id;
        if !(2..=40).contains(&id.len())
            || !id.chars().all(letter)
            || !id.starts_with(|c: char| c.is_ascii_lowercase())
            || id.ends_with('-')
        {
            self.add("id", "2 to 40 lowercase letters, digits and dashes, a letter first");
        }
        let mut line = |key, text: Option<&String>, most| {
            let Some(text) = text else { return };
            if text.trim().is_empty() || text.chars().any(char::is_control) {
                self.add(key, "one line of text");
            } else if text.chars().count() > most {
                self.add(key, format!("at most {most} characters"));
            }
        };
        line("name", Some(&written.name), 40);
        line("description", Some(&written.description), 160);
        line("author", written.author.as_ref(), 80);
        line("license", written.license.as_ref(), 80);
        if semver::Version::parse(&written.version).is_err() {
            self.add("version", "three numbers, such as 1.0.0");
        }
        if written.protocol != PROTOCOL_VERSION {
            let why = format!("this floon speaks version {PROTOCOL_VERSION}");
            self.add("protocol", why);
        }
        for (key, link) in [("homepage", &written.homepage), ("repository", &written.repository)] {
            let is_web =
                |link: &String| url::Url::parse(link).is_ok_and(|url| url.scheme() == "https");
            if link.as_ref().is_some_and(|link| !is_web(link)) {
                self.add(key, "an address with https://");
            }
        }
        if written.categories.len() > 3 {
            self.add("categories", "at most 3");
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
            self.add(key, format!("a path from / or ~/ without .., not {path:?}"));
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
read = ["~/notes"]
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

    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_folder_is_no_file_of_it() {
        let folder = folder();
        std::os::unix::fs::symlink("/etc/hostname", folder.path().join("out.ts")).unwrap();
        let wrong = read(&folder, &SMALL.replace("main.ts", "out.ts")).unwrap_err();
        assert!(wrong.contains("no file out.ts"), "{wrong}");
    }
}
