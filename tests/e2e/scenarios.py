"""What a user does in floon, in a real terminal. Each scenario is a floon of
its own, or two; none needs an agent signed in, a phone or a database server."""

import fcntl
import json
import os
import pty
import signal
import struct
import subprocess
import termios
import threading
import time
import zlib

from floon import BINARY, Floon
from services import Relay

LEFT, MIDDLE, RIGHT = (0, 30), (30, 112), (112, 150)
SEED = """\
git init -q -b main . && git config user.email t@example.com && git config user.name Test
echo one > a.txt; mkdir src; echo hi > src/main.rs; git add .; git commit -qm 'First commit'
echo two >> a.txt; printf 'DB_CONNECTION=sqlite\\nDB_DATABASE=shop.sqlite\\n' > .env
sqlite3 shop.sqlite "create table users(id integer primary key, name text, email text);
insert into users(name, email) values('Ana', 'ana@example.com'), ('Ben', 'ben@example.com');"
"""


def open_floon(name, **options):
    floon = Floon(name, **options)
    floon.shell(SEED)
    try:
        floon.start()
        floon.see("No agent needs you", "project$", "main")
    except BaseException:
        floon.stop()
        raise
    return floon


def workspace():
    """Tabs, splits, typing, a second window, quitting and coming back."""
    with open_floon("workspace") as f:
        f.run("echo typed-$((40+2))")
        f.see("typed-42")
        f.key("M-r")
        f.until(lambda: screen_has(f, "project$", 2), "a split")
        f.run("echo right-$((1+1))")
        f.see("right-2")
        f.key("M-Left")
        f.run("echo left-$((1+2))")
        f.see("left-3")
        # Typed in the same instant as the move: it goes to the pane moved to.
        for n in range(1, 7):
            side, to = (("C", (74, 118)) if n % 2 else ("D", (30, 74)))
            f.type(f"\x1b[1;3{side}: at-{n}\r")
            f.wait_at(f": at-{n}", within=to)
        f.key("M-n")
        f.see("New terminal")
        f.key("Enter")
        f.see("2 tabs") if f.find("2 tabs") else f.wait_at("2 project")
        f.run("echo second-tab")
        f.key("C-Space")
        f.see("left-3")
        # A further window has a workspace of its own.
        f.start(window="second")
        f.see("No agent needs you", "project$", window="second")
        assert "left-3" not in f.screen("second")
        f.quit("second")
        # A program that runs is asked about.
        f.run("sleep 300")
        f.wait_at("sleep", within=LEFT)
        f.key("C-q")
        f.see("Quit floon?", "1 program is still running", "Click to open")
        f.key("Escape")
        f.gone("Quit floon?")
        # From another tab, the list leads to it.
        f.key("M-n")
        f.see("New terminal")
        f.key("Enter")
        f.gone("New terminal")
        f.run("echo else-$((40+2))")
        f.see("else-42")
        f.key("C-q")
        f.see("Quit floon?")
        f.key("Down", "Enter")
        f.gone("Quit floon?")
        f.gone("else-42")
        f.see("sleep 300")
        f.key("C-c")
        # Once what runs ended, the dialog says so.
        f.shell("mkfifo ../held")
        f.run("cat ../held")
        f.wait_at("cat", within=LEFT)
        f.key("C-q")
        f.see("1 program is still running")
        f.shell("echo > ../held")
        f.see("Nothing is running any more")
        f.key("Escape")
        f.gone("Quit floon?")
        f.run("sleep 300")
        f.wait_at("sleep", within=LEFT)
        f.quit()
        saved = json.loads((f.state / "state.json").read_text())
        assert len(json.dumps(saved)) > 100
        f.start()
        f.see("No agent needs you")
        f.until(lambda: screen_has(f, "project$", 2), "the split restored")
        f.wait_at("2 project")
        # Closing the terminal window saves as quitting does.
        f.kill()
        f.start()
        f.until(lambda: screen_has(f, "project$", 2), "restored after its window closed")


def screen_has(floon, text, times):
    return len(floon.find(text)) >= times


def files():
    """The tree, search, new, rename, delete, the editor, a project's folder."""
    with open_floon("files") as f:
        f.wait_at("shop.sqlite", within=RIGHT)
        f.shell("echo made > beside.txt")
        f.wait_at("beside.txt", within=RIGHT)
        f.click("Search files")
        f.type("main")
        f.wait_at("main.rs", within=RIGHT)
        f.key("Escape")
        f.wait_at("beside.txt", within=RIGHT)
        f.click("beside.txt", button=2, within=RIGHT)
        f.click("Rename…")
        retype(f, "renamed.txt")
        f.wait_at("renamed.txt", within=RIGHT)
        assert (f.project / "renamed.txt").read_text() == "made\n"
        f.click("renamed.txt", button=2, within=RIGHT)
        f.click("Delete…")
        f.see("Delete file?")
        f.key("Enter")
        f.until(lambda: not (f.project / "renamed.txt").exists(), "moved to the trash")
        f.click("a.txt", double=True, within=RIGHT)
        # Too narrow for nano's name: its keys tell it.
        f.see("^X", "two")
        f.key("C-x")
        f.gone("^X")
        # The menu offers the editor for a text, not for another file.
        f.shell("printf 'a\\0b' > data.bin")
        f.wait_at("data.bin", within=RIGHT)
        f.click("data.bin", button=2, within=RIGHT)
        f.see("Rename…", "Delete…")
        assert not f.find("Open in split")
        f.key("Escape")
        f.gone("Rename…")
        f.click("a.txt", button=2, within=RIGHT)
        f.click("Open in split")
        f.see("^X", "two")
        f.key("C-x")
        f.gone("^X")
        # A folder is found by a part of its name or by its path, or made.
        f.shell("mkdir -p ../other ../shoes/red && ln -s other ../linked")
        f.click("+", within=(18, 24))
        f.see("New project", "shoes")
        f.type("oes")
        f.gone("linked")
        f.see("shoes", "New folder")
        f.key("Tab")
        f.see("shoes/ ", "red")
        f.key("Escape")
        f.gone("New project")
        f.click("+", within=(18, 24))
        f.see("New project")
        f.type("brand new")
        f.see("New folder", "brand-new")
        assert not (f.dir / "brand-new").exists()
        f.key("Enter")
        f.wait_at("brand-new", within=LEFT)
        assert (f.dir / "brand-new").is_dir()
        # Each project has its open panels.
        f.see("Search files")
        f.panel("Database")
        f.see("Filter tables")
        f.click("1 project", within=LEFT)
        f.see("Search files")
        f.click("1 brand-new", within=LEFT)
        f.see("Filter tables")
        f.panel("Files", at="Database")
        f.see("Search files")
        f.click("+", within=(18, 24))
        f.see("New project")
        retype(f, str(f.dir / "other"))
        f.wait_at("other", within=LEFT)
        # Its settings say so too, and save nothing; then another folder.
        f.click("other", button=2, within=LEFT)
        f.click("Settings…")
        f.see("Project settings")
        f.key("Tab")
        retype(f, str(f.dir / "missing"))
        f.see("Project settings", "missing is not a f")
        retype(f, str(f.dir / "linked"))
        f.gone("Project settings")
        # Where a folder leads that is a link.
        x, y = f.wait_at("other", within=LEFT)
        time.sleep(1.5)
        f.mouse(35, x, y)
        f.see("linked → ")
        f.click("other", button=2, within=LEFT)
        f.click("Remove project")
        f.see("Remove project?")
        f.key("Enter")
        f.until(lambda: not f.find("other", LEFT), "the project removed")


def retype(floon, text):
    """Replaces what a field holds, then Enter."""
    floon.key("End")
    floon.tmux("send-keys", "-t", "main", "-N", 120, "BSpace")
    floon.type(text)
    floon.key("Enter")


def git():
    """Changes, the diff, a commit, a push, the history and a new branch."""
    with open_floon("git") as f:
        f.shell("git init -q --bare ../remote.git && git remote add origin ../remote.git"
                " && git push -qu origin main")
        f.panel("Git")
        f.wait_at("Changes 1 file", within=RIGHT)
        f.click("a.txt", double=True, within=RIGHT)
        f.see("Changes  3 files changed", "+1 −0", "+ two")
        f.key("Escape")
        f.gone("files changed")
        f.click("Commit message", within=RIGHT)
        f.type("Second commit")
        f.key("M-Enter")
        f.until(lambda: "Second commit" in f.shell("git log --oneline"), "committed")
        # The button, not the count of commits beside the branch.
        f.wait_at("↑1", within=RIGHT)
        f.click("↑ Push", within=RIGHT)
        f.see(" Push  to ", "Second commit")
        f.click(" Push ", nth=-1)
        f.until(lambda: "Second commit" in f.shell("git log --oneline origin/main"), "pushed")
        f.click("⑂ main", within=RIGHT)
        f.see("New branch")
        f.key("Escape")
        f.shell("git switch -qc side")
        f.wait_at("side", within=LEFT)


def database():
    """A table, read only until allowed; an edit held, undone, submitted; the
    console."""
    with open_floon("database") as f:
        value = "sqlite3 -cmd '.timeout 2000' shop.sqlite 'select name from users where id = 1'"
        f.panel("Database")
        f.click("users", double=True, within=RIGHT)
        f.see("Read only", "ana@example.com", "1–2 of 2")
        f.click("Read only")
        f.see("llow")
        f.key("Enter")
        f.gone("Read only")
        f.click("Ana", double=True)
        retype(f, "Anna")
        f.see("Anna", "1 row changed")
        assert f.shell(value) == "Ana\n", "held until submitted"
        # Closing its tab would lose the change: asked first.
        f.key("M-w")
        f.see("not submitted")
        f.key("Escape")
        f.click("Revert")
        f.gone("1 row changed")
        f.click("Ana", double=True)
        retype(f, "Anna")
        f.click("Submit")
        f.until(lambda: f.shell(value) == "Anna\n", "submitted")
        f.click("users", button=2, within=RIGHT)
        f.click("Table info")
        f.see("Size", "Indexes", "KB")
        f.key("Tab", "Enter")
        f.gone("Count exactly")
        f.key("Enter")
        f.gone("Indexes")
        f.click("shop.sqlite", button=2, within=RIGHT)
        f.click("Query console")
        f.see("3 ")
        f.type("select upper(email) as shouted from users")
        f.key("M-Enter")
        f.see("ANA@EXAMPLE.COM")
        # All at once, in one transaction, until one fails; shown as written.
        f.key("C-a", "BSpace")
        f.paste("update users\n  set name = 'One'\nwhere id = 1;\nupdate users set name = 'Two' where id = 2;\nselec;\nselect 4")
        f.click("Run all 4")
        f.see("Stopped: 2 of 4 ran, 1 failed, 1 not run", "2 rows not committed")
        f.key("Escape", "Home")
        f.see("BEGIN", "    set name = 'One'")
        f.click("Run all 4")
        f.see("Stopped: 2 of 4 ran, 1 failed, 1 not run", "4 rows not committed")
        f.gone("BEGIN")
        x, y = f.wait_at("Stopped:")
        for _ in range(12):
            f.mouse(64, x, y)
        f.see("BEGIN")
        assert f.shell(value) == "Anna\n", "not committed"
        f.click("Commit")
        f.until(lambda: f.shell(value) == "One\n", "committed")
        f.key("Escape")
        f.see("Alt+Enter run")
        f.key("C-a")
        f.see("Run 4 selected")
        # What ran goes, the text stays.
        f.click("Clear")
        f.gone("COMMIT")
        f.see("set name = 'One'")


def edits():
    """Rows changed, added and deleted, held until submitted: undone, kept
    while another tab shows, previewed, refused as a whole, made, and asked
    about before quitting."""
    with open_floon("edits") as f:
        names = "sqlite3 -cmd '.timeout 2000' shop.sqlite 'select group_concat(name) from (select name from users order by id)'"
        f.panel("Database")
        f.click("users", double=True, within=RIGHT)
        f.click("Read only")
        f.see("llow")
        f.key("Enter")
        f.gone("Read only")
        f.click("Ana", double=True)
        retype(f, "Anna")
        f.see("1 row changed")
        # Typed right after the row was added, without a wait between.
        f.key("Insert", "C", "l", "e", "o", "Enter")
        f.see("Cleo", "2 rows changed")
        f.click("Ben")
        f.key("Delete")
        f.see("3 rows changed")
        f.key("C-z")
        f.see("2 rows changed")
        f.click("1 project", within=MIDDLE)
        f.gone("rows changed")
        f.click("2 ▦ users", within=MIDDLE)
        f.see("Anna", "Cleo", "2 rows changed")
        f.click("Preview")
        f.see("In one transaction", "INSERT INTO", "UPDATE")
        f.key("Escape")
        f.gone("In one transaction")
        # Changed elsewhere meanwhile: none is made, all stay held.
        f.shell("sqlite3 shop.sqlite \"update users set name = 'Other' where id = 1\"")
        f.click("Submit")
        f.see("The row changed or is gone", "2 rows changed")
        assert f.shell(names) == "Other,Ben\n", "none made"
        f.shell("sqlite3 shop.sqlite \"update users set name = 'Ana' where id = 1\"")
        f.click("Submit")
        f.until(lambda: f.shell(names) == "Anna,Ben,Cleo\n", "both made")
        f.gone("rows changed")
        f.see("1–3 of 3")
        f.click("Ben")
        f.key("Delete")
        f.see("1 row changed")
        f.key("C-q")
        f.see("Quit floon?", "not submitted")
        f.key("Escape")
        f.gone("Quit floon?")
        f.click("Revert")
        f.gone("1 row changed")
        assert f.shell(names) == "Anna,Ben,Cleo\n"


def json_values():
    """JSON on one line, edited laid out: untouched it is no change, and set
    it is one line again."""
    with open_floon("json_values") as f:
        stored = json.dumps([{"cols": n, "rows": 1, "widget": f"widget-{n}", "settings": []} for n in range(1, 21)])
        f.shell(f"sqlite3 shop.sqlite \"create table boards(id integer primary key, layout text);\" "
                f"\"insert into boards(layout) values('{stored.replace(chr(34), chr(92) + chr(34))}')\"")
        value = "sqlite3 -cmd '.timeout 2000' shop.sqlite 'select layout from boards'"
        assert f.shell(value) == stored + "\n"
        f.panel("Database")
        f.click("boards", double=True, within=RIGHT)
        f.click("Read only")
        f.see("llow")
        f.key("Enter")
        f.gone("Read only")
        f.click('[{"cols"', double=True)
        f.see('"widget": "widget-1",', '"widget": "widget-3",', "Unchanged", f"{len(stored)} characters")
        # The wheel scrolls the text, not the rows behind it.
        x, y = f.wait_at('"widget": "widget-3",')
        for _ in range(8):
            f.mouse(65, x, y)
        f.see('"widget": "widget-6",')
        f.gone('"widget": "widget-1",')
        # The scrollbar, at the box's right edge, drags to the end and back.
        x, y = f.wait_at("Unchanged")
        x = f.wait_at("Set Alt+Enter")[0] + len("Set Alt+Enter ")
        top = f.wait_at("text · NULL allowed")[1] + 2
        f.mouse(0, x, y - 1)
        f.mouse(32, x, y + 5)
        f.see('"widget": "widget-20",')
        f.mouse(32, x, top - 5)
        f.mouse(0, x, top - 5, "m")
        f.see('"widget": "widget-1",')
        f.key("M-Enter")
        f.gone("Unchanged")
        assert not f.find("1 row changed"), "only looked at"
        f.click('[{"cols"', double=True)
        f.key("Down", "Down", "End", "BSpace")
        f.type("5")
        f.see("Not valid JSON")
        f.type(",")
        f.see("Edited")
        f.key("M-Enter")
        f.see("1 row changed")
        f.click("Submit")
        changed = stored.replace('"cols": 1,', '"cols": 15,', 1)
        f.until(lambda: f.shell(value) == changed + "\n", "submitted on one line")


def screenshots():
    """A screenshot taken shows, and a click pastes its path."""
    f = Floon("screenshots")
    f.shell(SEED)
    pictures = f.dir / "pictures"
    pictures.mkdir()
    f.config.write_text(f.config.read_text() + f'\n[screenshots]\nfolder = "{pictures}"\n')
    with f:
        f.start()
        f.see("No agent needs you", "project$")
        f.key("M-s")
        f.see("Screenshots you take show here")
        (pictures / "shot.png").write_bytes(png(64, 48))
        f.gone("Screenshots you take show here")
        # Drawn in the image's colour.
        f.until(lambda: "208;48;48" in f.tmux("capture-pane", "-pe", "-t", "main"), "the picture")
        assert not f.find("No preview")
        (pictures / "broken.png").write_bytes(b"no image")
        f.see("No preview")
        # The configuration applies while floon runs.
        f.config.write_text(f.config.read_text().replace('icons = "unicode"', 'icons = "unicode"\neditor = "cat"'))
        f.see("Configuration reloaded")
        # Another folder too: what is saved there is listed.
        others = f.dir / "others"
        others.mkdir()
        f.config.write_text(f.config.read_text().replace(str(pictures), str(others)))
        time.sleep(1)
        for shot in pictures.iterdir():
            shot.unlink()
        (others / "late.png").write_bytes(png(48, 64))
        f.wait_at("just now")


def resized():
    """What is typed while the window changes its size is read at once, not
    with the next key. In a terminal of its own, which says what is unread."""
    f = Floon("resized")
    size = lambda cols: fcntl.ioctl(outer, termios.TIOCSWINSZ, struct.pack("HHHH", 42, cols, 0, 0))
    unread = lambda: struct.unpack("i", fcntl.ioctl(inner, termios.FIONREAD, bytes(4)))[0]
    outer, inner = pty.openpty()
    size(150)
    window = subprocess.Popen([BINARY], env=f.env, cwd=f.project, stdin=inner, stdout=inner, stderr=inner,
                              start_new_session=True, preexec_fn=lambda: fcntl.ioctl(0, termios.TIOCSCTTY, 0))
    shown = bytearray()
    threading.Thread(target=lambda: [shown.extend(os.read(outer, 65536)) for _ in iter(int, 1)], daemon=True).start()
    try:
        f.until(lambda: b"No agent needs you" in shown, "floon")
        for turn in range(10):
            for step in range(50):
                size(150 - (turn + step) % 2)
            os.write(outer, b"a")
            f.until(lambda: not unread(), "what was typed is read", timeout=2)
    finally:
        window.terminate()
        window.wait(20)
        f.stop()


def updates():
    """Asked for, floon looks for a new version, and says what it found."""
    with open_floon("updates", env={"FLOON_NO_SELF_UPDATE": "1"}) as f:
        f.click("Check for updates")
        f.until(lambda: any(said in f.screen() for said in (
            "No update available", "self-update off", "Could not check")), "an answer", timeout=30)


def png(width, height):
    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))
    rows = b"".join(b"\0" + b"\xd0\x30\x30" * width for _ in range(height))
    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")


def start_stand_in(floon):
    """A shell floon takes for Claude Code: it echoes what it reads."""
    agent = floon.dir / "bin/claude"
    floon.shell(f"mkdir -p {agent.parent} && cp /bin/bash {agent}")
    floon.run(f"clear; ../bin/claude -c 'while read -r l; do [ \"$l\" = bye ] && exit; echo \"heard $l\"; done'")
    floon.see("Claude Code", timeout=15)


def sharing():
    """A session shared through the relay: joined, watched, written to, left."""
    with Relay("sharing") as relay, open_floon("owner", relay=relay.url) as owner, \
            open_floon("visitor", relay=relay.url) as visitor:
        start_stand_in(owner)
        owner.click("⚇")
        owner.see("Copy link", timeout=15)
        owner.key("c")
        owner.until(lambda: "://" in owner.copied(), "the link copied")
        visitor.click("Connect")
        visitor.see("Got a link?")
        # What is typed or pasted anywhere in the dialog is the link.
        visitor.type("no link")
        visitor.key("Enter")
        visitor.see("That isn't a link from floon")
        visitor.key("C-u")
        visitor.paste(owner.copied())
        visitor.see("A session someone shares with you", "Join")
        visitor.key("Enter")
        visitor.see("Join a shared session", "Your name")
        visitor.type("Vera")
        visitor.key("Enter")
        owner.see("Vera", timeout=15)
        owner.key("y")
        visitor.see("Ask to write", timeout=15)
        owner.key("Escape")
        owner.run("from the owner")
        visitor.see("heard from the owner")
        visitor.click("Ask to write")
        owner.see("Vera", "asks to write")
        owner.key("y")
        owner.click(" Let write ")
        visitor.see("Give back")
        owner.key("Escape")
        owner.gone("People")
        visitor.run("from the guest")
        owner.see("heard from the guest")
        visitor.click("Leave")
        visitor.gone("heard from the guest")


def devices():
    """Two computers pair through the relay; one is paused and removed."""
    with Relay("devices") as relay, open_floon("home", relay=relay.url) as home, \
            open_floon("away", relay=relay.url) as away:
        home.key("M-p")
        home.see("Your devices", "Add a phone", "Got a link?")
        home.key("Enter")
        home.see("Scan the code", "Copy link", timeout=15)
        home.key("Escape")
        home.see("Got a link?")
        home.click("Add a computer")
        home.see("open Connect and paste this link", "Copy link", timeout=15)
        home.click("Copy link")
        home.until(lambda: "://" in home.copied(), "the link copied")
        home.see("✓ Copied")
        # Pasted while one is added here: it is the other's link.
        away.key("M-p")
        away.key("Down", "Enter")
        away.see("open Connect and paste this link")
        away.paste(home.copied())
        away.see("Your other computer", "Pair")
        away.key("Enter")
        home.see("Allow", timeout=15)
        home.key("y")
        home.see("is paired")
        home.see("Computer · ")
        home.gone("Connecting to")
        home.key("Up")
        home.see("Remove")
        home.key("Delete")
        home.gone("Remove")
        home.gone("Computer · ")


def startup():
    """What floon starts from: a further window, a workspace it cannot read,
    and being ended by the system."""
    with open_floon("startup") as f:
        f.run("echo kept-$((40+2))")
        f.see("kept-42")
        # Phones and joined sessions are the first window's.
        f.start(window="second")
        f.see("No agent needs you", "project$", window="second")
        f.key("M-p", window="second")
        f.see("Connecting works in the first floon window", window="second")
        f.key("Escape", window="second")
        f.gone("Connecting works in", window="second")
        f.quit("second")
        assert (f.state / "state-2.json").exists()
        # Ended by the system, it saves as on quit.
        f.key("M-n")
        f.see("New terminal")
        f.key("Enter")
        f.wait_at("2 project")
        pid = int(f.tmux("display-message", "-p", "-t", "main", "#{pane_pid}"))
        os.kill(pid, signal.SIGTERM)
        f.until(lambda: not f.running(), "floon ended")
        f.start()
        f.wait_at("2 project")
        f.quit()
        # Set aside, and told.
        (f.state / "state.json").write_text("not json")
        f.start()
        f.see("Started fresh", "project$")
        assert not f.find("2 project")
        kept = [file for file in f.state.iterdir() if file.is_file() and file.read_bytes() == b"not json"]
        assert len(kept) == 1, kept


def colors():
    """The terminal turns light and dark again; what is typed meanwhile
    arrives, and nothing else."""
    dark, light = "fg=#dddddd,bg=#111111", "fg=#222222,bg=#ffffff"
    with Floon("colors") as f:
        f.shell(SEED)
        f.start(colors=dark)
        f.see("No agent needs you", "project$")
        # What is chosen has the accent, the rest is a gray near the ground.
        f.until(lambda: f.backgrounds() and all(max(c) < 128 for c in f.backgrounds()), "dark colors")
        first = f.backgrounds()
        for turn, (colors, fits) in enumerate([(light, lambda c: min(c) > 128),
                                               (dark, lambda c: max(c) < 128)] * 2):
            f.type("echo be")
            f.turn(colors)
            if turn < 2:
                # Already while the terminal's menu is open.
                f.until(lambda: all(map(fits, f.backgrounds())), "turned with the menu open", timeout=1)
            f.back()
            f.type(f"fore-{turn}-$((1+1))\r")
            f.see(f"before-{turn}-2")
            f.until(lambda: f.backgrounds() and all(map(fits, f.backgrounds())), f"the colors of {colors}")
            # In a dialog too, and Esc closes it at once.
            f.key("M-n")
            f.see("New terminal")
            f.until(lambda: all(fits(c) for c in f.backgrounds() if max(c) - min(c) < 40), "the dialog's")
            f.key("Escape")
            f.gone("New terminal")
        assert f.backgrounds() == first, "as it started"
        assert "rgb:" not in f.screen() and "]11" not in f.screen(), f.screen()


ALL = [workspace, resized, startup, colors, files, git, database, edits, json_values, screenshots, updates, sharing, devices]
