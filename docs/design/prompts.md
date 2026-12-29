# Prompts in the terminal

An answer can be many screens long, and reads from its beginning: right
below the prompt it answers. **Ctrl+↑** goes there, once more to the prompt
before, and **Ctrl+↓** to the next (Alt+Shift+↑ and ↓ on macOS, where the
system has the others). A bar on the left marks each prompt, for those who
scroll. While the user goes from one to the next, the bar of the prompt they
are at stays bright and the others fade: at the end of a session, several
show at once and nothing scrolls. `agent.show_prompt` does the same for any interface and plugin: to
the previous or next prompt, to one by what it says, or to a heading in the
answer to it.

## The program scrolls, not floon

Claude Code, Codex and OpenCode take the whole terminal and scroll by
themselves. floon has no history of what they show, and cannot ask where
they are. So it does what the user would: it turns the wheel, presses Page
Up and looks at the screen, until the prompt is at the top. Antigravity
writes into floon's own history, where the same search takes no time.

What is passed on the way does not flash by: the screen stays as it was until
the prompt shows. After 0.4 seconds a line at its top says so, with a button to
stop; Esc does too, wherever the keys go, and `agent.stop_seeking` for other
interfaces. That Esc never reaches the agent, which would stop its work. After
10 seconds floon gives up by itself. Both lead to the end.

A click on another prompt takes the place of the one still looked for. Presses
of Ctrl+↑ and ↓ follow each other, as each goes on from the last.

## Fast over long answers

An answer can be hundreds of pages. In this order:

- **A shortcut of the program,** such as the header in Claude Code: a click on
  it goes to the prompt, however far that is (`leap`).
- **From the end, also for a later prompt:** the ones passed on the way up are
  remembered. Going down again to one of the last few, it goes to the end and
  back up by such shortcuts.
- **Strides:** while the header says that it is still the same answer
  (`header`), it takes 1, 2, 4 and up to 64 pages at once, which a program
  draws as fast as one. Once the header changed, it passed a prompt: it goes
  back and on in smaller strides. A command that the program leaves out of its
  header can be passed that way when going down.

A program that does not move may be at its end or only busy. Where it shows
that there is more (`more`), floon waits up to two seconds instead of taking
it for the end: else it stops at the wrong prompt just when the computer has
much to do.

## Who knows what

| Part | Knows |
|---|---|
| `crates/engine/src/agents/<agent>/prompts.rs` | How a prompt looks in this agent, what covers the first and last rows, and its shortcuts, such as the header a click on which leads to the prompt, and whether there is more to scroll to |
| `crates/term/src/prompts.rs` | What a terminal needs to be told of a program (`Prompts`), and how a prompt is told by its words |
| `crates/term/src/seek.rs` | The way: from a screen to the next move, and whether it is there. It moves nothing itself, so tests run it on made-up programs |
| `crates/term/src/session/seeking.rs` | Moving, and waiting until the program has drawn |

An agent that changes how it looks needs a change in its own file alone. The
colours and signs there are as seen with the version named in it.

## By what a prompt is told

By its letters and digits, the first 80: each agent wraps, indents and styles
prompts its own way, and cuts long ones. Users say `yes` more than once, so
what is right above and below counts too, and `later` says how many later
ones read the same.

A heading is a row that reads like it, between its prompt and the next. An
agent may show one otherwise than it wrote it: then there is no such place,
and the caller goes to the prompt.

## While the agent asks something

Going to a prompt never answers a question: it uses keys that scroll and the
wheel, which no agent takes as a choice. The question is not marked as a
prompt, although OpenCode draws both alike.

## Limits

- What an agent does not show any more cannot be gone to. Claude Code keeps all
  while it runs, but continues a session from its last summary: what came
  before is not in the terminal. `shown_since` in `agent.read_work` says from
  when on it is, so that nobody looks for it in vain.
- Antigravity's prompts are there as far back as the history floon keeps.
- A header may take the first row. Where an agent scrolls by several rows at
  once, a prompt stands up to a few rows lower.
- A prompt near the end stays where it is, as far down as the agent scrolls.
