# Syncing agent sessions

How you continue an agent session on another computer: your own, or a
colleague's. The concept, the decisions, the format that keeps large
sessions fast, what was tested, and the order it is built in. It builds
on [sharing.md](sharing.md) (live sessions with guests) and
[remote.md](remote.md) (keys, pairing, the relay).

Sharing lets people into a session where it runs. Sync lets the
session run somewhere else.

## The use cases

1. **Me, between my computers.** I work with Claude Code on my laptop,
   continue on my desktop at home, and back on the laptop in the
   office. Each time the session is where I left it.
2. **My team.** I sync a session to the team. Anyone on the team
   continues it on their own computer, each in their own version. They
   can continue from each other's versions too.
3. **A colleague in my share.** Alex joined my session live. I hand it
   over: Alex continues it on their computer, and my floon can close.

The three are one thing: *continue a session from some point, on this
computer*. Case 1 continues your own version, 2 and 3 start a new
version from someone else's.

## Scope

The first release is **private sync**: one person, their own computers.
*Team* and *Hand off* come later, when someone needs them, on the same
base. That base is shaped for all three from the start, where changing
it later would mean migrating what is already on remotes:

| Prepared now | Why |
|---|---|
| Ref layout `refs/floon/me/…`, with `refs/floon/team/…` reserved | Refs on remotes can't be renamed cheaply |
| `Version` with `person` and `from` | Private sync needs them already: two computers that both went on split into two versions |
| A format version number, and encryption as a setting of each version | Team versions add "not encrypted", not a new format |
| Each agent's export and import, with the portable copy as a step that changes nothing yet | Team fills in that step, per agent, without reworking the agents |
| A version sent as a stream of pieces, not tied to git | Hand off sends the same stream over the share's link |

Not in the first release: the *Team* mode and its interface, redaction,
the public check, portable copies, hand off, and the test with a second
account. The sections below describe all three; those parts are marked
*(later)*.

## Decisions

| Question | Decided |
|---|---|
| What syncs | The agent session only: its conversation and its own files. Never the code |
| The code | Is git's job. Commit and push, then the other side checks out the branch. floon records the branch and commit and helps check it out |
| Where it is kept | The project's own git remote, under refs that clones don't fetch. No extra service. Another repository is a setting |
| Who sees it | *Private*: encrypted for my computers. *Team* (later): readable by everyone with access to the repo, redacted first, never on a public repo |
| Several people continue | Each person has their own version. Nobody writes to another's, so there are no conflicts |
| One person, two computers | One version, synced back and forth. If both continued without syncing, it splits into two versions; nothing is lost |
| Someone else's version (later) | Continued from a *portable copy*: the agent's files without what only the first account can use |
| When it syncs | Saved after each finished turn; pushed in batches, at once when the pane closes or idles |
| Turned on | Per project, with a per-session override |
| Live hand-off (later) | Sent directly over the share's encrypted link, no git needed |
| Agents | Claude Code, Codex, OpenCode and Antigravity |

## Words

- **Session**: one agent conversation, as floon knows it, with its own
  sync id. It keeps that id across computers and versions.
- **Version**: one line of a session, of one person. My version moves
  with me between my computers. A new version starts *from* a point of
  another: a version and a turn.
- **Sync**: upload the new part of my version, or download the new part
  of any version.
- **Continue**: open a version on this computer and run its agent.
  Continuing someone else's version starts my own.
- **Portable copy**: a version as another person's agent can continue
  it (see *The agents*).
- **Hand off**: in a live share, give a guest the session to continue
  on their computer.

## Principles

- **Fast however large.** A sync after a turn sends only what the turn
  added. A session is cut into pieces that never change once full, so
  a 200 MB session sends kilobytes per turn (see *Size and speed*).
- **Git does the transport.** floon writes git objects and pushes refs,
  with the user's git and the user's credentials. git sends only
  missing objects and works with every host.
- **floon never touches your checkout's git.** It keeps its own bare
  repository per remote. Your `.git`, its config, your branches and
  your working tree stay as they are. Checking out a branch is
  offered, never done on its own.
- **The agent's own files, changed as little as possible.** Each
  agent's part of floon knows where its sessions are and how to bring
  one back. My own versions come back byte for byte. A portable copy
  leaves out only what tests showed another account can't use.
- **Every change must restore exactly.** Taking images out, or any
  change to a line, is done only when putting it back gives the same
  bytes. Otherwise the line stays as it is.
- **Background and quiet.** Syncing never blocks typing or the agent,
  and never asks for a password or a key touch. A failed sync retries
  and shows a small mark; it doesn't interrupt.

## The parts

| Part | What it adds |
|---|---|
| `model` | A pane's sync: its session sync id, mode (off, private, team), version, last synced point |
| `protocol` | Commands to set sync, continue a version, hand off; events with versions to continue |
| `engine` | When to sync, versions per project, divergence, the push queue |
| `engine/src/agents/*` | Per agent: where its sessions are, export a session as files, import files for a folder, make a portable copy |
| `sync` (new crate) | The format: pieces, images, compression, encryption, redaction, manifests. No git, no IO beyond what it is given; tested on its own |
| `engine/src/git` | floon's bare repository per remote: write objects, push, fetch, list refs, without prompts |
| `remote`, `guest` | Hand off: send a version over a share's link |
| `tui` | Sync in the pane menu and header, synced versions in the project's sessions, the Continue dialog, *Devices* |
| `floon-mobile` | Later: see synced versions, start a continue on a computer |

## The agents

How each agent keeps its sessions, checked in December 2026 (Claude
Code, Codex CLI 0.177, OpenCode 2.5, Antigravity CLI):

| Agent | Where | Format |
|---|---|---|
| Claude Code | `~/.claude/projects/<folder with / as ->/<id>.jsonl`, and a folder `<id>/` (tool results, subagents, title) | One JSONL file per session, appended to |
| Codex | `~/.codex/sessions/<y>/<m>/<d>/rollout-<time>-<id>.jsonl`, plus SQLite indexes (`state_*.sqlite`, `thread_history_*.sqlite`) | JSONL per session; Codex is moving history into SQLite (`codex migrate-rollouts`) |
| OpenCode | `~/.local/share/opencode/opencode.db`, all sessions in one database | SQLite; its tables changed between versions |
| Antigravity | `~/.gemini/antigravity-cli/`: a database per conversation, a shared index, and `brain/<id>/` | SQLite and files |

**No places to configure.** Each agent has a fixed place and a variable
to move it: `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `XDG_DATA_HOME`. floon
reads them from the environment the agent runs in, as it already does
to list sessions. A per-agent folder in the settings covers anything
unusual.

**floon never writes into an agent's shared database.** It writes a
session's own files (Antigravity's database per conversation is one),
or uses the agent's own import:

| Agent | Export | Import (continue) | Portable copy leaves out |
|---|---|---|---|
| Claude Code | The session's file and folder | Written to the folder for this project, file dates set to now (Claude deletes sessions untouched for 30 days) | Nothing so far (see *Tested*) |
| Codex | The rollout file, under its own name | In place of the copy here, else into the folder of the day it started; Codex indexes it itself on resume. Someone else's (later): under a new id | `encrypted_content` of reasoning items |
| OpenCode | `opencode session export --standalone <id>` | `opencode session import --standalone --directory <folder>`. It refuses an id it has (and still exits with 0), so the copy here is deleted first. Someone else's (later): under new ids | `reasoning.encrypted` details |
| Antigravity | The conversation's own database, copied with `VACUUM INTO` (it runs in WAL mode), and its `brain/<id>/` folder | In place of the copy here, without the old `-wal` and `-shm`; Antigravity indexes it itself on resume. Someone else's (later): under a new id, replaced in its files at the same length | Nothing found to leave out (see *Tested*) |

A session's lines are not rewritten for the new folder. Agents find the
session by where floon puts it, and the new turn tells the agent its
folder. Rewriting would have to match whole paths inside JSON escapes
(`…/plain\n` is a path end), which the tests showed is easy to get
wrong.

Interactively, two agents keep the folder recorded in the session
when it exists (tested on one machine, where it does): Codex asks
whether to use the session's folder or the current one (*Use current
directory* is right; its `resume_cwd` setting can't be given on the
command line), and Antigravity runs its commands in the recorded
folder. Computers with the project at the same path are not affected.
Open: how both behave when the recorded folder is missing, on two real
computers.

### Tested

Run on this computer in December 2026, each on a copy of a real
session, resumed non-interactively with one question about its earlier
turns:

| Test | Claude Code | Codex | OpenCode | Antigravity |
|---|---|---|---|---|
| Moved to another folder, under a new id where the agent needs one | Continues, remembers | Continues, remembers, indexes it | Imported with its own import, continues, remembers | Continues, remembers, indexes it |
| Another person's account named in the file (`session-owner`, `creator_account_id`) | Continues: not checked | Continues: not checked | No account in the file | No account found |
| What only the first account can read made invalid (a thinking signature; encrypted reasoning) | Continues: thinking of finished turns isn't sent again | **Refused** by the server: `invalid_encrypted_content` | Continues (its `reasoning.encrypted`, with the model it used) | Kept in binary steps; nothing to find by name |
| The same, with that part left out | | Continues, remembers | Continues, remembers | |

So syncing to the team can work: a portable copy without Codex's
encrypted reasoning continues on any account; the agent loses only the
hidden reasoning of earlier turns, not the conversation. OpenCode keeps
encrypted reasoning too; its model here ignored it when invalid, but
with OpenAI's models it likely fails like Codex, so its portable copy
leaves it out as well.

Still to test with a second real account (a colleague's): all four end
to end, OpenCode with an OpenAI model, and Antigravity, whose steps
can't be read by field name.

Step 1 (export and import) was then tested with all four agents: a
session exported, imported for another folder, continued (it remembered
a word from its first turn), and imported again over the copy there
(for Claude Code, that last part only in the unit tests).

Antigravity writes its own index row on resume, with the folder from
the conversation, so its own list shows a copy under the first folder.
floon starts it by id, so that doesn't matter to floon.

## The model

```text
Pane.sync         Sync { id: SessionSyncId, mode: Off | Private | Team,
                         version: VersionId, synced: Option<Point> }
Version           { id, session, person, from: Option<Point>,
                    agent, agent_session, title, branch, commit,
                    pushed: bool, turns, at }
Point             { version, turn }
```

- A session's versions are listed per project: mine first, then the
  team's, newest first.
- `branch`, `commit` and `pushed` describe the code at the last sync:
  the branch, its commit, and whether that commit was on the remote.
- `from` is where a version started. A first version has none.

## Where it is kept

Each version is a ref in the project's remote, one ref per version, all
names in lower case (macOS and Windows don't tell `a` from `A` in ref
files):

```text
refs/floon/me/<person>/<session>/<version>     private, encrypted
refs/floon/team/<session>/<version>            team, readable
```

- Normal clones and fetches take only branches and tags, so these refs
  stay out of everyone's way. Hosts don't show them as branches.
- One ref per version means people never push to the same ref, so
  their pushes never race. (Entire, which keeps agent transcripts in
  git, moved from one shared branch to a ref each for this reason.)
- Each sync is a new commit on the version's ref. The ref's history is
  the session's history; earlier points are free to continue from.
- A project is recognised by its remote's host, owner and name, so
  `git@github.com:a/b` and `https://github.com/a/b.git` are the same
  project, in whatever folder it is checked out.
- The remote is the one the current branch tracks, else `origin`. A
  setting allows another repository instead: for projects without a
  remote, for hosts whose push rules refuse floon's commits (GitLab
  applies them to every ref), or for a team that wants sessions kept
  apart.

### floon's local copy

Nothing to create: sessions go to the project's existing remote. To
send and fetch them, floon keeps a hidden local copy of that remote
per project, a bare repository in floon's data folder that fetches
only `refs/floon/*`. It never touches the project's folder or its
`.git`, so branches, the index and the working tree stay as they are.

- Listing uses `git ls-remote <remote> refs/floon/…`, with the prefix,
  so the host sends only these refs. Never while typing; on opening a
  project, every few minutes, and on opening the project's sessions.
- Fetching takes the commits and trees of changed refs; their blobs
  come when a version is continued, the missing ones in one request
  (`fetch --stdin` with their ids). A partial clone
  (`--filter=blob:none`) does this where the host supports it, else the
  ref is fetched whole. Both stay inside floon's local copy.
- git never fetches a missing object by itself (`GIT_NO_LAZY_FETCH`),
  and pushes are not thin (`--no-thin`): a thin pack reads the
  parent's blobs as bases for deltas, which the copy needn't have, and
  sealed objects make no deltas anyway.
- Tested on GitHub (December 2026, a private repository, over HTTPS):
  it takes `refs/floon/…` and serves them partly. 20 MB pushed in 6 to
  8 s; listing and fetching without blobs 1.7 s; the 21 blobs then in
  one request 2 s; a push after a turn 1.7 s; a push of a version that
  went on elsewhere refused, not overwritten. Run it again, also for
  other hosts, with the ignored test `a_real_host…` in
  `local_copy_tests.rs`.
- Every git call runs without prompts: `GIT_TERMINAL_PROMPT=0`,
  `GCM_INTERACTIVE=never`, and SSH with `BatchMode=yes` and a connect
  timeout. If a push needs a password or a key touch, it fails at once;
  floon then pushes only when the pane closes or on *Sync now*, and
  says why once.

## The format

A sync commit holds the Version (above) in its message, sealed and in
base64, so that listing versions needs only commits, and a tree:

```text
manifest         the session's files, each as its pieces and images
p/<name>         a piece of a file, compressed (and encrypted)
i/<name>         an image found in the conversation, as its bytes (encrypted)
```

Commits are by `floon <sync@floon.invalid>`: no one's name or address.

### Pieces

- floon cuts the agent's files into pieces of about 1 MB (at least
  256 KB, at most 4 MB) where a rolling hash of the content says so
  (content-defined chunking), at the next line end. A database export
  is cut the same way.
- Unchanged pieces have the same name and the same git object, so they
  are never uploaded again; git sends only the new ones.
- Growing changes only the last piece. If an agent rewrites part of its
  file, the cuts after the change fall in the same places, and only the
  changed pieces are new.
- Each piece is compressed with zstd, level 3: a turn's pieces take
  milliseconds. Level 19 made the text a fifth smaller (2.7 MB to
  2.1 MB in the measurement below) at a hundred times the time; floon
  may recompress full pieces at a higher level later, in the background.
- Where two versions split (*One version, two computers*), the point is
  the last line they share, which the pieces show without reading
  every line.

### Images

Large sessions are large because of images: screenshots pasted in, and
images the agent read. They are kept in the conversation as base64,
often twice (in the message, and in the tool's result), and don't
compress.

- floon takes every base64 image out of the lines before cutting: a
  run of base64 in a JSON string (or after `base64,`) that decodes to a
  PNG, JPEG, GIF or WebP. The manifest notes where each was; restoring
  puts the same base64 back there. An image whose base64 wouldn't come
  back exactly stays in the line. This works alike for every agent.
- So an image costs its real size (a quarter less than base64), once
  per session however often it appears, and once in the repository for
  all sessions and versions that have it.
- Images are not compressed again; they already are.

### Names

- In team versions, a piece or image is named by the hash of its
  content.
- In *private* versions, names are keyed hashes (BLAKE2b with a key
  derived from the sync key). Git shows file names to the host, and a
  plain hash would let it confirm that a known file or image is in my
  session.

### Encryption

- *Private* versions are encrypted, pieces, images, manifest and
  version alike, with XChaCha20-Poly1305 and a key of my own (*the
  sync key*).
- A piece's or image's key and nonce are derived from the sync key and
  its name, so the same content gives the same encrypted object and is
  stored once, in every version. Each is bound to its kind and name as
  associated data, so the host can't pass one off as another.
- The manifest and the version change with every sync: encrypted with
  a random nonce, and bound to their ref and version, so the host can't
  move them to another.
- The sync key is made by my first computer, and given to my other
  computers when I pair them: a computer pairs like a phone, with the
  same kind of link, in *Devices › Add a computer* (see step 4). The computer paired keeps the
  floon it paired with (`guest/paired.json`), with its key, to reach it
  again: working in its sessions from here will. The guest's side hands
  the sync key to whoever keeps it (`KeepSyncKey`), so it doesn't know
  where sync keeps it.
- Piece sizes stay visible to the host. For conversations this tells
  little; padding pieces is possible later if it matters.

### Team versions (later)

Before a team push, floon prepares the version:

- **The portable copy** (see *The agents*).
- **Redaction**: secrets in the lines are replaced with
  `[redacted: <kind>]`: known token shapes, credentials in URLs,
  connection strings, and long high-entropy strings. Only new lines are
  checked; earlier ones were. It is best effort, and images aren't
  checked; floon says both.
- **Never these files**, whatever an agent's folder holds:
  `.credentials.json`, `.env*`, `*.pem`, `*.key`, `auth.json`.
- **Never a public repository.** If the remote answers `ls-remote`
  without credentials, it is public, and *Team* isn't offered.
  *Private* still is: it is encrypted.
- **Told once**, the first time a session goes to the team: *Everyone
  with access to this repository can read it. Secrets are removed
  where floon finds them. Once pushed, it can't be fully taken back.*

## Syncing

- **Saved** after each turn the agent finished: floon cuts and
  compresses from the first changed piece, writes the new objects and
  the commit in its local copy, and puts the ref in the **push
  queue**. That is local and takes milliseconds.
- **Pushed** from the queue in one `git push` for all refs waiting: at
  most every 2 minutes per repository, and at once when a pane closes,
  its agent has been idle for a minute, floon quits, or on *Sync now*.
  GitHub recommends no more than about 6 pushes a minute per
  repository; a team stays well below that.
- **The queue** is kept on disk, with a lock, as all of a project's
  floons share floon's local copy. A ref leaves it only once its push
  is confirmed, so a crash or a closed lid loses nothing; it goes out
  the next time.
- **Pushes are plain, never forced.** floon pushes only `refs/floon/*`,
  never a branch.
- **Refused pushes**: a host rule or secret scanning that refuses a
  push is shown with its reason and not retried. A refused piece of a
  team version keeps that version from syncing until it is redacted or
  the version is moved to *Private*.
- **Down**: `ls-remote` as above. Commits come for refs that changed;
  content only on continue.
- **Not pushed code**: when the code isn't on the remote yet
  (uncommitted changes, or commits not pushed), the sync goes ahead and
  the pane header notes *Your changes aren't pushed. Others won't see
  them.*

### One version, two computers

- Each computer remembers the last commit it synced of my version.
- If the remote's is newer and this computer added nothing since, the
  session here is behind: the sidebar shows *Newer on desktop, 5 min
  ago*, and continuing takes the new part first.
- If both added turns, the push is refused (it isn't forced). floon
  keeps the other computer's turns in my version and pushes this
  computer's as a new version, *from* the point where they split:
  *This session went on on your desktop too. Both are kept.*
- When my computers are paired and both are on, continuing on one
  while the agent works on the other shows *Still running on desktop*
  first.
- A session the agent deleted on one computer (Claude does after 30
  days) is not deleted in the sync.

## Continuing

1. The project's sessions (its sessions button in the sidebar, and the
   new-tab picker) list the synced versions not open here, above the
   saved ones: title, computer, when, and *newer* where it is. The
   button counts them, and lights up while one is newer. This
   computer's own versions show only once newer elsewhere.
2. Choosing one opens *Continue*:
   - It shows the version's agent, computer and when. If its branch
     differs from this checkout's: *It was on `feature/x`. You're on
     `main`. Switch branches first for its code.* floon does not check
     out for you: the checkout stays the user's.
   - If the commit isn't on the remote: *Its code wasn't pushed. The
     code here may be behind.*
3. *Continue* downloads what is missing, restores the files through the
   agent's import, and opens a pane with the agent resumed. A version
   continued here before only gets what is new.

Continuing my own version keeps it. *(Later)* Continuing someone
else's starts mine from their latest turn, from its portable copy; it
syncs like any of mine, in the same mode as the one it came from.

## Hand off, in a live share (later)

- In the share's people, *Hand off to Alex*. floon sends the portable
  copy directly to Alex's floon over the share's link, in the same
  format, without git. Alex's floon offers *Continue*, as above.
- When Alex continued, my agent stops and my pane says *Alex continues
  this.* The share ends; my other guests are told so.
- Alex's version starts *from* mine and syncs in Alex's mode from
  then on.
- A guest in the app (on a phone) can't be handed a session.

## Size and speed

Measured in December 2026 on the largest session of each agent here,
with `cargo run --release -p sync --example measure` (the last 300 KB
taken as the last turn):

| Session | Size | First sync stores | Sync after a turn | Restore |
|---|---|---|---|---|
| Claude Code, the largest | 760 MB, 1051 distinct images | 186 MB, in 3 s | 102 KB (one piece) | 1 s, byte for byte |
| Claude Code | 372 MB | 97 MB, in 1 s | 323 KB (a piece and the turn's image) | 0.6 s |
| Codex | 417 KB | 30 KB | 53 KB | 1 ms |
| OpenCode (its export) | 33 KB | 7 KB | 7 KB | <1 ms |
| Antigravity (its database) | 832 KB | 62 KB | 97 KB | 3 ms |

- **Images** are most of a large session: the 760 MB session is 186 MB
  once its images are kept once, as bytes, and the text compressed.
- **The first sync** of such a session uploads that once. Most sessions
  are far smaller.
- **A sync after a turn** stores the grown last piece and the turn's new
  images: up to a piece's size compressed, usually tens to a hundred KB.
- **Packing reads the whole session**: 2 s and 1.3 GB of memory for the
  760 MB session, on a background worker. In the engine, a sync after
  a turn of a 416 MB Claude Code session takes 1.3 s and stores only
  what changed; a 136 KB Codex session 86 ms. Reading only what was
  added to a file that only grows would make large sessions cheap
  too, if checking that nothing before it changed stays exact.
- **Listing** is one `git ls-remote` per remote, for floon's refs only.
- **Continuing** downloads only what this computer doesn't have; on my
  own computers usually the last few pieces.
- A piece is at most 4 MB, far under any host's limits on object size
  (GitHub refuses objects over 100 MB, pushes over 2 GB).

## The interfaces

- **Pane menu**: *Sync…*, or *Sync now* and *Stop
  syncing*; once Team comes, *Sync: Off · Private · Team*.
- **Project settings**: *Sync agent sessions*, the project's default.
  A session turned off on its own stays off.
- **Pane header** (the tab, for a tab's only pane): a sync button once
  a session syncs, lit while syncing or newer elsewhere, a warning
  mark when a sync failed. Hover says why; a click retries. A failed
  one shows the *not pushed* note. *Newer on …* when the session went
  on on another computer: close it, then continue the newer one.
- **Sessions**: synced versions in the project's sessions, as above.
- **Devices** (the status bar): the user's own phones and computers,
  listed by kind. *Add your phone* shows the code the app scans. *Add a
  computer* shows this computer's link to paste on the other, and takes
  the other's link: whichever starts, the two pair, and show the same
  code to compare. Sharing with other people is not here: *Share* is on
  the session, and *Join* in the status bar.
- Sync is set in floon's own interface only, the project's default
  too: the commands are refused from phones, other devices and guests,
  and its events go only to local clients. The phone shows no sync.

## Security

- *Private* versions can't be read by the host or by anyone with the
  repository; only my paired computers have the sync key. Losing all
  of them loses those versions.
- Team versions are as private as the repository, redacted as far as
  floon finds secrets, and never on a public one.
- **Deleting is not erasing.** Deleting a version deletes its ref, and
  floon keeps a list of deleted versions so that none of my computers
  pushes it again. But a host can keep pushed objects, reachable by
  their id: GitHub does, even through forks, until its support removes
  them. Others may have fetched it. floon says so on *Delete*, and
  before the first team sync.
- floon only pushes `refs/floon/*`, never forced, and only from its own
  repository. It never pushes a branch and never asks for credentials.
- Sync commits are signed when the user signs their commits, as far as
  that works without a prompt.

## Order

Each step is tested on its own before the next.

0. **Can it work across computers and people** (done, see *Tested*).

### First release: private sync

1. **The agents** (`engine/src/agents`): one interface for all four:
   find a session, export it as files, import it for a folder, and the
   portable copy as a step that changes nothing yet. Tested on fixtures,
   then by resuming real copied sessions.
2. **The format** (`sync` crate): pieces, images, compression, names,
   encryption, manifest, format version; a version written and restored
   byte for byte, tampering refused. Measured on large real sessions.
3. **floon's local copy** (`engine/src/git/local_copy.rs`): commits
   without a working tree (`git fast-import`), the push queue, push,
   list, fetch, read, without prompts. Tested against a local bare
   remote, then a private test repository on GitHub. The transport
   interface comes with step 5, where the engine uses it.
4. **Me and my computers** (`sync/src/identity.rs`,
   `store/src/sync_identity.rs`, `remote`, `guest`): my person id and
   sync key in one file only I can read (`sync/identity`), made by my
   first computer; each computer's own id (`sync/computer`), never
   shared. A computer pairs like a phone, with the same link: Noise
   over the relay with the link's secret, the same 6 digits on both.
   Its floon says it syncs; once I allow it, it becomes one of the
   other floon's devices and is also given my person id and sync key.
   *Remove* cuts its access at once but can't take the key back; a new
   key for all my computers comes later. Tested end to end with a relay
   and two floons, including coming back as a device.
5. **The sync engine** (`engine/src/syncing`): a turn is finished when
   a pane's agent stops working on its session; then export, pack,
   commit, queue, on one background worker. Pushed at once the first
   time, then after a quiet minute or at most every 2 minutes, at once
   when the agent ends, and when floon quits (waited for up to 15 s).
   Versions listed every 5 minutes, *newer* where another computer
   synced since. Continuing pushes this computer's turns first. When
   both went on, the remote's version stays and this computer's turns
   go on in a new one, *from* where they split. A refused push is kept
   with its reason and not retried. What this computer syncs is in
   `sync/sessions.json`, shared by its floons under a lock. Tested with
   two computers on one machine and a local remote, and with real
   sessions of all four agents, restored byte for byte. Turning sync on
   comes with the pane menu in step 6.
6. **Protocol and interface** (`model`, `protocol`, `tui`): the pane
   menu, the header, synced versions in the project's sessions, the
   Continue dialog, the project's default, and *Devices* for phones and
   computers, with pasting its link on the other computer. Protocol
   revision 11. Tested with two floons on one machine and a local
   remote, with all four agents: synced, continued on the other, went
   on there, shown *newer* back on the first and continued again; each
   remembered the other's turns. Two computers going on at once were
   kept apart, as above. Open: Codex and Antigravity keep the folder
   recorded in the session (see *The agents*).

### Seams for later

One pipeline: export, portable copy, redact, pack, seal, send. Team and
Hand off add to it at four places and change nothing that exists:

| Seam | First release | Later | In the code |
|---|---|---|---|
| Audience: ref prefix and sealing | *Private*: encrypted, `refs/floon/me/…` | *Team*: redacted, readable, `refs/floon/team/…` | `syncing/audience.rs`; `Me` names a version's audience; `SyncMode` adds `Team` |
| The agent's portable copy | Unchanged files | Leaves out what only the first account can read | `agents::portable` |
| Transport | The git remote, through floon's local copy | The share's link, for Hand off | `syncing/content.rs` holds what a version is, apart from `work.rs`, which keeps it in the local copy |
| `Version { person, from }` | My versions, and two computers that went on | A version from someone else's | `sync::Version` |

No code for Team or Hand off is written before they are built.

### Later, on the same base

7. **Team**: the portable copy per agent, tested with a second real
   account (all four agents, OpenCode with an OpenAI model); redaction,
   the public check, secret scanning on a test repository; team
   versions, continuing someone else's. Tested with a colleague.
8. **Hand off** in a live share.

## Later

- **Working in another computer's sessions from my terminal**, as the
  phone does: a paired floon is already one of that floon's devices
  and connects back without the code; what's missing is the interface,
  its sessions listed and opened in a pane.
- A new sync key for all my computers, after removing one.
- The app lists synced versions and continues one on a computer.
- Tidying: delete old versions, or ones not continued for a while.
- A version handed to one person without a live share, encrypted to
  them.
- Moving a live share's guests to the new owner on hand-off.
- A zstd dictionary trained on agent lines, if small syncs need it.
- Padding piece sizes in *private* versions.
