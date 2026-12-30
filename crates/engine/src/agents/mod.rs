//! Coding agents, each with its own handler: an [`Agent`] knows how to
//! recognise its agent's process, start it, continue its sessions, read
//! the sessions it saved and tell whose turn it is.
//!
//! The engine asks agents only through [`Agent`], one strategy per agent;
//! [`of`] gives the handler of each [`AgentKind`]. A new agent is a new
//! handler and a line in [`of`], which the compiler asks for.
//!
//! An agent is recognised by its process: the executable name, or for
//! agents running on an interpreter (`node`, `bun`, `deno`) by the script.
//! Whose turn it is, the agent tells where it can: most report their state
//! (OSC 7501: Claude Code, Codex, Antigravity CLI, `OpenCode`). An agent
//! that tells nothing is working while its
//! screen keeps changing on its own; output right after the user's own
//! input (the echo of typing, the redraw after a resize or a click) is a
//! reaction and does not count. Once the screen rests, the agent either
//! asks the user something (a permission, a choice), recognised by the
//! prompt at the bottom of its screen, or is simply idle.

mod antigravity;
mod changes;
mod claude;
mod codex;
mod form;
mod headings;
pub(crate) mod models;
mod opencode;
mod prompts;
mod question;
mod saved;
mod search_path;
mod steps;
mod transcript;
pub(crate) mod work;

use std::{
    collections::{BTreeSet, HashMap},
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use model::PaneId;
use protocol::{AgentKind, AgentSession, AgentState, ModelInUse, shell};
use term::{KeyCode, KeyInput, Modifiers, ProgramStatus};

pub(crate) use self::{
    form::{Form, FormKeys},
    question::{Asked, Input, Reply, asks_user},
    saved::{RelPath, SavedFile, Snapshot},
    transcript::{Image, Page, Transcript},
    work::WorkReader,
};
use crate::history::SessionFiles;

/// What floon knows about one coding agent: how to recognise its process
/// and start it; the rest where the agent allows it.
pub(crate) trait Agent: Sync {
    fn kind(&self) -> AgentKind;

    /// Its executable names, lowercase.
    fn names(&self) -> &'static [&'static str];

    /// Parts of its script's path, where an interpreter runs it.
    fn markers(&self) -> &'static [&'static str] {
        &[]
    }

    /// The program that starts a new session.
    fn program(&self) -> &'static str;

    /// The command that starts it with `prompt`, a word for the shell
    /// already. Not one that answers and ends.
    fn start_with(&self, prompt: &str) -> String;

    /// The command that continues the session `id`, which is plain enough
    /// to type into a shell.
    fn resume(&self, id: &str) -> String;

    /// The session its command line names, e.g. `claude --resume <id>`.
    fn session_argument(&self, _command: &[String]) -> Option<String> {
        None
    }

    /// The session its process `pid`, started at `started`, works on now,
    /// where the agent keeps a record of that; `started` is in seconds since
    /// the Unix epoch. Reads the file system: called from a background
    /// worker.
    fn running(&self, _pid: u32, _started: u64) -> Option<String> {
        None
    }

    /// Its state, as far as the agent tells it; `None` where it tells
    /// nothing, and its screen has to be read. Agents that report their
    /// state (OSC 7501) need nothing else.
    fn state(&self, signs: Signs) -> Option<AgentState> {
        signs.reported()
    }

    /// The sessions it saved that ran in one of `folders` and can be
    /// continued. Agents that keep a file per session read them through
    /// `files`, which reads each once and again only when it changes.
    /// Reads the file system: called from a background worker.
    fn sessions(&self, _folders: &[PathBuf], _files: &mut SessionFiles) -> Vec<AgentSession> {
        Vec::new()
    }

    /// The questions it asks together in session `id` and waits for, as
    /// it keeps them in the record of the session; `None` where it waits
    /// for none, or floon cannot read them. Reads the file system: called
    /// from a background worker.
    fn form(&self, _id: &str) -> Option<Form> {
        None
    }

    /// How its forms are answered with keys.
    fn form_keys(&self) -> FormKeys {
        FormKeys::TABS
    }

    /// It asks its forms while it goes on working, rather than waiting
    /// for the answer (Codex): it needs the user all the same.
    fn asks_while_working(&self) -> bool {
        false
    }

    /// How its prompts show in a terminal, and how it goes to one.
    fn prompts(&self) -> &'static dyn term::Prompts;

    /// The models it offers in `cwd`, with their efforts; `None` where
    /// floon cannot tell. May run its program: called from a background
    /// worker.
    fn models(&self, _cwd: &Path) -> io::Result<Option<models::Catalog>> {
        Ok(None)
    }

    /// What the record of session `id` says of its model. Reads the file
    /// system: called from a background worker.
    fn model_in_use(&self, _id: &str, _catalog: &models::Catalog) -> models::InUse {
        models::InUse::default()
    }

    /// How its session `session` goes on with `to` instead of `from`.
    fn switch_model(
        &self,
        _session: Option<&str>,
        _to: &ModelInUse,
        _from: Option<&ModelInUse>,
    ) -> Option<models::Switch> {
        None
    }

    /// Another effort has it read the conversation again too, as each is a
    /// model of its own.
    fn effort_rereads(&self) -> bool {
        false
    }

    /// The key that stops its turn.
    fn interrupt(&self) -> KeyInput {
        KeyInput::new(KeyCode::Escape, Modifiers::empty())
    }

    /// Follows the conversation of session `id`, a plain id; `None` where
    /// floon cannot read the agent's conversations, or finds no record of
    /// the session. Reads the file system: called from a background
    /// worker.
    fn transcript(&self, _id: &str) -> Option<Box<dyn Transcript>> {
        None
    }

    /// Reads what it did in session `id`, a plain id, and when; `None`
    /// where there is no record of the session. Called from a background
    /// worker.
    fn work(&self, id: &str) -> Option<Box<dyn WorkReader>>;

    /// Its session `id` as files, to sync: a plain id. Reads the file
    /// system, and may run the agent's program: called from a background
    /// worker.
    fn export(&self, id: &str) -> io::Result<Snapshot>;

    /// Puts `snapshot` where the agent continues it in `folder`, in place
    /// of the session's copy on this computer, if there is one. Never
    /// while the agent runs the session. Called from a background worker.
    fn import(&self, snapshot: &Snapshot, folder: &Path) -> io::Result<()>;

    /// `snapshot` as another person's account can continue it. Changes
    /// nothing yet: team sync will leave out what only the first account
    /// can read (see `docs/design/sync.md`).
    fn portable(&self, snapshot: Snapshot) -> Snapshot {
        snapshot
    }

    /// The folder it reads the user's skills from, one folder each. Most
    /// read the one agents share.
    fn skills(&self) -> Option<PathBuf> {
        std::env::home_dir().map(|home| home.join(".agents/skills"))
    }
}

/// The handler of `kind`.
pub(crate) fn of(kind: AgentKind) -> &'static dyn Agent {
    match kind {
        AgentKind::ClaudeCode => &claude::Claude,
        AgentKind::Codex => &codex::Codex,
        AgentKind::Antigravity => &antigravity::Antigravity,
        AgentKind::OpenCode => &opencode::OpenCode,
    }
}

/// What the agent of `kind` asks on `screen`: the question of `form` that
/// shows, where one does; else the question read off the screen, such as
/// a permission, which a form the agent no longer asks never hides.
pub(crate) fn asked(kind: AgentKind, form: Option<&Form>, screen: &term::Screen) -> Option<Asked> {
    asked_in(kind, form, &question::text(screen)).next()
}

/// The question the agent of `kind` shows on `screen`, as each way to read
/// it has it, the best first. The user may answer it as another way had it:
/// a form's shows on the screen a moment before the session tells of it.
pub(crate) fn asked_each_way(
    kind: AgentKind,
    form: Option<&Form>,
    screen: &term::Screen,
) -> Vec<Asked> {
    asked_in(kind, form, &question::text(screen)).collect()
}

/// What the agent of `kind` asks in its screen's `text`, each way read only
/// once it is needed.
fn asked_in(kind: AgentKind, form: Option<&Form>, text: &str) -> impl Iterator<Item = Asked> {
    let of_form = form.and_then(|form| form::asked(form, of(kind).form_keys(), text));
    of_form.into_iter().chain(std::iter::once_with(|| question::read(text)).flatten())
}

/// The handlers of all agents.
pub(crate) fn all() -> impl Iterator<Item = &'static dyn Agent> {
    AgentKind::ALL.into_iter().map(of)
}

/// What an agent's terminal shows of its state.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Signs {
    /// The state it reported last (OSC 7501).
    pub reported: Option<ProgramStatus>,
}

impl Signs {
    /// The state the agent reported.
    pub(crate) fn reported(self) -> Option<AgentState> {
        Some(match self.reported? {
            ProgramStatus::Working => AgentState::Working,
            ProgramStatus::Blocked => AgentState::NeedsInput,
            ProgramStatus::Done | ProgramStatus::Idle | ProgramStatus::Error => AgentState::Idle,
            ProgramStatus::Clear => return None,
        })
    }
}

/// The command that starts a new session of `agent`, with `prompt` if there
/// is something in it.
pub(crate) fn start(agent: AgentKind, prompt: Option<&str>) -> String {
    let agent = of(agent);
    // It is typed into a shell, to which control characters are keys.
    let plain = |c: char| if c.is_control() && c != '\n' { ' ' } else { c };
    let prompt: String = prompt.unwrap_or_default().chars().map(plain).collect();
    match prompt.trim() {
        "" => agent.program().to_owned(),
        prompt => agent.start_with(&shell::quote(prompt)),
    }
}

/// The command that continues the session `id` of `agent`; `None` if the
/// id is not plain enough to type into a shell.
pub(crate) fn resume(agent: AgentKind, id: &str) -> Option<String> {
    is_plain(id).then(|| of(agent).resume(id))
}

/// Follows the conversation of the session `id` of `agent`; `None` if
/// floon cannot, or the id is not plain enough to name a file.
pub(crate) fn transcript(agent: AgentKind, id: &str) -> Option<Box<dyn Transcript>> {
    is_plain(id).then(|| of(agent).transcript(id)).flatten()
}

/// What the record of `agent`'s session `id` says of its model.
pub(crate) fn model_in_use(agent: AgentKind, id: &str, catalog: &models::Catalog) -> models::InUse {
    if is_plain(id) { of(agent).model_in_use(id, catalog) } else { models::InUse::default() }
}

/// The folders agents' programs are found in: the `PATH` of the user's
/// shell.
pub(crate) fn search_path() -> std::ffi::OsString {
    search_path::get()
}

/// Reads what `agent` did in its session `id`; `None` if there is no record
/// of it, or the id is not plain enough to name a file.
pub(crate) fn work(agent: AgentKind, id: &str) -> Option<Box<dyn WorkReader>> {
    is_plain(id).then(|| of(agent).work(id)).flatten()
}

/// The session `id` of `agent` as files, to sync. Reads the file system,
/// and may run the agent's program: call it from a background worker.
pub(crate) fn export(agent: AgentKind, id: &str) -> io::Result<Snapshot> {
    if !is_plain(id) {
        return Err(saved::invalid(format!("not a session id: {id}")));
    }
    of(agent).export(id)
}

/// Puts `snapshot` where its agent continues it in `folder`, in place of
/// the session's copy on this computer. Never while the agent runs the
/// session: call it from a background worker.
pub(crate) fn import(snapshot: &Snapshot, folder: &Path) -> io::Result<()> {
    if !is_plain(&snapshot.id) {
        return Err(saved::invalid(format!("not a session id: {}", snapshot.id)));
    }
    of(snapshot.agent).import(snapshot, folder)
}

/// `snapshot` as another person's account can continue it.
#[expect(dead_code, reason = "team sync uses it")]
pub(crate) fn portable(snapshot: Snapshot) -> Snapshot {
    of(snapshot.agent).portable(snapshot)
}

/// Where `program` is on the `PATH` of the user's shell.
pub(crate) fn program_path(program: &str) -> Option<PathBuf> {
    std::env::split_paths(&search_path::get())
        .map(|dir| dir.join(program))
        .find(|path| path.is_file())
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

/// The session the process `pid` of `agent`, started at `started`, works on
/// now, as the agent itself records it.
pub(crate) fn running(agent: AgentKind, pid: u32, started: u64) -> Option<String> {
    of(agent).running(pid, started).filter(|id| is_plain(id))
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

/// The agents whose program is on the `PATH` of the user's shell. Reads the file system and, the first time, starts the
/// shell: call it from a background worker.
pub(crate) fn installed() -> Vec<AgentKind> {
    all().filter(|agent| program_path(agent.program()).is_some()).map(Agent::kind).collect()
}

/// Where the agents on this computer read the user's skills from, and where
/// others would. Reads the file system, as [`installed`] does.
#[must_use]
pub fn skill_folders() -> SkillFolders {
    let here = installed();
    let (used, others) = all().partition::<Vec<_>, _>(|agent| here.contains(&agent.kind()));
    let folders = |agents: Vec<&dyn Agent>| -> BTreeSet<PathBuf> {
        agents.into_iter().filter_map(Agent::skills).collect()
    };
    let (used, mut others) = (folders(used), folders(others));
    others.retain(|folder| !used.contains(folder));
    SkillFolders { used, others }
}

/// Folders of skills.
#[derive(Debug, Clone, Default)]
pub struct SkillFolders {
    /// Those an agent on this computer reads.
    pub used: BTreeSet<PathBuf>,
    /// Those of agents that are not here, or not any more.
    pub others: BTreeSet<PathBuf>,
}

/// Programs that run agents written as scripts.
const INTERPRETERS: [&str; 3] = ["node", "bun", "deno"];

/// The agent a process runs, from its name and command line.
pub(crate) fn detect(name: &str, command: &[String]) -> Option<AgentKind> {
    let name = name.to_ascii_lowercase();
    if let Some(agent) = all().find(|agent| agent.names().contains(&name.as_str())) {
        return Some(agent.kind());
    }
    if !INTERPRETERS.contains(&name.as_str()) {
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
    /// When the user last typed or pasted, in seconds since the Unix epoch,
    /// as sessions are dated.
    typed: Option<u64>,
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

    pub(crate) fn typed(&mut self, pane: PaneId, at: u64) {
        self.panes.entry(pane).or_default().typed = Some(at);
    }

    /// Whether the user typed into `pane` at `since` or later.
    pub(crate) fn typed_since(&self, pane: PaneId, since: u64) -> bool {
        self.panes.get(&pane).and_then(|times| times.typed).is_some_and(|typed| typed >= since)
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
    fn an_agent_starts_with_a_prompt() {
        let start = |agent, prompt| start(agent, Some(prompt));
        assert_eq!(start(AgentKind::ClaudeCode, "Fix it's test"), r"claude -- 'Fix it'\''s test'");
        assert_eq!(start(AgentKind::Codex, "-v is $5"), "codex -- '-v is $5'");
        assert_eq!(start(AgentKind::OpenCode, "Fix it"), "opencode --prompt='Fix it'");
        assert_eq!(start(AgentKind::Antigravity, "Fix it"), "agy --prompt-interactive='Fix it'");
        assert_eq!(start(AgentKind::Codex, " \n"), "codex", "nothing to say");
        assert_eq!(start(AgentKind::Codex, "a\x18\x05b\nc"), "codex -- 'a  b\nc'", "no keys");
    }

    #[test]
    fn a_form_no_longer_asked_hides_no_permission() {
        let form = Form {
            id: "toolu_1".to_owned(),
            questions: vec![form::FormQuestion {
                text: "Which color do you prefer?".to_owned(),
                header: None,
                options: form::options(&serde_json::json!(["Red", "Blue"])).unwrap(),
                several: false,
                own: true,
                answered: false,
            }],
        };
        let permission = "\
 Bash command
   rm notes.md
 Do you want to proceed?
 ❯ 1. Yes
   2. No
";
        let asked = asked_in(AgentKind::ClaudeCode, Some(&form), permission).next().unwrap();
        assert_eq!(asked.question.text, "Do you want to proceed?");
        assert!(!asked.of_form());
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
        assert_eq!(start(AgentKind::ClaudeCode, None), "claude");
        assert_eq!(start(AgentKind::Codex, None), "codex");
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
        assert_eq!(detect("agy", &args(&["agy", "-c"])), Some(AgentKind::Antigravity));
        assert_eq!(
            detect("node", &args(&["node", "--inspect", "/x/opencode"])),
            Some(AgentKind::OpenCode)
        );
        assert_eq!(detect("node", &args(&["node", "server.js"])), None);
        assert_eq!(detect("python3", &args(&["python3", "/bin/opencode"])), None);
    }

    #[test]
    fn reports_tell_the_state_until_withdrawn() {
        let signs = |reported| Signs { reported };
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
}
