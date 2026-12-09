#!/usr/bin/env python3
"""End-to-end check of the Linux daemon against a virtual DualSense.

Flow: a uhid DualSense (bound by the stock hid-playstation driver) is driven
step by step; the daemon maps it; everything it injects is captured from its
grabbed uinput device (never reaches the desktop) and asserted per step.
    tools/linux-e2e/run_e2e.py [--binary target/release/ds4cc] [--external-pad]

Needs sudo for /dev/uhid and the packaged udev rule installed (uaccess on
the controller's evdev/hidraw nodes and /dev/uinput). With `--external-pad`
the virtual pad is already running (started by the caller with sudo, control
FIFO at /fast/scratch/omegag/e2e/ctl.fifo, `--stream-hz 250`) — use this when
the runner itself cannot gain privileges. Prints PASS/FAIL per step and
exits non-zero on any failure.
"""

import argparse
import glob
import json
import os
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
SCRATCH = "/fast/scratch/omegag/e2e"  # overridden by --workdir
FIXTURES = "/fast/scratch/omegag/fixtures"  # overridden by --fixtures

CONFIG = """
profiles = 5
profile_lightbar = [[255, 0, 0], [0, 255, 0]]

[buttons]
cross      = "text:godspeed"
circle     = "line:ok"
square     = "ctrl+shift+t"
triangle   = "seq:ctrl+b n"
l1         = "hold:shift"
r1         = "exec:touch {scratch}/exec-ok"
r2         = "tmux:-L ds4cc-e2e new-session -d -s e2e"
share      = "sh:echo sh-ok > {scratch}/sh-ok"
options    = "mouse:right"
l3         = "pageup"
r3         = "vk:0x5B"
touchpad   = ""
mute       = "text:m"
l2_full    = "text:f"
dpad_left  = "rumble:200,100,150"

[gyro]
enabled   = true
activate  = "r1"
dead_zone = 1.5

[profile_1]
cross = "text:pp"
l1    = "hold:shift"
ps    = "profile:next"
"""


def sh(*cmd, **kw):
    return subprocess.run(cmd, check=False, capture_output=True, text=True, **kw)


class Rig:
    def __init__(self, binary, external_pad):
        os.makedirs(SCRATCH, exist_ok=True)
        for f in glob.glob(f"{SCRATCH}/*-ok"):
            os.remove(f)
        self.cfg_home = f"{SCRATCH}/xdg"
        os.makedirs(f"{self.cfg_home}/ds4cc", exist_ok=True)
        with open(f"{self.cfg_home}/ds4cc/config.toml", "w") as f:
            f.write(CONFIG.format(scratch=SCRATCH))
        self.fifo = f"{SCRATCH}/ctl.fifo"
        self.pad = None
        uhid_glob = "/sys/devices/virtual/misc/uhid/0003:054C:0CE6.*"
        before = set() if external_pad else set(glob.glob(uhid_glob))
        if not external_pad:
            if os.path.exists(self.fifo):
                os.remove(self.fifo)
            self.pad_log = open(f"{SCRATCH}/uhid.log", "w")
            self.pad = subprocess.Popen(
                ["sudo", sys.executable, f"{HERE}/uhid_dualsense.py",
                 "--fixtures", FIXTURES, "--control", self.fifo,
                 "--stream-hz", "250"],
                stdout=self.pad_log, stderr=subprocess.STDOUT)
        deadline = time.monotonic() + 10
        self.hid_id = None
        while time.monotonic() < deadline and self.hid_id is None:
            new = set(glob.glob(uhid_glob)) - before
            if new and os.path.exists(self.fifo):
                self.hid_id = os.path.basename(sorted(new)[-1])
            time.sleep(0.1)
        if self.hid_id is None:
            raise SystemExit("virtual DualSense did not appear")
        time.sleep(1.0)  # let udev apply ACLs to the new nodes
        self.ctl = open(self.fifo, "w")
        env = dict(os.environ, XDG_CONFIG_HOME=self.cfg_home, RUST_LOG="debug")
        self.daemon_log = open(f"{SCRATCH}/daemon.log", "w")
        self.daemon = subprocess.Popen(
            [binary, "--no-tray", "--verbose", "--device", self.hid_id],
            env=env, stdout=self.daemon_log, stderr=subprocess.STDOUT)
        self.capture_out = open(f"{SCRATCH}/capture.jsonl", "w")
        self.capture = subprocess.Popen(
            [sys.executable, f"{HERE}/capture_virtual_input.py", "--seconds", "120",
             "--include-syn"],
            stdout=self.capture_out, stderr=subprocess.STDOUT)
        time.sleep(1.5)

    def send(self, *lines, settle=0.35):
        """Send control lines; the window covers the emulator's own `sleep`
        lines (it executes them serially) plus `settle` for the daemon."""
        t = time.monotonic()
        self.ctl.write("".join(line + "\n" for line in lines))
        self.ctl.flush()
        slept = sum(int(l.split()[1]) for l in lines if l.startswith("sleep ")) / 1000
        time.sleep(slept + settle)
        return t, time.monotonic()

    def events(self, start, end):
        out = []
        with open(f"{SCRATCH}/capture.jsonl") as f:
            for line in f:
                try:
                    ev = json.loads(line)
                except json.JSONDecodeError:
                    continue  # capture is still writing this line
                if "t" in ev and start <= ev["t"] <= end:
                    out.append(ev)
        return out

    def close(self):
        self.send("quit", settle=0.2)
        self.daemon.terminate()
        self.daemon.wait(5)
        self.capture.terminate()
        if self.pad is not None:
            self.pad.wait(5)


def key_downs(evs):
    return [e["code"] for e in evs if e["type"] == "EV_KEY" and e["value"] == 1]


def key_ups(evs):
    return [e["code"] for e in evs if e["type"] == "EV_KEY" and e["value"] == 0]


def rel_sum(evs, code):
    return sum(e["value"] for e in evs if e["type"] == "EV_REL" and e["code"] == code)


def letters(word):
    return [f"KEY_{c.upper()}" for c in word]


def main():
    global SCRATCH, FIXTURES
    ap = argparse.ArgumentParser()
    ap.add_argument("--binary", default=f"{ROOT}/target/release/ds4cc")
    ap.add_argument("--external-pad", action="store_true")
    ap.add_argument("--workdir", default=SCRATCH,
                    help="config, logs, capture and control FIFO (FIFO: <workdir>/ctl.fifo)")
    ap.add_argument("--fixtures", default=FIXTURES, help="output of capture_fixtures.py")
    opts = ap.parse_args()
    SCRATCH, FIXTURES = opts.workdir, opts.fixtures
    rig = Rig(opts.binary, opts.external_pad)
    results = []

    def check(name, ok, detail=""):
        results.append(ok)
        print(f"{'PASS' if ok else 'FAIL'}  {name}" + (f"  — {detail}" if detail and not ok else ""))

    def tap(button, settle=0.35):
        return rig.send(f"press {button}", "sleep 30", f"release {button}", settle=settle)

    try:
        w = tap("cross", 0.5)
        check("text: types literal text", key_downs(rig.events(*w)) == letters("godspeed"),
              key_downs(rig.events(*w)))

        w = tap("circle", 0.5)
        check("line: text then Enter", key_downs(rig.events(*w)) == letters("ok") + ["KEY_ENTER"],
              key_downs(rig.events(*w)))

        w = tap("square")
        evs = rig.events(*w)
        check("combo ctrl+shift+t", key_downs(evs) == ["KEY_LEFTCTRL", "KEY_LEFTSHIFT", "KEY_T"]
              and sorted(key_ups(evs)) == sorted(key_downs(evs)), evs)

        w = tap("triangle", 0.5)
        check("seq: chord sequence", key_downs(rig.events(*w)) == ["KEY_LEFTCTRL", "KEY_B", "KEY_N"],
              key_downs(rig.events(*w)))

        w = tap("l3")
        check("named key pageup (was a silent no-op)", key_downs(rig.events(*w)) == ["KEY_PAGEUP"],
              key_downs(rig.events(*w)))

        w = tap("r3")
        check("raw vk:0x5B → Super", key_downs(rig.events(*w)) == ["KEY_LEFTMETA"],
              key_downs(rig.events(*w)))

        w1 = rig.send("press l1", settle=0.3)
        held = rig.events(*w1)
        w2 = rig.send("release l1", settle=0.3)
        check("hold: down on press, up on release",
              key_downs(held) == ["KEY_LEFTSHIFT"] and not key_ups(held)
              and key_ups(rig.events(*w2)) == ["KEY_LEFTSHIFT"], (held, rig.events(*w2)))

        w1 = rig.send("press l2", "trigger l 120", settle=0.3)
        held = rig.events(*w1)
        w2 = rig.send("release l2", "trigger l 0", settle=0.3)
        check("L2 default hold:ctrl+super",
              key_downs(held) == ["KEY_LEFTCTRL", "KEY_LEFTMETA"]
              and sorted(key_ups(rig.events(*w2))) == ["KEY_LEFTCTRL", "KEY_LEFTMETA"],
              (held, rig.events(*w2)))

        w = rig.send("trigger l 255", "sleep 50", "trigger l 0", settle=0.4)
        check("l2_full analog threshold", "KEY_F" in key_downs(rig.events(*w)),
              key_downs(rig.events(*w)))

        w = rig.send("dpad up", "sleep 750", "dpad none", settle=0.3)
        ups = key_downs(rig.events(*w)).count("KEY_UP")
        check("D-pad repeat (300 ms delay, 100 ms rate)", 4 <= ups <= 7, f"{ups} presses")

        w = tap("options")
        evs = rig.events(*w)
        check("mouse:right click", key_downs(evs) == ["BTN_RIGHT"] and key_ups(evs) == ["BTN_RIGHT"], evs)

        tap("r1", 0.6)
        check("exec: argv without shell", os.path.exists(f"{SCRATCH}/exec-ok"))

        tap("share", 0.6)
        ok = os.path.exists(f"{SCRATCH}/sh-ok") and open(f"{SCRATCH}/sh-ok").read().strip() == "sh-ok"
        check("sh: shell command", ok)

        sh("tmux", "-L", "ds4cc-e2e", "kill-server")
        tap("r2", 0.8)
        check("tmux: runs tmux directly", sh("tmux", "-L", "ds4cc-e2e", "has-session", "-t", "e2e").returncode == 0)
        sh("tmux", "-L", "ds4cc-e2e", "kill-server")

        w = rig.send("touch 0 400 400", "sleep 20", "touch 0 600 500", "sleep 20",
                     "touch 0 800 600", "sleep 20", "untouch 0", settle=0.3)
        evs = rig.events(*w)
        check("touchpad → cursor", rel_sum(evs, "REL_X") > 0 and rel_sum(evs, "REL_Y") > 0,
              (rel_sum(evs, "REL_X"), rel_sum(evs, "REL_Y")))

        w = rig.send("touch 1 900 500", "sleep 20", "touch 1 1100 500", "sleep 20",
                     "touch 0 100 100", "sleep 20", "untouch 1", "sleep 20",
                     "touch 0 140 100", "sleep 20", "untouch 0", settle=0.3)
        evs = rig.events(*w)
        jump = max([abs(e["value"]) for e in evs if e["type"] == "EV_REL" and e["code"] == "REL_X"] or [0])
        check("finger handoff without cursor jump", jump <= 2500, f"max |dx|={jump}")

        w = tap("touchpad")
        check("touchpad click → BTN_LEFT", key_downs(rig.events(*w)) == ["BTN_LEFT"],
              key_downs(rig.events(*w)))

        w = rig.send("stick l 255 128", "sleep 300", "stick l 128 128", settle=0.05)
        moving = rig.events(*w)
        quiet = rig.events(*rig.send("sleep 0", settle=0.4))
        check("left stick → cursor, stops at center",
              rel_sum(moving, "REL_X") > 0 and rel_sum(quiet, "REL_X") == 0,
              (rel_sum(moving, "REL_X"), rel_sum(quiet, "REL_X")))

        w = rig.send("stick r 128 0", "sleep 400", "stick r 128 128", settle=0.3)
        evs = rig.events(*w)
        check("right stick → scroll up", rel_sum(evs, "REL_WHEEL") > 0 or rel_sum(evs, "REL_WHEEL_HI_RES") > 0,
              (rel_sum(evs, "REL_WHEEL"), rel_sum(evs, "REL_WHEEL_HI_RES")))

        before = open(f"{SCRATCH}/uhid.log").read().count("rumble=")
        rig.send("dpad left", "sleep 30", "dpad none", settle=0.5)
        outs = [l for l in open(f"{SCRATCH}/uhid.log").read().splitlines() if "rumble=" in l][before:]
        check("rumble: kernel FF → motor bytes on the pad",
              any(l.split("rumble=")[1][:4] not in ("", "0000") for l in outs), outs[-3:])

        w = rig.send("gyro 0 3000 0", "sleep 300", "gyro 0 0 0", settle=0.3)
        idle_gyro = rel_sum(rig.events(*w), "REL_X")
        w = rig.send("press r1", "sleep 30", "gyro 0 3000 0", "sleep 300", "gyro 0 0 0",
                     "sleep 30", "release r1", settle=0.3)
        evs = rig.events(*w)
        check("gyro cursor only while activate button held",
              idle_gyro == 0 and rel_sum(evs, "REL_X") != 0, (idle_gyro, rel_sum(evs, "REL_X")))

        w = tap("mute", 0.5)
        check("mute button (hidraw reader) → mapped action", key_downs(rig.events(*w)) == ["KEY_M"],
              key_downs(rig.events(*w)))

        tap("ps", 0.5)
        w = tap("cross", 0.5)
        check("PS → P2 profile map active", key_downs(rig.events(*w)) == letters("pp"),
              key_downs(rig.events(*w)))
        log = open(f"{SCRATCH}/uhid.log").read()
        check("P2 player LEDs 0x0A + green lightbar written", "leds=0a00ff00" in log.replace(" ", ""),
              [l for l in log.splitlines() if l.startswith("output")][-3:])

        rig.ctl.write("press l1\n")
        rig.ctl.flush()
        time.sleep(0.3)
        t0 = time.monotonic()
        rig.daemon.terminate()
        rig.daemon.wait(5)
        time.sleep(0.3)
        check("SIGTERM releases held keys", "KEY_LEFTSHIFT" in key_ups(rig.events(t0, time.monotonic())),
              rig.events(t0, time.monotonic()))
    finally:
        try:
            rig.close()
        except Exception as e:  # noqa: BLE001 - teardown must not mask results
            print(f"teardown: {e}")

    passed = sum(results)
    print(f"\n{passed}/{len(results)} passed  (logs in {SCRATCH})")
    return 0 if passed == len(results) else 1


if __name__ == "__main__":
    sys.exit(main())
