//! `floon plugin`: the user's plugins, and what those who make one need.

mod guide;
mod publish;
mod show;
pub mod text;

use std::{
    io::{IsTerminal, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use clap::Subcommand;
use config::Config;
use miette::{IntoDiagnostic, miette};
use plugins::{CheckError, Folders, Manifest, lookup, similar};
use protocol::{
    Answer, Command, Plugin, PluginCommand, PluginId, PluginRan, PluginRequest, PluginSetting,
    PluginSettingKind, PluginSource, PluginState, PluginTarget, PluginValue,
};

use crate::{
    running::{Answers, GivenAnswer, Running, the_one},
    ui, window,
};

/// The guide for those who make plugins, as of this version.
const GUIDE: &str = include_str!("../../../../docs/develop/plugins.md");
/// All methods and events.
const REFERENCE: &str = include_str!("../../../../docs/develop/protocol-reference.md");

#[derive(Debug, Subcommand)]
pub enum Action {
    /// Make a new plugin, and turn it on.
    New {
        /// The folder to make, named after the plugin, e.g.
        /// floon-plugin-ci-status for the plugin ci-status.
        folder: PathBuf,
    },
    /// Search the plugin list; without words, list all of it.
    Search {
        words: Vec<String>,
        /// As JSON, for scripts.
        #[arg(long)]
        json: bool,
    },
    /// Add a plugin: from the plugin list, a git repository, or a folder it
    /// is used in.
    Add {
        /// The id it is listed as; an address, e.g.
        /// github.com/you/ci-status, with #v1.2.0 after it for a tag, branch
        /// or commit; or a folder, whose changes take effect at once.
        #[arg(default_value = ".")]
        from: String,
        /// Allow what it asks for, without a question.
        #[arg(long)]
        yes: bool,
    },
    /// List your plugins, and how they are.
    List {
        /// As JSON, for scripts.
        #[arg(long)]
        json: bool,
    },
    /// Allow a plugin what it asks for.
    Allow {
        /// Its id or name.
        plugin: String,
        /// Without a question.
        #[arg(long)]
        yes: bool,
    },
    /// Turn a plugin on.
    Enable {
        /// Its id or name.
        plugin: String,
    },
    /// Turn a plugin off.
    Disable {
        /// Its id or name.
        plugin: String,
    },
    /// Start a plugin again.
    Restart {
        /// Its id or name.
        plugin: String,
    },
    /// Update a plugin that floon fetched; without one, all.
    Update {
        /// Its id or name.
        plugin: Option<String>,
        /// Allow what it asks for, without a question.
        #[arg(long)]
        yes: bool,
    },
    /// Run a command of a plugin's; without one, list its commands.
    Run {
        /// Its id or name.
        plugin: String,
        /// The command's id.
        command: Option<String>,
        /// The texts the command takes, each in quotes.
        #[arg(value_parser = text::given)]
        texts: Vec<String>,
        /// The project it is for, by name or id; else the one you are in.
        #[arg(long)]
        project: Option<String>,
        /// The file or folder it is for.
        #[arg(long)]
        file: Option<PathBuf>,
        /// Answer what the plugin asks: yes, no, or its fields as JSON,
        /// {"title": "Milk"}. May be given again, for the next question.
        #[arg(long, value_name = "ANSWER", value_parser = GivenAnswer::read)]
        answer: Vec<GivenAnswer>,
    },
    /// Print what a plugin's view shows; without one, list its views.
    Show {
        /// Its id or name.
        plugin: String,
        /// The view's id.
        view: Option<String>,
        /// The project it is for, by name or id; else the one you are in.
        #[arg(long)]
        project: Option<String>,
        /// Choose something in it first, by its title; "row > title" in a
        /// row's menu, "/text" to search. May be given again.
        #[arg(long, value_name = "TITLE", requires = "view")]
        choose: Vec<String>,
        /// Answer what the plugin asks: yes, no, or its fields as JSON,
        /// {"title": "Milk"}. May be given again, for the next question.
        #[arg(long, value_name = "ANSWER", value_parser = GivenAnswer::read, requires = "choose")]
        answer: Vec<GivenAnswer>,
        /// As JSON, for scripts.
        #[arg(long, requires = "view")]
        json: bool,
    },
    /// Set a plugin's settings; without one, list them.
    Set {
        /// Its id or name.
        plugin: String,
        /// The setting's id.
        setting: Option<String>,
        /// Without it you are asked, so that a secret shows nowhere.
        value: Option<String>,
        /// Back to its default.
        #[arg(long, conflicts_with = "value", requires = "setting")]
        unset: bool,
    },
    /// Remove a plugin and what it kept; a folder it was used in stays.
    Remove {
        /// Its id or name.
        plugin: String,
    },
    /// Show what a plugin prints, and what goes wrong with it.
    Log {
        /// Its id.
        plugin: String,
        /// Go on as more comes, until Ctrl+C.
        #[arg(long, short)]
        follow: bool,
    },
    /// Check a plugin's manifest and types, and what it needs to be listed.
    Check {
        /// The plugin's folder; or its file in the plugin list, which is
        /// checked against the plugin it names.
        #[arg(default_value = ".")]
        folder: PathBuf,
    },
    /// Propose a plugin for the plugin list, or a new version of it.
    Publish {
        /// The plugin's folder, the top of its git repository.
        #[arg(default_value = ".")]
        folder: PathBuf,
        /// Open the pull request without a question.
        #[arg(long)]
        yes: bool,
        /// Print its file for the list instead.
        #[arg(long, conflicts_with = "yes")]
        print: bool,
    },
    /// Print how your coding agents use your plugins, from their terminal.
    Guide {
        /// Let your agents use your plugins when you ask for it, on or off:
        /// saves a short guide where each agent looks for its skills.
        #[arg(long, value_name = "ON|OFF", value_parser = on_or_off)]
        agents: Option<bool>,
    },
    /// Print the guide on making plugins.
    Docs {
        /// What a method, event or type is made of instead, e.g.
        /// agent.prompt or Workspace.
        names: Vec<String>,
        /// Every method and event instead.
        #[arg(long, conflicts_with = "names")]
        reference: bool,
    },
}

pub fn run(paths: &meta::Paths, config_path: &Path, action: Action) -> miette::Result<()> {
    let folders = Folders::of(paths);
    let public_list =
        || Ok::<_, miette::Report>(Config::load(config_path).into_diagnostic()?.plugins.list);
    match action {
        Action::Docs { names, reference } => return docs(&names, reference),
        Action::Check { folder } => return check(&folders, &public_list()?, &folder),
        Action::Publish { folder, yes, print } => {
            let list = public_list()?;
            let publishing = publish::publish(&folders, &list, &folder, yes, print);
            return window::runtime()?.block_on(publishing);
        }
        Action::Log { plugin, follow } => return log(&folders, &plugin, follow),
        _ => {}
    }
    window::runtime()?.block_on(ask_floon(paths, &folders, action))
}

/// Does what needs a running floon.
async fn ask_floon(paths: &meta::Paths, folders: &Folders, action: Action) -> miette::Result<()> {
    // Made first: that works without a running floon.
    let made = match &action {
        Action::New { folder } => Some(plugins::scaffold(folders, folder).into_diagnostic()?),
        _ => None,
    };
    if let Some(made) = &made {
        ui::step("Made", &ui::short_path(&made.folder));
    }
    let mut floon = Running::connect(paths).await.map_err(|err| match &made {
        Some(made) => miette!(
            help = format!(
                "Start it, then run `{} plugin add {}`.",
                meta::APP_NAME,
                made.folder.display()
            ),
            "It is not turned on: {err}"
        ),
        None => err,
    })?;
    if !floon.plugins.served {
        return Err(miette!("Plugins cannot run: see the log in {}", paths.log_dir().display()));
    }
    match action {
        Action::New { folder } => new(&mut floon, &folder).await,
        Action::Search { words, json } => search(&mut floon, &words.join(" "), json).await,
        Action::Add { from, yes } => add(&mut floon, source(&from)?, yes).await,
        Action::Update { plugin, yes } => update(&mut floon, plugin.as_deref(), yes).await,
        Action::List { json } => list(&floon, json),
        Action::Allow { plugin, yes } => {
            let Plugin { id, about, state, .. } = find(&floon, &plugin)?.clone();
            if state == PluginState::Asks {
                return allow(&mut floon, &id, yes).await;
            }
            ui::skip(&about.name, "is allowed all it asks for");
            Ok(())
        }
        Action::Enable { plugin } => {
            let plugin = find(&floon, &plugin)?.id.clone();
            floon
                .ask(request(PluginRequest::Enable { plugin: plugin.clone(), enabled: true }))
                .await?;
            settled(&mut floon, &plugin).await
        }
        Action::Disable { plugin } => {
            let Plugin { id, about, .. } = find(&floon, &plugin)?.clone();
            floon.ask(request(PluginRequest::Enable { plugin: id, enabled: false })).await?;
            ui::step("Turned off", &about.name);
            Ok(())
        }
        Action::Restart { plugin } => {
            let plugin = find(&floon, &plugin)?.id.clone();
            floon.ask(request(PluginRequest::Restart { plugin: plugin.clone() })).await?;
            settled(&mut floon, &plugin).await
        }
        Action::Remove { plugin } => {
            let Plugin { id, about, .. } = find(&floon, &plugin)?.clone();
            floon.ask(request(PluginRequest::Remove { plugin: id })).await?;
            ui::step("Removed", &about.name);
            Ok(())
        }
        Action::Run { plugin, command, texts, project, file, answer } => {
            let plugin = find(&floon, &plugin)?.clone();
            let Some(command) = command else {
                commands(&plugin);
                return Ok(());
            };
            let at = target(&floon, project.as_deref(), file.as_deref())?;
            check_texts(&plugin, &command, texts.len())?;
            let run = PluginRequest::Run { plugin: plugin.id, command, at, texts };
            run_command(&mut floon, run, answer.into_iter()).await
        }
        Action::Show { plugin, view, project, choose, answer, json } => {
            let plugin = find(&floon, &plugin)?.clone();
            let Some(view) = view else {
                show::list(&plugin);
                return Ok(());
            };
            let project = shown_for(&floon, project.as_deref())?;
            let chosen = show::Chosen { titles: &choose, answers: answer.into_iter() };
            show::show(&mut floon, &plugin, view, project, chosen, json).await
        }
        Action::Guide { agents: None } => print(guide::text(&floon.plugins).as_bytes()),
        Action::Guide { agents: Some(tell) } => tell_agents(&mut floon, tell).await,
        Action::Set { plugin, setting, value, unset } => {
            let plugin = find(&floon, &plugin)?.clone();
            let Some(setting) = setting else {
                settings(&plugin);
                return Ok(());
            };
            set(&mut floon, &plugin, &setting, value, unset).await
        }
        Action::Log { .. }
        | Action::Check { .. }
        | Action::Publish { .. }
        | Action::Docs { .. } => Ok(()),
    }
}

async fn tell_agents(floon: &mut Running, tell: bool) -> miette::Result<()> {
    floon.ask(request(PluginRequest::TellAgents { tell })).await?;
    if tell {
        ui::step("On", "Agents you start from now on use your plugins when you ask for it");
    } else {
        ui::step("Off", "Agents you start from now on do not know your plugins");
    }
    Ok(())
}

fn on_or_off(text: &str) -> Result<bool, String> {
    match text {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err("say on or off".to_owned()),
    }
}

fn request(request: PluginRequest) -> Command {
    Command::Plugin(request)
}

fn find<'a>(floon: &'a Running, named: &str) -> miette::Result<&'a Plugin> {
    the_one(&floon.plugins.plugins, "plugin", named, |plugin| {
        vec![plugin.id.to_string(), plugin.about.name.clone()]
    })
}

/// Turns on a plugin just made. What it asks for is floon's own choice, and
/// little.
async fn new(floon: &mut Running, folder: &Path) -> miette::Result<()> {
    add(floon, source_in(folder)?, true).await?;
    let id = floon.plugins.plugins.iter().find(|plugin| is_in(plugin, folder));
    let id = id.map(|plugin| plugin.id.to_string()).unwrap_or_default();
    let name = meta::APP_NAME;
    ui::done(&format!(
        "Change main.ts and see `{name} plugin log {id}`. Or have your agent build it: AGENTS.md tells it how."
    ));
    Ok(())
}

fn is_in(plugin: &Plugin, folder: &Path) -> bool {
    let PluginSource::Folder(own) = &plugin.source else { return false };
    folder.canonicalize().is_ok_and(|folder| folder == *own)
}

/// Where the plugin named `from` is: a folder that is there comes before an
/// address or an id that reads the same.
fn source(from: &str) -> miette::Result<PluginSource> {
    match PluginSource::typed(from) {
        source if source.is_fetched() && !Path::new(from).is_dir() => Ok(source),
        _ => source_in(Path::new(from)),
    }
}

/// `folder`, as seen from here: floon runs in a folder of its own.
fn source_in(folder: &Path) -> miette::Result<PluginSource> {
    let whole = folder.canonicalize();
    whole.map(PluginSource::Folder).map_err(|_| miette!("{} is not a folder", folder.display()))
}

async fn search(floon: &mut Running, text: &str, json: bool) -> miette::Result<()> {
    let search = PluginRequest::Search { text: text.to_owned() };
    let Answer::PluginsFound(found) = floon.ask_patiently(request(search)).await? else {
        return Err(miette!("The plugin list was not searched"));
    };
    if json {
        return ui::json(&found);
    }
    println!();
    for plugin in &found.plugins {
        let has = floon.plugins.plugins.iter().any(|has| has.id == plugin.id);
        let about = &plugin.about;
        let by = about.author.as_ref().map(|author| format!("  ·  {author}")).unwrap_or_default();
        let added = if has { "  ·  added" } else { "" };
        ui::entry(has, &about.name, &format!("{}  ·  {}{by}{added}", plugin.id, about.version));
        println!("    {}", about.description);
    }
    match (found.total, found.plugins.len()) {
        (0, _) if text.trim().is_empty() => ui::note("  The plugin list is empty."),
        (0, _) => ui::note(&format!("  Nothing found for {text}.")),
        (total, shown) if total > shown => ui::note(&format!("  And {} more.", total - shown)),
        _ => {}
    }
    println!();
    Ok(())
}

async fn add(floon: &mut Running, source: PluginSource, yes: bool) -> miette::Result<()> {
    if source.is_fetched() {
        let of = match &source {
            PluginSource::Listed(id) => id.to_string(),
            other => other.for_people(ui::short_path),
        };
        ui::skip("Fetching", &of);
    }
    // git may ask the user for a password first.
    let add = PluginRequest::Add { source, allow: None };
    let added = floon.ask_patiently(request(add)).await?;
    let Answer::PluginAdded(added) = added else {
        return Err(miette!("The plugin was not added"));
    };
    let plugin = find(floon, &added.plugin.0)?;
    ui::step("Added", &format!("{} {}", plugin.about.name, plugin.about.version));
    if plugin.state == PluginState::Asks {
        allow(floon, &added.plugin, yes).await?;
    } else {
        settled(floon, &added.plugin).await?;
    }
    // Said while it is not decided, as the dialog asks.
    if floon.plugins.agents.is_none() && find(floon, &added.plugin.0)?.is_for_agents() {
        ui::note(&format!(
            "`{} plugin guide --agents on` lets your agents use it.",
            meta::APP_NAME
        ));
    }
    Ok(())
}

/// Has `named` be of its newest version, or all that come from a
/// repository.
async fn update(floon: &mut Running, named: Option<&str>, yes: bool) -> miette::Result<()> {
    // One that cannot be reached holds up no other.
    let mut looked = Ok(());
    let of = if let Some(named) = named {
        vec![find(floon, named)?.id.clone()]
    } else {
        ui::skip("Looking", "for newer versions");
        looked = floon.ask_patiently(request(PluginRequest::LookForUpdates)).await.map(drop);
        let newer = floon.plugins.plugins.iter().filter(|plugin| plugin.update.is_some());
        newer.map(|plugin| plugin.id.clone()).collect()
    };
    if of.is_empty() && looked.is_ok() {
        ui::done("Your plugins are up to date.");
    }
    for id in of {
        let before = find(floon, &id.0)?.about.version.clone();
        floon.ask_patiently(request(PluginRequest::Update { plugin: id.clone() })).await?;
        let Plugin { about, state, .. } = find(floon, &id.0)?.clone();
        if about.version == before {
            ui::skip(&about.name, &format!("is up to date, {before}"));
        } else {
            ui::step("Updated", &format!("{} {before} to {}", about.name, about.version));
        }
        match state {
            PluginState::Asks => allow(floon, &id, yes).await?,
            _ => settled(floon, &id).await?,
        }
    }
    looked
}

/// Shows what the plugin asks for, and allows it if the user agrees.
async fn allow(floon: &mut Running, id: &PluginId, yes: bool) -> miette::Result<()> {
    let plugin = find(floon, &id.0)?.clone();
    println!();
    println!("  {}{} asks to:{}", ui::bold(), plugin.about.name, ui::reset());
    for line in plugin.access.for_people(ui::short_path) {
        println!("  · {line}");
    }
    if let Some(why) = floon.plugins.cannot_limit.as_ref().filter(|_| plugin.access.unlimited) {
        println!("  {}{why}, so plugins cannot be limited here.{}", ui::dim(), ui::reset());
    }
    if plugin.full_access {
        println!(
            "  {}So it could do all you can. Only allow it if you trust it.{}",
            ui::bold(),
            ui::reset()
        );
    }
    println!();
    if !yes && !std::io::stdin().is_terminal() {
        // A script or a coding agent: neither may decide it.
        let allow = format!("`{} plugin allow {id}`", meta::APP_NAME);
        ui::note(&format!(
            "It runs once the user allows it: under Plugins in the window, or with {allow}."
        ));
        return Ok(());
    }
    if !yes && !ui::ask("Allow it").await? {
        ui::note("Not allowed: it does not run.");
        return Ok(());
    }
    let access = plugin.access;
    floon.ask(request(PluginRequest::Allow { plugin: id.clone(), access })).await?;
    ui::step("Allowed", &plugin.about.name);
    settled(floon, id).await
}

/// Waits until the plugin runs or will not, and says which.
async fn settled(floon: &mut Running, id: &PluginId) -> miette::Result<()> {
    let mut said = false;
    loop {
        let Some(plugin) = floon.plugins.plugins.iter().find(|plugin| plugin.id == *id) else {
            return Err(miette!("The plugin was removed"));
        };
        let name = &plugin.about.name;
        match &plugin.state {
            PluginState::Preparing if !said => {
                said = true;
                ui::skip("Fetching", "what it needs to run; the first plugin takes longer");
            }
            PluginState::Starting | PluginState::Preparing => {}
            PluginState::Running => {
                ui::step("Runs", name);
                return Ok(());
            }
            PluginState::Waiting => {
                ui::step("Ready", &format!("{name}, starts when it is used"));
                return Ok(());
            }
            PluginState::Ended => {
                ui::step("Ran", &format!("{name}, and ended"));
                return Ok(());
            }
            PluginState::Off => {
                ui::skip(name, "is turned off");
                return Ok(());
            }
            PluginState::Asks => {
                let allow = format!("{} plugin allow {id}", meta::APP_NAME);
                ui::skip(name, &format!("asks for more than you allowed: run `{allow}`"));
                return Ok(());
            }
            PluginState::Failed { message } => {
                let log = format!("`{} plugin log {id}` shows more.", meta::APP_NAME);
                return Err(miette!(help = log, "{name} does not run: {message}"));
            }
        }
        floon.next().await?;
    }
}

fn commands(plugin: &Plugin) {
    if plugin.commands.is_empty() {
        ui::skip(&plugin.about.name, "has no commands");
    }
    for command in &plugin.commands {
        ui::entry(plugin.state.is_usable(), &usage(command), &command.title);
    }
}

/// How a command is written, with the texts it takes: those that may be left
/// out in brackets.
fn usage(command: &PluginCommand) -> String {
    command.takes.iter().fold(command.id.clone(), |usage, text| {
        let name = &text.name;
        usage + &if text.optional { format!(" [\"{name}\"]") } else { format!(" \"{name}\"") }
    })
}

/// Says how `command` is written where `given` is not how many texts it
/// takes. That there is no such command is for floon to say.
fn check_texts(plugin: &Plugin, command: &str, given: usize) -> miette::Result<()> {
    let Some(known) = plugin.commands.iter().find(|known| known.id == command) else {
        return Ok(());
    };
    let (least, most) = known.takes_from_to();
    if (least..=most).contains(&given) {
        return Ok(());
    }
    let written = format!("`{} plugin run {} {}`", meta::APP_NAME, plugin.id, usage(known));
    Err(miette!(help = written, "It takes other texts than the {given} given"))
}

/// What a command run from here is for.
fn target(
    floon: &Running,
    project: Option<&str>,
    file: Option<&Path>,
) -> miette::Result<PluginTarget> {
    let whole =
        |path: &Path| path.canonicalize().map_err(|_| miette!("There is no {}", path.display()));
    let projects = &floon.workspace.projects;
    let project = if let Some(named) = project {
        let names = |project: &model::Project| vec![project.id.to_string(), project.name.clone()];
        Some(the_one(projects, "project", named, names)?)
    } else {
        let here = whole(Path::new("."))?;
        let around = projects.iter().filter(|project| here.starts_with(&project.root));
        around.max_by_key(|project| project.root.components().count())
    };
    let project = project.map(|project| project.id);
    Ok(PluginTarget { project, pane: None, file: file.map(whole).transpose()? })
}

/// The project a view shows for: the one named or around, else the first.
fn shown_for(floon: &Running, named: Option<&str>) -> miette::Result<model::ProjectId> {
    let first = floon.workspace.projects.first().map(|project| project.id);
    let project = target(floon, named, None)?.project.or(first);
    project.ok_or_else(|| miette!("There is no project to show it for"))
}

async fn run_command(
    floon: &mut Running,
    run: PluginRequest,
    mut answers: Answers,
) -> miette::Result<()> {
    let PluginRequest::Run { command, .. } = &run else { return Ok(()) };
    let command = command.clone();
    match floon.ask_plugin(request(run), &mut answers).await? {
        Answer::PluginRan(ran) => {
            done(&ran, &command);
            Ok(())
        }
        _ => Err(miette!("The command was not run")),
    }
}

/// Says what came of `asked`.
fn done(ran: &PluginRan, asked: &str) {
    ui::step("Done", ran.message.as_deref().unwrap_or(asked));
    if let Some(address) = &ran.open {
        ui::step("Open", address);
    }
    match &ran.copy {
        // As it is, to be read or taken on.
        Some(text) if text.contains('\n') => println!("\n{text}"),
        Some(text) => ui::step("Copy", text),
        None => {}
    }
}

fn settings(plugin: &Plugin) {
    if plugin.settings.is_empty() {
        ui::skip(&plugin.about.name, "has no settings");
    }
    for setting in &plugin.settings {
        let value = match &setting.value {
            Some(PluginValue::Switch(on)) => if *on { "on" } else { "off" }.to_owned(),
            Some(PluginValue::Number(number)) => number.to_string(),
            Some(PluginValue::Text(text)) => text.clone(),
            None if setting.is_set => "set".to_owned(),
            None => "not set".to_owned(),
        };
        let about = setting.description.as_ref().map(|about| format!("  ·  {about}"));
        let detail = format!("{value}  ·  {}{}", setting.title, about.unwrap_or_default());
        ui::entry(setting.is_set, &setting.id, &detail);
    }
}

async fn set(
    floon: &mut Running,
    plugin: &Plugin,
    setting: &str,
    value: Option<String>,
    unset: bool,
) -> miette::Result<()> {
    let known = plugin.settings.iter().find(|known| known.id == setting).ok_or_else(|| {
        let list = format!("`{} plugin set {}` lists them.", meta::APP_NAME, plugin.id);
        miette!(help = list, "{} has no setting {setting}", plugin.about.name)
    })?;
    let value = match value {
        _ if unset => None,
        Some(value) => Some(value),
        None => Some(ui::read_line(&known.title, known.kind == PluginSettingKind::Secret)?),
    };
    let value = value.map(|text| read_value(known, text)).transpose()?;
    let set = PluginRequest::Set { plugin: plugin.id.clone(), setting: known.id.clone(), value };
    floon.ask(request(set)).await?;
    ui::step(if unset { "Unset" } else { "Set" }, &known.title);
    Ok(())
}

/// `text` as a value of `setting`; floon checks whether it fits.
fn read_value(setting: &PluginSetting, text: String) -> miette::Result<PluginValue> {
    match setting.kind {
        PluginSettingKind::Switch => match text.to_lowercase().as_str() {
            "on" | "true" | "yes" => Ok(PluginValue::Switch(true)),
            "off" | "false" | "no" => Ok(PluginValue::Switch(false)),
            _ => Err(miette!("{} is on or off", setting.title)),
        },
        PluginSettingKind::Number => {
            let number = text.trim().parse().map(PluginValue::Number);
            number.map_err(|_| miette!("{} is a whole number", setting.title))
        }
        PluginSettingKind::Text | PluginSettingKind::Secret | PluginSettingKind::Choice => {
            Ok(PluginValue::Text(text))
        }
    }
}

fn list(floon: &Running, json: bool) -> miette::Result<()> {
    let plugins = &floon.plugins.plugins;
    if json {
        return ui::json(plugins);
    }
    if plugins.is_empty() {
        ui::skip("None", &format!("make one with `{} plugin new <folder>`", meta::APP_NAME));
    }
    for plugin in plugins {
        let state = plugin.state.for_people();
        let full = if plugin.full_access { "  ·  full access" } else { "" };
        let from = plugin.source.for_people(ui::short_path);
        let newer = plugin.update.as_ref().map(|newer| format!("  ·  {newer} is out"));
        let newer = newer.unwrap_or_default();
        let detail = format!("{}  ·  {state}{full}{newer}  ·  {from}", plugin.id);
        let on = matches!(plugin.state, PluginState::Running | PluginState::Waiting);
        ui::entry(on, &plugin.about.name, &detail);
    }
    Ok(())
}

/// Prints the guide or the reference, or what each of `names` is made of.
fn docs(names: &[String], reference: bool) -> miette::Result<()> {
    if names.is_empty() {
        let page = if reference { REFERENCE } else { GUIDE };
        return print(with_whole_links(page).as_bytes());
    }
    let found: Result<Vec<_>, _> = names.iter().map(|name| lookup(name).ok_or(name)).collect();
    let found = found.map_err(|name| {
        let like = similar(name);
        let like = if like.is_empty() {
            format!("`{} plugin docs --reference` has them all.", meta::APP_NAME)
        } else {
            format!("There is {}.", like.join(", "))
        };
        miette!(help = like, "No method, event or type is named {name}")
    })?;
    print((found.join("\n\n") + "\n").as_bytes())
}

fn check(folders: &Folders, list: &str, named: &Path) -> miette::Result<()> {
    let fetching = || ui::skip("Fetching", "TypeScript, for this first check");
    let is_entry = named.extension().is_some_and(|kind| kind == "json") && named.is_file();
    let checked = if is_entry {
        plugins::check_entry(folders, list, named, fetching).map(|entry| (entry.about, Vec::new()))
    } else {
        let folder = checked_folder(named)?;
        plugins::check(folders, &folder, fetching).map(|manifest| {
            let missing = plugins::missing(&folder, &manifest.about);
            if manifest.has_views_alone() {
                ui::note(&format!(
                    "It has no commands. One or two let agents use it with ease: see \"For agents\" \
                     in `{} plugin docs`.",
                    meta::APP_NAME
                ));
            }
            (manifest.about, missing)
        })
    };
    match checked {
        Ok((about, missing)) => {
            ui::step("Right", &format!("{} {}", about.name, about.version));
            // It works without, and most are for their author alone.
            if !missing.is_empty() {
                ui::note("To be listed for others, it still needs:");
                for what in missing {
                    ui::note(&format!("- {what}"));
                }
            }
            Ok(())
        }
        Err(CheckError::Wrong(wrong)) => {
            println!("{wrong}");
            Err(miette!("The plugin is not right yet"))
        }
        Err(err) => Err(miette!("{err}")),
    }
}

/// The folder to check. In a plugin's folder its id is as good, as the
/// other commands take that.
fn checked_folder(named: &Path) -> miette::Result<PathBuf> {
    let here = Path::new(".");
    if named.is_dir() {
        return Ok(named.to_owned());
    }
    if Manifest::read(here).is_ok_and(|manifest| Path::new(&manifest.id.0) == named) {
        return Ok(here.to_owned());
    }
    Err(miette!(help = "Name the plugin's folder.", "{} is not a folder", named.display()))
}

fn log(folders: &Folders, plugin: &str, follow: bool) -> miette::Result<()> {
    let path = folders.log(&PluginId(plugin.to_owned()));
    let open = || std::fs::File::open(&path);
    let mut file = open().map_err(|_| {
        let list = format!("`{} plugin list` lists your plugins.", meta::APP_NAME);
        miette!(help = list, "There is no log of a plugin {plugin}")
    })?;
    let mut text = Vec::new();
    loop {
        text.clear();
        file.read_to_end(&mut text).into_diagnostic()?;
        print(&text)?;
        if !follow {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(200));
        // Another file by now: it starts anew once it is large.
        let at = file.stream_position().into_diagnostic()?;
        if let Ok(mut now) = open()
            && now.seek(SeekFrom::End(0)).into_diagnostic()? < at
        {
            now.rewind().into_diagnostic()?;
            file = now;
        }
    }
}

/// A page of `docs/develop` with links that lead somewhere from anywhere.
fn with_whole_links(page: &str) -> String {
    let docs = format!("{}/blob/v{}/docs", meta::REPOSITORY, meta::VERSION);
    page.replace("](../../", &format!("]({docs}/../"))
        .replace("](../", &format!("]({docs}/"))
        .replace("](protocol", &format!("]({docs}/develop/protocol"))
}

/// Prints `text`; a reader that has seen enough, such as `head`, is no
/// error.
fn print(text: &[u8]) -> miette::Result<()> {
    let mut out = std::io::stdout().lock();
    match out.write_all(text).and_then(|()| out.flush()) {
        Err(err) if err.kind() != std::io::ErrorKind::BrokenPipe => Err(err).into_diagnostic(),
        _ => Ok(()),
    }
}
