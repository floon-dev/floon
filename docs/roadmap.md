# Roadmap

What is not built yet, by area. Nothing here is promised, and the order
within an area is not a plan. Once built, a line moves into the page that
describes it.

## Plugins

Plugins [run](develop/plugins.md), hear what happens, have commands and
settings, show panels, pages, marks and questions, come from a folder, a git
address or the public list, and are found and managed in the Plugins dialog.
Next ([design](design/plugins.md#to-come)):

- New versions that ask for no more listed without waiting for a person.
- Markdown and a board with columns in what plugins show, web pages, themes,
  and asking plugins before something happens, as plugins need them.

## Themes

floon follows the terminal's colours, so it has every theme the terminal has.
Themes of its own can be [added](design/themes.md#adding-a-theme); it comes
with none. Should it get some, a list to choose from in the window comes with
them.

## Several interfaces at once

- **Terminal sizes:** a terminal has one size and one scroll position for
  all, and only the window's view is saved. Two of the owner's interfaces
  that show the same terminal need a rule.
- **Others' sessions:** the screens watched are those the last interface
  asked for.
- **Tables:** once one interface submitted changes, others that show the
  table are told that the changes are no longer held, not that the rows are
  others now.
- **Files:** reading and saving a file's contents, for interfaces with an
  editor of their own.
- **Screenshots:** only floon's own interface can show their pictures.

## Devices and the app

- iOS: a release, and notifications through Apple's push service.
- A pairing link scanned with the camera app opens floon's app.
- A device that may only watch.
- Keeping a laptop awake while an agent works.
- An app lock with fingerprint or face.
- Web apps that ask for HTTP credentials, or are served only over TLS with
  a local certificate.

## Sharing

- Who wrote a prompt or answer, shown in the conversation.
- Who looks at a session, and who is typing.
- A list of colleagues to share with again without a code.
- Web apps on `https` for a guest's floon.

## Sync

- **Team:** a session readable by everyone with access to the repository,
  under `refs/floon/team/…` and never on a public one. Each person continues
  in a version of their own. Secrets are taken out first, as far as floon
  finds them, and so is what only the first account can use (below).
- **Hand off:** in a live share, a guest is given the session to continue
  on their computer, over the share's connection, without git.
- Deleting synced versions. A host can keep what was pushed even then.
- A new sync key for all of the user's computers, after removing one.
- Working in another computer's sessions from the terminal, as the phone
  does.
- A warning when the session still runs on another computer.
- Another repository for a project's sessions, for hosts that refuse
  floon's commits.
- The app lists synced versions and continues one on a computer.
- To test on two real computers: how Codex and Antigravity behave when the
  folder recorded in a session is missing.

### What was tested for teams

In December 2026, on copies of real sessions, each resumed with a question
about its earlier turns:

| Test | Claude Code | Codex | OpenCode | Antigravity |
|---|---|---|---|---|
| Moved to another folder, under a new id where needed | Continues | Continues | Continues | Continues |
| Another person's account named in the file | Not checked by it | Not checked by it | None in the file | None found |
| What only the first account can read made invalid | Continues | **Refused** (`invalid_encrypted_content`) | Continues, with the model used | Can't be told apart by name |
| The same, with that part left out | | Continues | Continues | |

So a session can go to a colleague once Codex's encrypted reasoning
(`encrypted_content`) is left out, and OpenCode's (`reasoning.encrypted`),
which likely fails the same way with OpenAI's models. The agent loses the
hidden reasoning of earlier turns, not the conversation. Still to test with
a second real account: all four, end to end.

The code has one place for each of the differences, and nothing written
ahead: who a version is for (`syncing/audience.rs`), what is left out
(`agents::portable`), and what a version is apart from where it is kept
(`syncing/content.rs`).
