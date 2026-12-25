# Known bugs

Found while testing floon 0.1.29 before the move to a service, and left
as they were, so that floon behaves the same before and after it. To fix
once the move is done.

- [ ] **Devices dialog:** after a device is allowed, it goes back to
  "Connecting to…" until closed. The invite is gone by the time the device
  asks, so `adding` is never cleared (`crates/tui/src/app/phone.rs`,
  `on_devices`).
- [ ] **A question answered at once is refused** with "The agent no longer
  asks this". floon reads it off the screen first, and a moment later from
  the session, by another id (`agents::asked`, `agent_input.rs`).
- [ ] **The app keeps redrawing** after an agent has answered, about 35
  times a second with nothing moving, also when opened again. Cause not
  found; cancelling the pulse of `StatusDot` does not stop it.
- [ ] **The app's open conversation does not say that the phone was
  removed;** only the list shows "Offline".
- [ ] **A pairing link used within milliseconds is not answered:** it shows
  before the relay has the invite, and a device that asks sooner waits in
  vain. Nobody scans that fast, but `crates/guest/tests/pair_floon.rs`
  fails with it now and then on a busy computer.
- [x] **A key within about 1 ms of changing panes goes to the pane
  before.** Fixed with the move, by `Command::Settle`: an interface
  that asked for another pane waits for the answer before it sends keys.
- [x] **A terminal in a folder whose name is not UTF-8** kept the workspace
  from being saved. Its folder now counts as the nearest above it.
