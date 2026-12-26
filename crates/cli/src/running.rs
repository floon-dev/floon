//! Reaching the floon that runs on this computer.

use std::{io::ErrorKind, path::Path, sync::Arc, time::Duration};

use client::{Client, ConnectError, Connected, Who};
use miette::{IntoDiagnostic, miette};
use protocol::{Activity, Answer, Command, ErrorCode, Event, Topic, wire::PROTOCOL_REVISION};

use crate::background;

/// How long to wait for an answer.
const ANSWER: Duration = Duration::from_secs(10);

/// How long a window that just closed may take to let go of its place.
const PLACE: Duration = Duration::from_millis(500);

/// What runs, for a window to open on.
pub enum Found {
    Service(Connected),
    /// A service whose workspace another window shows.
    InUse,
    Nothing,
}

/// Connects a window to the service, if one runs.
pub async fn window(paths: &meta::Paths) -> miette::Result<Found> {
    let end = tokio::time::Instant::now() + PLACE;
    loop {
        match connect(paths, true).await {
            Err(ConnectError::Refused(refused)) if refused.code == ErrorCode::WindowOpen => {
                if tokio::time::Instant::now() > end {
                    return Ok(Found::InUse);
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            found => {
                return match checked(found)? {
                    Some(connected) if connected.floon.revision != PROTOCOL_REVISION => {
                        Err(other_version())
                    }
                    found => Ok(found.map_or(Found::Nothing, Found::Service)),
                };
            }
        }
    }
}

async fn connect(paths: &meta::Paths, window: bool) -> Result<Connected, ConnectError> {
    connect_at(&service::socket(paths), window).await
}

async fn connect_at(path: &Path, window: bool) -> Result<Connected, ConnectError> {
    let who = Who { name: meta::APP_NAME, version: meta::VERSION, window };
    tokio::time::timeout(ANSWER, client::connect(path, who))
        .await
        .unwrap_or_else(|_| Err(std::io::Error::from(ErrorKind::TimedOut).into()))
}

/// The service connected to; none where none runs.
fn checked(found: Result<Connected, ConnectError>) -> miette::Result<Option<Connected>> {
    match found {
        Ok(connected) => Ok(Some(connected)),
        Err(ConnectError::Refused(_)) => Err(other_version()),
        // Left by one that did not end by itself.
        Err(ConnectError::Io(err))
            if matches!(err.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) =>
        {
            Ok(None)
        }
        Err(err) => Err(miette!("Could not reach the {} service: {err}", meta::APP_DISPLAY_NAME)),
    }
}

/// The service that runs says things this floon does not know, or the other
/// way round.
fn other_version() -> miette::Report {
    miette!(
        help = background::how_to_restart(),
        "The {0} service is of another version than this {0}, {1}",
        meta::APP_DISPLAY_NAME,
        meta::VERSION
    )
}

/// How floon runs on the user's first workspace.
pub enum State {
    Service(Running),
    /// In a window, in its process.
    Window,
    Nothing,
}

/// Looks how floon runs. A service may be of another version: what it said
/// before, it still says.
pub async fn look(paths: &meta::Paths) -> miette::Result<State> {
    match checked(connect(paths, false).await)? {
        Some(connected) => Running::on(connected).await.map(State::Service),
        None => Ok(without_service(paths)),
    }
}

/// How floon runs where no service answers.
fn without_service(paths: &meta::Paths) -> State {
    if service::Claim::first(paths).is_ok() { State::Nothing } else { State::Window }
}

/// Why `serve` cannot start: floon runs.
pub fn open_already(paths: &meta::Paths) -> miette::Report {
    let name = meta::APP_DISPLAY_NAME;
    if std::os::unix::net::UnixStream::connect(service::socket(paths)).is_ok() {
        miette!(
            help = format!("Run `{}` to open its window.", meta::APP_NAME),
            "The {name} service runs already"
        )
    } else {
        miette!(
            help = "Quit it first: the service works on the same projects.",
            "{name} is open in a window"
        )
    }
}

/// The floon that runs, asked something from the command line.
pub struct Running {
    /// floon's version.
    pub version: String,
    client: Client,
    /// How things are, as last told.
    pub workspace: Arc<model::Workspace>,
    pub activity: Arc<Activity>,
    pub devices: Arc<protocol::Devices>,
    pub plugins: Arc<protocol::Plugins>,
}

impl Running {
    /// Connects to it, whether it runs as a service or in a window, and
    /// learns how things are.
    pub async fn connect(paths: &meta::Paths) -> miette::Result<Self> {
        for path in [service::socket(paths), service::socket_beside_window(paths)] {
            match checked(connect_at(&path, false).await)? {
                Some(connected) if connected.floon.revision == PROTOCOL_REVISION => {
                    let mut running = Self::on(connected).await?;
                    // What another version may not know, asked of this one.
                    let events =
                        vec![Topic::Workspace, Topic::Activity, Topic::Devices, Topic::Plugins];
                    running.ask(Command::Subscribe { events }).await?;
                    return Ok(running);
                }
                Some(_) => return Err(other_version()),
                None => {}
            }
        }
        let name = meta::APP_DISPLAY_NAME;
        Err(match without_service(paths) {
            State::Window => miette!(
                help = format!("Quit it, and open it again as version {}.", meta::VERSION),
                "{name} is open in a window, but does not answer"
            ),
            _ => miette!(help = background::how_to_start(), "{name} does not run"),
        })
    }

    async fn on(connected: Connected) -> miette::Result<Self> {
        let mut running = Self {
            version: connected.floon.server.version,
            client: connected.interface.client,
            workspace: Arc::default(),
            activity: Arc::default(),
            devices: Arc::default(),
            plugins: Arc::default(),
        };
        // How things are comes before the answer.
        let events = vec![Topic::Workspace, Topic::Activity, Topic::Devices];
        running.ask(Command::Subscribe { events }).await?;
        Ok(running)
    }

    /// How many terminals of `project` run a program.
    pub fn busy(&self, project: &model::Project) -> usize {
        let panes = project.tabs.iter().flat_map(model::Tab::panes);
        panes.filter(|pane| self.activity.pane(pane.id).is_some_and(|pane| pane.busy)).count()
    }

    /// How many terminals run a program, in all projects.
    pub fn all_busy(&self) -> usize {
        self.workspace.projects.iter().map(|project| self.busy(project)).sum()
    }

    /// Has it carry out `command`, and waits until it did, however long
    /// that takes.
    pub async fn ask_patiently(&mut self, command: Command) -> miette::Result<Answer> {
        let asked = self.client.connection.send(command);
        loop {
            match self.next().await? {
                Event::Answer { request, answer } if request == asked => {
                    return match answer {
                        Answer::Failed(failure) => Err(miette!("{}", failure.message)),
                        done => Ok(done),
                    };
                }
                _ => {}
            }
        }
    }

    /// Has it carry out `command`, which it does right away.
    pub async fn ask(&mut self, command: Command) -> miette::Result<Answer> {
        tokio::time::timeout(ANSWER, self.ask_patiently(command))
            .await
            .into_diagnostic()
            .map_err(|_| miette!("{} does not answer", meta::APP_DISPLAY_NAME))?
    }

    /// The next event; what it tells of how things are is taken.
    pub async fn next(&mut self) -> miette::Result<Event> {
        let event = self.client.events.recv().await;
        let event = event.ok_or_else(|| miette!("{} stopped", meta::APP_DISPLAY_NAME))?;
        match &event {
            Event::Model { workspace, .. } => self.workspace = Arc::clone(workspace),
            Event::Activity { activity } => self.activity = Arc::clone(activity),
            Event::Devices { devices } => self.devices = Arc::clone(devices),
            Event::Plugins { plugins } => self.plugins = Arc::clone(plugins),
            _ => {}
        }
        Ok(event)
    }

    /// Waits until its devices are as `holds` says.
    pub async fn until(
        &mut self,
        holds: impl Fn(&protocol::Devices) -> bool,
    ) -> miette::Result<()> {
        while !holds(&self.devices) {
            self.next().await?;
        }
        Ok(())
    }
}

/// The one entry `named` so: by its id or its name, whatever its case.
pub fn the_one<'a, T>(
    entries: &'a [T],
    kind: &str,
    named: &str,
    called: impl Fn(&T) -> Vec<String>,
) -> miette::Result<&'a T> {
    let named_so = |entry: &&T| called(entry).iter().any(|name| name.eq_ignore_ascii_case(named));
    let found: Vec<&T> = entries.iter().filter(named_so).collect();
    let list = format!("`{} {kind} list --json` lists their ids.", meta::APP_NAME);
    match found[..] {
        [entry] => Ok(entry),
        [] => Err(miette!(help = list, "No {kind} is named {named}")),
        _ => Err(miette!(help = list, "Several {kind}s are named {named}: use the id")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_is_found_by_name_or_id_if_only_one_has_it() {
        let entries = [("1", "Pixel"), ("2", "pixel"), ("3", "Laptop")];
        let find = |named| {
            let names = |entry: &(&str, &str)| vec![entry.0.to_owned(), entry.1.to_owned()];
            the_one(&entries, "device", named, names).map(|entry| entry.0)
        };
        assert_eq!(find("laptop").unwrap(), "3");
        assert_eq!(find("2").unwrap(), "2");
        assert!(find("Pixel").unwrap_err().to_string().contains("Several"));
        assert!(find("x").unwrap_err().to_string().contains("No device"));
    }
}
