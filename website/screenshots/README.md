# The website's screenshots

The pictures in `website/img` are cut from screenshots of a real floon:
the build in `target/debug`, in a terminal (Ptyxis) on a hidden display
(Xvfb), with its own home folder in `stage/`. Nothing here touches the
installed floon or its saved workspace. `stage/` is not in git.

Needs: `Xvfb`, `ptyxis`, Python 3 with Pillow, `node`, and the agents
that are to be shown (`claude`, `codex`, `agy`, `opencode`).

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

- `og.sh` draws `og.html` into `website/img/og.jpg`, the picture that
  links to floon.dev show where they are shared. Run it again when the
  headline or `hero.webp` changes.
- `plugin-og.py` draws a plugin's `og-image.png`, the picture that links to
  its page show, into the plugin's folder. Run it again when its name,
  description, icon or pictures change.
- `readme.sh` draws `readme-floon.html` and `readme-mobile.html` into the
  pictures of the two READMEs, and `social-mobile.html` into the one that
  links to the floon-mobile repo show. Run it again, for both, when `hero.webp`,
  the phone's pictures or the balloon change.
- `icons.sh` draws `website/favicon.svg` as `favicon.ico`, for browsers
  that take no SVG. Run it again when the favicon changes. The home
  screen icon comes from `website/art`.
- `make-sessions.py` holds a few short Claude Code conversations in the
  shop and dates them back, for the session picker.
- `make-repos.py` also gives the shop a small SQLite database
  (`data/shop.sqlite`) and the `.env` that names it, for the Database
  tool, and two branches beside the one worked on, for the list of
  branches. `make-repos.py --database` writes the database alone anew;
  floon has to start again to read it.
- `make-devices.py` gives the staged floon a phone and a computer that
  are paired, with made-up keys, for the Devices dialog; `--none` takes
  them away. Run it while floon is not running.
- `theme-shot.sh <palette> <dark|light> <name>` takes a picture in
  another color scheme of the terminal.
- `relay.py` runs floon and types what `keys.py` sends; `enter.sh` is
  what the terminal starts; `env.sh` holds the paths.

## Good to know

- The agents in the stage are your own, with your own logins. `claude`
  and `agy` (Antigravity) are wrappers in `stage/bin`, `codex` and
  `opencode` are links to the real programs. Their folders in the staged
  home are links to the real ones (`~/.claude`, `~/.codex`, `~/.gemini`
  with Antigravity's, and OpenCode's folders under `~/.config`,
  `~/.local/share`, `~/.local/state` and `~/.cache`), so the sessions
  are saved there, under the stage's paths.
- Start each agent, give it its task and take the picture while it works.
  `stage/claude-settings.json` keeps the agents to the Edit tool, so that
  their changes show as colored diffs.
- Name a Claude Code session when it starts (`claude -n 'discount code
  form'`), not with `/rename` and `/clear`: `/clear` begins a new session,
  and with two agents in one folder floon then showed one's name on the
  other's tab.
  `"spinnerTipsEnabled": false` in `stage/claude-settings.json` keeps the
  "Tip:" lines away. Claude Code's start banner (version, model, plan)
  stays at the top of its pane until the conversation fills the pane:
  in `hero-now` two questions and their answers fill it, and the frame
  is taken right after the third prompt, before the first tool line.
- The screenshots panel only lists pictures written to
  `stage/home/Pictures` while floon runs: `make-shots.py <folder>` draws
  six plain grey stand-ins with a picture sign and "takes" them there.
  This terminal shows no images, so floon draws the small pictures in
  rough blocks; `crop.py` then puts the pictures themselves
  (`shots/1.png` …) in their place, as a terminal that shows images does.
  The site shows no picture of that panel at present (`PASTE` in
  `crop.py` is empty).
- The Devices dialog is the one picture whose content is changed after
  its capture: `make-devices.py` makes up a phone and a computer, so
  neither is connected. `RETYPE` in `crop.py` draws them as connected, as
  floon shows it: a filled dot, and "Connected" at the row's end.
  `shots/shop-pages` holds real screenshots of a demo shop that were
  tried first; they are not used.
- A desktop notification cannot be captured here: the hidden display has
  no notification service.

## The phone app's pictures

`phone/` keeps the screenshots of the phone app as an Android emulator
took them, 1080 x 2400; `crop.py` saves them smaller for the pages (its
`PHONE` list). They are not taken with the rig above. How they were made:

1. A staged floon as above, but under a home folder of its own with the
   demo projects in `~/Code`, since the app shows whole paths. Its
   `config.toml` names a relay on this computer (`[remote] relay =
   "ws://127.0.0.1:8797"`).
2. In `floon-mobile`: `npm run dev` starts that relay and the app on a
   running emulator (`emulator -avd <name> -no-window`).
3. Pair them: Devices in floon, Add your phone, copy the link; in the app
   Settings, Add machine, "Paste a pairing link instead".
4. Android's demo mode sets the clock to 9:41 and clears the status bar;
   the app runs in its light look.
5. Start the agents in floon and give them the prompts; take the pictures
   with `adb exec-out screencap -p`.

The agents are real, so every run reads a little differently. Look at
each picture for paths and names of this computer before keeping it.
