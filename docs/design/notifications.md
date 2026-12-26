# Notifications on the phone

An agent that needs you, or that finished a turn of at least ten seconds,
becomes a push to your phone (`agent.attention` in the
[protocol](../develop/protocol.md)). Neither the relay nor Google can read
it.

## When

A device is told when its person may see the session, and

- its app is not open: a device says whether its app is in the background,
  and one that is connected and not away shows it already;
- nobody is at the computer: every interface says how its window is used,
  and while one has the focus and was used in the last two minutes, no
  phone is notified. The window keeps the focus when the user walks away,
  so the focus alone does not count.

A guest is told only of sessions shared with them.

## How it travels

1. floon words the notification as its interface does (`building-floon
   needs you`, the project and what it asks), seals it to the device's
   key and hands it to the relay with the device's push address
   (`crates/remote/src/push.rs`). The seal is made from a key for it
   alone and from floon's own key: the relay, which knows the device's
   key, can neither read a notification nor make one.
2. The relay sends it through Google's push service (FCM) as a data
   message, to devices the floon allows, at most 30 at once and one more
   every 20 seconds (`crates/relay/src/fcm.rs`). It holds the key of the
   service account that may send for the app's Firebase project, which
   cannot ship in an open-source program: `floon-relay --fcm-key`.
3. A task of the app opens it on the phone and shows it, also when the
   app does not run (`src/phone/notifications.ts` in the app). Google
   sees an encrypted blob.

Tapping it opens that agent.
