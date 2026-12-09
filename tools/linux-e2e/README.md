# Linux end-to-end harness

Tests the Linux daemon (`ds4cc`) against a virtual DualSense that the stock
kernel driver binds to, so input travels the same path as with real hardware:
uhid → `hid-playstation` → evdev/hidraw → `ds4cc` → uinput. Everything the
daemon injects is captured from its own grabbed uinput device, so nothing
reaches your desktop while the tests run.

| File | Purpose |
|---|---|
| `uhid_dualsense.py` | Virtual USB DualSense on `/dev/uhid` (needs root). Carries the real report descriptor, answers the kernel's probe, is driven by text lines on a control FIFO, and logs the output reports it receives (rumble, LEDs). |
| `capture_virtual_input.py` | Grabs the daemon's `ds4cc-virtual-input` device exclusively and prints one JSON line per event, with read time `t` (monotonic) and kernel timestamp `kt` (exact gaps between injected events). |
| `run_e2e.py` | Scenario runner: 41 assertions — the built-in omp profile (macro event order and timing, long press, touchpad tap/hold, workspace cycling, touchpad acceleration), mapping grammar, process commands, cursor, scroll, profiles, LEDs, rumble, gyro, mute, SIGTERM release. |
| `measure_idle.sh` | CPU time and wakeups of a running daemon over a window. |
| `capture_fixtures.py` | Reads the descriptor and probe feature reports from a real DualSense. Read-only: writes nothing to the controller. |

## Requirements

- The packaged udev rule installed (`packaging/linux/install.sh`): the
  daemon needs uaccess on the controller's evdev/hidraw nodes and on
  `/dev/uinput`.
- `sudo` for `/dev/uhid` (root-only by default), or a pad started by someone
  who has it — see [Without sudo in the runner](#without-sudo-in-the-runner).
- Read access to the daemon's virtual input node (`/dev/input/eventN`, group
  `input` on Arch) for the capture: membership in `input`.
- Python 3 with `python-evdev` (Arch: `python-evdev`), and `tmux` for the
  `tmux:` assertion.
- A release build: `cargo build --release` (or pass `--binary`).
- The installed daemon stopped while testing: `systemctl --user stop ds4cc`.
  It holds the single-instance lock and would also pick up the virtual pad.

## Paths

| Path | Default | Where it is set |
|---|---|---|
| Working directory (config, logs, capture, control FIFO) | `/fast/scratch/omegag/e2e` | `--workdir DIR` |
| Control FIFO | `<working directory>/ctl.fifo` | derived from `--workdir` |
| Fixtures | `/fast/scratch/omegag/fixtures` | `--fixtures DIR` |

These are defaults for this development host. To run elsewhere, pass
`--workdir` and `--fixtures` pointing at directories you can write to, and
use the same paths in the commands below.

## 1. Capture fixtures (once)

Connect a real DualSense over USB, find its hidraw node and copy the probe
data:

```bash
ls -l /sys/class/hidraw | grep 054C:0CE6      # → hidrawN
tools/linux-e2e/capture_fixtures.py /dev/hidrawN /fast/scratch/omegag/fixtures
```

This writes `dualsense-usb.rdesc`, `feature-05.bin`, `feature-09.bin` and
`feature-20.bin`. The virtual pad replaces the pairing MAC, so the real
controller may stay connected during the tests.

## 2. Run the scenarios

```bash
cargo build --release
systemctl --user stop ds4cc
tools/linux-e2e/run_e2e.py                  # [--binary path/to/ds4cc]
```

The runner starts the virtual pad with `sudo` (streaming 250 reports/s like
real hardware), writes a test config under `<working directory>/xdg`, starts
the daemon with `--no-tray --verbose --device <virtual pad id>`, and prints
`PASS`/`FAIL` per step followed by `N/41 passed`. It exits non-zero on any
failure. Logs stay in the working directory: `daemon.log`, `uhid.log`,
`capture.jsonl`, `hyprctl.log`.

P1 runs on the built-in Linux omp map (only `mute`, `l2_full` and
`dpad_left` are overridden as test hooks); P2 (`[profile_1]`) covers the rest
of the grammar. Macro timing is asserted on kernel timestamps: each `~N` wait
must show up as a gap of at least N−1 ms.

Workspace cycling never touches your desktop: the runner puts a fake
`hyprctl` first on the daemon's `PATH` (`<working directory>/fakebin`). It
answers `-j activeworkspace` from `<working directory>/hypr-ws`, records every
`dispatch` in `hyprctl.log` without forwarding it, and passes every other
call to the real `hyprctl` (the daemon issues only the read-only `-j devices`
there, for the keyboard layout).

### Without sudo in the runner

When the runner cannot gain privileges (CI step, agent, restricted shell),
start the virtual pad yourself with sudo first. Its output must go to
`uhid.log` in the working directory, because the rumble and LED assertions
read it:

```bash
mkdir -p /fast/scratch/omegag/e2e
sudo tools/linux-e2e/uhid_dualsense.py \
    --fixtures /fast/scratch/omegag/fixtures \
    --control /fast/scratch/omegag/e2e/ctl.fifo \
    --stream-hz 250 > /fast/scratch/omegag/e2e/uhid.log 2>&1 &

tools/linux-e2e/run_e2e.py --external-pad
```

The runner sends `quit` on the FIFO at the end, which removes the virtual
pad.

## Driving the pad by hand

With the pad running, write control lines to the FIFO (state persists
between lines; every state-changing line sends one input report):

```bash
echo 'press cross'   > /fast/scratch/omegag/e2e/ctl.fifo
echo 'release cross' > /fast/scratch/omegag/e2e/ctl.fifo
```

| Line | Effect |
|---|---|
| `press <button>` / `release <button>` | `cross circle square triangle l1 r1 l2 r2 share options l3 r3 ps touchpad mute` |
| `dpad <dir>` | `up down left right upleft upright downleft downright none` |
| `stick <l\|r> <x> <y>` | 0–255 each, 128 = centre |
| `trigger <l\|r> <value>` | 0–255 |
| `touch <slot> <x> <y>` / `untouch <slot>` | slot 0 or 1, x 0–1919, y 0–1079 |
| `gyro <pitch> <yaw> <roll>` | raw signed 16-bit sensor units |
| `sleep <ms>` | pause before the next line |
| `quit` | destroy the virtual pad and exit |

To watch what the daemon injects without it reaching the desktop:

```bash
tools/linux-e2e/capture_virtual_input.py --seconds 10
```

## Measuring idle cost

With the daemon running and the controller untouched:

```bash
tools/linux-e2e/measure_idle.sh "$(pgrep -x ds4cc)" 10
```

It prints `cpu_ms`, voluntary/involuntary context switches (all threads) and
`wakeups_per_s` for the window. On a real DualSense expect a small number of
wakeups from the pad's own stick jitter; a virtual pad with steady sticks
should show 0.
