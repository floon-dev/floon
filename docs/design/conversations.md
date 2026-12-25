# Conversations: agents without a terminal

On a phone, an agent is a conversation, not a terminal. The app sees who
works, who needs you and who is done, reads what an agent did, answers it
and writes the next prompt. It has no shell, no git and no files: floon on
the computer has those.

**floon decides, the app shows.** What an agent is doing, what it asks and
which keys answer it is worked out once, in the engine, for every
interface.

## Where it comes from

Each of the four agents (Claude Code, Codex, OpenCode, Antigravity) has a
handler in `crates/engine/src/agents`. It reads two sources, each where it
is best:

1. **The agent's own record of its session**: session files, or OpenCode's
   database. The handler turns its format into one shape, the
   `Conversation`: prompts, replies in Markdown, tool calls with what they
   returned and changed, and notes such as *interrupted*.
2. **The screen**, for what the record does not have: a permission to
   give, and which of several questions shows.

A session floon cannot read, as in a format an agent just introduced,
still works: its status, its questions and prompts.

## Questions

A question an agent asks with a tool of its own (Claude Code's
`AskUserQuestion`) is read whole from the record, with what each answer
means. A permission is read off the screen. A question shows on the screen
a moment before the record tells of it, and may be answered by either's id.

The client answers with the option; floon types the keys the agent needs,
and takes no second answer while the first is still on its way.

## Prompts

Writing a prompt is one command: floon pastes it and submits it as that
agent needs. Interrupting is one too.

A prompt sent while the agent works gets into its record only once the
agent takes it. Until then floon sends it as `waiting`, so that it shows at
once, and once.

Photos and files come with a prompt, at most ten of 10 MB each and 11 MB
together, so that they fit in one message. floon keeps them in its data
folder, readable by the user only, for a week and 1 GB in all. The prompt
names their paths first, as a file dropped into the terminal would be, so
every agent can read them. Only paired devices of the owner bring files.

## Fast on a phone

Every byte is decrypted in JavaScript, so a client asks only for what it
shows, while it shows it:

- A conversation starts with its last 200 entries and grows; earlier ones
  come a page at a time as the user scrolls back.
- A tool's images are named, not sent, until one is shown.
- The saved sessions are sent only while the app lists them.

The app's own parts (navigation, lists, storage) are described in
[its repository](https://github.com/floon-dev/floon-mobile/blob/main/docs/development.md).
