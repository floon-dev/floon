# Panels

What stands beside the terminals: the projects, the files, git, databases, and
what plugins show. Each sidebar has as many **areas** as the user wants, one
below the other, each in a frame of its own, and each area has one **panel** or
several as its **tabs**. What is always to be seen gets an area, what is only
looked at now and then a tab.

```
╭ Files ─ Git ⌄ ──────── ↕  ›  × ╮
│ ⌕ Search files                 │
╰────────────────────────────────╯
╭ CI ⌄ ─────────────────────── × ╮
│ ⑂ main                         │
╰────────────────────────────────╯
```

## How it works

- **The sign behind the names lists all panels,** by name, with a search. Where
  a panel is alone, its name does too. A click, or Enter, opens one as the last
  tab there; **+ New area**, a button of the lit row and the key `+`, opens it in
  an area below. One with a check mark is open, and is shown where it is: only
  dragging moves a panel. In an empty sidebar it does come over.
- **A press on a tab shows it,** and gives it the keys. The cross closes the tab
  that shows, the middle button any. The next one shows then, or the last.
- **A panel is dragged by its name.** Among other names it goes between them, on
  the middle of an area behind its last tab, and near the top or bottom of one
  it gets an area of its own there. Where it would go is lit meanwhile. Esc
  leaves everything where it was.
- **"Use layout in all projects"**, below the list, gives every project what
  shows: the areas, their tabs and heights, and what is folded. From then on
  each changes on its own again. A message says so and offers **Undo**. With one
  project, or while panels are searched, it is not there.
- **Tabs without room for their name** are counted before the sign, as `+2`, and
  are in the list. The first ones keep their place, and the one that shows
  always has its name. Before one goes, the buttons move together, and the
  panel's own give way, but for the last.
- **The line between two areas is dragged** to make one higher and the other
  lower. The others stay as they are.
- **Every panel can be closed,** the last one too. A sidebar without any folds
  to a strip and never vanishes: a panel is let go there, and a click or the
  key opens it, empty, with a button to open a panel.
- **The agents waiting for the user are always at the bottom left,** in a frame
  of their own below the panels, whichever these are. It is one line high while
  none or one waits, grows to five, then scrolls. A click goes to the agent.
  While the left sidebar is folded, its strip has a dot there, with how many
  wait.
- **The panel with the keys has a lit frame.** A click in a panel gives it
  them: the arrows move, Enter opens, Esc goes back to the terminal. A click on
  a tab among the projects goes there, so its terminal has the keys at once.
- **A list's scrollbar is the frame's right line,** heavier where the list is.
  It has the frame's colour, or a lit frame would seem to have a gap there.
- **Ctrl+Shift+←, → and ↑** fold and unfold the left sidebar, the right one and
  both.
- **Each project has its own arrangement:** which panels show, where, how high,
  and which sidebars are folded. How wide the sidebars are is the same for all.
  A project the user was not in before starts with what shows, so nothing
  jumps. A new floon has the projects on the left and the files on the right.

## Why this way

- **A list of all, and tabs for those the user picked.** Five names fill a
  sidebar, and thirty plugins have more than five panels. So nothing becomes a
  tab by itself. Letters or icons for all would have to be learned; a name is
  read. The list is as good with six as with sixty, and takes no room while it
  is closed.
- **The list has one sign and one text in a row.** Icons for floon's own panels
  beside letters for the plugins', and words for where each is open, made it hard
  to read. A plugin is only named where its panel's name does not say why it was
  found, or two are called the same.
- **Another tab shows at once.** Only a new area slides in: what stays in its
  place should not move.
- **Opening never closes.** What was there is still a tab, or keeps its area:
  nobody has to remember what to bring back.
- **One frame for each area.** With several panels in one frame only a thin
  line tells them apart. All frames begin and end where the terminal's does.
- **One panel is in one place.** There are never two of the same, so opening
  one that shows moves it, and nothing has to be kept in step.
- **The waiting agents are not a panel.** They are of all projects, and what
  the user must not miss cannot be closed or moved away. Their list grows only
  as far as every panel above it keeps its place, and is left out in a window
  too low for a panel and the list.
- **What is opened from elsewhere,** such as from the list of plugins or a mark,
  gets an area of its own below the others on the right, as long as each keeps
  ten rows. Else it is a tab of the lowest: nothing gets so low that it is of no
  use. By hand the user may go down to five.
- **Heights are shares, not rows.** So an arrangement fits every window. Areas
  that do not fit into a low window are left out there, from the bottom, and
  are back once there is room.
- **A panel of a plugin that is off keeps its place** for when it is on again;
  meanwhile the tab beside it shows. That of a removed one goes.

## Where it lives

| Part | What it knows |
|---|---|
| `crates/model/src/panels.rs` | Which areas there are, their tabs and which of them shows, for each project, and how opening, moving and closing change that. No screen, no mouse |
| `view.open_panel`, `view.close_panel`, `view.resize_panels`, `view.set_sidebar` | The same as commands: another interface arranges panels its own way |
| `crates/tui/src/panels/` | From an arrangement and a window to rectangles (`place.rs`), which names have room (`tabs.rs`), and from a pointer to where a dragged panel goes (`drop.rs`). It draws nothing |
| `crates/tui/src/views/panels/` | The frames, the list and the dragged panel. `content.rs` is the only place that knows what each panel shows |
| `crates/tui/src/views/inbox.rs` | The list of waiting agents, and its mark on the folded strip. How high it is, `place.rs` says |
| `crates/tui/src/app/panels.rs` | What a click, a key and a drag do |

A new panel of floon's own is a new `Panel` in the model and its line in
`content.rs`. One of a plugin needs neither: it is a `[[views]]` with
`place = "panel"` in the plugin's manifest.
