#!/usr/bin/env python3
"""Runs the end-to-end scenarios, each in a process of its own, all at once.

    run.py [name…]      FLOON_BIN=… for another floon than target/release/floon
"""

import os
import sys
import time
import traceback
from concurrent.futures import ProcessPoolExecutor, as_completed

import scenarios


def run(name):
    start = time.monotonic()
    try:
        getattr(scenarios, name)()
        error = None
    except Exception:
        error = traceback.format_exc()
    return name, time.monotonic() - start, error


def main():
    names = sys.argv[1:] or [scenario.__name__ for scenario in scenarios.ALL]
    failed = 0
    with ProcessPoolExecutor(min(8, 2 * os.cpu_count())) as pool:
        for done in as_completed([pool.submit(run, name) for name in names]):
            name, took, error = done.result()
            print(f"{'FAILED' if error else 'ok    '} {name} ({took:.1f} s)", flush=True)
            if error:
                failed += 1
                print(error)
    return failed


if __name__ == "__main__":
    sys.exit(main())
