# The website's screenshots

The pictures in `website/img` are cut from screenshots of a real floon:
the build in `target/debug`, in a terminal (Ptyxis) on a hidden display
(Xvfb), with its own home folder in `stage/`. Nothing here touches the
installed floon or its saved workspace. `stage/` is not in git.

Needs: `Xvfb`, `ptyxis`, Python 3 with Pillow, `node`, and the agents
that are to be shown (`claude`, `codex`, `gemini`, `opencode`).

## Taking a picture again

    cargo build                    # the floon that is shown
    ./make-repos.py                # the projects: shop, api, docs, dotfiles
    ./make-state.py                # floon's projects, tabs and splits
    ./stage.sh start 160 45        # hidden display, terminal, floon
    ./keys.py click 15 4 , wait 1  # use floon: text, keys, mouse
    ./shot.py name --ruler         # stage/raw/name.png, and one with
                                   # column and row numbers
    ./stage.sh stop

    ./crop.py --keep name          # keeps it: captures/name.webp
    ./crop.py --sheet              # cuts website/img/*.webp, and a sheet
                                   # of all cuts to check them

`captures/` holds the whole terminal of the captures that pictures are cut
from, at full size: a picture can be cut differently, or another part
shown, without taking it again. A capture that no picture uses does not
stay; it is taken again when it is needed. Look at a capture before
keeping it: the folder is in git, and the agents in the stage run with
your own logins.

`crop.py` lists which picture is cut from which capture in `captures/`, in
cells of the terminal. The page shows each picture at half its pixels; the sizes it
prints go into the `width` and `height` of the `<img>`.

## What else is here

- `og.sh` draws `og.html` into `website/img/og.png`, the picture that
  links to floon.dev show where they are shared. Run it again when the
  headline or `hero.webp` changes.
- `icons.sh` draws `website/favicon.svg` as `favicon.ico` and
  `apple-touch-icon.png`, for browsers and phones that take no SVG. Run
  it again when the favicon changes.
- `make-sessions.py` holds a few short Claude Code conversations in the
  shop and dates them back, for the session picker.
- `theme-shot.sh <palette> <dark|light> <name>` takes a picture in
  another color scheme of the terminal.
- `relay.py` runs floon and types what `keys.py` sends; `enter.sh` is
  what the terminal starts; `env.sh` holds the paths.

## Good to know

- The agents in the stage are your own, with your own logins. `claude`
  and `gemini` are wrappers in `stage/bin`, `codex` and `opencode` are
  links to the real programs. Their folders in the staged home are links
  to the real ones (`~/.claude`, `~/.codex`, `~/.gemini`, and OpenCode's
  folders under `~/.config`, `~/.local/share`, `~/.local/state` and
  `~/.cache`), so the sessions are saved there, under the stage's paths.
- Gemini CLI drops a session that never got an answer, and floon then
  no longer lists it.
- Start each agent, give it its task and take the picture while it works.
  `stage/claude-settings.json` keeps the agents to the Edit tool, so that
  their changes show as colored diffs.
- The screenshots panel only lists pictures written to
  `stage/home/Pictures` while floon runs: `make-shots.py <folder>` draws
  six plain grey stand-ins with a picture sign and "takes" them there.
  This terminal shows no images, so floon draws the small pictures in
  rough blocks; `crop.py` then puts the pictures themselves
  (`shots/1.png` …) in their place, as a terminal that shows images does.
  It is one of two pictures that are put together: in the hero, the
  pane of Claude Code shows the conversation of a few seconds before
  (`hero-01`) above one short edit (`SPLICES` in `crop.py`).
  `shots/shop-pages` holds real screenshots of a demo shop that were
  tried first; they are not used.
- A desktop notification cannot be captured here: the hidden display has
  no notification service.
