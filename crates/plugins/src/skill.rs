//! Tells the user's coding agents of their plugins: with a skill, a small
//! file each agent reads by itself where its skills are. It says which
//! plugins there are, and that floon's guide says the rest: every session
//! of an agent has it before it, so it is short.

use std::{fs, io, path::Path};

use engine::SkillFolders;
use protocol::{Plugin, PluginSource, PluginState};
use tokio::sync::watch;

/// The skill's name, and its folder's.
const NAME: &str = "floon-plugins";
const FILE: &str = "SKILL.md";
/// In a file of floon's: without it, the file is the user's own.
const MADE: &str = "Written by floon";
/// Characters of a plugin's name and of what it is for.
const PLUGIN_NAME: usize = 40;
const PLUGIN_FOR: usize = 160;
/// Agents take a description of up to 1024 characters.
const DESCRIPTION: usize = 1000;

/// What is to be of the skill.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Wanted {
    /// Nothing was told yet, and there is nothing to tell: what is there may
    /// be of another floon of the user's.
    Untouched,
    Text(String),
    Gone,
}

/// Keeps the skill as it is to be, without anybody waiting for it.
#[derive(Debug)]
pub(crate) struct Skill(watch::Sender<Wanted>);

impl Skill {
    /// Called within a runtime. `folders` says where skills are; it may
    /// block.
    pub(crate) fn new(folders: fn() -> SkillFolders) -> Self {
        let (sender, mut wanted) = watch::channel(Wanted::Untouched);
        tokio::spawn(async move {
            while wanted.changed().await.is_ok() {
                let wanted = wanted.borrow_and_update().clone();
                let _ = tokio::task::spawn_blocking(move || apply(&folders(), &wanted)).await;
            }
        });
        Self(sender)
    }

    /// Takes whether agents are told, where the user chose it, and of which
    /// plugins.
    pub(crate) fn follow(&self, tell: Option<bool>, plugins: &[Plugin]) {
        self.0.send_if_modified(|wanted| {
            let now = next(wanted, tell, plugins);
            let changed = *wanted != now;
            *wanted = now;
            changed
        });
    }

    /// Takes the skill away, also one that this floon did not write: the user
    /// wants none.
    pub(crate) fn turn_off(&self) {
        self.0.send_replace(Wanted::Gone);
    }
}

/// What is to be of the skill after `before`.
fn next(before: &Wanted, tell: Option<bool>, plugins: &[Plugin]) -> Wanted {
    match text(plugins).filter(|_| tell != Some(false)) {
        Some(text) => Wanted::Text(text),
        None if *before == Wanted::Untouched => Wanted::Untouched,
        None => Wanted::Gone,
    }
}

/// What the skill says; nothing where no plugin is of use to agents.
fn text(plugins: &[Plugin]) -> Option<String> {
    let app = meta::APP_NAME;
    let mut about = "Read and use the user's floon plugins from the terminal:".to_owned();
    let start = about.len();
    // One that starts, or failed for now, is still there.
    let there = |plugin: &&Plugin| {
        plugin.enabled && plugin.state != PluginState::Asks && plugin.has_something_for_agents()
    };
    for plugin in plugins.iter().filter(there) {
        let between = if about.len() == start { " " } else { "; " };
        let one = format!("{between}{}", named(plugin));
        if about.len() + one.len() > DESCRIPTION {
            about.push_str("; and more");
            break;
        }
        about.push_str(&one);
    }
    if about.len() == start {
        return None;
    }
    about.push_str(". Use it when the user asks for something one of them knows or does.");
    // JSON's strings are YAML's too, whatever is in them.
    let about = serde_json::Value::String(about);
    Some(format!(
        "---\nname: {NAME}\ndescription: {about}\n---\n\n\
         Run `{app} plugin guide` first: it says what each plugin does, and the commands for it.\n\n\
         <!-- {MADE}, which keeps it up to date: changes are lost. \
         `{app} plugin guide --agents off` removes it. -->\n"
    ))
}

/// A plugin as every session of an agent sees it. What it is for is only
/// taken from the user's own and from the public list, where somebody
/// looked at it: another could tell the agent something else there.
fn named(plugin: &Plugin) -> String {
    let name = line(&plugin.about.name, PLUGIN_NAME);
    match plugin.source {
        PluginSource::Folder(_) | PluginSource::Listed(_) => {
            format!("{name} ({})", line(&plugin.about.description, PLUGIN_FOR))
        }
        PluginSource::Repository(_) => name,
    }
}

/// `text` in one line of at most `most` characters.
fn line(text: &str, most: usize) -> String {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    words.chars().filter(|c| !c.is_control()).take(most).collect()
}

fn apply(folders: &SkillFolders, wanted: &Wanted) {
    let (used, others) = (folders.used.iter(), folders.others.iter());
    let done = |folder: &Path, done: io::Result<()>| {
        if let Err(err) = done {
            tracing::warn!(%err, "the skill in {} stays as it is", folder.display());
        }
    };
    match wanted {
        Wanted::Untouched => {}
        Wanted::Text(text) => {
            used.for_each(|folder| done(folder, write(folder, text)));
            others.for_each(|folder| done(folder, remove(folder)));
        }
        Wanted::Gone => used.chain(others).for_each(|folder| done(folder, remove(folder))),
    }
}

/// What the skill in `folder` says, if there is one; an error if it is not
/// floon's.
fn read(folder: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(folder.join(NAME).join(FILE)) {
        Ok(text) if text.contains(MADE) => Ok(Some(text)),
        Ok(_) => Err(io::Error::other("somebody else wrote it")),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

fn write(folder: &Path, text: &str) -> io::Result<()> {
    if read(folder)?.is_some_and(|there| there == text) {
        return Ok(());
    }
    let own = folder.join(NAME);
    fs::create_dir_all(&own)?;
    store::write_atomic(&own.join(FILE), text.as_bytes())
}

fn remove(folder: &Path) -> io::Result<()> {
    if read(folder)?.is_none() {
        return Ok(());
    }
    let own = folder.join(NAME);
    fs::remove_file(own.join(FILE))?;
    // Something of the user's in it keeps it.
    let _ = fs::remove_dir(own);
    Ok(())
}

#[cfg(test)]
mod tests {
    use protocol::{PluginAbout, PluginCommand, PluginId, PluginRepository};

    use super::*;

    fn plugin(name: &str, source: PluginSource) -> Plugin {
        let about = PluginAbout {
            name: name.into(),
            description: "Says \"no\":\nto all".into(),
            ..PluginAbout::default()
        };
        let command = PluginCommand {
            id: "a".into(),
            title: "A".into(),
            menus: Vec::new(),
            agents: true,
            takes: Vec::new(),
        };
        Plugin {
            id: PluginId(name.to_lowercase()),
            about,
            source,
            update: None,
            access: protocol::PluginAccess::default(),
            full_access: false,
            enabled: true,
            state: PluginState::Running,
            commands: vec![command],
            settings: Vec::new(),
            views: Vec::new(),
            marks: Vec::new(),
        }
    }

    #[test]
    fn it_names_the_plugins_agents_can_use() {
        let own = plugin("Mine", PluginSource::Folder("/a".into()));
        let from = PluginRepository { address: "https://a.b/c".into(), version: None };
        let others = plugin("Theirs", PluginSource::Repository(from));
        let mut off = plugin("Off", PluginSource::Folder("/b".into()));
        off.enabled = false;
        let mut quiet = plugin("Quiet", PluginSource::Folder("/c".into()));
        quiet.commands.clear();
        // Not allowed yet: the user may not want it.
        let mut asks = plugin("Asks", PluginSource::Folder("/d".into()));
        asks.state = PluginState::Asks;
        let said = text(&[own, others, off.clone(), quiet.clone(), asks]).unwrap();
        assert!(said.contains(r#"terminal: Mine (Says \"no\": to all); Theirs. Use"#), "{said}");
        assert!(!["Off", "Quiet", "Asks"].iter().any(|name| said.contains(name)), "{said}");
        assert_eq!(text(&[off, quiet]), None);
        let many: Vec<_> =
            (0..50).map(|n| plugin(&format!("P{n}"), PluginSource::Folder("/a".into()))).collect();
        let said = text(&many).unwrap();
        let about = said.lines().find(|line| line.starts_with("description")).unwrap();
        assert!(about.contains("; and more. Use") && about.len() < 1200, "{about}");
    }

    #[test]
    fn agents_are_told_unless_the_user_turned_it_off() {
        let some = [plugin("Mine", PluginSource::Folder("/a".into()))];
        let told = Wanted::Text(text(&some).unwrap());
        let new = Wanted::Untouched;
        assert_eq!(
            [None, Some(true)].map(|tell| next(&new, tell, &some)),
            [told.clone(), told.clone()]
        );
        assert_eq!(next(&told, Some(false), &some), Wanted::Gone);
        // One that tells nothing leaves another floon's; its own goes with the
        // last plugin.
        assert_eq!(next(&new, None, &[]), Wanted::Untouched);
        assert_eq!(next(&new, Some(false), &some), Wanted::Untouched);
        assert_eq!(next(&told, None, &[]), Wanted::Gone);
        assert_eq!(next(&Wanted::Gone, None, &[]), Wanted::Gone);
    }

    #[test]
    fn it_is_written_where_agents_are_and_never_over_the_users_own() {
        let home = tempfile::tempdir().unwrap();
        let [used, own, gone] = ["used", "own", "gone"].map(|name| home.path().join(name));
        let file = |folder: &Path| folder.join(NAME).join(FILE);
        fs::create_dir_all(own.join(NAME)).unwrap();
        fs::write(file(&own), "mine").unwrap();
        write(&gone, MADE).unwrap();
        let folders = SkillFolders {
            used: [used.clone(), own.clone()].into(),
            others: [gone.clone()].into(),
        };
        apply(&folders, &Wanted::Untouched);
        assert!(!used.exists() && file(&gone).exists());
        let text = format!("one {MADE}");
        apply(&folders, &Wanted::Text(text.clone()));
        assert_eq!(fs::read_to_string(file(&used)).unwrap(), text);
        assert_eq!(fs::read_to_string(file(&own)).unwrap(), "mine");
        assert!(!gone.join(NAME).exists());
        apply(&folders, &Wanted::Gone);
        assert!(!used.join(NAME).exists() && file(&own).exists());
    }
}
