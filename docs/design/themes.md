# Themes

Out of the box floon has no colours of its own for the ground and the text:
it takes them from the terminal, dark or light, follows them while it runs,
and adds an accent and a few hues that read on both. In `config.toml` that
is `theme = "terminal"`, under `[ui]`. Other themes bring all their colours,
so that floon looks the same in every terminal.

## A few colours, the rest is mixed

A theme says what cannot be worked out: text, background, the four colours
that mean something, and the 16 that programs in a terminal use. Borders,
quiet text, chosen rows, dialogs and buttons are mixed from those, in the
same way as from the terminal's. So a theme is a file of some twenty lines,
and what is new in floon fits all themes without touching one.

Projects and charts keep floon's hues in every theme, in a tone that reads
on its ground: they tell things apart, and were measured for the colour
blind.

## Painted last

Views leave the ground and plain text to the terminal, and programs in
floon's terminals ask for "red" or "the background". When a frame is
finished, a theme gives its own colours to all of that at once
(`Theme::paint`). No view knows whether a theme is on. Exact colours a
program chose stay as they are. The cursor gets the colour of the text, as
the terminal's own may not show on the theme's ground.

What floon cannot paint is the edge some terminals leave around the
characters: it keeps the terminal's colour.

## Adding a theme

1. Write `crates/tui/themes/<name>.toml`:

   ```toml
   name = "My theme"        # as people read it

   [dark]                   # [light] too, or only that
   foreground = "#e0e0e0"
   background = "#102030"
   accent = "#80c0ff"       # what is chosen or has the keys
   busy = "#80d080"         # a program runs
   attention = "#e0a060"    # something needs the user
   danger = "#e08080"
   # ignored = "#b0a070"    # files git ignores; a soft amber if not said
   terminal = [             # black, red, green, yellow, blue, magenta, cyan, white
     "#203040", "#e08080", "#80d080", "#e0d080", "#80a0e0", "#c090e0", "#80d0d0", "#c0c0c0",
     "#506070", "#f0a0a0", "#a0e0a0", "#f0e0a0", "#a0c0f0", "#d0b0f0", "#a0e0e0", "#ffffff",
   ]
   ```

   With both, the theme is dark or light as the terminal is.
2. List it in `BUILT_IN` in `crates/tui/src/theme/scheme.rs`.
3. `cargo test -p tui theme` checks that it is complete and reads well.

## To come

- Themes to choose from in the window, each shown as the user goes through
  the list.
- Programs in floon's terminals learning whether the theme is dark or light.
- Themes of the user's own, and from others: the same file, from somewhere
  else than the program.
