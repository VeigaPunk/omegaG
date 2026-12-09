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
import shutil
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

# P1: the built-in Linux "omp" defaults, plus three test hooks on keys the
# omp map leaves free or that only the rumble test needs.
[buttons]
mute      = "text:m"
l2_full   = "text:f"
dpad_left = "rumble:200,100,150"

[gyro]
enabled   = true
activate  = "r1"
dead_zone = 1.5

# P2: grammar coverage. Every key the tests touch is set; missing keys take
# the classic map, which has no long-press actions.
[profile_1]
cross         = "text:godspeed"
circle        = "line:ok"
square        = "ctrl+shift+t"
triangle      = "seq:ctrl+b n"
l1            = "hold:shift"
r1            = ""
l2            = "exec:touch {scratch}/exec-ok"
r2            = "tmux:-L ds4cc-e2e new-session -d -s e2e"
share         = "sh:echo sh-ok > {scratch}/sh-ok"
options       = "mouse:right"
l3            = "pageup"
r3            = "vk:0x5B"
touchpad      = ""
ps            = "profile:next"
"""

# Stand-in for hyprctl, first on the daemon's PATH: answers
# `-j activeworkspace` from a state file, logs every dispatch and applies
# `dispatch workspace N` to the state, never forwarding a dispatch. Other
# read-only queries (the keymap's `-j devices`) go to the real hyprctl.
FAKE_HYPRCTL = """#!/bin/sh
state='{scratch}/hypr-ws'
for arg in "$@"; do
  case "$arg" in
    dispatch)
      printf '%s\\n' "$*" >> '{scratch}/hyprctl.log'
      if [ "$1" = dispatch ] && [ "$2" = workspace ]; then
        printf '%s\\n' "$3" > "$state"
      fi
      echo ok
      exit 0 ;;
    activeworkspace)
      printf '{{"id": %s, "name": "%s"}}\\n' "$(cat "$state")" "$(cat "$state")"
      exit 0 ;;
  esac
done
real='{real}'
[ -n "$real" ] && exec "$real" "$@"
exit 1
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
        # Fake hyprctl first on the daemon's PATH; the real one (if any) only
        # answers read-only queries, so no workspace ever changes.
        fake_bin = f"{SCRATCH}/fakebin"
        os.makedirs(fake_bin, exist_ok=True)
        with open(f"{fake_bin}/hyprctl", "w") as f:
            f.write(FAKE_HYPRCTL.format(scratch=SCRATCH, real=shutil.which("hyprctl") or ""))
        os.chmod(f"{fake_bin}/hyprctl", 0o755)
        if os.path.exists(f"{SCRATCH}/hyprctl.log"):
            os.remove(f"{SCRATCH}/hyprctl.log")
        self.set_workspace(1)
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
        env = dict(os.environ, XDG_CONFIG_HOME=self.cfg_home, RUST_LOG="debug",
                   PATH=f"{fake_bin}{os.pathsep}{os.environ.get('PATH', '')}")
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

    def set_workspace(self, n):
        with open(f"{SCRATCH}/hypr-ws", "w") as f:
            f.write(f"{n}\n")

    def dispatches(self):
        """Argument lines of every `hyprctl dispatch` the daemon ran."""
        try:
            with open(f"{SCRATCH}/hyprctl.log") as f:
                return f.read().splitlines()
        except FileNotFoundError:
            return []


def key_downs(evs):
    return [e["code"] for e in evs if e["type"] == "EV_KEY" and e["value"] == 1]


def key_ups(evs):
    return [e["code"] for e in evs if e["type"] == "EV_KEY" and e["value"] == 0]


def rel_sum(evs, code):
    return sum(e["value"] for e in evs if e["type"] == "EV_REL" and e["code"] == code)


def letters(word):
    return [f"KEY_{c.upper()}" for c in word]


def key_events(evs):
    """EV_KEY down/up events (autorepeat value 2 dropped), in order."""
    return [e for e in evs if e["type"] == "EV_KEY" and e["value"] in (0, 1)]


def key_seq(evs):
    return [(e["code"], e["value"]) for e in key_events(evs)]


def gap_ms(ks, a, b):
    """Kernel-timestamp gap between key events `a` and `b` of `ks`, in ms."""
    return (ks[b]["kt"] - ks[a]["kt"]) * 1000


MACRO_KEYS = {"super": "KEY_LEFTMETA", "alt": "KEY_LEFTALT", "shift": "KEY_LEFTSHIFT",
              "enter": "KEY_ENTER", "escape": "KEY_ESC", "contextmenu": "KEY_COMPOSE"}


def timed(evs, steps):
    """Check key events against a key-only macro (`+KEY`, `-KEY`, `~N`): exact
    order, and every gap at least the summed waits minus 1 ms. Returns
    (ok, measured gaps in ms or the mismatching sequence)."""
    want, need, wait = [], [], 0
    for tok in steps.split():
        if tok[0] == "~":
            wait += int(tok[1:])
            continue
        if want:
            need.append(wait)
        want.append((MACRO_KEYS.get(tok[1:], f"KEY_{tok[1:].upper()}"), 1 if tok[0] == "+" else 0))
        wait = 0
    ks = key_events(evs)
    if [(e["code"], e["value"]) for e in ks] != want:
        return False, [(e["code"], e["value"]) for e in ks]
    gaps = [round(gap_ms(ks, i, i + 1), 1) for i in range(len(ks) - 1)]
    return all(g >= n - 1 for g, n in zip(gaps, need)), gaps


def typed_then_enter(evs, word):
    """`"/<word>" +enter ~15 -enter`: the slash may take modifiers on the
    active layout, so assert the word's letters, then one Enter held ≥ 14 ms."""
    ks = key_events(evs)
    downs = key_downs(evs)
    ok = (len(downs) >= 2 and downs[-1] == "KEY_ENTER" and downs.count("KEY_ENTER") == 1
          and downs[-1 - len(word):-1] == letters(word)
          and (ks[-2]["code"], ks[-2]["value"], ks[-1]["code"], ks[-1]["value"])
          == ("KEY_ENTER", 1, "KEY_ENTER", 0)
          and gap_ms(ks, len(ks) - 2, len(ks) - 1) >= 14
          and sorted(key_ups(evs)) == sorted(downs))
    return ok, key_seq(evs)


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

    def hold(button, ms, settle=0.4):
        """Hold `button` for `ms`; events while held, events after release, press time."""
        held = rig.send(f"press {button}", f"sleep {ms}", settle=0)
        released = rig.send(f"release {button}", settle=settle)
        return rig.events(*held), rig.events(*released), held[0]

    def workspace(button, start):
        rig.set_workspace(start)
        seen = len(rig.dispatches())
        tap(button, 0.5)
        return rig.dispatches()[seen:]

    def dispatched(lines, n):
        return len(lines) == 1 and lines[0].split()[-3:] == ["dispatch", "workspace", str(n)]

    def swipe(y, step, steps, ms):
        """One finger from x=400 in `steps` moves of `step` units, `ms` apart."""
        lines = [f"touch 0 400 {y}", f"sleep {ms}"]
        for i in range(1, steps + 1):
            lines += [f"touch 0 {400 + step * i} {y}", f"sleep {ms}"]
        lines.append("untouch 0")
        return rel_sum(rig.events(*rig.send(*lines, settle=0.3)), "REL_X")

    try:
        # ── P1: built-in Linux "omp" defaults ──────────────────────────────
        w1 = rig.send("press cross", settle=0.2)
        held = rig.events(*w1)
        after = rig.events(*rig.send("release cross", settle=0.2))
        ok, gaps = timed(held, "+enter ~15 -enter")
        check("macro: cross Enter down→up ≥ 14 ms, fires on press (no _long)",
              ok and not key_events(after), (key_seq(held), gaps, key_seq(after)))

        evs = rig.events(*tap("circle"))
        ok, gaps = timed(evs, "+escape ~15 -escape")
        check("macro: circle Escape down→up ≥ 14 ms", ok, (key_seq(evs), gaps))

        for button, word in (("triangle", "switch"), ("square", "restart"), ("share", "export")):
            evs = rig.events(*tap(button, 0.6))
            ok, detail = typed_then_enter(evs, word)
            check(f'macro: {button} types "/{word}" then Enter (≥ 14 ms)', ok, detail)

        evs = rig.events(*tap("options", 1.0))
        ks = key_events(evs)
        head_ok, head_gaps = timed(ks[:6], "+super ~5 +alt ~5 +enter ~11 -super ~5 -alt ~5 -enter")
        downs = key_downs(evs)
        enters = [i for i, e in enumerate(ks) if e["code"] == "KEY_ENTER"]
        tail_ok = (
            downs == (["KEY_LEFTMETA", "KEY_LEFTALT", "KEY_ENTER"] + letters("cd") + ["KEY_SPACE"]
                      + letters("projects") + ["KEY_ENTER"] + letters("omp") + ["KEY_ENTER"])
            and sorted(key_ups(evs)) == sorted(downs)
            and len(enters) == 6
            and gap_ms(ks, 5, 6) >= 4                      # ~5 before "cd projects"
            and ks[enters[2]]["value"] == 1 and ks[enters[3]]["value"] == 0
            and gap_ms(ks, enters[2], enters[3]) >= 4      # +enter ~5 -enter
            and gap_ms(ks, enters[3], enters[3] + 1) >= 4  # ~5 before "omp"
            and ks[enters[4]]["value"] == 1 and ks[enters[5]]["value"] == 0
            and enters[5] == len(ks) - 1
            and gap_ms(ks, enters[4], enters[5]) >= 4)
        check("macro: options full sequence (Super+Alt+Enter, cd projects, omp) with timing",
              head_ok and tail_ok, (key_seq(evs), head_gaps))

        w1 = rig.send("press l2", "trigger l 120", settle=0.3)
        held = rig.events(*w1)
        rel = rig.events(*rig.send("release l2", "trigger l 0", settle=0.3))
        check("L2 default super+alt+space (Omarchy menu)",
              key_downs(held) == ["KEY_LEFTMETA", "KEY_LEFTALT", "KEY_SPACE"]
              and sorted(key_ups(held + rel)) == sorted(key_downs(held)), (key_seq(held), key_seq(rel)))

        evs = rig.events(*tap("r2"))
        check("R2 default super+space (app launcher)",
              key_downs(evs) == ["KEY_LEFTMETA", "KEY_SPACE"] and sorted(key_ups(evs)) == sorted(key_downs(evs)),
              key_seq(evs))

        steps = {start: workspace("r1", start) for start in (5, 3, 8)}
        check("workspace:next wraps 5→1, steps 3→4, outside range 8→1",
              dispatched(steps[5], 1) and dispatched(steps[3], 4) and dispatched(steps[8], 1), steps)
        steps = {start: workspace("l1", start) for start in (1, 4, 8)}
        check("workspace:prev wraps 1→5, steps 4→3, outside range 8→5",
              dispatched(steps[1], 5) and dispatched(steps[4], 3) and dispatched(steps[8], 5), steps)

        held, rel, _ = hold("l3", 300)
        ok, gaps = timed(rel, "+alt ~5 +a ~17 -alt ~5 -a")
        check("long press: L3 tap < 750 ms → alt+a macro on release only",
              not key_events(held) and ok, (key_seq(held), key_seq(rel), gaps))

        held, rel, t0 = hold("l3", 900)
        ok, gaps = timed(held, "+super ~5 +a ~5 -super ~5 -a ~17 +super ~5 +c ~5 -super ~5 -c")
        early = [e for e in key_events(held) if e["t"] < t0 + 0.7]
        check("long press: L3 held 900 ms → super+a then super+c at threshold, nothing on release",
              ok and not early and not key_events(rel), (key_seq(held), gaps, key_seq(rel)))

        held, rel, _ = hold("r3", 300)
        ok, gaps = timed(rel, "+shift ~5 +alt ~17 -shift ~5 -alt")
        check("long press: R3 tap → shift+alt macro on release only",
              not key_events(held) and ok, (key_seq(held), key_seq(rel), gaps))

        held, rel, t0 = hold("r3", 900)
        ok, gaps = timed(held, "+super ~5 +v ~5 -super ~5 -v ~17 +enter ~5 -enter")
        early = [e for e in key_events(held) if e["t"] < t0 + 0.7]
        check("long press: R3 held 900 ms → super+v then Enter, nothing on release",
              ok and not early and not key_events(rel), (key_seq(held), gaps, key_seq(rel)))

        held, rel, _ = hold("touchpad", 200)
        check("touchpad tap → BTN_LEFT on release",
              not key_events(held) and key_seq(rel) == [("BTN_LEFT", 1), ("BTN_LEFT", 0)],
              (key_seq(held), key_seq(rel)))

        held, rel, _ = hold("touchpad", 900)
        ok, gaps = timed(held, "+contextmenu ~5 -contextmenu")
        check("touchpad held 900 ms → KEY_COMPOSE (context menu), no click",
              ok and not key_events(rel), (key_seq(held), gaps, key_seq(rel)))

        w = rig.send("trigger l 255", "sleep 50", "trigger l 0", settle=0.4)
        check("l2_full analog threshold", "KEY_F" in key_downs(rig.events(*w)),
              key_downs(rig.events(*w)))

        w = rig.send("dpad up", "sleep 750", "dpad none", settle=0.3)
        ups = key_downs(rig.events(*w)).count("KEY_UP")
        check("D-pad repeat (300 ms delay, 100 ms rate)", 4 <= ups <= 7, f"{ups} presses")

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

        slow = swipe(500, 10, 20, 40)  # 200 units at ~250 units/s
        fast = swipe(500, 50, 4, 10)   # 200 units at ~5000 units/s
        check("touchpad acceleration: fast flick travels farther than slow drag (same 200 units)",
              slow > 0 and fast >= 1.5 * slow, f"slow={slow} fast={fast}")

        tiny = swipe(300, 2, 5, 40)    # 10 units, slow
        check("touchpad acceleration: slow small motion is precise but still moves",
              1 <= tiny <= 8, f"dx={tiny}")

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

        w = tap("mute", 0.5)
        check("mute button (hidraw reader) → mapped action", key_downs(rig.events(*w)) == ["KEY_M"],
              key_downs(rig.events(*w)))

        # ── P2: grammar coverage ───────────────────────────────────────────
        tap("ps", 0.5)
        w = tap("cross", 0.5)
        check("PS → P2 profile map active; text: types literal text",
              key_downs(rig.events(*w)) == letters("godspeed"), key_downs(rig.events(*w)))
        log = open(f"{SCRATCH}/uhid.log").read()
        check("P2 player LEDs 0x0A + green lightbar written", "leds=0a00ff00" in log.replace(" ", ""),
              [l for l in log.splitlines() if l.startswith("output")][-3:])

        w = tap("circle", 0.5)
        check("line: text then Enter", key_downs(rig.events(*w)) == letters("ok") + ["KEY_ENTER"],
              key_downs(rig.events(*w)))

        held = rig.events(*rig.send("press square", settle=0.3))
        rig.send("release square", settle=0.2)
        check("combo ctrl+shift+t, fired on press",
              key_downs(held) == ["KEY_LEFTCTRL", "KEY_LEFTSHIFT", "KEY_T"]
              and sorted(key_ups(held)) == sorted(key_downs(held)), key_seq(held))

        w = tap("triangle", 0.5)
        check("seq: chord sequence", key_downs(rig.events(*w)) == ["KEY_LEFTCTRL", "KEY_B", "KEY_N"],
              key_downs(rig.events(*w)))

        w = tap("l3")
        check("named key pageup", key_downs(rig.events(*w)) == ["KEY_PAGEUP"],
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

        w = tap("options")
        evs = rig.events(*w)
        check("mouse:right click", key_downs(evs) == ["BTN_RIGHT"] and key_ups(evs) == ["BTN_RIGHT"], evs)

        tap("l2", 0.6)
        check("exec: argv without shell", os.path.exists(f"{SCRATCH}/exec-ok"))

        tap("share", 0.6)
        ok = os.path.exists(f"{SCRATCH}/sh-ok") and open(f"{SCRATCH}/sh-ok").read().strip() == "sh-ok"
        check("sh: shell command", ok)

        sh("tmux", "-L", "ds4cc-e2e", "kill-server")
        tap("r2", 0.8)
        check("tmux: runs tmux directly", sh("tmux", "-L", "ds4cc-e2e", "has-session", "-t", "e2e").returncode == 0)
        sh("tmux", "-L", "ds4cc-e2e", "kill-server")

        w = tap("touchpad")
        check('touchpad "" → BTN_LEFT click', key_downs(rig.events(*w)) == ["BTN_LEFT"],
              key_downs(rig.events(*w)))

        w = rig.send("gyro 0 3000 0", "sleep 300", "gyro 0 0 0", settle=0.3)
        idle_gyro = rel_sum(rig.events(*w), "REL_X")
        w = rig.send("press r1", "sleep 30", "gyro 0 3000 0", "sleep 300", "gyro 0 0 0",
                     "sleep 30", "release r1", settle=0.3)
        evs = rig.events(*w)
        check("gyro cursor only while activate button held",
              idle_gyro == 0 and rel_sum(evs, "REL_X") != 0, (idle_gyro, rel_sum(evs, "REL_X")))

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
