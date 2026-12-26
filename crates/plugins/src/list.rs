//! The public list of plugins: a git repository with a file for each, which
//! says where its code is and which commit was looked at. floon keeps a copy
//! of it and searches that, so there is no server to ask.

use std::path::{Path, PathBuf};

use engine::{copy_repository, newest_commit};
use protocol::{ListedPlugin, PluginId, PluginRepository};

use crate::{Folders, copies, manifest};

/// The folder of the list that has the files, one for each plugin, called
/// as its id.
pub const ENTRIES: &str = "plugins";

/// Larger than any that is right.
const ENTRY_BYTES: u64 = 64 * 1024;

/// The list as it was when it was fetched last.
#[derive(Debug, Default)]
pub(crate) struct List {
    pub(crate) commit: String,
    /// By name.
    plugins: Vec<ListedPlugin>,
}

impl List {
    /// The one kept, if there is one.
    pub(crate) fn load(folders: &Folders, from: &str) -> Option<Self> {
        let kept = std::fs::read_dir(folders.public_list()).ok()?.flatten().next()?;
        let commit = kept.file_name().into_string().ok()?;
        Some(Self::read(&kept.path(), commit, from))
    }

    /// The one at `from` now, which is kept; none if that is still the one
    /// of commit `known`. Blocks.
    pub(crate) fn fetch(
        folders: &Folders,
        from: &str,
        known: Option<&str>,
    ) -> Result<Option<Self>, String> {
        let at = PluginRepository { address: from.to_owned(), version: None };
        copies::check(&at)?;
        let not_reached = |why: String| {
            if copies::is_missing(&why) {
                format!("There is no list of plugins at {from}")
            } else {
                format!("The list of plugins cannot be reached: {}", copies::plain(&why))
            }
        };
        if let Some(known) = known
            && newest_commit(from, None).map_err(not_reached)? == known
        {
            return Ok(None);
        }
        let kept = |err: std::io::Error| format!("The list of plugins cannot be kept: {err}");
        let folder = copies::temporary(folders).map_err(kept)?;
        let commit = copy_repository(from, None, folder.path()).map_err(not_reached)?;
        let place = folders.public_list();
        // Named after its commit; the one before goes.
        let _ = std::fs::remove_dir_all(&place);
        std::fs::create_dir_all(&place).map_err(kept)?;
        std::fs::rename(folder.path(), place.join(&commit)).map_err(kept)?;
        Ok(Some(Self::read(&place.join(&commit), commit, from)))
    }

    /// Reads what is right in `folder`; what is not is left out.
    fn read(folder: &Path, commit: String, from: &str) -> Self {
        let files = std::fs::read_dir(folder.join(ENTRIES)).into_iter().flatten().flatten();
        let read = |file: std::fs::DirEntry| {
            let path = file.path();
            path.extension().is_some_and(|kind| kind == "json").then_some(())?;
            read_entry(&path, from)
                .inspect_err(|why| tracing::warn!(path = %path.display(), %why, "not listed"))
                .ok()
        };
        let mut plugins: Vec<ListedPlugin> = files.filter_map(read).map(at_home).collect();
        plugins.sort_by_cached_key(|plugin| plugin.about.name.to_lowercase());
        Self { commit, plugins }
    }

    pub(crate) fn find(&self, id: &PluginId) -> Option<&ListedPlugin> {
        self.plugins.iter().find(|plugin| plugin.id == *id)
    }

    /// Those that have every word of `text`: first where it starts the name,
    /// then where it is in it, then the rest.
    pub(crate) fn search(&self, text: &str) -> Vec<&ListedPlugin> {
        let text = text.trim().to_lowercase();
        let mut found: Vec<(u8, &ListedPlugin)> = self
            .plugins
            .iter()
            .filter_map(|plugin| {
                let about = &plugin.about;
                let name = about.name.to_lowercase();
                let author = about.author.as_deref().unwrap_or_default();
                let of = about.categories.iter().map(|category| category.for_people());
                let of = of.collect::<Vec<_>>().join(" ");
                let all = format!("{name} {} {} {author} {of}", plugin.id, about.description);
                let all = all.to_lowercase();
                text.split_whitespace().all(|word| all.contains(word)).then_some(())?;
                let at_start = name.starts_with(&text) || plugin.id.0.starts_with(&text);
                Some((if at_start { 0 } else { u8::from(!name.contains(&text)) + 1 }, plugin))
            })
            .collect();
        // Those that are as good stay by name.
        found.sort_by_key(|(rank, _)| *rank);
        found.into_iter().map(|(_, plugin)| plugin).collect()
    }
}

/// The entry in `file` of a list that is at `list`, if it is right.
pub(crate) fn read_entry(file: &Path, list: &str) -> Result<ListedPlugin, String> {
    let size = file.metadata().map_err(|err| err.to_string())?.len();
    if size > ENTRY_BYTES {
        return Err(format!("It is larger than {} KB", ENTRY_BYTES / 1024));
    }
    let text = std::fs::read_to_string(file).map_err(|err| err.to_string())?;
    let entry: ListedPlugin = serde_json::from_str(&text).map_err(|err| err.to_string())?;
    if file.file_stem().and_then(|name| name.to_str()) != Some(&entry.id.0) {
        return Err(format!("It has to be called {}.json", entry.id));
    }
    manifest::check_listed(&entry)?;
    copies::check(&repository_of(&entry))?;
    let is_commit = |text: &str| text.len() == 40 && text.bytes().all(|c| c.is_ascii_hexdigit());
    if !is_commit(&entry.commit) {
        return Err("`commit`: a commit in full".to_owned());
    }
    // One that is on this computer is for trying things.
    let is_open = entry.repository.starts_with("https://");
    if !is_open && !list.starts_with("file:") {
        return Err("`repository`: an address with https://, which all can read".to_owned());
    }
    Ok(entry)
}

/// Where the code of `plugin` is: at the commit that is listed, whatever its
/// author did since.
pub(crate) fn repository_of(plugin: &ListedPlugin) -> PluginRepository {
    PluginRepository { address: plugin.repository.clone(), version: Some(plugin.commit.clone()) }
}

/// `plugin` with the paths it asks for as they are on this computer.
fn at_home(mut plugin: ListedPlugin) -> ListedPlugin {
    let access = &mut plugin.access;
    for path in access.read.iter_mut().chain(&mut access.write) {
        *path = engine::expand_home(path);
    }
    plugin
}

/// `path` as it is written in a list: the user's home folder as `~`.
pub(crate) fn portable(path: &Path, home: Option<&Path>) -> PathBuf {
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => Path::new("~").join(rest),
        None => path.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use protocol::{PluginAbout, PluginAccess, PluginCategory};

    use super::*;

    fn listed(id: &str, name: &str, description: &str) -> ListedPlugin {
        ListedPlugin {
            id: PluginId(id.into()),
            repository: format!("https://github.com/a/{id}"),
            commit: "a".repeat(40),
            about: PluginAbout {
                name: name.into(),
                description: description.into(),
                version: "1.0.0".into(),
                categories: vec![PluginCategory::Git],
                ..PluginAbout::default()
            },
            access: PluginAccess { read: vec!["~/notes".into()], ..PluginAccess::default() },
        }
    }

    fn write(folder: &Path, name: &str, plugin: &ListedPlugin) {
        std::fs::create_dir_all(folder.join(ENTRIES)).unwrap();
        let text = serde_json::to_string(plugin).unwrap();
        std::fs::write(folder.join(ENTRIES).join(name), text).unwrap();
    }

    #[test]
    fn the_best_match_comes_first() {
        let folder = tempfile::tempdir().unwrap();
        for plugin in [
            listed("pulls", "Pull requests", "What waits for a review"),
            listed("ci-status", "CI status", "Checks of the pull requests"),
            listed("my-pulls", "My pulls", "Mine"),
        ] {
            write(folder.path(), &format!("{}.json", plugin.id), &plugin);
        }
        let list = List::read(folder.path(), "c".into(), "https://a.b/c");
        let found = |text: &str| -> Vec<&str> {
            list.search(text).iter().map(|plugin| &*plugin.id.0).collect()
        };
        assert_eq!(found(""), ["ci-status", "my-pulls", "pulls"]);
        assert_eq!(found("pull"), ["pulls", "my-pulls", "ci-status"]);
        assert_eq!(found("GIT requests"), ["ci-status", "pulls"], "a category counts");
        assert_eq!(found("requests nothing"), [""; 0]);
        let read = &list.find(&PluginId("pulls".into())).unwrap().access.read;
        assert_eq!(*read, [engine::expand_home(Path::new("~/notes"))]);
    }

    #[test]
    fn what_is_not_right_is_left_out() {
        let folder = tempfile::tempdir().unwrap();
        let right = listed("right", "Right", "Fine");
        write(folder.path(), "right.json", &right);
        write(folder.path(), "other-name.json", &right);
        let wrong = |id: &str, change: &dyn Fn(&mut ListedPlugin)| {
            let mut plugin = listed(id, "Wrong", "Not fine");
            change(&mut plugin);
            write(folder.path(), &format!("{id}.json"), &plugin);
        };
        wrong("escapes", &|plugin| plugin.about.name = "\u{1b}[31mred".into());
        wrong("commitless", &|plugin| plugin.commit = "main".into());
        wrong("local", &|plugin| plugin.repository = "file:///srv/x".into());
        wrong("options", &|plugin| plugin.repository = "--upload-pack=x".into());
        wrong("hosts", &|plugin| plugin.access.net = vec!["a.b\u{7}".into()]);
        wrong("paths", &|plugin| plugin.access.read = vec!["/a\nb".into()]);
        std::fs::write(folder.path().join("plugins/text.json"), "text").unwrap();
        let ids = |from: &str| -> Vec<String> {
            let list = List::read(folder.path(), "c".into(), from);
            list.plugins.iter().map(|plugin| plugin.id.0.clone()).collect()
        };
        assert_eq!(ids("https://a.b/c"), ["right"]);
        assert_eq!(ids("file:///srv/list"), ["right", "local"], "to try things");
    }

    #[test]
    fn a_path_says_nothing_of_who_wrote_it() {
        let home = Some(Path::new("/home/ada"));
        for (path, written) in
            [("/home/ada/notes", "~/notes"), ("/home/ada", "~"), ("/srv/x", "/srv/x")]
        {
            assert_eq!(portable(Path::new(path), home), Path::new(written));
        }
    }
}
