# Phone, sharing and servers

Your agents run on one computer. You can reach them from your phone, let a colleague
in, or move them to a server that never sleeps.

![The window for connecting a phone or another computer](../../website/img/devices.webp)

For all of this floon has to be running. To keep it running while its window is
closed, run it in the background:

```sh
floon service install
```

## Your phone

With the [Android app](https://floon.dev/download) you read along, answer your agents
and start new ones, from anywhere. It also opens the web app you are working on, as it
runs on your computer.

1. Press <kbd>Alt+P</kbd> and choose **Add a phone**.
2. Scan the code with the app.
3. Compare the digits on both screens, then allow the phone.

There is no account and no port to open. A phone you lost is removed in the same
window, and is locked out at once.

## Share a session

Right-click an agent's terminal, choose **Share…** and send the link, or let your
colleague scan the code. They join with the app or their own floon, and nobody gets in
before you allow it.

- **They see this one session, live.** Not your files, your other sessions or a plain
  terminal.
- **They write only if you let them,** one person at a time. You can take it back at
  any moment.

> [!NOTE]
> Whoever writes to your agent can have it run commands on your computer. Let only
> people write whom you trust with that.

## Your other computers

Start a session on one computer and continue it on another. Press <kbd>Alt+P</kbd>,
choose **Add a computer**, and turn on **Sync agent sessions** in the settings of the
project.

The sessions travel through the project's own git remote, encrypted so that only your
computers can read them. Your code doesn't travel along: commit and push it as usual.

## A server

On a server, your agents keep working while your own computer is off. Install floon
there, keep it running and pair your phone:

```sh
curl -fsSL https://floon.dev/install | bash
floon service install
floon device add
```

To see the whole workspace, connect with `ssh` and run `floon`. Closing it again leaves
everything running.
