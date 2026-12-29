# What agents did

`agent.read_work` says of a saved session when its agent worked, what the
models read and wrote, which files it changed, which headings its answers
have, and which commits were made meanwhile. It is what time tracking, costs
and statistics are made of, and it works for sessions from before floon knew
of it too: all of it is in what the agents record.

## Facts here, meaning in plugins

The engine tells only what it can know: times, tokens, files, headings,
commits. What a task is, what a token costs, and how long the user themselves
worked depends on how someone works, on prices that change and on taste: a
plugin decides that, and another may decide it otherwise.

Phones and guests have no right to it. It is of the same right as sessions
(`agents.read`); the commits in it also need `git.read`, and are left out
without.

## When an agent works

An agent's record is read in order into a `Ledger`
(`crates/engine/src/agents/work.rs`), which makes **stretches** of it:

- One begins with a prompt, and ends with the turn.
- **A question ends it**, until the answer: the agent waited for the user.
- **A silence of more than 15 minutes ends it.** It waited for a permission,
  or the computer slept. A command known to have run that long goes on.
- **Each commit ends one**, and the next goes on from there. So what led to a
  commit is the stretches up to it, also in the middle of a turn.
- Tokens belong to the stretch in which they were asked for, those of
  subagents too. They are told by model and by how much was sent, in steps
  of 50,000, as long requests may cost more.
- So do the files the agent and its subagents changed with their own tools.
  What a command changed, such as `sed -i`, no agent records: it is missing.
- And the headings of its answers, for [going to one](prompts.md).

A prompt that nothing came of yet is told apart, as `begun`: the agent thinks
about it, or it was a command of the agent's own program.

How each agent records this differs, and is read in its own folder
(`agents/<agent>/work.rs`):

| Agent | Tokens | A turn ends |
|---|---|---|
| Claude Code | With each part of an answer, of the whole request so far: the last counts | `turn_duration` |
| Codex | `token_usage_record`; older versions only counted, `token_count` | `task_complete`, `turn_aborted` |
| OpenCode | With each message, in its database | `idle` |
| Antigravity | With each answer | With its last step |

**What agents do not record is missing:** above all the request that sums up
a long conversation. Costs worked out from the tokens are a few percent below
what Claude Code itself says, and more where a session was summed up often.

## Whose commit it is

Commands seldom print what they committed, so a commit is matched by its
time: if the agent ran a command with `git commit` just then, it is the
agent's. Others the user made in the session's repository are told as made by
hand (`by_agent: false`), until a day after the session's end. Several sessions
may be told of the same one; only who sees them all can say whose it was.

Commits are the user's own, by git's `user.email`, on any branch and without
merges. The time is when a commit was first made, which a rebase keeps.

## Speed

Sessions grow to hundreds of megabytes, and are read off the engine's task,
one at a time. The last 8 stay open: asked again, only what was added is read.
A first read takes under a second for 900 MB. Git needs long to count the
lines of commits, so they are counted for those that matter alone, and once.
