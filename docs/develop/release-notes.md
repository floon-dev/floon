# Release notes

For whoever makes a release, of floon or of its app. The notes are written
once, on GitHub, and read in two places: there, and word for word on
[floon.dev/changelog](https://floon.dev/changelog). So they are for people who
use floon, not for those who build it.

## When

1. Write them before the release, from what changed since the last one:
   `git log <last tag>..HEAD`. Read the changes, not only their subjects.
2. Show them to the user together with the version, and release once they
   agree.
3. floon: put them into `docs/release-notes/X.Y.Z.md`, in the commit that
   raises the version. `scripts/release-notes.sh vX.Y.Z` checks them and shows
   what GitHub will. Without them the release stops before it builds.

   The app: give them to `gh release create` with `--notes-file notes.md`.

Every release gets notes, also the smallest: one line is enough.

Notes can be changed at any time, on GitHub, with
`gh release edit vX.Y.Z --notes-file notes.md`. The website follows within
minutes for floon (`.github/workflows/notes.yml`). For the app, and for releases
older than that workflow, it follows when it next looks, which can take hours:
`gh workflow run pages.yml --ref main` does it at once.

## How they are written

```markdown
- **Panels your way:** split each sidebar into areas, and drag panels where you want them
- **Jump to your prompts:** Ctrl+↑ and Ctrl+↓ go to the prompt before or after. On macOS it is Alt+Shift+↑ and ↓
- **Fixed:** a tab opened for a game came back as an empty shell when floon started again
- **For plugins:** lists can open days and cards, and stay at their end like a chat
- Works with app 0.2.0 and newer
```

- **One line for each thing a user notices,** the most important first. Leave
  out what nobody sees: refactoring, tests, docs, pictures, the website.
- **A few words in bold, then what it does for the user** and how to get to it,
  with the real names of buttons and keys. Not how it was built.
- **Short:** one or two sentences. Six lines are many, except for a large
  release.
- **One fix in each line,** as a whole sentence: what went wrong, and when.
- **Say what somebody has to do** or will miss after the update, if anything.
- **The exact version, where another one is needed:** "Needs floon 0.6.0", not
  "a floon newer than 0.5.2".
- **Each platform and agent** it works with, where not all of them do.
- No headings, no lists in lists, no pictures, no "various improvements", no
  names of files, types or commits.

What stands at the end is for GitHub alone:

- floon: a link to all commits, "Full changelog". The script adds it. Keep it
  when you change notes on GitHub.
- The app: how to install it, after an empty line:
  ``Install `floon-X.Y.Z.apk` over an earlier version: it is signed with the same key.``

These beginnings mean something to the changelog:

| A line begins with | It is shown |
|---|---|
| `**Fixed:**` | under "Fixed". Say what went wrong for the user |
| `**For plugins:**`, `**For apps:**` | under "For developers" |
| `Works with app …`, `Works with floon …` | on GitHub alone |
| anything else | as what is new |

A large release can have a picture there: its name goes into `PICTURES` in
`website/releases.py`.

## Plugins

The changelog names a plugin once, when it comes to the
[list](https://github.com/floon-dev/plugins), with the `description` of its
`plugin.toml`. So that sentence is its release note: see
[the guide](plugins.md). New versions of a plugin are not named.
