---
name: update-pictures
description: Retakes the pictures of floon (website start page, plugin pages, sharing pictures, READMEs of floon and floon-mobile) after its interface or the phone app changed, with the same invented data and the same shots. Use when pictures or screenshots of floon are outdated, or a new one is needed.
---

# Update the pictures of floon

How everything works is in `website/screenshots/README.md`: read it first.
This is the order to go in.

1. **See what is outdated.** Look at the pictures as they are and at what
   changed since: `git log` of `crates/tui`, of `floon-mobile/src`, of each
   plugin. Every picture that shows floon's window is outdated when the
   frame, the sidebars or the bottom bar changed. Leave what still is right:
   icons, the balloon, the banner of the GitHub organization
   (`floon-dev/.github`, `profile/banner.webp`).
2. **Take them again,** the same data and the same shots, with
   `website/screenshots/sets/*.sh`. The installed floon is the one shown:
   it should be the released one. Sets can run side by side, two at a time.
3. **Look at each picture,** at full size: does it show the same as before,
   did every click land, is anything cut off, is there a name or a path of
   this computer in it? Correct the cells in the set's script, not the
   picture.
4. **Cut and draw:** `crop.py`, `keep-plugin.sh`, `og.sh`, `readme.sh`.
   Correct sizes and descriptions in `website/src/images.json`.
5. **Check:** `floon plugin check` in each plugin's folder (through
   `cli.sh`), and the pages with `./preview.py`, wide and at phone width.
6. **Show the user** the preview and say what is new and what stayed.
   Commit, publish and release only when they say so: the plugins first,
   then the website (README, "Publishing them"). Say which pictures they
   have to upload on GitHub by hand.

Rules:

- Never the user's floon, sessions or repositories: only the stages.
  Stop only what the scripts started.
- Only invented data. Nothing asks a real API or uses anyone's quota.
- Leave the stages when done: small corrections often follow.
- A change to a set, a cut or a size changes the README, too.
