#!/usr/bin/env python3
"""Works the phone app in a running Android emulator, by what it shows.

    phone.py tap <text>        presses what has this text or label
    phone.py hold <text>       keeps it pressed for a second
    phone.py type <text>       types into the field in use
    phone.py key <KEYCODE>     presses a key, such as BACK or ENTER
    phone.py look              lists what is on the screen
    phone.py wait <text>       until it is there, for up to 25 seconds
    phone.py shot <file.png>   takes the picture
    phone.py demo              9:41, full battery, no notifications, light
Several at once, with a comma between: phone.py tap Settings , look
"""
import os
import re
import subprocess
import sys
import time
import xml.etree.ElementTree as ET

ADB = os.path.join(os.environ.get("ANDROID_HOME", os.path.expanduser("~/Android/Sdk")), "platform-tools", "adb")


def adb(*args, **more):
    return subprocess.run([ADB, *args], capture_output=True, timeout=20, **more).stdout


def nodes():
    for _ in range(3):
        out = adb("exec-out", "uiautomator", "dump", "/dev/tty").decode(errors="replace")
        if "<hierarchy" in out:
            tree = ET.fromstring(out[out.index("<?xml") : out.rindex("</hierarchy>") + 12])
            return [(n.get("text") or n.get("content-desc"), [int(v) for v in re.findall(r"\d+", n.get("bounds"))])
                    for n in tree.iter("node") if n.get("text") or n.get("content-desc")]
    return []


def find(text):
    seen = nodes()[::-1]  # What lies on top comes last.
    for fits in (lambda name: name == text, lambda name: text.lower() in name.lower()):
        for name, (left, top, right, bottom) in seen:
            if fits(name):
                return (left + right) // 2, (top + bottom) // 2
    return None


def wait(text):
    end = time.time() + 25
    while time.time() < end:
        if at := find(text):
            return at
        time.sleep(0.5)
    sys.exit(f"not on the screen: {text}\n" + "\n".join(name for name, _ in nodes()))


def demo():
    adb("shell", "settings put global sysui_demo_allowed 1; cmd uimode night no; svc power stayon true")
    for what in ("enter", "clock -e hhmm 0941", "notifications -e visible false", "battery -e level 100 -e plugged false",
                 "network -e wifi show -e level 4 -e fully true -e mobile hide"):
        adb("shell", f"am broadcast -a com.android.systemui.demo -e command {what}")


def run(what, *rest):
    text = " ".join(rest)
    if what == "tap":
        adb("shell", "input tap %d %d" % wait(text))
    elif what == "hold":
        x, y = wait(text)
        adb("shell", f"input swipe {x} {y} {x} {y} 1000")
    elif what == "type":
        adb("shell", "input text '" + text.replace(" ", "%s") + "'")
    elif what == "key":
        adb("shell", f"input keyevent KEYCODE_{text}")
    elif what == "look":
        print("\n".join(f"{name}  {bounds}" for name, bounds in nodes()))
    elif what == "wait":
        wait(text)
    elif what == "sleep":
        time.sleep(float(text))
    elif what == "shot":
        with open(text, "wb") as file:
            file.write(adb("exec-out", "screencap", "-p"))
    elif what == "demo":
        demo()
    else:
        sys.exit(__doc__)


words, one = sys.argv[1:] or ["help"], []
for word in [*words, ","]:
    if word != ",":
        one.append(word)
    elif one:
        run(*one)
        one = []
