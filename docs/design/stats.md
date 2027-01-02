# Counting

floon counts how often it was installed and opened, and which plugins of the
public list were installed. It does not know who: nothing it sends says whose
numbers they are, or that two of them are from the same person.

The terminal and the Android app count the same way and report to the same
server, `stats.floon.dev`, which shows its numbers to floon's makers alone.

## What is sent

```json
{
  "app": "terminal",
  "version": "0.7.0",
  "os": "linux",
  "source": "install-command",
  "events": [
    { "name": "installed", "count": 1 },
    { "name": "opened", "value": "day", "count": 1 },
    { "name": "plugin.installed", "value": "notes", "count": 1 }
  ]
}
```

| Event | When | Value |
|---|---|---|
| `installed` | Once. Not where floon was used before it counted | |
| `opened` | The first time floon is open, in a window or as a service, in a day, a week and a month, in UTC | `day`, `week` or `month` |
| `plugin.installed` | A plugin of the public list is added. Not an update | Its id |

Never sent: an id of the person or the computer, prompts, files, projects,
paths, keys, and plugins that are not in the public list, whose ids the server
drops.

## Users without an id

Usually each install has an id, and the server counts how many it saw. Here
floon itself knows whether it was open today, this week or this month
already, and says so only the first time. Added up, `opened` with `month` is
how many installs were used in a month. What that gives up: whether the
same people come back, and whether those who do one thing also do another.

## Telling

floon counts unless told not to. It says so in one short line that leads to
floon.dev/privacy, which has the rest and how to turn it off:

- **The install command** says it once it is done. Nothing is sent before the
  user opens floon. Without a terminal, in scripts and images, it says and
  notes nothing.
- **`floon serve`** says it where it prints that it runs, if floon did not
  count there before. As a background service, that is in the system's log.
- **The app** says it on its first screen, before a computer is paired.
- **The window** says nothing. Whoever downloaded floon from GitHub finds it
  on the page, in the docs and in `floon --help`.

After its first start, floon sends nothing for 30 seconds, unless the install
command said it already; the app does the same.

`floon stats` shows the last report that was sent and the next one, word for
word. `floon stats off` turns it off, in the app *This phone* in the settings does.
What was not sent yet is forgotten. `FLOON_NO_STATS=1` and `DO_NOT_TRACK=1` do
it for one run, and `CI` too. Only builds of a release count, not those made
from the source.

## In floon

`crates/stats` holds the format and the `Counter`, which keeps
`stats.json` in floon's data folder. Reporting is in the background: nothing
waits for it, a server that does not answer is given up after three seconds,
and what did not arrive is sent the next time.

The app has the same in `src/phone/counting.ts` and `stats.ts`. Both test
that they write the same example. It does not count on iPhones: Apple asks
for consent first, even for anonymous numbers.

## The server

`floon-stats` (`crates/stats-server`) adds each report to the sums of its day
and forgets the report. A row is a day, app, version, system, source, event
and value, with a count.

| Address | For | What |
|---|---|---|
| `POST /v1/report` | The apps | Takes a report |
| `GET /dashboard` | floon's makers, with a password | All numbers |
| Any other | Who looks by | Leads to floon.dev |

- **Addresses** of senders are in memory for an hour at most, to limit
  reports, and wrong passwords, to 60 an hour from one address. They are never written down; the
  web server in front must keep no log either.
- **Only what it knows is kept:** an event, a value or a plugin that is not on
  its list is left out.
- Anyone can send a report, so the numbers can be inflated, within that
  limit. They are good for a trend, not for a proof.

It is run like the relay, behind a web server with TLS:

```sh
floon-stats --listen 127.0.0.1:8090 --behind-proxy \
  --data /var/lib/floon-stats/numbers.sqlite --password-file /etc/floon-stats/password
```

The database is all there is to back up, with `sqlite3 numbers.sqlite
".backup copy.sqlite"`: the newest numbers may still be in a file beside it.

The dashboard is `crates/stats-server/src/page`: the server puts the counts of each
day into it, and its script draws them. It loads nothing from elsewhere.

## Counting something new

An event is a name, a value from a fixed list and a count. For a new one, add
its name to `EventName` and the values it may have to `Event::is_right`, say on
[floon.dev/privacy](https://floon.dev/privacy) that it is counted, and count
it where it happens. The server's database stays as it is. The server goes
first: an older one leaves out what it does not know.
