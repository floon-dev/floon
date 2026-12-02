//! Which program runs in each terminal, and where the shell is.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};

use model::PaneId;
use protocol::AgentKind;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use term::TerminalHandle;

/// The foreground program of a pane.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Program {
    pub name: String,
    /// Not the shell itself.
    pub busy: bool,
    pub agent: Option<AgentKind>,
    /// The session the agent's command line names, if any.
    pub session: Option<String>,
    /// When the program started, in seconds since the Unix epoch.
    pub started: u64,
}

/// Result of one sampling round.
#[derive(Debug, Default)]
pub(crate) struct Sample {
    pub programs: HashMap<PaneId, Program>,
    /// Current directory of each pane's shell.
    pub cwds: HashMap<PaneId, PathBuf>,
}

#[derive(Debug)]
pub(crate) struct Processes {
    /// `None` where process information is unavailable; activity stays empty.
    system: Option<System>,
    /// The processes of the last sample, to drop those that ended.
    known: HashSet<Pid>,
}

impl Default for Processes {
    fn default() -> Self {
        let system = System::new()
            .inspect_err(|err| tracing::warn!(%err, "process information unavailable"))
            .ok();
        Self { system, known: HashSet::new() }
    }
}

impl Processes {
    pub(crate) fn sample(&mut self, sessions: &[(PaneId, TerminalHandle)]) -> Sample {
        let mut sample = Sample::default();
        let Some(system) = &mut self.system else { return sample };
        let pids: Vec<Pid> = sessions
            .iter()
            .flat_map(|(_, handle)| [handle.child_pid(), handle.foreground_pid()])
            .flatten()
            .map(Pid::from_u32)
            .collect();
        // Only processes refreshed are dropped when they ended: refresh
        // those of the last sample that are gone from this one, e.g. `ls`.
        let current: HashSet<Pid> = pids.iter().copied().collect();
        let gone: Vec<Pid> = self.known.difference(&current).copied().collect();
        if !gone.is_empty() {
            system.refresh_processes_specifics(
                ProcessesToUpdate::Some(&gone),
                true,
                ProcessRefreshKind::nothing(),
            );
        }
        self.known = current;
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&pids),
            true,
            ProcessRefreshKind::nothing()
                .with_cwd(UpdateKind::Always)
                .with_cmd(UpdateKind::OnlyIfNotSet),
        );

        for (pane, handle) in sessions {
            let shell = handle.child_pid();
            let foreground = handle.foreground_pid().or(shell);
            let process = foreground.and_then(|pid| system.process(Pid::from_u32(pid)));
            let name = process
                .map(|process| process.name().to_string_lossy().into_owned())
                .unwrap_or_default();
            let busy = foreground.is_some() && foreground != shell;
            let command: Vec<String> = process
                .filter(|_| busy)
                .map(|process| {
                    process.cmd().iter().map(|arg| arg.to_string_lossy().into_owned()).collect()
                })
                .unwrap_or_default();
            let agent = crate::agents::detect(&name, &command).filter(|_| busy);
            let session = agent.and_then(|agent| crate::agents::session_argument(agent, &command));
            let started = process.map_or(0, sysinfo::Process::start_time);
            sample.programs.insert(*pane, Program { name, busy, agent, session, started });

            if let Some(cwd) = shell
                .and_then(|pid| system.process(Pid::from_u32(pid)))
                .and_then(|process| process.cwd())
            {
                sample.cwds.insert(*pane, cwd.to_owned());
            }
        }
        sample
    }
}
