# The pictures of floon

Every picture of floon on the website, in the READMEs and on the plugins'
pages is made here: from the released floon, in a terminal (Ptyxis) on a
hidden display (Xvfb), with invented projects, sessions and answers. None
of it touches your floon, your agents' sessions or your accounts.

Needs: Linux with `Xvfb`, `ptyxis`, `google-chrome`, `node`, Python 3 with
Pillow, floon and Claude Code installed; for the phone also the Android
emulator, and `floon-mobile` beside this repository. The plugins lie in
`floon-plugins/` beside it, or where `PLUGINS_AT` says.

## All of them, step by step

    sets/website.sh                # and the other sets, see below
    ./crop.py --keep hero-now share git-history database-console \
      workspace-small q-ctt devices splits picker5
    ./crop.py --sheet              # cuts website/img, and a sheet to check
    ./keep-plugin.sh github-actions logbook prompt-history notes high-floon
    ./og.sh; ./readme.sh; ./readme.sh ../../../floon-mobile
    ./preview.py                   # the website with all of it, port 8137

Look at every picture before you keep it: at its content, at its edges,
and for names or paths of your computer. Those of `website/img` are in
git, so an old and a new one are easy to compare.

## The sets

A set is one stage and the pictures taken on it. Its script builds the
stage from nothing, does what the pictures need and takes them, into
`stage/sets/<set>/raw`: `<name>.png`, and `<name>.ruler.png` with numbers
for columns and rows. Sets have nothing in common and can run side by
side, two at a time; not `website` and `github-actions`, whose shops both
serve on port 3001.

| Set | Shows | Window | Taken |
|---|---|---|---|
| `website` | shop, api, docs, dotfiles: two agents work, one asks | 160×45, 110×42, 76×28, 95×45 | `hero-now`, `share`, `git-history`, `database-console`, `workspace-small`, `q-ctt`, `devices`, `splits`, `picker5` |
| `github-actions` | a commit whose tests failed, invented runs | 160×40 | `window` |
| `logbook` | an invented month of ten tasks | 144×36, 110×53 | `window`, `search`, `task` |
| `prompt-history` | a session of three days in the shop | 156×39 | `window`, `step`, `search` |
| `notes` | an agent beside the note it works with | 150×38 | `send`, `window`, `list` |
| `high-floon` | the game, held still in chosen scenes | 160×40, 100×42, 104×52 | `window`, `levels`, `friday`, `tokio`, `needs-you`, `title`, `square` |
| `phone` | the shop's agents, for the phone app | 160×42 | see below |

A part of a set can be taken alone where its script names parts:
`sets/website.sh sessions`, `sets/high-floon.sh square`.

**When floon's interface changed,** clicks may miss: they are cells, column
and row, in `sets/*.sh`. Take the picture before the click, find the cell
in its `.ruler.png` and correct it. `crop.py` (`CUTS`) and
`keep-plugin.sh` name the cells a picture is cut from.

**To try something by hand,** with the stage of a set running:

    export SET=website; source env.sh
    ./keys.py click 15 4 , wait 1 , text "npm test" , key enter
    ./shot.py look --ruler
    ./cli.sh plugin list           # floon's commands, in the stage
    ./stage.sh stop

## What is invented, and where

| File | Holds |
|---|---|
| `make-repos.py` | the projects with their history, branches and database |
| `make-sessions.py` | the agents' saved sessions |
| `make-state.py` | floon's projects, tabs, splits and panels |
| `make-devices.py` | a paired phone and computer |
| `stand-in.py` | what Claude Code answers: it asks this instead of the API, so nobody's account or quota is used, and it answers the same each time |
| `sets/<set>-work.py` | what a set has instead of the usual sessions |
| `sets/<set>-clean.py` | what is taken out of a set's pictures |
| `sets/high-floon-scene.ts` | the scene the game shows |

`prepare.sh` puts a stage together from these, `make-home.sh` its home
folder, `env.sh` says where each set's stage, display and port are.
It is always about four in the afternoon there. `stage/` is not in git.

One picture is changed after it was taken: the paired phone is made up,
so it never is connected. `RETYPE` in `crop.py` draws it as connected, as
floon shows it. A desktop notification cannot be taken: the hidden
display has none; the page draws them itself.

## The phone app

The three pictures in `phone/` (1080×2400) come from an Android emulator.
`crop.py` saves them smaller for the pages.

    emulator -avd <name> -no-window -read-only    # keeps nothing of it
    (cd ../../../floon-mobile && npx expo start --port 8082 --dev-client)
    sets/phone.sh; sets/phone.sh agents           # floon, its agents
    sets/phone.sh app; sets/phone.sh pair         # the app, and the two paired
    sets/phone.sh shot agents
    sets/phone.sh total
    ./phone.py tap "Agents, one needs you" , sleep 1.5 , tap "cart total, Ready" , sleep 4
    sets/phone.sh shot conversation

The emulator needs a development build of the app: the released one is
for phones alone (arm64). The code comes from the checkout, so check out
what is released. floon and the app meet at a relay on this computer
(`cargo build --release -p relay`).

`phone-webapp.png`, a web page in the app's browser, is from December 2026
and has no script: its page, an invented sales page, was not kept.

## Drawn from them

| Script | Draws | Again when |
|---|---|---|
| `og.sh` | `website/img/og.jpg`, for links to floon.dev | the headline, `hero.webp` or `phone-conversation.webp` changes |
| `readme.sh` | `assets/readme/floon.webp` | `hero.webp` changes |
| `readme.sh <floon-mobile>` | that README's picture, and `social.jpg` for links to its repository | the phone's pictures change |
| `plugin-og.py` | a plugin's `og-image.png` | its name, description, icon or pictures change; `keep-plugin.sh` runs it |
| `icons.sh` | `website/favicon.ico` | `favicon.svg` changes |

The balloon, the clouds and the home screen icon come from `website/art`.

`website/src/images.json` holds each picture's size, half its pixels, as
`crop.py` prints it, and its description for people who cannot see it.
Correct both when a picture shows something else than before.

## Publishing them

1. **Plugins:** a new version of each plugin whose pictures changed, and
   its entry in the list: the website shows the pictures of the commit
   the list names.
2. **Website:** a push to `main` that changes `website/` publishes it, and
   reads the list again.
3. **By hand on GitHub,** in each repository's settings under Social
   preview: `website/img/og.jpg` for floon, `assets/readme/social.jpg` for
   floon-mobile, `og-image.png` for a plugin.

## Also here

- `theme-shot.sh <palette> <dark|light> <name>` takes a picture in another
  color scheme of the terminal.
- `make-shots.py` and `PASTE` in `crop.py` are for a picture of the
  screenshots panel, which no page shows at present.
