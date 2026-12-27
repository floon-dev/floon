//! For those who make plugins: a new one to start from, and a check of what
//! it became.

use std::{
    io,
    path::{Path, PathBuf},
    process::Command,
};

use protocol::{PluginId, wire::PROTOCOL_VERSION};

use crate::{Folders, MANIFEST, Manifest, fetch, manifest::Program, sdk};

/// The files of a new plugin.
const TEMPLATE: [(&str, &str); 6] = [
    (MANIFEST, include_str!("../template/plugin.toml")),
    ("main.ts", include_str!("../template/main.ts")),
    ("README.md", include_str!("../template/README.md")),
    ("AGENTS.md", include_str!("../template/AGENTS.md")),
    ("tsconfig.json", include_str!("../template/tsconfig.json")),
    (".gitignore", "node_modules/\n"),
];

/// Claude reads its instructions from a file of its own.
const CLAUDE: (&str, &str) = ("CLAUDE.md", "@AGENTS.md\n");

/// A plugin made.
#[derive(Debug)]
pub struct Made {
    pub id: PluginId,
    pub folder: PathBuf,
}

#[derive(Debug, thiserror::Error)]
pub enum ScaffoldError {
    #[error("{0} is no name for a plugin: use letters, digits and dashes, such as ci-status")]
    Name(String),
    #[error("{} is there already", .0.display())]
    There(PathBuf),
    #[error("the plugin could not be written: {0}")]
    Io(#[from] io::Error),
}

/// Makes a plugin that works, in a new folder at `path`, named after it.
pub fn scaffold(folders: &Folders, path: &Path) -> Result<Made, ScaffoldError> {
    let named = path.file_name().unwrap_or_default().to_string_lossy();
    let id = id_from(&named).ok_or_else(|| ScaffoldError::Name(named.clone().into_owned()))?;
    if path.exists() {
        return Err(ScaffoldError::There(path.to_owned()));
    }
    std::fs::create_dir_all(path)?;
    let mut name = id.replace('-', " ");
    name[..1].make_ascii_uppercase();
    for (file, text) in TEMPLATE.into_iter().chain([CLAUDE]) {
        let text = text
            .replace("{id}", &id)
            .replace("{name}", &name)
            .replace("{protocol}", &PROTOCOL_VERSION.to_string());
        std::fs::write(path.join(file), text)?;
    }
    sdk::write(folders)?;
    sdk::set_up_editor(folders, path)?;
    Ok(Made { id: PluginId(id), folder: path.canonicalize()? })
}

/// An id made of what a folder is called. A repository is best called
/// `floon-plugin-ci-status`: its plugin is `ci-status`.
fn id_from(name: &str) -> Option<String> {
    let whole: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c == ' ' || c == '_' || c == '.' { '-' } else { c })
        .collect();
    let prefix = format!("{}-plugin-", meta::APP_NAME);
    let id = whole.strip_prefix(&prefix).unwrap_or(&whole);
    let fits = (2..=40).contains(&id.len())
        && id.starts_with(|c: char| c.is_ascii_lowercase())
        && !id.ends_with('-')
        && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    fits.then(|| id.to_owned())
}

#[derive(Debug, thiserror::Error)]
pub enum CheckError {
    /// What is wrong with the plugin.
    #[error("{0}")]
    Wrong(String),
    #[error("it could not be checked: {0}")]
    Io(#[from] io::Error),
}

/// Checks the plugin in `folder`: its manifest and, for one in TypeScript,
/// its types. `fetching` hears of it when the checker is fetched first.
/// Blocks.
pub fn check(
    folders: &Folders,
    folder: &Path,
    fetching: impl FnOnce(),
) -> Result<Manifest, CheckError> {
    let folder = &folder.canonicalize()?;
    let manifest = Manifest::read(folder).map_err(CheckError::Wrong)?;
    if !matches!(manifest.program, Program::Script(_)) {
        return Ok(manifest);
    }
    let tools = folders.tools();
    if !fetch::has_bun(&tools) || !fetch::checker_folder(&tools).is_dir() {
        fetching();
    }
    let (bun, modules) = (fetch::bun(&tools)?, fetch::checker(&tools)?);
    sdk::write(folders)?;
    let settings = sdk::set_up_editor(folders, folder)?;
    let checked = Command::new(bun)
        .arg(modules.join("typescript/bin/tsc"))
        .args(["--pretty", "false", "--project"])
        .arg(settings)
        .current_dir(folder)
        .output()?;
    if checked.status.success() {
        return Ok(manifest);
    }
    let said = [checked.stdout, checked.stderr].concat();
    Err(CheckError::Wrong(String::from_utf8_lossy(&said).trim().to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_plugin_is_right_and_none_is_written_over() {
        let folder = tempfile::tempdir().unwrap();
        let folders = Folders::within(&folder.path().join("data"), &folder.path().join("logs"));
        let path = folder.path().join("My_plugin");
        let made = scaffold(&folders, &path).unwrap();
        assert_eq!(made.id.0, "my-plugin");
        let manifest = Manifest::read(&made.folder).unwrap();
        assert_eq!((manifest.id, &*manifest.about.name), (made.id, "My plugin"));
        for file in ["AGENTS.md", "CLAUDE.md", "README.md", ".floon/tsconfig.json"] {
            let text = std::fs::read_to_string(path.join(file)).unwrap();
            assert!(!text.contains("{id}") && !text.contains("{name}"), "{file}");
        }
        assert!(matches!(scaffold(&folders, &path), Err(ScaffoldError::There(_))));
        let named = scaffold(&folders, &folder.path().join("1-ü"));
        assert!(matches!(named, Err(ScaffoldError::Name(_))));
    }

    #[test]
    fn a_folder_called_like_its_repository_gives_the_short_id() {
        let folder = tempfile::tempdir().unwrap();
        let folders = Folders::within(&folder.path().join("data"), &folder.path().join("logs"));
        let path = folder.path().join("floon-plugin-ci-status");
        let made = scaffold(&folders, &path).unwrap();
        assert_eq!(made.folder, path.canonicalize().unwrap());
        let manifest = Manifest::read(&made.folder).unwrap();
        assert_eq!((&*manifest.id.0, &*manifest.about.name), ("ci-status", "Ci status"));

        assert_eq!(id_from("Floon_Plugin_Notes").as_deref(), Some("notes"));
        // Only as the start of a name, and only when a name is left.
        assert_eq!(id_from("floon-plugin").as_deref(), Some("floon-plugin"));
        assert_eq!(id_from("my-floon-plugin-x").as_deref(), Some("my-floon-plugin-x"));
        assert_eq!(id_from("floon-plugin-"), None);
        assert_eq!(id_from("floon-plugin-1"), None);
    }
}
