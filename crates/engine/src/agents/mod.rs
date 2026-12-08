//! Coding agents, each with its own handler: an [`Agent`] knows how to
//! recognise its agent's process, start it, continue its sessions, read
//! the sessions it saved and tell whose turn it is.
//!
//! The engine asks agents only through [`Agent`], one strategy per agent;
//! [`of`] gives the handler of each [`AgentKind`]. A new agent is a new
//! handler and a line in [`of`], which the compiler asks for.
//!
//! An agent is recognised by its process: the executable name, or for
//! agents running on an interpreter (`node`, `python`, …) by the script.
//! Whose turn it is, the agent tells where it can: most report their state
//! (OSC 7501: Claude Code, Codex, `OpenCode`), some show it in the window
//! title (Gemini CLI). An agent that tells nothing is working while its
//! screen keeps changing on its own; output right after the user's own
//! input (the echo of typing, the redraw after a resize or a click) is a
//! reaction and does not count. Once the screen rests, the agent either
//! asks the user something (a permission, a choice), recognised by the
//! prompt at the bottom of its screen, or is simply idle.

mod claude;
mod codex;
mod gemini;
mod opencode;
mod recognised;
mod search_path;
mod transcript;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use model::PaneId;
use protocol::{AgentKind, AgentSession, AgentState};
use term::{ProgramStatus, Screen};

pub(crate) use self::transcript::Transcript;
use crate::history::SessionFiles;

/// What floon knows about one coding agent. Everything but recognising
/// the process is optional: an agent floon only recognises is still shown
/// with its state, guessed from its screen.
pub(crate) trait Agent: Sync {
    fn kind(&self) -> AgentKind;

    /// Its executable names, lowercase.
    fn names(&self) -> &'static [&'static str];

    /// Parts of its script's path, where an interpreter runs it.
    fn markers(&self) -> &'static [&'static str] {
        &[]
    }

    /// The program that starts a new session; `None` if floon does not
    /// start the agent.
    fn program(&self) -> Option<&'static str> {
        None
    }

    /// The command that continues the session `id`, which is plain enough
    /// to type into a shell.
    fn resume(&self, _id: &str) -> Option<String> {
        None
    }

    /// The session its command line names, e.g. `claude --resume <id>`.
    fn session_argument(&self, _command: &[String]) -> Option<String> {
        None
    }

    /// Its state, as far as the agent tells it; `None` where it tells
    /// nothing, and its screen has to be read. Agents that report their
    /// state (OSC 7501) need nothing else.
    fn state(&self, signs: &Signs<'_>) -> Option<AgentState> {
        signs.reported()
    }

    /// The sessions it saved that ran in one of `folders` and can be
    /// continued. Agents that keep a file per session read them through
    /// `files`, which reads each once and again only when it changes.
    /// Reads the file system: called from a background worker.
    fn sessions(&self, _folders: &[PathBuf], _files: &mut SessionFiles) -> Vec<AgentSession> {
        Vec::new()
    }

    /// Follows the conversation of session `id`, a plain id; `None` where
    /// floon cannot read the agent's conversations, or finds no record of
    /// the session. Reads the file system: called from a background
    /// worker.
    fn transcript(&self, _id: &str) -> Option<Box<dyn Transcript>> {
        None
    }
}

/// The handler of `kind`.
pub(crate) fn of(kind: AgentKind) -> &'static dyn Agent {
    match kind {
        AgentKind::ClaudeCode => &claude::Claude,
        AgentKind::Codex => &codex::Codex,
        AgentKind::Gemini => &gemini::Gemini,
        AgentKind::OpenCode => &opencode::OpenCode,
        AgentKind::Aider => &recognised::AIDER,
        AgentKind::CursorAgent => &recognised::CURSOR_AGENT,
        AgentKind::Amp => &recognised::AMP,
        AgentKind::Copilot => &recognised::COPILOT,
    }
}

/// The handlers of all agents.
pub(crate) fn all() -> impl Iterator<Item = &'static dyn Agent> {
    AgentKind::ALL.into_iter().map(of)
}

/// What an agent's terminal shows of its state.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Signs<'a> {
    /// The state it reported last (OSC 7501).
    pub reported: Option<ProgramStatus>,
    /// Its window title (OSC 0 and 2).
    pub title: &'a str,
}

impl Signs<'_> {
    /// The state the agent reported.
    pub(crate) fn reported(&self) -> Option<AgentState> {
        Some(match self.reported? {
            ProgramStatus::Working => AgentState::Working,
            ProgramStatus::Blocked => AgentState::NeedsInput,
            ProgramStatus::Done | ProgramStatus::Idle | ProgramStatus::Error => AgentState::Idle,
            ProgramStatus::Clear => return None,
        })
    }
}

/// The command that starts a new session of `agent`, if floon can.
pub(crate) fn start(agent: AgentKind) -> Option<String> {
    of(agent).program().map(str::to_owned)
}

/// The command that continues the session `id` of `agent`; `None` if
/// floon cannot, or the id is not plain enough to type into a shell.
pub(crate) fn resume(agent: AgentKind, id: &str) -> Option<String> {
    is_plain(id).then(|| of(agent).resume(id)).flatten()
}

/// Follows the conversation of the session `id` of `agent`; `None` if
/// floon cannot, or the id is not plain enough to name a file.
pub(crate) fn transcript(agent: AgentKind, id: &str) -> Option<Box<dyn Transcript>> {
    is_plain(id).then(|| of(agent).transcript(id)).flatten()
}

/// Whether a session's id is only letters, digits, `-` and `_`: safe to
/// type into a shell and to name a file with. Ids come from command lines
/// and agents' files.
fn is_plain(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The session an agent's command line names.
pub(crate) fn session_argument(agent: AgentKind, command: &[String]) -> Option<String> {
    of(agent).session_argument(command)
}

/// The value of the first of `options` in `command`: `--option value` or
/// `--option=value`.
fn option_value(command: &[String], options: &[&str]) -> Option<String> {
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

/// The agents floon can start whose program is on the `PATH` of the
/// user's shell. Reads the file system and, the first time, starts the
/// shell: call it from a background worker.
pub(crate) fn installed() -> Vec<AgentKind> {
    let path = search_path::get();
    all()
        .filter(|agent| {
            agent.program().is_some_and(|program| {
                std::env::split_paths(&path).any(|dir| dir.join(program).is_file())
            })
        })
        .map(Agent::kind)
        .collect()
}

/// Programs that run agents written as scripts.
const INTERPRETERS: [&str; 5] = ["node", "bun", "deno", "python", "python3"];

/// The agent a process runs, from its name and command line.
pub(crate) fn detect(name: &str, command: &[String]) -> Option<AgentKind> {
    let name = name.to_ascii_lowercase();
    if let Some(agent) = all().find(|agent| agent.names().contains(&name.as_str())) {
        return Some(agent.kind());
    }
    let interpreter = INTERPRETERS.iter().any(|i| name == *i || name.starts_with("python3."));
    if !interpreter {
        return None;
    }
    let script = command.iter().skip(1).find(|arg| !arg.starts_with('-'))?.to_ascii_lowercase();
    let stem = Path::new(&script).file_stem()?.to_string_lossy().into_owned();
    all()
        .find(|agent| {
            agent.names().contains(&stem.as_str())
                || agent.markers().iter().any(|m| script.contains(m))
        })
        .map(Agent::kind)
}

/// Output within this time means the agent is working.
const WORKING_WINDOW: Duration = Duration::from_millis(1500);

/// Output this soon after user input is a reaction to it.
const ECHO_WINDOW: Duration = Duration::from_millis(400);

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

/// What each pane's agent reported, and when the pane last produced
/// output and received input, for agents that report nothing.
#[derive(Debug, Default)]
pub(crate) struct Turns {
    panes: HashMap<PaneId, Times>,
}

#[derive(Debug, Default, Clone, Copy)]
struct Times {
    output: Option<Instant>,
    input: Option<Instant>,
    /// The state the agent reported last (OSC 7501).
    reported: Option<ProgramStatus>,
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

    /// The state the agent reported, unless it withdrew it.
    pub(crate) fn reported(&self, pane: PaneId) -> Option<ProgramStatus> {
        self.panes.get(&pane).and_then(|times| times.reported)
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

    pub(super) fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn every_agent_has_its_own_handler() {
        for kind in AgentKind::ALL {
            assert_eq!(of(kind).kind(), kind);
        }
    }

    #[test]
    fn commands_continue_sessions_but_reject_odd_ids() {
        assert_eq!(
            resume(AgentKind::ClaudeCode, "ab-12").as_deref(),
            Some("claude --resume ab-12")
        );
        assert_eq!(resume(AgentKind::ClaudeCode, "x; rm -rf ~"), None);
        assert_eq!(start(AgentKind::ClaudeCode).as_deref(), Some("claude"));
        assert_eq!(start(AgentKind::Codex).as_deref(), Some("codex"));
        assert_eq!(start(AgentKind::Aider), None);
    }

    #[test]
    fn options_are_read_with_and_without_an_equals_sign() {
        let options = ["--resume", "-r"];
        assert_eq!(option_value(&args(&["x", "-r", "ab"]), &options).as_deref(), Some("ab"));
        assert_eq!(option_value(&args(&["x", "--resume=ab"]), &options).as_deref(), Some("ab"));
        assert_eq!(option_value(&args(&["x", "--resume", "-c"]), &options), None);
        assert_eq!(option_value(&args(&["x", "-c"]), &options), None);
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
        let gemini =
            args(&["node", "--max-old-space-size=8192", "/n/@google/gemini-cli/bundle/gemini.js"]);
        assert_eq!(detect("node", &gemini), Some(AgentKind::Gemini));
        assert_eq!(detect("node", &args(&["node", "server.js"])), None);
        assert_eq!(
            detect("python3.12", &args(&["python3.12", "/bin/aider"])),
            Some(AgentKind::Aider)
        );
    }

    #[test]
    fn reports_tell_the_state_until_withdrawn() {
        let signs = |reported| Signs { reported, title: "" };
        assert_eq!(signs(Some(ProgramStatus::Working)).reported(), Some(AgentState::Working));
        assert_eq!(signs(Some(ProgramStatus::Blocked)).reported(), Some(AgentState::NeedsInput));
        assert_eq!(signs(Some(ProgramStatus::Done)).reported(), Some(AgentState::Idle));
        assert_eq!(signs(Some(ProgramStatus::Clear)).reported(), None);
        assert_eq!(signs(None).reported(), None);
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
        assert_eq!(turns.reported(pane), None);
        turns.report(pane, ProgramStatus::Blocked);
        assert_eq!(turns.reported(pane), Some(ProgramStatus::Blocked));
        turns.report(pane, ProgramStatus::Clear);
        assert_eq!(turns.reported(pane), None);
        turns.report(pane, ProgramStatus::Working);
        turns.unreport(pane);
        assert_eq!(turns.reported(pane), None);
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
