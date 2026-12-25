//! `floon project`: the projects of the running floon.

use std::path::{Path, PathBuf};

use clap::Subcommand;
use miette::miette;
use model::Project;
use protocol::Command;

use crate::{
    running::{Running, the_one},
    ui, window,
};

#[derive(Debug, Subcommand)]
pub enum Action {
    /// Add a folder as a project.
    Add {
        /// The project's folder.
        #[arg(default_value = ".")]
        folder: PathBuf,
        /// What to call it; else as the folder.
        #[arg(long)]
        name: Option<String>,
    },
    /// List the projects.
    List {
        /// As JSON, for scripts.
        #[arg(long)]
        json: bool,
    },
    /// Remove a project and close its terminals; its files stay.
    Remove {
        /// Its name, folder or id.
        project: String,
        /// Also if programs still run in it.
        #[arg(long)]
        force: bool,
    },
}

/// A project as `list --json` gives it.
#[derive(serde::Serialize)]
struct Listed<'a> {
    id: String,
    name: &'a str,
    folder: &'a Path,
    tabs: usize,
    /// Terminals in which a program runs.
    busy: usize,
}

pub fn run(paths: &meta::Paths, action: Action) -> miette::Result<()> {
    window::runtime()?.block_on(async {
        let mut floon = Running::connect(paths).await?;
        match action {
            Action::Add { folder, name } => add(&mut floon, &folder, name).await,
            Action::List { json } => list(&floon, json),
            Action::Remove { project, force } => remove(&mut floon, &project, force).await,
        }
    })
}

async fn add(floon: &mut Running, folder: &Path, name: Option<String>) -> miette::Result<()> {
    // As seen from here: the service runs in a folder of its own.
    let root = std::fs::canonicalize(folder)
        .ok()
        .filter(|root| root.is_dir())
        .ok_or_else(|| miette!("{} is not a folder", folder.display()))?;
    if let Some(project) = floon.workspace.projects.iter().find(|project| project.root == root) {
        ui::skip(&project.name, "is a project already");
        return Ok(());
    }
    floon.ask(Command::CreateProject { name, root: root.clone() }).await?;
    ui::step("Added", &ui::short_path(&root));
    Ok(())
}

fn list(floon: &Running, json: bool) -> miette::Result<()> {
    let projects = &floon.workspace.projects;
    if json {
        let listed: Vec<Listed<'_>> = projects
            .iter()
            .map(|project| Listed {
                id: project.id.to_string(),
                name: &project.name,
                folder: &project.root,
                tabs: project.tabs.len(),
                busy: busy(floon, project),
            })
            .collect();
        return ui::json(&listed);
    }
    if projects.is_empty() {
        ui::skip("None", &format!("add one with `{} project add <folder>`", meta::APP_NAME));
    }
    for project in projects {
        let busy = busy(floon, project);
        let runs = if busy > 0 { format!("  ·  {busy} running") } else { String::new() };
        ui::entry(busy > 0, &project.name, &format!("{}{runs}", ui::short_path(&project.root)));
    }
    Ok(())
}

async fn remove(floon: &mut Running, named: &str, force: bool) -> miette::Result<()> {
    let folder = std::fs::canonicalize(named).ok();
    let project = the_one(&floon.workspace.projects, "project", named, |project| {
        // By its folder, named from here.
        let here = (folder.as_ref() == Some(&project.root)).then(|| named.to_owned());
        [project.id.to_string(), project.name.clone()].into_iter().chain(here).collect()
    })?;
    let running = busy(floon, project);
    if running > 0 && !force {
        let programs = if running == 1 { "A program runs" } else { "Programs run" };
        return Err(miette!(
            help = "Add --force to stop what runs there.",
            "{programs} in {}",
            project.name
        ));
    }
    let (id, name) = (project.id, project.name.clone());
    floon.ask(Command::RemoveProject { project: id }).await?;
    ui::step("Removed", &name);
    Ok(())
}

/// How many of its terminals run a program.
fn busy(floon: &Running, project: &Project) -> usize {
    let panes = project.tabs.iter().flat_map(model::Tab::panes);
    panes.filter(|pane| floon.activity.pane(pane.id).is_some_and(|pane| pane.busy)).count()
}
