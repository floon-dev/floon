#!/usr/bin/env python3
"""Gives the staged floon a phone and a computer that are paired, for the
Devices dialog: written as floon itself keeps them. Their keys are made
up, so nothing can connect as them; each was "seen" a while before this
ran. Run it while floon is not running.

    make-devices.py           writes the devices
    make-devices.py --none    takes them away again
"""
import base64
import json
import os
import random
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
HOME = os.path.join(HERE, "stage", "home")
DEVICES = os.path.join(HOME, ".local", "share", "floon", "remote", "devices.json")

MINUTE, DAY = 60, 24 * 60 * 60

# Name, platform ("floon" is a computer, anything else a phone), paired
# and last seen: how long ago, in seconds.
PAIRED = [
    ("Pixel 9", "android", 19 * DAY, 12 * MINUTE),
    ("workshop", "floon", 6 * DAY, 3 * 60 * MINUTE),
]

random.seed(11)


def key():
    return base64.urlsafe_b64encode(random.randbytes(32)).decode().rstrip("=")


def main():
    if "--none" in sys.argv:
        if os.path.exists(DEVICES):
            os.remove(DEVICES)
        return
    now = int(time.time())
    devices = [
        {"key": key(), "name": name, "platform": platform, "paired": now - paired, "seen": now - seen}
        for name, platform, paired, seen in PAIRED
    ]
    os.makedirs(os.path.dirname(DEVICES), exist_ok=True)
    with open(DEVICES, "w") as file:
        json.dump({"devices": devices}, file, indent=2)
    print("wrote", DEVICES)


main()
