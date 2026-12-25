# Known bugs

Found while testing floon 0.1.29 around its move to a service. All are
fixed; new ones go on top, open.

- [x] **Devices dialog:** after a device was allowed, it went back to
  "Connecting to…" until closed. It now shows the devices.
- [x] **A question answered at once was refused** with "The agent no longer
  asks this". floon reads it off the screen first, and a moment later from
  the session, by another id: either now answers it
  (`agents::asked_each_way`).
- [x] **The app kept redrawing** after an agent had answered, about 40
  times a second with nothing moving. Legend List moved a short
  conversation by half a point and back, for ever: a row measures a pixel
  taller or shorter depending on where it is, and the space above it
  followed. Patched in the app (`patches/@legendapp+list+3.9.4.patch`);
  3.10.0 has it too.
- [x] **The app's open conversation did not say that its machine was out of
  reach,** as when the phone was removed. It says "Offline" under its name.
- [x] **A pairing link used within milliseconds was not answered:** it
  showed before the relay had the invite. It now shows once the relay does.
- [x] **A key within about 1 ms of changing panes goes to the pane
  before.** Fixed with the move, by `Command::Settle`: an interface
  that asked for another pane waits for the answer before it sends keys.
- [x] **A terminal in a folder whose name is not UTF-8** kept the workspace
  from being saved. Its folder now counts as the nearest above it.
