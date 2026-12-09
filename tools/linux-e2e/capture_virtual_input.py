#!/usr/bin/env python3
"""Capture what the daemon injects, without it reaching the desktop.

Waits for the daemon's uinput device (`ds4cc-virtual-input` by default),
grabs it exclusively (EVIOCGRAB) so the compositor never sees the events,
and prints one JSON object per event:

    {"t": 81234.5678, "kt": 1765300000.123456, "type": "EV_KEY", "code": "KEY_LEFTCTRL", "value": 1}

`t` is CLOCK_MONOTONIC seconds at read time (comparable across processes);
`kt` is the kernel's event timestamp (exact gaps between injected events,
free of reader scheduling jitter). Stops after `--seconds` or
`--max-events`, whichever comes first.
"""

import argparse
import json
import select
import sys
import time

import evdev
from evdev import ecodes


def find_device(name, wait_s):
    deadline = time.monotonic() + wait_s
    while time.monotonic() < deadline:
        for path in evdev.list_devices():
            dev = evdev.InputDevice(path)
            if dev.name == name:
                return dev
            dev.close()
        time.sleep(0.05)
    return None


def code_name(etype, code):
    names = ecodes.bytype.get(etype, {}).get(code, code)
    return names[0] if isinstance(names, (list, tuple)) else names


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--name", default="ds4cc-virtual-input")
    ap.add_argument("--wait", type=float, default=10.0)
    ap.add_argument("--seconds", type=float, default=5.0)
    ap.add_argument("--max-events", type=int, default=10_000)
    ap.add_argument("--include-syn", action="store_true")
    opts = ap.parse_args()

    dev = find_device(opts.name, opts.wait)
    if dev is None:
        print(f"device {opts.name!r} not found", file=sys.stderr)
        return 2
    dev.grab()
    print(json.dumps({"device": dev.path, "name": dev.name}), flush=True)
    start = time.monotonic()
    seen = 0
    try:
        while seen < opts.max_events:
            left = opts.seconds - (time.monotonic() - start)
            if left <= 0:
                break
            ready, _, _ = select.select([dev.fd], [], [], left)
            if not ready:
                break
            for ev in dev.read():
                if ev.type == ecodes.EV_SYN and not opts.include_syn:
                    continue
                seen += 1
                print(json.dumps({
                    "t": round(time.monotonic(), 4),
                    "kt": ev.timestamp(),
                    "type": ecodes.EV.get(ev.type, ev.type),
                    "code": code_name(ev.type, ev.code),
                    "value": ev.value,
                }), flush=True)
    finally:
        try:
            dev.ungrab()
        except OSError:
            pass  # device already gone (daemon exited)
        dev.close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
