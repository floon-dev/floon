//! The models of the agents in panes: which they offer and which their
//! session uses (`agent.models`), and switching them (`agent.set_model`),
//! as the user would in the agent. What each agent offers is kept a while:
//! some take seconds to tell.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use model::PaneId;
use protocol::{AgentKind, AgentModels, AgentState, Answer, ErrorCode, Failure, ModelInUse};
use term::{KeyCode, KeyInput, Modifiers};

use crate::{
    Due, Engine,
    agent_input::no_agent,
    agents::{
        self,
        models::{Catalog, InUse, Switch},
    },
};

/// How long what an agent offers is kept: it changes with its updates.
const KEPT_FOR: Duration = Duration::from_secs(10 * 60);

/// How long after a command is pasted it is sent off, as with a prompt.
const SUBMIT_AFTER: Duration = Duration::from_millis(80);

/// How long an agent may take to ask whether it should switch.
const ASKS_WITHIN: Duration = Duration::from_secs(3);

/// How often its screen is looked at meanwhile.
const LOOKS_EVERY: Duration = Duration::from_millis(100);

/// How long an agent takes a command before the next is typed.
const TAKES_COMMAND: Duration = Duration::from_millis(600);

/// What floon knows of agents' models, shared with the workers that read
/// them.
#[derive(Default)]
pub(crate) struct Models(Arc<Mutex<Book>>);

#[derive(Default)]
struct Book {
    catalogs: HashMap<(AgentKind, PathBuf), (Instant, Arc<Catalog>)>,
    /// What floon switched each pane to, until its record says it too or
    /// says something newer: some agents record a switch only with their
    /// next answer, and a session that has none yet records nothing.
    chosen: HashMap<PaneId, Chosen>,
}

struct Chosen {
    session: Option<String>,
    model: ModelInUse,
    /// In milliseconds since 1970.
    at: u64,
}

impl Chosen {
    /// Whether the record of `session` says what the agent goes on with
    /// instead: it said this choice too, so that a switch made at the
    /// computer since shows, also where it has no time; or it said
    /// something after it; or the pane has another session.
    fn outdated(&self, session: Option<&str>, recorded: &InUse) -> bool {
        let said = recorded.now.as_ref() == Some(&self.model);
        let newer = recorded.at.is_some_and(|at| at >= self.at);
        self.session.as_deref() != session || said || newer
    }
}

/// Where the agent of a pane is, and what it does.
struct Place {
    agent: AgentKind,
    state: AgentState,
    session: Option<String>,
    cwd: PathBuf,
}

impl Engine {
    /// Answers with the models of the agent in `pane`.
    pub(crate) fn models(&self, due: Due, pane: PaneId) {
        let place = match self.place(pane) {
            Ok(place) => place,
            Err(failure) => return due.settle(Err(failure)),
        };
        let book = Arc::clone(&self.models.0);
        tokio::task::spawn_blocking(move || {
            let read = models_of(&book, pane, &place).map(|(catalog, current, _)| AgentModels {
                models: catalog.choices.clone(),
                current,
            });
            due.settle(read.map(Answer::Models));
        });
    }

    /// Has the agent in `pane` go on with `model` and `effort`.
    pub(crate) fn set_model(
        &self,
        due: Due,
        pane: PaneId,
        model: String,
        effort: Option<String>,
        confirmed: bool,
    ) {
        let place = match self.place(pane) {
            Ok(place) => place,
            Err(failure) => return due.settle(Err(failure)),
        };
        if place.state == AgentState::NeedsInput {
            return due.fail(ErrorCode::NotAllowed, "The agent asks something: answer it first");
        }
        let Some(terminal) = self.terminals.get(pane) else { return due.settle(Err(no_agent())) };
        let book = Arc::clone(&self.models.0);
        tokio::task::spawn_blocking(move || {
            let done = switch(&book, pane, &place, &model, effort.as_deref(), confirmed, |typed| {
                type_into(&terminal, typed)
            });
            due.settle(done.map(|()| Answer::Done));
        });
    }

    fn place(&self, pane: PaneId) -> Result<Place, Failure> {
        let activity = self.activity.pane(pane).and_then(|activity| activity.agent.as_ref());
        let activity = activity.ok_or_else(no_agent)?;
        let cwd = self.workspace.panes().find(|each| each.id == pane).map(|each| each.cwd.clone());
        let cwd = cwd.ok_or_else(no_agent)?;
        Ok(Place {
            agent: activity.kind,
            state: activity.state,
            session: activity.session.clone(),
            cwd,
        })
    }
}

/// What the agent at `place` offers, what its session uses, and what its
/// record says of it.
fn models_of(
    book: &Mutex<Book>,
    pane: PaneId,
    place: &Place,
) -> Result<(Arc<Catalog>, Option<ModelInUse>, InUse), Failure> {
    let catalog = catalog(book, place.agent, &place.cwd)?;
    let recorded = match &place.session {
        Some(id) => agents::model_in_use(place.agent, id, &catalog),
        None => InUse::default(),
    };
    let mut current = recorded.now.clone().or_else(|| catalog.default.clone());
    let mut book = book.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(chosen) = book.chosen.get(&pane) {
        if chosen.outdated(place.session.as_deref(), &recorded) {
            book.chosen.remove(&pane);
        } else {
            current = Some(chosen.model.clone());
        }
    }
    Ok((catalog, current, recorded))
}

/// What `agent` offers in `cwd`, as kept or asked anew.
fn catalog(book: &Mutex<Book>, agent: AgentKind, cwd: &Path) -> Result<Arc<Catalog>, Failure> {
    let key = (agent, cwd.to_owned());
    {
        let book = book.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((at, catalog)) = book.catalogs.get(&key)
            && at.elapsed() < KEPT_FOR
        {
            return Ok(Arc::clone(catalog));
        }
    }
    let name = agent.name();
    let catalog = agents::of(agent)
        .models(cwd)
        .map_err(|err| {
            Failure::new(ErrorCode::CannotStart, format!("{name} did not list its models: {err}"))
        })?
        .filter(|catalog| !catalog.choices.is_empty())
        .ok_or_else(|| Failure::new(ErrorCode::CannotStart, format!("{name} lists no models")))?;
    let mut catalog = catalog;
    agents::models::arrange(&mut catalog.choices);
    let catalog = Arc::new(catalog);
    let mut book = book.lock().unwrap_or_else(PoisonError::into_inner);
    book.catalogs.insert(key, (Instant::now(), Arc::clone(&catalog)));
    Ok(catalog)
}

/// Switches the agent at `place` to `model` and `effort`, typing with
/// `type_in` where it is switched by its commands.
fn switch(
    book: &Mutex<Book>,
    pane: PaneId,
    place: &Place,
    model: &str,
    effort: Option<&str>,
    confirmed: bool,
    type_in: impl Fn(&agents::models::Typed) -> Result<(), Failure>,
) -> Result<(), Failure> {
    let handler = agents::of(place.agent);
    let name = place.agent.name();
    let (catalog, current, recorded) = models_of(book, pane, place)?;
    let Some(choice) = catalog.choice(model) else {
        return Err(Failure::new(ErrorCode::NotFound, format!("{name} offers no model {model}")));
    };
    let effort = match effort {
        Some(effort) if !choice.efforts.is_empty() => {
            Some(catalog.effort_of(model, Some(effort)).ok_or_else(|| {
                Failure::new(
                    ErrorCode::NotFound,
                    format!("{} takes no effort {effort}", choice.name),
                )
            })?)
        }
        // Without one, it goes on with the model's own, which is shown.
        _ => catalog.own_effort(model),
    };
    let to = ModelInUse { model: model.to_owned(), effort };
    if current.as_ref() == Some(&to) {
        return Ok(());
    }
    if !confirmed && rereads(&recorded, current.as_ref(), &to, handler.effort_rereads()) {
        // Where each effort is a model of its own, it is named too.
        let effort = to.effort.as_deref().filter(|_| handler.effort_rereads());
        let effort = effort.and_then(|id| choice.efforts.iter().find(|effort| effort.id == id));
        let model = match effort {
            Some(effort) => format!("{} ({})", choice.name, effort.name),
            None => choice.name.clone(),
        };
        let message = format!(
            "{name} reads the whole conversation again with {model}: its next answer takes longer and uses more tokens."
        );
        return Err(Failure::new(ErrorCode::NeedsConfirmation, message));
    }
    let switch =
        handler.switch_model(place.session.as_deref(), &to, current.as_ref()).ok_or_else(|| {
            // OpenCode switches a session, which it starts with the first prompt.
            Failure::new(
                ErrorCode::CannotStart,
                format!(
                    "{name} switches its model once its session has started: send a prompt first."
                ),
            )
        })?;
    // Dated before, as the agent may record it while it is typed.
    let at = now();
    match switch {
        Switch::Type(typed) => {
            for (at, typed) in typed.iter().enumerate() {
                if at > 0 {
                    std::thread::sleep(TAKES_COMMAND);
                }
                type_in(typed)?;
            }
        }
        Switch::Run(args) => run(place.agent, &args)?,
    }
    let mut book = book.lock().unwrap_or_else(PoisonError::into_inner);
    book.chosen.insert(pane, Chosen { session: place.session.clone(), model: to, at });
    // Some keep the choice for their new sessions: what they offer is read
    // again, with it.
    book.catalogs.retain(|(agent, _), _| *agent != place.agent);
    Ok(())
}

/// Whether going on with `to` instead of `current` has the agent read the
/// conversation again, which the user has not agreed to yet: it is cached
/// for the model of its last answer, and for that effort too where each is
/// a model of its own.
fn rereads(
    recorded: &InUse,
    current: Option<&ModelInUse>,
    to: &ModelInUse,
    effort_rereads: bool,
) -> bool {
    let same =
        |one: &ModelInUse| one.model == to.model && (!effort_rereads || one.effort == to.effort);
    recorded.replied.as_ref().is_some_and(|replied| !same(replied)) && !current.is_some_and(same)
}

/// Types `typed` into `terminal` and sends it off, and says yes where the
/// agent then asks whether to switch.
fn type_into(
    terminal: &term::TerminalHandle,
    typed: &agents::models::Typed,
) -> Result<(), Failure> {
    let failed = |err: term::Error| {
        Failure::new(ErrorCode::NoAgent, format!("Could not type into the agent: {err}"))
    };
    let enter = KeyInput::new(KeyCode::Enter, Modifiers::empty());
    terminal.paste(typed.line.clone()).map_err(failed)?;
    std::thread::sleep(SUBMIT_AFTER);
    terminal.send_key(enter).map_err(failed)?;
    let Some(asks) = typed.confirm else { return Ok(()) };
    let started = Instant::now();
    while started.elapsed() < ASKS_WITHIN {
        std::thread::sleep(LOOKS_EVERY);
        let screen = terminal.screen();
        let size = screen.size();
        let text =
            screen.text_between((0, 0), (size.cols.saturating_sub(1), size.rows.saturating_sub(1)));
        if text.contains(asks) {
            return terminal.send_key(enter).map_err(failed);
        }
    }
    Ok(())
}

/// Runs the agent's program with `args`.
fn run(agent: AgentKind, args: &[String]) -> Result<(), Failure> {
    let name = agent.name();
    let program = agents::of(agent).program();
    let cannot =
        |why: String| Failure::new(ErrorCode::CannotStart, format!("{name} did not switch: {why}"));
    let path = agents::program_path(program)
        .ok_or_else(|| cannot(format!("{program} is not installed")))?;
    let mut command = std::process::Command::new(path);
    command.args(args).env("PATH", agents::search_path()).env("NO_COLOR", "1");
    let finished =
        crate::child::run(command, RUNS_WITHIN).map_err(|err| cannot(err.to_string()))?;
    if finished.status.success() {
        return Ok(());
    }
    Err(cannot(String::from_utf8_lossy(&finished.stderr).trim().to_owned()))
}

/// How long the agent's program may take to switch.
const RUNS_WITHIN: Duration = Duration::from_secs(15);

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn used(model: &str, effort: Option<&str>) -> ModelInUse {
        ModelInUse { model: model.into(), effort: effort.map(str::to_owned) }
    }

    #[test]
    fn a_choice_holds_until_the_record_says_it_or_something_newer() {
        let chosen = Chosen { session: Some("s".into()), model: used("haiku", None), at: 1_000 };
        let before = InUse { now: Some(used("opus", None)), at: Some(900), ..InUse::default() };
        assert!(!chosen.outdated(Some("s"), &before));
        assert!(!chosen.outdated(Some("s"), &InUse { at: None, ..before.clone() }));
        assert!(chosen.outdated(Some("s"), &InUse { at: Some(1_100), ..before.clone() }));
        assert!(chosen.outdated(Some("t"), &before));
        // Said without a time, as Codex records it: what comes next rules.
        let said = InUse { now: Some(used("haiku", None)), ..InUse::default() };
        assert!(chosen.outdated(Some("s"), &said));
    }

    #[test]
    fn another_model_reads_the_conversation_again() {
        let recorded = InUse { replied: Some(used("opus", Some("high"))), ..InUse::default() };
        let opus = used("opus", Some("high"));
        assert!(rereads(&recorded, Some(&opus), &used("haiku", Some("high")), false));
        assert!(!rereads(&recorded, Some(&opus), &used("opus", Some("low")), false));
        assert!(rereads(&recorded, Some(&opus), &used("opus", Some("low")), true));
        assert!(!rereads(&InUse::default(), None, &used("haiku", None), true));
        // Agreed to already: only its effort changes.
        let haiku = used("haiku", Some("low"));
        assert!(!rereads(&recorded, Some(&haiku), &used("haiku", Some("medium")), false));
        assert!(rereads(&recorded, Some(&haiku), &used("haiku", Some("medium")), true));
    }
}
