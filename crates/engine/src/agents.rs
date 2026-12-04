//! Coding agents: how to recognise them, start them and continue their
//! sessions, and telling whose turn it is.
//!
//! Everything floon knows about an agent's program is in [`AGENTS`].
//! An agent is recognised by its process: the executable name, or for
//! agents running on an interpreter (`node`, `python`, …) by the script.
//! It is working while its screen keeps changing on its own; output right
//! after the user's own input (the echo of typing, the redraw after a
//! resize or a click) is a reaction and does not count.
//! Once the screen rests, the agent either asks the user something (a
//! permission, a choice), recognised by the prompt at the bottom of its
//! screen, or is simply idle.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use model::PaneId;
use protocol::AgentKind;
use term::{ProgramStatus, Screen};

/// Output within this time means the agent is working.
const WORKING_WINDOW: Duration = Duration::from_millis(1500);

/// Output this soon after user input is a reaction to it.
const ECHO_WINDOW: Duration = Duration::from_millis(400);

/// What floon knows about an agent's program.
struct Agent {
    kind: AgentKind,
    /// Executable names.
    names: &'static [&'static str],
    /// Parts of the script path of agents run by an interpreter.
    markers: &'static [&'static str],
    /// How to start the agent and continue its sessions; only for agents
    /// whose saved sessions [`crate::history`] lists.
    cli: Option<Cli>,
}

/// The command line of an agent.
struct Cli {
    /// The program to run.
    program: &'static str,
    /// The option that continues a session: `<program> <resume> <id>`.
    resume: &'static str,
    /// Options followed by the id of the session the agent works on.
    session_options: &'static [&'static str],
}

const AGENTS: [Agent; 8] = [
    Agent {
        kind: AgentKind::ClaudeCode,
        names: &["claude"],
        markers: &["claude-code", "@anthropic-ai"],
        cli: Some(Cli {
            program: "claude",
            resume: "--resume",
            session_options: &["--resume", "-r", "--session-id"],
        }),
    },
    Agent { kind: AgentKind::Codex, names: &["codex"], markers: &["@openai/codex"], cli: None },
    Agent {
        kind: AgentKind::Gemini,
        names: &["gemini"],
        markers: &["gemini-cli", "@google/gemini"],
        cli: None,
    },
    Agent { kind: AgentKind::OpenCode, names: &["opencode"], markers: &["opencode"], cli: None },
    Agent { kind: AgentKind::Aider, names: &["aider"], markers: &["aider"], cli: None },
    Agent {
        kind: AgentKind::CursorAgent,
        names: &["cursor-agent"],
        markers: &["cursor-agent"],
        cli: None,
    },
    Agent { kind: AgentKind::Amp, names: &["amp"], markers: &["@sourcegraph/amp"], cli: None },
    Agent {
        kind: AgentKind::Copilot,
        names: &["copilot"],
        markers: &["@github/copilot"],
        cli: None,
    },
];

/// The command line of `agent`, if floon can start it.
fn cli(agent: AgentKind) -> Option<&'static Cli> {
    AGENTS.iter().find(|a| a.kind == agent).and_then(|a| a.cli.as_ref())
}

/// The command that starts a new session of `agent`, if floon can.
pub(crate) fn start(agent: AgentKind) -> Option<String> {
    Some(cli(agent)?.program.to_owned())
}

/// The command that continues the session `id` of `agent`; `None` if
/// floon cannot start the agent, or the id is not plain enough to type
/// into a shell.
pub(crate) fn resume(agent: AgentKind, id: &str) -> Option<String> {
    let plain =
        !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    let cli = cli(agent).filter(|_| plain)?;
    Some(format!("{} {} {id}", cli.program, cli.resume))
}

/// The session an agent's command line names, e.g. `claude --resume <id>`.
pub(crate) fn session_argument(agent: AgentKind, command: &[String]) -> Option<String> {
    let options = cli(agent)?.session_options;
    let mut args = command.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        let value = if options.contains(&arg) {
            args.next()
        } else {
            arg.split_once('=')
                .filter(|(option, _)| options.contains(option))
                .map(|(_, value)| value)
        };
        if let Some(value) = value.filter(|value| !value.is_empty() && !value.starts_with('-')) {
            return Some(value.to_owned());
        }
    }
    None
}

/// The agents floon can start whose program is on the `PATH`. Reads the
/// file system: call it from a background worker.
pub(crate) fn installed() -> Vec<AgentKind> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    AGENTS
        .iter()
        .filter(|agent| {
            agent.cli.as_ref().is_some_and(|cli| {
                std::env::split_paths(&path).any(|dir| dir.join(cli.program).is_file())
            })
        })
        .map(|agent| agent.kind)
        .collect()
}

/// Lines with text at the bottom of the screen where a pending prompt
/// shows. Prompts answered earlier have scrolled further up.
const PROMPT_LINES: usize = 12;

/// Phrases of prompts that ask the user, lowercase. Agents show them for
/// permissions, choices and confirmations.
const QUESTIONS: [&str; 14] = [
    "do you want to proceed",
    "do you want to make this edit",
    "do you want to create",
    "do you want to allow",
    "would you like to proceed",
    "would you like to run",
    "would you like to make",
    "esc to cancel",
    "allow execution",
    "apply this change?",
    "waiting for user confirmation",
    "(y)es/(n)o",
    "[y/n]",
    "(y/n)",
];

/// Pointers agents draw in front of the chosen option of a list.
const POINTERS: [char; 4] = ['❯', '›', '▶', '→'];

/// Programs that run agents written as scripts.
const INTERPRETERS: [&str; 5] = ["node", "bun", "deno", "python", "python3"];

/// The agent a process runs, from its name and command line.
pub(crate) fn detect(name: &str, command: &[String]) -> Option<AgentKind> {
    let name = name.to_ascii_lowercase();
    if let Some(agent) = AGENTS.iter().find(|agent| agent.names.contains(&name.as_str())) {
        return Some(agent.kind);
    }
    let interpreter = INTERPRETERS.iter().any(|i| name == *i || name.starts_with("python3."));
    if !interpreter {
        return None;
    }
    let script = command.iter().skip(1).find(|arg| !arg.starts_with('-'))?.to_ascii_lowercase();
    let stem = std::path::Path::new(&script).file_stem()?.to_string_lossy().into_owned();
    AGENTS
        .iter()
        .find(|agent| {
            agent.names.contains(&stem.as_str()) || agent.markers.iter().any(|m| script.contains(m))
        })
        .map(|agent| agent.kind)
}

/// Whether an agent's screen shows a prompt that asks the user.
pub(crate) fn asks_user(screen: &Screen) -> bool {
    let size = screen.size();
    let text =
        screen.text_between((0, 0), (size.cols.saturating_sub(1), size.rows.saturating_sub(1)));
    asks(&text)
}

/// Whether the last lines of `text` ask the user.
fn asks(text: &str) -> bool {
    let lower = text.to_lowercase();
    let mut lines: Vec<&str> =
        lower.lines().rev().filter(|line| !line.trim().is_empty()).take(PROMPT_LINES).collect();
    lines.reverse();
    let bottom = lines.join("\n");
    QUESTIONS.iter().any(|question| bottom.contains(question)) || lines.iter().any(|l| is_choice(l))
}

/// A line like `❯ 1. Yes`: the pointer on a numbered option.
fn is_choice(line: &str) -> bool {
    let Some(rest) = line.trim_start().strip_prefix(POINTERS) else { return false };
    let rest = rest.trim_start();
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    digits > 0 && rest[digits..].starts_with(". ")
}

/// Whose turn it is in each pane: what the agent reports, where it does;
/// else guessed from when the pane last produced output and received input.
#[derive(Debug, Default)]
pub(crate) struct Turns {
    panes: HashMap<PaneId, Times>,
}

#[derive(Debug, Default, Clone, Copy)]
struct Times {
    output: Option<Instant>,
    input: Option<Instant>,
    /// The state the agent reported last (OSC 7501), e.g. Claude Code.
    reported: Option<ProgramStatus>,
}

/// An agent's turn, as far as it is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Turn {
    Working,
    /// Waiting for the user: a permission, a question, a sign-in.
    Blocked,
    /// Done, idle or failed.
    Quiet,
    /// It reports nothing: only its output tells.
    Unreported,
}

impl Turns {
    /// The agent's own report; `Clear` withdraws it.
    pub(crate) fn report(&mut self, pane: PaneId, status: ProgramStatus) {
        let reported = (status != ProgramStatus::Clear).then_some(status);
        self.panes.entry(pane).or_default().reported = reported;
    }

    /// Forgets the report of a pane whose agent ended without withdrawing
    /// it, e.g. when it crashed.
    pub(crate) fn unreport(&mut self, pane: PaneId) {
        if let Some(times) = self.panes.get_mut(&pane) {
            times.reported = None;
        }
    }

    /// The turn the agent reported.
    pub(crate) fn reported(&self, pane: PaneId) -> Turn {
        match self.panes.get(&pane).and_then(|times| times.reported) {
            Some(ProgramStatus::Working) => Turn::Working,
            Some(ProgramStatus::Blocked) => Turn::Blocked,
            Some(ProgramStatus::Done | ProgramStatus::Idle | ProgramStatus::Error) => Turn::Quiet,
            Some(ProgramStatus::Clear) | None => Turn::Unreported,
        }
    }

    pub(crate) fn output(&mut self, pane: PaneId, at: Instant) {
        self.panes.entry(pane).or_default().output = Some(at);
    }

    pub(crate) fn input(&mut self, pane: PaneId, at: Instant) {
        self.panes.entry(pane).or_default().input = Some(at);
    }

    pub(crate) fn forget(&mut self, pane: PaneId) {
        self.panes.remove(&pane);
    }

    /// Whether the pane changed on its own recently.
    pub(crate) fn working(&self, pane: PaneId, now: Instant) -> bool {
        let times = self.panes.get(&pane).copied().unwrap_or_default();
        let Some(output) = times.output else { return false };
        let recent = now.saturating_duration_since(output) < WORKING_WINDOW;
        let echo = times.input.is_some_and(|input| {
            output >= input && output.saturating_duration_since(input) < ECHO_WINDOW
        });
        recent && !echo
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn commands_continue_sessions_but_reject_odd_ids() {
        assert_eq!(
            resume(AgentKind::ClaudeCode, "ab-12").as_deref(),
            Some("claude --resume ab-12")
        );
        assert_eq!(resume(AgentKind::ClaudeCode, "x; rm -rf ~"), None);
        assert_eq!(start(AgentKind::ClaudeCode).as_deref(), Some("claude"));
        assert_eq!(start(AgentKind::Codex), None);
    }

    #[test]
    fn command_lines_name_the_session() {
        let claude = AgentKind::ClaudeCode;
        assert_eq!(
            session_argument(claude, &args(&["claude", "--resume", "ab-1"])).as_deref(),
            Some("ab-1")
        );
        assert_eq!(
            session_argument(claude, &args(&["node", "cli.js", "--resume=ab"])).as_deref(),
            Some("ab")
        );
        assert_eq!(session_argument(claude, &args(&["claude", "-c"])), None);
    }
    #[test]
    fn agents_are_recognised_by_name_and_script() {
        assert_eq!(detect("claude", &[]), Some(AgentKind::ClaudeCode));
        assert_eq!(detect("bash", &[]), None);
        let script = args(&["node", "/usr/lib/node_modules/@openai/codex/bin/codex.js"]);
        assert_eq!(detect("node", &script), Some(AgentKind::Codex));
        assert_eq!(
            detect("node", &args(&["node", "--inspect", "/x/gemini"])),
            Some(AgentKind::Gemini)
        );
        assert_eq!(detect("node", &args(&["node", "server.js"])), None);
        assert_eq!(
            detect("python3.12", &args(&["python3.12", "/bin/aider"])),
            Some(AgentKind::Aider)
        );
    }

    #[test]
    fn output_on_its_own_means_working() {
        let pane = PaneId::new();
        let start = Instant::now();
        let mut turns = Turns::default();
        assert!(!turns.working(pane, start));

        turns.output(pane, start);
        assert!(turns.working(pane, start + Duration::from_millis(500)));
        assert!(!turns.working(pane, start + Duration::from_secs(2)));

        // Typing: the echo follows the key presses and does not count.
        let typed = start + Duration::from_secs(3);
        turns.input(pane, typed);
        turns.output(pane, typed + Duration::from_millis(20));
        assert!(!turns.working(pane, typed + Duration::from_millis(100)));
    }

    #[test]
    fn what_the_agent_reports_counts_until_it_withdraws_it() {
        let pane = PaneId::new();
        let mut turns = Turns::default();
        assert_eq!(turns.reported(pane), Turn::Unreported);
        turns.report(pane, ProgramStatus::Working);
        assert_eq!(turns.reported(pane), Turn::Working);
        turns.report(pane, ProgramStatus::Blocked);
        assert_eq!(turns.reported(pane), Turn::Blocked);
        turns.report(pane, ProgramStatus::Done);
        assert_eq!(turns.reported(pane), Turn::Quiet);
        turns.report(pane, ProgramStatus::Clear);
        assert_eq!(turns.reported(pane), Turn::Unreported);
        turns.report(pane, ProgramStatus::Working);
        turns.unreport(pane);
        assert_eq!(turns.reported(pane), Turn::Unreported);
    }

    #[test]
    fn prompts_that_ask_the_user_are_recognised() {
        let permission =
            " Bash command\n   rm -rf build\n Do you want to proceed?\n ❯ 1. Yes\n   2. No";
        assert!(asks(permission));
        assert!(asks("❯ 2. Change the figures\nEnter to select · Esc to cancel"));
        assert!(asks("Run tests? (Y)es/(N)o [Yes]:"));
        assert!(is_choice("  › 1. Allow once"));
        // An idle agent: its input box and help line.
        assert!(!asks("● Done. All tests pass.\n╭──────╮\n│ > │\n╰──────╯\n  ? for shortcuts"));
        assert!(!is_choice("❯ 1.5 is the version"));
        assert!(!is_choice("> fix bug 1. then"));
        // A prompt answered long ago is no longer at the bottom.
        let answered = format!("Do you want to proceed?\n❯ 1. Yes\n{}", "output\n".repeat(20));
        assert!(!asks(&answered));
    }
}
