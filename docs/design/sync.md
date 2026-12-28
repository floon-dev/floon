# Syncing agent sessions

You work with an agent on your laptop, continue on your desktop at home,
and go back to the laptop in the office. Each time the session is where you
left it. [Sharing](sharing.md) lets people into a session where it runs;
sync lets it run somewhere else.

It is private: one person, their own computers. For a team it is
[planned](../roadmap.md#sync), and the format is ready for it.

## Decisions

| Question | Decided |
|---|---|
| What syncs | The agent session only: its conversation and its own files. Never the code |
| The code | Is git's job: commit and push it. floon records the branch and commit, and says when they differ |
| Where it is kept | The project's own git remote, under refs that clones don't fetch. No extra service |
| Who can read it | Only your paired computers: it is encrypted |
| Two computers that both went on | The session splits into two versions; nothing is lost |
| Turned on | Per project, with a per-session override |
| Agents | Claude Code, Codex, OpenCode and Antigravity |

- **Session**: one agent conversation, with a sync id of its own that it
  keeps across computers and versions.
- **Version**: one line of a session. It moves with you between your
  computers; where two went on at once, there are two.
- **Sync**: upload the new part of a version, or download it.
- **Continue**: open a version on this computer and run its agent.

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
  one back. Versions come back byte for byte.
- **Every change must restore exactly.** Taking images out, or any
  change to a line, is done only when putting it back gives the same
  bytes. Otherwise the line stays as it is.
- **Background and quiet.** Syncing never blocks typing or the agent,
  and never asks for a password or a key touch. A failed sync retries
  and shows a small mark; it doesn't interrupt.

## The parts

| Part | What it does |
|---|---|
| `crates/sync` | The format: pieces, images, compression, encryption, manifests. No git and no IO; tested on its own |
| `crates/engine/src/syncing` | When to sync, the versions of each project, where two split, the push queue |
| `crates/engine/src/agents` | Per agent: export a session as files, import it for a folder |
| `crates/engine/src/git/local_copy.rs` | floon's bare repository per remote: write, push, list, fetch, without prompts |
| `crates/remote`, `crates/guest` | Pairing two computers, which hands over the sync key |

Only floon's own interface has the right to sync: phones and guests can
neither ask for it nor are told of it.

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
to list sessions.

**floon never writes into an agent's shared database.** It writes a
session's own files (Antigravity's database per conversation is one),
or uses the agent's own import:

| Agent | Export | Import (continue) |
|---|---|---|
| Claude Code | The session's file and folder | Written to the folder for this project, file dates set to now (Claude deletes sessions untouched for 30 days) |
| Codex | The rollout file, under its own name | In place of the copy here, else into the folder of the day it started; Codex indexes it itself on resume. |
| OpenCode | `opencode session export --standalone <id>` | `opencode session import --standalone --directory <folder>`. It refuses an id it has (and still exits with 0), so the copy here is deleted first. |
| Antigravity | The conversation's own database, copied with `VACUUM INTO` (it runs in WAL mode), and its `brain/<id>/` folder | In place of the copy here, without the old `-wal` and `-shm`; Antigravity indexes it itself on resume. |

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
How both behave when the recorded folder is missing is
[untested](../roadmap.md#sync).

## What a version holds

`sync::Version`: whose it is, the computer that synced it last, the agent
and its session, the title, when, and the code at that moment: the branch,
its commit, and whether that was on the remote. `from` is the version and
sync it split from, if it did.

## Where it is kept

Each version is a ref in the project's remote, one ref per version, all
names in lower case (macOS and Windows don't tell `a` from `A` in ref
files):

```text
refs/floon/me/<person>/<session>/<version>
```

- Normal clones and fetches take only branches and tags, so these refs
  stay out of everyone's way. Hosts don't show them as branches.
- One ref per version, so that computers rarely push to the same one.
- Each sync is a new commit on the version's ref. The ref's history is
  the session's history; earlier points are free to continue from.
- A project is recognised by its remote's host, owner and name, so
  `git@github.com:a/b` and `https://github.com/a/b.git` are the same
  project, in whatever folder it is checked out.
- The remote is the one the current branch tracks, else `origin`. A
  project without a remote does not sync, nor one whose host refuses
  floon's commits.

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
  2.1 MB in the measurement below) at a hundred times the time.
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

- Names are keyed hashes of the content (BLAKE2b with a key derived from
  the sync key). Git shows file names to the host, and a plain hash would
  let it confirm that a known file or image is in a session.

### Encryption

- All of a version is encrypted, pieces, images, manifest and the
  version's own data, with XChaCha20-Poly1305 and a key of the user's own (*the
  sync key*).
- A piece's or image's key and nonce are derived from the sync key and
  its name, so the same content gives the same encrypted object and is
  stored once, in every version. Each is bound to its kind and name as
  associated data, so the host can't pass one off as another.
- The manifest and the version change with every sync: encrypted with
  a random nonce, and bound to their ref and version, so the host can't
  move them to another.
- The sync key is made by the first computer, and given to the others
  when they are paired: a computer pairs like a phone, with the
  same kind of link, from *Connect › Add a computer* on one to *Connect*
  on the other. It is
  kept in a file only the user can read (`sync/identity` in floon's data
  folder).
- Piece sizes stay visible to the host. For conversations this tells
  little.

## Syncing

- **Saved** after each turn the agent finished: floon cuts and
  compresses from the first changed piece, writes the new objects and
  the commit in its local copy, and puts the ref in the **push
  queue**. That is local, beside the engine's loop.
- **Pushed** from the queue in one `git push` for all refs waiting: at
  most every 2 minutes per repository, and at once when a pane closes,
  its agent has been idle for a minute, floon quits, or on *Sync now*.
  GitHub recommends no more than about 6 pushes a minute per
  repository.
- **The queue** is kept on disk, with a lock, as all of a project's
  floons share floon's local copy. A ref leaves it only once its push
  is confirmed, so a crash or a closed lid loses nothing; it goes out
  the next time.
- **Pushes are plain, never forced.** floon pushes only `refs/floon/*`,
  never a branch.
- **Refused pushes**: a host that refuses a push is shown with its reason,
  and the push is not retried.
- **Down**: `ls-remote` as above. Commits come for refs that changed;
  content only on continue.
- **Not pushed code**: when the code isn't on the remote yet
  (uncommitted changes, or commits not pushed), the sync goes ahead and
  the pane's sync mark says so.

### One version, two computers

- Each computer remembers the last commit it synced of a version.
- If the remote's is newer, the pane says *Newer on desktop*: close it, and
  continue the newer one from the project's sessions.
- If both added turns, the push is refused, as it is never forced. floon
  keeps the other computer's turns in the version and pushes this
  computer's as a new one, *from* the point where they split.
- A session the agent deleted on one computer (Claude does after 30 days)
  is not deleted in the sync.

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
- **Packing reads the whole session**: 2 s and 1.3 GB of memory for the 760
  MB session, on a background worker. In the engine, a sync after a turn of
  a 416 MB Claude Code session takes 1.3 s and stores only what changed; a
  136 KB Codex session 86 ms. It runs beside the engine's loop, so nothing
  waits for it.
- **Listing** is one `git ls-remote` per remote, for floon's refs only.
- **Continuing** downloads only what this computer doesn't have; usually
  the last few pieces.
- A piece is at most 4 MB, far under any host's limits on object size
  (GitHub refuses objects over 100 MB, pushes over 2 GB).

## Security

- Neither the host nor anyone with the repository can read a version; only
  the user's paired computers have the sync key. Losing all of them loses
  the versions.
- Removing a computer cuts its access to floon at once, but cannot take
  back the sync key it was given.
- **What was pushed stays.** floon has no way to delete a synced version
  yet, and a host can keep pushed objects even once their ref is gone.
- floon only pushes `refs/floon/*`, never forced, and only from its own
  repository. It never pushes a branch and never asks for credentials.
