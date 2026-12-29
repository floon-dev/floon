//! What runs in the terminals: foreground programs, folders, git branches,
//! agents, whose turn it is and which saved session each agent works on.
//!
//! Observing reads `/proc` and `.git` folders, so it runs in the background
//! ([`observe`]); the [`Monitor`] keeps the last observation and combines
//! it with the agents' turns into the published [`Activity`].

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::Instant,
};

use model::{PaneId, ProjectId, Workspace};
use protocol::{Activity, AgentActivity, AgentKind, AgentSessions, AgentState, PaneActivity};
use term::TerminalHandle;

use crate::{
    ScreenSource,
    agents::{self, Asked, Form, Signs, Turns},
    git,
    processes::{Processes, Program},
    terminals::Terminals,
};

/// What to observe: the terminals, the folders of panes and projects,
/// and the sessions of the agents that may ask.
pub(crate) struct Targets {
    pub terminals: Vec<(PaneId, TerminalHandle)>,
    pub panes: Vec<(PaneId, PathBuf)>,
    pub projects: Vec<(ProjectId, PathBuf)>,
    /// Agents that wait for the user, or ask while they work, with their
    /// session: the questions they wait for are read from it.
    pub asking: Vec<(PaneId, AgentKind, String)>,
}

impl Targets {
    pub(crate) fn of(workspace: &Workspace, terminals: &Terminals, activity: &Activity) -> Self {
        let asking = activity
            .panes
            .iter()
            .filter_map(|(pane, activity)| {
                let agent = activity.agent.as_ref()?;
                let asks = agent.state == AgentState::NeedsInput
                    || agents::of(agent.kind).asks_while_working();
                asks.then(|| Some((*pane, agent.kind, agent.session.clone()?))).flatten()
            })
            .collect();
        Self {
            terminals: terminals.handles(),
            panes: workspace.panes().map(|pane| (pane.id, pane.cwd.clone())).collect(),
            projects: workspace.projects.iter().map(|p| (p.id, p.root.clone())).collect(),
            asking,
        }
    }
}

/// One observation of the targets.
#[derive(Debug, Default)]
pub(crate) struct Observation {
    pub programs: HashMap<PaneId, Program>,
    /// Current folder of each pane's shell.
    pub cwds: HashMap<PaneId, PathBuf>,
    pub pane_branches: HashMap<PaneId, String>,
    pub project_branches: HashMap<ProjectId, String>,
    /// Projects whose folder does not exist.
    pub missing: HashSet<ProjectId>,
    /// Where projects' folders lead that are links.
    pub links: HashMap<ProjectId, PathBuf>,
    /// The questions agents wait for, as they keep them.
    pub forms: HashMap<PaneId, Form>,
}

/// Observes the targets; blocking.
pub(crate) fn observe(processes: &mut Processes, targets: &Targets) -> Observation {
    let sample = processes.sample(&targets.terminals);
    // A pane's branch is the one of the folder it just moved to.
    let pane_branches = targets
        .panes
        .iter()
        .filter_map(|(pane, cwd)| {
            let cwd = sample.cwds.get(pane).unwrap_or(cwd);
            git::branch(cwd).map(|branch| (*pane, branch))
        })
        .collect();
    let project_branches = targets
        .projects
        .iter()
        .filter_map(|(project, root)| git::branch(root).map(|branch| (*project, branch)))
        .collect();
    let missing = targets
        .projects
        .iter()
        .filter(|(_, root)| !root.is_dir())
        .map(|(project, _)| *project)
        .collect();
    let links = targets
        .projects
        .iter()
        .filter_map(|(project, root)| {
            let real = std::fs::canonicalize(root).ok()?;
            (real != *root).then_some((*project, real))
        })
        .collect();
    let forms = targets
        .asking
        .iter()
        .filter_map(|(pane, kind, session)| Some((*pane, agents::of(*kind).form(session)?)))
        .collect();
    Observation {
        programs: sample.programs,
        cwds: sample.cwds,
        pane_branches,
        project_branches,
        missing,
        links,
        forms,
    }
}

/// Seconds after an agent let go of its session in which what is written
/// to it is still its own: an agent writes as it exits, after its program
/// is seen gone, as Claude Code writes what it cost.
const RELEASED: u64 = 30;

/// Now, in seconds since the Unix epoch.
pub(crate) fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// The saved session an agent works on.
#[derive(Debug, Clone)]
struct Assigned {
    /// When the agent started; another program in the pane starts over.
    started: u64,
    id: String,
}

/// The last observation, and what follows from it over time.
#[derive(Debug, Default)]
pub(crate) struct Monitor {
    observation: Observation,
    pub turns: Turns,
    /// The session of each agent; kept, so that two agents in one folder
    /// don't swap sessions from one observation to the next.
    assigned: HashMap<PaneId, Assigned>,
    /// When each session an agent worked on was let go of, as its pane
    /// closed or it moved on: another agent takes it only once it is
    /// written to well after, as when continued there.
    released: HashMap<String, u64>,
    /// The question last answered in each pane, by all its ids, and until
    /// when the agent
    /// may still show it.
    answered: HashMap<PaneId, (Vec<String>, Instant)>,
}

impl Monitor {
    /// Takes a new observation; returns the panes' current folders.
    pub(crate) fn update(&mut self, mut observation: Observation) -> HashMap<PaneId, PathBuf> {
        let cwds = std::mem::take(&mut observation.cwds);
        for (pane, program) in &observation.programs {
            if program.agent.is_none() {
                self.turns.unreport(*pane);
            }
        }
        self.observation = observation;
        cwds
    }

    /// What the agent of `kind` in `pane` asks now on `screen`, with the
    /// keys that answer it, as each way to read it has it.
    pub(crate) fn asked(&self, pane: PaneId, kind: AgentKind, screen: &term::Screen) -> Vec<Asked> {
        agents::asked_each_way(kind, self.observation.forms.get(&pane), screen)
    }

    /// Notes that the question of the agent in `pane` with the ids
    /// `question` was answered, which it may show until `until`: the keys of
    /// the answer are typed, and the agent draws what follows.
    pub(crate) fn answering(&mut self, pane: PaneId, question: Vec<String>, until: Instant) {
        self.answered.insert(pane, (question, until));
    }

    /// Whether `question` of the agent in `pane` was answered, though it may
    /// show still: answered again, its keys would answer what follows.
    pub(crate) fn answered(&self, pane: PaneId, question: &str, now: Instant) -> bool {
        self.answered.get(&pane).is_some_and(|(answered, until)| {
            now < *until && answered.iter().any(|id| id == question)
        })
    }

    /// When the agent that works on `session` started, in seconds since the
    /// Unix epoch.
    pub(crate) fn started(&self, session: &str) -> Option<u64> {
        self.assigned.values().find(|assigned| assigned.id == session).map(|at| at.started)
    }

    /// Forgets a pane whose terminal ended.
    pub(crate) fn forget(&mut self, pane: PaneId) {
        self.turns.forget(pane);
        // Its session is let go of: no other agent takes it for its own.
        if let Some(assigned) = self.assigned.remove(&pane) {
            self.released.insert(assigned.id, unix_now());
        }
        self.answered.remove(&pane);
        self.observation.programs.remove(&pane);
    }

    /// The activity of all panes now.
    pub(crate) fn activity(
        &mut self,
        workspace: &Workspace,
        saved: &AgentSessions,
        terminals: &Terminals,
        now: Instant,
    ) -> Activity {
        let mut session_ids = self.session_ids(workspace, saved, unix_now());
        let observation = &self.observation;
        // Panes closed since the observation are left out.
        let panes = observation
            .programs
            .iter()
            .filter(|(pane, _)| workspace.find_pane(**pane).is_some())
            .map(|(pane, program)| {
                let agent = program.agent.map(|kind| {
                    let form = self.observation.forms.get(pane);
                    let mut state = self.agent_state(*pane, kind, terminals, now);
                    let asks_while_working =
                        form.is_some() && agents::of(kind).asks_while_working();
                    let asked = (state == AgentState::NeedsInput || asks_while_working)
                        .then(|| terminals.screen(*pane))
                        .flatten()
                        .and_then(|screen| agents::asked(kind, form, &screen));
                    // An agent that asks while it works needs the user all the
                    // same, while its question shows.
                    if asks_while_working && asked.as_ref().is_some_and(Asked::of_form) {
                        state = AgentState::NeedsInput;
                    }
                    AgentActivity {
                        kind,
                        state,
                        session: session_ids.remove(pane),
                        question: asked
                            .filter(|_| state == AgentState::NeedsInput)
                            .map(|asked| asked.question),
                    }
                });
                let activity = PaneActivity {
                    program: program.name.clone(),
                    busy: program.busy,
                    agent,
                    branch: observation.pane_branches.get(pane).cloned(),
                };
                (*pane, activity)
            })
            .collect();
        // Projects removed since are left out too.
        let missing = observation
            .missing
            .iter()
            .filter(|project| workspace.projects.iter().any(|p| p.id == **project))
            .copied()
            .collect();
        let links = observation
            .links
            .iter()
            .filter(|(project, _)| workspace.project(**project).is_some())
            .map(|(project, real)| (*project, real.clone()))
            .collect();
        Activity { panes, branches: observation.project_branches.clone(), missing, links }
    }

    /// What the agent tells of its state, through its handler; else what
    /// its screen shows.
    fn agent_state(
        &self,
        pane: PaneId,
        kind: AgentKind,
        terminals: &Terminals,
        now: Instant,
    ) -> AgentState {
        let screen = terminals.screen(pane);
        let signs = Signs { reported: self.turns.reported(pane) };
        if let Some(state) = agents::of(kind).state(signs) {
            state
        } else if self.turns.working(pane, now) {
            AgentState::Working
        } else if screen.is_some_and(|screen| agents::asks_user(&screen)) {
            AgentState::NeedsInput
        } else {
            AgentState::Idle
        }
    }

    /// The session each agent works on: the one it says itself, once that is
    /// saved. For agents that don't say, it starts with the one the command
    /// line names, else the latest in its folder that changed since it
    /// started and that no other agent works on. It moves on when a newer
    /// session nobody works on shows up in its folder, and the user typed
    /// into it since its own was last written to: agents start one when the
    /// user clears or switches the conversation. When several agents could
    /// take it, the one whose session went quiet longest does. `now` is in
    /// seconds since the Unix epoch.
    fn session_ids(
        &mut self,
        workspace: &Workspace,
        saved: &AgentSessions,
        now: u64,
    ) -> HashMap<PaneId, String> {
        let programs = &self.observation.programs;
        let released = &mut self.released;
        self.assigned.retain(|pane, assigned| {
            let kept = programs
                .get(pane)
                .is_some_and(|p| p.agent.is_some() && p.started == assigned.started);
            if !kept {
                released.insert(assigned.id.clone(), now);
            }
            kept
        });
        for (pane, program) in programs.iter().filter(|(_, program)| program.agent.is_some()) {
            if let Some(id) = &program.session
                && !self.assigned.contains_key(pane)
            {
                self.assigned.insert(*pane, Assigned { started: program.started, id: id.clone() });
            }
        }
        for (pane, program) in programs {
            let Some((agent, id)) = program.agent.zip(program.running.as_ref()) else { continue };
            let Some((project, _, _)) = workspace.find_pane(*pane) else { continue };
            // A new one is saved with its first prompt; until then there is
            // nothing to continue.
            if saved.find(project.id, agent, id).is_none() {
                continue;
            }
            released.remove(id);
            let assigned = Assigned { started: program.started, id: id.clone() };
            if let Some(before) = self.assigned.insert(*pane, assigned)
                && before.id != *id
            {
                released.insert(before.id, now);
            }
        }
        let mut claimed: HashSet<String> =
            self.assigned.values().map(|assigned| assigned.id.clone()).collect();

        // Agents without a session first, the oldest first; then those
        // with one, the quietest first. The same order every time.
        let mut agents: Vec<(PaneId, &Program, Option<u64>)> = programs
            .iter()
            .filter(|(_, program)| program.agent.is_some() && program.running.is_none())
            .filter_map(|(pane, program)| {
                let (project, _, _) = workspace.find_pane(*pane)?;
                let agent = program.agent?;
                let updated = self.assigned.get(pane).map(|assigned| {
                    saved.find(project.id, agent, &assigned.id).map_or(0, |s| s.updated)
                });
                // What it was not asked for is another's: of an agent outside
                // of floon, or in the background.
                let asked = updated.is_none_or(|at| self.turns.typed_since(*pane, at));
                asked.then_some((*pane, program, updated))
            })
            .collect();
        agents.sort_by_key(|(pane, program, updated)| {
            (updated.is_some(), *updated, program.started, *pane)
        });
        for (pane, program, updated) in agents {
            let Some((project, _, info)) = workspace.find_pane(pane) else { continue };
            let newer = saved
                .of(project.id)
                .iter()
                .filter(|session| Some(session.agent) == program.agent && session.cwd == info.cwd)
                .filter(|session| session.updated + 2 >= program.started)
                .filter(|session| updated.is_none_or(|current| session.updated > current))
                .filter(|session| {
                    self.released.get(&session.id).is_none_or(|at| session.updated > at + RELEASED)
                })
                .find(|session| !claimed.contains(&session.id));
            if let Some(session) = newer {
                claimed.insert(session.id.clone());
                self.released.remove(&session.id);
                let assigned = Assigned { started: program.started, id: session.id.clone() };
                if let Some(before) = self.assigned.insert(pane, assigned) {
                    self.released.insert(before.id, now);
                }
            }
        }
        self.assigned.iter().map(|(pane, assigned)| (*pane, assigned.id.clone())).collect()
    }
}

#[cfg(test)]
mod tests {
    use protocol::AgentSession;

    use super::*;

    #[test]
    fn a_question_answered_is_answered_no_more_while_it_may_show() {
        let mut monitor = Monitor::default();
        let pane = PaneId::new();
        let now = Instant::now();
        let ids = vec!["q1".to_owned(), "q1 off the screen".to_owned()];
        monitor.answering(pane, ids, now + std::time::Duration::from_secs(2));
        assert!(monitor.answered(pane, "q1", now));
        assert!(monitor.answered(pane, "q1 off the screen", now));
        assert!(!monitor.answered(pane, "q2", now));
        assert!(!monitor.answered(pane, "q1", now + std::time::Duration::from_secs(3)));
        monitor.forget(pane);
        assert!(!monitor.answered(pane, "q1", now));
    }

    fn session(id: &str, cwd: &str, updated: u64) -> AgentSession {
        AgentSession {
            agent: AgentKind::ClaudeCode,
            id: id.into(),
            title: id.into(),
            cwd: cwd.into(),
            branch: None,
            updated,
            size: 0,
        }
    }

    fn claude(started: u64) -> Program {
        Program {
            name: "claude".into(),
            busy: true,
            agent: Some(AgentKind::ClaudeCode),
            session: None,
            running: None,
            started,
        }
    }

    #[test]
    fn agents_that_tell_their_session_are_not_given_another() {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(None, "/src".into());
        let first = workspace.panes().next().unwrap().id;
        let tab = workspace.add_tab(project, None).unwrap();
        let second = workspace.find_tab(tab).unwrap().1.first_pane().unwrap();
        let tells = |id: &str| Program { running: Some(id.into()), ..claude(100) };
        let mut saved = AgentSessions::default();
        saved.projects.insert(project, vec![session("a", "/src", 200), session("b", "/src", 110)]);
        let mut monitor = Monitor::default();
        monitor.observation.programs = HashMap::from([(first, tells("a")), (second, tells("b"))]);
        let ids = monitor.session_ids(&workspace, &saved, 1000);
        assert_eq!((ids[&first].as_str(), ids[&second].as_str()), ("a", "b"));

        // The first goes on in the background as "c": the second, quiet for
        // longer, keeps its own, also before the first tells of it.
        saved.projects.get_mut(&project).unwrap().insert(0, session("c", "/src", 300));
        monitor.turns.typed(second, 290);
        let ids = monitor.session_ids(&workspace, &saved, 1000);
        assert_eq!((ids[&first].as_str(), ids[&second].as_str()), ("a", "b"));
        monitor.observation.programs.insert(first, tells("c"));
        let ids = monitor.session_ids(&workspace, &saved, 1000);
        assert_eq!((ids[&first].as_str(), ids[&second].as_str()), ("c", "b"));

        // Cleared, it has nothing saved to continue yet.
        monitor.observation.programs.insert(second, tells("d"));
        assert_eq!(monitor.session_ids(&workspace, &saved, 1000)[&second], "b");
    }

    #[test]
    fn a_session_from_elsewhere_is_not_taken_by_an_agent_left_alone() {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(None, "/src".into());
        let pane = workspace.panes().next().unwrap().id;
        let mut saved = AgentSessions::default();
        saved.projects.insert(project, vec![session("a", "/src", 200)]);
        let mut monitor = Monitor::default();
        monitor.observation.programs = HashMap::from([(pane, claude(100))]);
        monitor.turns.typed(pane, 190);
        assert_eq!(monitor.session_ids(&workspace, &saved, 1000)[&pane], "a");
        saved.projects.get_mut(&project).unwrap().insert(0, session("x", "/src", 300));
        assert_eq!(monitor.session_ids(&workspace, &saved, 1000)[&pane], "a");
    }

    #[test]
    fn agents_keep_their_sessions() {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(None, "/src".into());
        let first = workspace.panes().next().unwrap().id;
        let tab = workspace.add_tab(project, None).unwrap();
        let second = workspace.find_tab(tab).unwrap().1.first_pane().unwrap();

        let mut saved = AgentSessions::default();
        saved.projects.insert(project, vec![session("b", "/src", 200), session("a", "/src", 150)]);
        let mut monitor = Monitor::default();
        monitor.observation.programs = HashMap::from([(first, claude(100)), (second, claude(120))]);

        let ids = monitor.session_ids(&workspace, &saved, 1000);
        // The older agent chose first: the latest session.
        assert_eq!(ids[&first], "b");
        assert_eq!(ids[&second], "a");

        // Session "a" is written to and becomes the latest: nobody swaps.
        saved.projects.insert(project, vec![session("a", "/src", 300), session("b", "/src", 250)]);
        let ids = monitor.session_ids(&workspace, &saved, 1000);
        assert_eq!((ids[&first].as_str(), ids[&second].as_str()), ("b", "a"));

        // The first agent's conversation is cleared: it starts session
        // "c", which only it takes, though the second is busier.
        monitor.turns.typed(first, 310);
        saved.projects.insert(
            project,
            vec![session("a", "/src", 330), session("c", "/src", 320), session("b", "/src", 250)],
        );
        let ids = monitor.session_ids(&workspace, &saved, 1000);
        assert_eq!((ids[&first].as_str(), ids[&second].as_str()), ("c", "a"));

        // A new program in the pane chooses again.
        monitor.observation.programs.insert(first, claude(400));
        let ids = monitor.session_ids(&workspace, &saved, 1000);
        assert!(!ids.contains_key(&first), "no session changed since it started");
    }

    #[test]
    fn a_session_let_go_of_is_not_taken_by_another_agent() {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(None, "/src".into());
        let first = workspace.panes().next().unwrap().id;
        let tab = workspace.add_tab(project, None).unwrap();
        let second = workspace.find_tab(tab).unwrap().1.first_pane().unwrap();
        let tab = workspace.add_tab(project, None).unwrap();
        let third = workspace.find_tab(tab).unwrap().1.first_pane().unwrap();
        // Times before now: the pane is closed now.
        let t = unix_now() - 1000;
        let sessions = |c: Option<u64>| {
            let mut sessions = vec![session("b", "/src", t + 200), session("a", "/src", t + 150)];
            sessions.extend(c.map(|c| session("c", "/src", c)));
            sessions
        };

        let mut saved = AgentSessions::default();
        saved.projects.insert(project, sessions(None));
        let mut monitor = Monitor::default();
        monitor.observation.programs =
            HashMap::from([(first, claude(t + 100)), (second, claude(t + 120))]);
        let ids = monitor.session_ids(&workspace, &saved, t + 210);
        assert_eq!((ids[&first].as_str(), ids[&second].as_str()), ("b", "a"));

        // A third agent starts session "c".
        monitor.observation.programs.insert(third, claude(t + 300));
        saved.projects.insert(project, sessions(Some(t + 310)));
        assert_eq!(monitor.session_ids(&workspace, &saved, t + 310)[&third], "c");

        // Its tab is closed: the others keep theirs, though "c" is newer,
        // and written to as the agent exits.
        monitor.forget(third);
        let now = t + 1000;
        let ids = monitor.session_ids(&workspace, &saved, now);
        assert_eq!((ids[&first].as_str(), ids[&second].as_str()), ("b", "a"));
        saved.projects.insert(project, sessions(Some(now + 5)));
        let ids = monitor.session_ids(&workspace, &saved, now + 10);
        assert_eq!((ids[&first].as_str(), ids[&second].as_str()), ("b", "a"));

        // Continued in the second agent, written to well after: it is its.
        monitor.turns.typed(second, now + 90);
        saved.projects.insert(project, sessions(Some(now + 100)));
        let ids = monitor.session_ids(&workspace, &saved, now + 100);
        assert_eq!((ids[&first].as_str(), ids[&second].as_str()), ("b", "c"));
    }

    #[test]
    fn a_named_session_is_left_for_a_newer_one() {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(None, "/src".into());
        let pane = workspace.panes().next().unwrap().id;
        let mut saved = AgentSessions::default();
        saved.projects.insert(project, vec![session("old", "/src", 50)]);
        let mut monitor = Monitor::default();
        let named = Program { session: Some("old".into()), ..claude(100) };
        monitor.observation.programs = HashMap::from([(pane, named)]);
        assert_eq!(monitor.session_ids(&workspace, &saved, 1000)[&pane], "old");

        // Resumed, then switched to another conversation.
        monitor.turns.typed(pane, 180);
        saved
            .projects
            .insert(project, vec![session("new", "/src", 200), session("old", "/src", 150)]);
        assert_eq!(monitor.session_ids(&workspace, &saved, 1000)[&pane], "new");
    }
}
