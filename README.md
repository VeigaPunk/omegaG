<p align="center">
  <img src="imgs/logo_nobg.png" alt="omegaG" width="320">
</p>

<h1 align="center">omegaG</h1>

<p align="center">
  Turn a PlayStation controller into a shortcut mapper for terminal-first development.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Rust-2024_edition-f74c00?logo=rust&logoColor=white" alt="Rust">
  <img src="https://img.shields.io/badge/Windows-10%2F11-0078D4?logo=windows&logoColor=white" alt="Windows">
  <img src="https://img.shields.io/badge/Linux-Ubuntu%20%2F%20Arch-FCC624?logo=linux&logoColor=black" alt="Linux">
  <img src="https://img.shields.io/badge/DualSense%20%2F%20DS4-USB%20%2B%20BT-003791?logo=playstation&logoColor=white" alt="Controllers">
</p>

<p align="center">
  <a href="https://veigapunk.github.io/omegag-site/"><b>Product site (primary)</b></a>
  · <a href="https://veigapunk.github.io/omegaG/">project Pages (docs mirror)</a>
  · <a href="https://ds4cc-proto.kimi.page/">kimi.page (may lag)</a>
  · <a href="https://github.com/VeigaPunk/omegaG/releases/tag/website-static">static zip</a>
  · source <a href="website/"><code>website/</code></a>
  · <a href="website/DEPLOY.md">deploy</a>
  · <code>bash website/publish-all.sh --execute</code>
  · <a href="WEBSITE-AUDIT.md">audit</a>
</p>

> **Primary site:** always link users to
> [https://veigapunk.github.io/omegag-site/](https://veigapunk.github.io/omegag-site/)
> first. Holdings org Pages and release assets are secondary docs/mirrors only —
> do not treat the holdings remote as the product homepage.

---

## Mission

OmegaG explores safe controller semantics for coding workflows while retaining
the proven DS4CC shortcut mapper and its simple defaults.

---

## What This Is

OmegaG is a fork of [VeigaPunk/DS4CC](https://github.com/VeigaPunk/DS4CC).
It preserves the `ds4cc` package, binary, configuration path, and MIT attribution
for compatibility.

**Controller foundation:** DualSense / DualShock HID knowledge — report layouts,
Bluetooth extended mode, lightbar / player LEDs / mute LED, CRC — is grounded in
the work of **[@Ryochan7](https://github.com/Ryochan7)** and
[**DS4Windows**](https://github.com/Ryochan7/DS4Windows). That research is the
base this daemon is built on. See [CREDITS.md](CREDITS.md).

The daemon runs in the system tray on **Windows and Linux**
(Ubuntu / Arch, USB **and** Bluetooth) and lets your controller:

- **Send keystrokes** — every button maps to a key combo or chord sequence
- **Drive tmux** — window navigation on the shoulder buttons, keybinds auto-detected from your running tmux server (natively on Linux, via WSL on Windows)
- **Drive Claude Code CLI** — map buttons to Claude Code actions (e.g. `chat:cycleMode`), auto-resolved from `~/.claude/keybindings.json`
- **Move the mouse** — touchpad swipe or left stick moves the cursor (on Linux also the gyro), touchpad press clicks or runs a mapped action
- **Scroll** — right stick, vertical + horizontal
- **Toggle the mic** — DualSense mute button toggles the system microphone (on Linux when `mute = "mic:toggle"` is mapped)

No hooks, no agent-state tracking. It is a shortcut mapper. On Linux it also
switches between up to five button profiles with PS.

An optional **OmegaG Codex controller runtime** (Windows-only) provides a testable semantic
engine. Exact ChatGPT desktop parity is impossible through public APIs today.
The runtime is disabled by default and cannot consume legacy controls unless
`enabled = true`. It talks only to a supervised local `codex app-server --stdio`.

---

## Quick Start

**Windows**

1. Download **[DS4CC-Setup.exe](https://github.com/VeigaPunk/DS4CC/releases/latest)** (upstream 3.1.0 installer; 3.3.0 ships none) and run it
2. When asked, leave **LordOfMice hidusbf** checked unless you opt out — optional USB HID
   buffering / overclock ([LordOfMice/hidusbf](https://github.com/LordOfMice/hidusbf));
   helpful for DualSense/DS4 latency (community ballpark: DS4 without tooling can sit in a
   ~200 ms class lag regime; DualSense with high-rate polling can reach sub‑ms order)
3. Plug in your controller — done

**Linux (Arch / Omarchy first; Ubuntu kept)**

Download `ds4cc-<version>-linux-x86_64.tar.gz` from the
[latest release](https://github.com/VeigaPunk/omegaG/releases/latest), then:

```bash
tar -xzf ds4cc-*-linux-x86_64.tar.gz && cd ds4cc-*-linux-x86_64
./install.sh                 # asks for sudo only when something changes
systemctl --user start ds4cc # or log in again
```

Or build it yourself: `cargo build --release && packaging/linux/install.sh`.

Keybinds are detected automatically on launch (one probe — native on Linux, WSL on Windows). Everything is configurable via `config.toml` (`%APPDATA%\ds4cc` on Windows, `~/.config/ds4cc` on Linux), but defaults work out of the box. Linux specifics: [Linux details](#linux-details).

---

## How It Works

1. You launch `ds4cc` — it backgrounds itself and a tray icon appears
2. One probe detects your tmux prefix + bindings and your Claude Code keybindings
3. Every configurable button resolves to a key sequence at startup
4. It reads your controller and maps input → keystrokes
   (HID + `SendInput` on Windows; the kernel `hid-playstation` input devices
   and a `uinput` virtual keyboard/mouse on Linux)

---

## Button Map

Every button is a key in `config.toml`, on both systems. The complete
reference — every button key, every kind of action, key names, long press,
profiles, recipes and troubleshooting — is the
**[mapping guide](docs/MAPPING.md)**.

### Linux: the omp map (default)

The Linux default map is built for driving [omp](https://omp.sh) — the
coding-agent CLI — from the controller on Omarchy / Hyprland.

| Button | What it does |
|---|---|
| Cross (×) / Circle (○) | Enter / Esc |
| Triangle (△) | types `/switch`, then Enter |
| Square (□) | types `/restart`, then Enter |
| Create | types `/export`, then Enter |
| D-pad | arrow keys, repeating while held |
| L1 / R1 | previous / next workspace, 1–5, wrapping around |
| R2 | Super+Space — app launcher |
| L2 | Super+Alt+Space — Omarchy menu |
| L3 — tap / hold 750 ms | Alt+A / Super+A, then Super+C (copy) |
| R3 — tap / hold 750 ms | Shift+Alt / Super+V (paste), then Enter |
| Options | Super+Alt+Enter (tmux terminal), then types `cd projects` and `omp` |
| Touchpad press — tap / hold 750 ms | left click / context menu |
| Touchpad swipe, left stick | cursor |
| Right stick | scroll |
| PS | next profile |

The exact values, with their key timings, are in
[Linux: buttons and defaults](#buttons-and-defaults).

### Classic map (Linux profile 2, Windows default)

PS switches to the classic map on Linux; on Windows it is the default.

| Button | Default | What it does |
|---|---|---|
| Cross (×) | `enter` | Enter |
| Circle (○) | `escape` | Esc |
| Triangle (△) | `tab` | Tab |
| Square (□) | `new-window` | tmux: new window |
| L1 / R1 | `previous-window` / `next-window` | tmux: previous / next window |
| R2 | `kill-window` | tmux: close window |
| L2 | `hold:ctrl+super` | holds Ctrl+Win while pressed (Wispr push-to-talk) |
| L3 | `launcher:godspeed` | types `\| godspeed`, then Enter |
| R3 | `ctrl+u` | clear line |
| Share / Options | *(empty)* | unmapped |
| Touchpad press | `new-window -c ~` | tmux: new window (sends the key your tmux binds to `new-window -c ~`, else the default new-window key); set it to `""` for a left click |
| D-pad | `repeat:up` … `repeat:right` | arrow keys, repeating while held |
| PS | `profile:next` | next profile |
| Mute | — | Windows: toggles the system microphone (DualSense only) |

The right stick scrolls; the left stick and the touchpad move the cursor.

A button value can be, among others:

1. **A tmux action name** — `"previous-window"` → sends prefix + the key bound to it (auto-detected from your tmux server, falling back to tmux defaults)
2. **A Claude Code action name** — `"chat:cycleMode"` → sends the key from `~/.claude/keybindings.json`
3. **A key combo or sequence** — `"ctrl+g"`, `"Shift+7"`, `"ctrl+b n"`
4. **Text, a timed macro, a command, a mouse button** — `"line:/export"`, `"macro:+f5 ~100 -f5"`, `"exec:firefox"`, `"mouse:right"`
5. **Empty string** — unmapped

---

## Configuration

Config file: `%APPDATA%\ds4cc\config.toml` (Windows) or `~/.config/ds4cc/config.toml` (Linux) — all settings optional.

On Linux the complete, commented reference is
[`packaging/linux/config.toml`](packaging/linux/config.toml) — tray →
*Open config* writes it to `~/.config/ds4cc/config.toml` when the file is
missing. Linux-only keys (profiles, gyro, rumble, every button) are described
under [Linux details](#linux-details).

```toml
[buttons]
l1 = "previous-window"      # tmux action
r1 = "next-window"
r2 = "kill-window"
square = "new-window"
share = "chat:cycleMode"    # Claude Code action
options = "ctrl+shift+b"    # direct combo

[tmux]
auto_detect = true          # query the running tmux server (native on Linux, WSL on Windows)
prefix = "Ctrl+B"           # fallback if auto-detect fails

[scroll]
dead_zone = 20
sensitivity = 1.0
horizontal = true

[touchpad]
enabled = true
sensitivity = 1.5           # cursor speed multiplier for touchpad swipe

[stick_mouse]
enabled = true
sensitivity = 8.0           # max pixels/frame at full deflection
dead_zone = 15

[lightbar]                  # static lightbar color
r = 255
g = 140
b = 0

[voice]                     # Linux: optional voice app for the tray menu
app_command = ""            # e.g. "wispr-flow" — empty hides the tray item

[codex_micro]               # Windows-only; parsed but ignored on Linux
enabled = false             # opt in; legacy defaults remain untouched
codex_executable = "codex"   # PATH name, or an absolute Windows/WSL path
cwd = ""                     # empty = process working directory
request_timeout_ms = 15000
reconnect_min_ms = 250
reconnect_max_ms = 8000
composer_limit = 16384
voice_argv = []              # e.g. ["C:\\Tools\\stt.exe", "--capture"]
voice_timeout_ms = 30000
voice_output_limit = 16384
brightness = 70             # 0..100
inactivity_seconds = 180    # lightbar sleeps after three minutes
analog_dead_zone = 48
analog_hysteresis = 12
source_policy = "recent"    # recent | pinned | priority | custom
custom_order = []           # exact thread IDs for custom policy

[codex_micro.commands]      # exact prompt text submitted as a turn
review = "Review the current changes."
[codex_micro.skills]
test = "test"               # exact current advertised skill name or path
[codex_micro.cardinal_actions]
up = "Summarize progress."
right = "Run the configured checks."
```

## OmegaG Codex controller runtime (Windows-only)

> **Platform note:** the codex runtime and its session-status lightbar
> projection are Windows features. On Linux the `[codex_micro]` section is
> parsed for compatibility but the runtime never starts (a warning is logged
> if `enabled = true`).

### Controller layer

Hold **PS** to enter the discoverable, exclusive modifier layer. While held:

| Control | Semantic intent |
|---|---|
| L1 / R1 | Previous / next of six chat slots |
| Share | Create a blank thread (`thread/start`) |
| Cross / Circle | One-shot accept / decline for selected armed approval |
| Square | Toggle advertised `priority` tier for subsequent turns |
| Triangle | Send bounded composer (`turn/start`) |
| Options | Fork selected thread (`thread/fork`) |
| L2 | Hold starts/release stops; second press within 350 ms toggles hands-free latch; next press stops |
| Right stick cardinal | Four analog actions with dead zone + hysteresis |
| D-pad up/down | Previous / next model-advertised reasoning effort |
| L3 / R3 | First configured command / skill (sorted by configured name) |
| Touchpad press | Select; second press reads and resumes |

The semantic model has exactly six slots, `recent`, `pinned`, `priority`, and
`custom` source policies, and `idle`, `thinking`, `complete-unread`,
`requires-input`, `error`, and `unassigned` states. A press selects; a second
press within 350 ms (inclusive) activates. Reasoning indexes the model-advertised
efforts. Commands/cardinals submit configured prompt text; skill favorites are
resolved against the current exact advertised name/path before submission.

### Feedback

Status RGB uses white (idle), blue (thinking), green (complete unread), amber
(input required), red (error), and off (unassigned). The lightbar projects the
selected chat only; `priority` controls slot ordering, not status selection.
The selected projection pulses at 500 ms, honors configured brightness, sleeps
after 180 seconds by default, and wakes on modifier input. RGB is composed into
the **existing single HID output loop**; there is no second writer. The same
report builders cover DualSense and DS4 over USB and Bluetooth. A controller
lightbar is lossy: it can show one selected status, not six colors at once; DS4
has no player or mute LEDs. A rejected mutation turns feedback red and logs a
sanitized error without command or transcript bodies.

### Runtime, setup, and safety

Install exactly `codex-cli 0.145.0-alpha.24`, verify `codex --version`, authenticate
Codex normally, and set `enabled = true`. omegaG starts local
`codex app-server --stdio`, performs initialize → response → initialized, then
requests model, thread, and skill catalogs. Version mismatch, malformed/oversized
frames, queue pressure, timeout, and EOF fail closed and reconnect with bounded
backoff. Server epochs remain independent of controller HID reconnects. This is
controller-native behavior comparable to a Codex frontend, not literal keyboard
hardware emulation, and it performs no ChatGPT desktop automation.

Approvals retain the original inbound JSON-RPC ID plus server epoch, method,
thread, turn, item, and optional approval ID. Cross/Circle are enabled only for
the selected armed request and can return only one-shot `accept` or `decline`.
Command bodies and voice transcripts are never logged. Queue admission is not
reported as completion: mutating controls turn green only after local validation
and the correlated app-server response. Voice adapters require an absolute
executable, run argv directly without a shell, begin on L2 press, treat stdin EOF
on release as the stop signal, and write only the final transcript to stdout.
Hard process, timeout, output, and composer limits apply. On Windows use a native
absolute path; under WSL, run omegaG and the adapter in the same environment so
paths remain valid. Controller, app-server, and application shutdown cancel and
reap an active capture instead of finalizing a partial transcript. Adapters must
remain in the launched process and must not daemonize detached helper processes.

Existing generic mappings outside the modifier remain unchanged. Reconnect
neutralizes held/latching state, emits a PTT stop intent where necessary, and
requires a neutral controller frame before accepting presses. Semantic releases
bypass generic action admission limits, and legacy `KeyUp` releases cannot be
dropped by saturated motion traffic. In active runtime mode the exclusive modifier
suppresses buttons, both sticks, and touch coordinates. No undocumented desktop
API or deep link is used.

The reducer accepts authoritative generation/sequence-guarded snapshots,
lifecycle/status/turn/error upserts, and removals into six slots.

### Capability matrix

- [x] Six-slot typed reducer, statuses, source arrangement, ordering/generation guards
- [x] Inclusive 350 ms slot activation and PTT double-press state machine
- [x] Cardinal analog neutral hysteresis and bounded physical reasoning control
- [x] Selected-status RGB/pulse/brightness/sleep/wake through the sole output loop
- [x] Full mutation identity validation, reconnect neutral gating, release bypass
- [x] Backward-compatible opt-in configuration and deterministic pure tests
- [x] Fast/approve/decline/start/fork/PTT/send/command/skill runtime effects
- [x] Supervised app-server handshake, catalogs, events, bounds, and reconnect
- [x] Supported thread read/resume activation without desktop automation

---

## Keybind Detection

On launch DS4CC runs a **single probe** that fetches:

- `tmux show-options -g prefix` — your prefix key
- `tmux list-keys -T prefix` — the full binding table (falls back to parsing `~/.tmux.conf` when no server is running)
- `~/.claude/keybindings.json` — Claude Code CLI keybindings

On Linux the probe runs natively; on Windows it runs through one WSL command.
Missing pieces degrade gracefully: no WSL/tmux → hardcoded defaults, no tmux server → config prefix, no Claude Code → action names fall through to direct-combo parsing.

---

## 🎙️ Controller + Voice = No Keyboard

DS4CC pairs with [Wispr Flow](https://ref.wisprflow.ai/vgpnk) on Windows
(configure any voice app on Linux via `[voice] app_command`):

- **Voice** handles all text input — you talk, it types (L2 is the push-to-talk hold)
- **DS4CC** handles everything else — navigation, tmux, scrolling, Enter/Escape/Tab

Voice dictates. Controller navigates. No keyboard required.

---

## Tray Icon

Windows menu:

| Menu item | What it does |
|---|---|
| Open Wispr Flow | Launch Wispr Flow |
| Restart | Restart DS4CC |
| Check for Update | Self-update from GitHub releases |
| Enable auto start-up | Toggle the startup registry entry |
| Mouse: Left Stick | Switch cursor control between touchpad and left stick |
| Show Log Window | Show/hide the console log window |
| Exit | Quit |

On Linux the tray is a StatusNotifierItem with its own menu — see
[Linux: tray](#tray-waybar).

---

## Supported Controllers

| Controller | USB | Bluetooth |
|---|:---:|:---:|
| DualSense | ✓ | ✓ |
| DualShock 4 | ✓ | ✓ |

USB takes priority; Bluetooth is the automatic fallback. On Windows, DS4 defaults to stick-mouse mode (no touchpad coordinate parsing).

On Linux, 3.3.0 was verified with a DualSense over USB. Bluetooth and the
DualShock 4 use the same kernel driver path and are recognised, but were not
tested on hardware; see [Limits and not verified](#limits-and-not-verified).

## Requirements

- **Windows** 10 / 11, or **Linux**: Ubuntu 22.04+ / Arch
- DualSense or DualShock 4 controller (USB or Bluetooth)
- **Optional:** WSL2 (Windows) or native `tmux` (Linux) — for tmux / Claude Code keybind detection
- **Linux only:** the udev rule from the installer (seat ACLs, no group changes); `libxkbcommon`; optional `pactl`/`wpctl` for `mic:toggle`, `wtype` (Wayland) or `xdotool` (X11) for text the active keyboard layout cannot type

---

## Install

### Windows — Installer (recommended)

Download **DS4CC-Setup.exe** from the [upstream DS4CC releases](https://github.com/VeigaPunk/DS4CC/releases) and run it. That installer is 3.1.0; 3.3.0 ships no Windows installer.

- Installs to `%LOCALAPPDATA%\DS4CC` — no admin rights needed
- Auto-start is **off by default** (opt-in checkbox)

### Linux — install script

From the release tarball (`./install.sh` inside it) or from a checkout:

```bash
cargo build --release
packaging/linux/install.sh
```

Installs `~/.local/bin/ds4cc`, the udev rule `/etc/udev/rules.d/70-ds4cc.rules`
and a `systemd --user` unit. No group changes and no re-login needed; see
[Linux details](#linux-details).

### Build from source

Requires [Rust](https://rustup.rs). Native Linux build:

```bash
cargo build --release          # binary: target/release/ds4cc
```

From WSL, cross-compile for Windows with the GNU toolchain:

```bash
rustup target add x86_64-pc-windows-gnu
sudo apt install gcc-mingw-w64-x86-64   # provides the linker + windres
cargo build --release --target x86_64-pc-windows-gnu
```

Binary: `target/x86_64-pc-windows-gnu/release/ds4cc.exe`. (`assets/ds4cc.res` is a COFF resource generated with `x86_64-w64-mingw32-windres assets/ds4cc.rc -O coff -o assets/ds4cc.res`.)

To build the installer, compile `installer/ds4cc.iss` with [Inno Setup](https://jrsoftware.org/isinfo.php) (`ISCC.exe installer\ds4cc.iss`).

---

## Architecture

```
main.rs            Startup, CLI flags, Windows connection loop, Linux daemon loop
keys.rs            Portable key model (combo parsing, per-OS lowering)
platform/          OS backends behind a shared interface
  linux/device.rs    kernel hid-playstation session: evdev input, udev hotplug,
                     hidraw mute reader, LED / rumble output
  linux/inject.rs    uinput virtual keyboard/mouse (evdev)
  linux/keymap.rs    characters → keycodes through the active xkb layout
  linux/mic.rs       pactl / wpctl microphone toggle
  linux/autostart.rs systemd user unit + XDG autostart
  linux/instance.rs  single-instance lock
  linux/paths.rs     XDG config/state directories
config.rs          TOML config with serde defaults (same schema on both OSes)
detect.rs          Single-probe keybind detection (native on Linux, WSL on Windows)
commands.rs        Non-blocking process actions (exec:, sh:, hypr:, tmux:)
hyprland.rs        Hyprland socket2 listener: follows keyboard-layout changes (Linux)
native_run.rs      Linux process runner (no shell, kill-on-timeout)
tmux_detect.rs     Pure tmux notation/binding parsers
controller.rs      VID/PID detection, controller type enums
hid.rs             HID device discovery, open, read/write (Windows)
state.rs           Raw HID report → validated UnifiedInput (Windows)
input.rs           Report parsing and the shared UnifiedInput model
mapper.rs          Button map resolution + dispatch, profiles, d-pad repeat,
                   scroll, mouse, gyro
output.rs          HID output reports (lightbar + player LED + mic LED)
mic.rs             Microphone toggle dispatch (Core Audio COM on Windows)
status.rs          Daemon ↔ tray status and commands (Linux)
tray.rs            Tray dispatch (tray-icon on Windows)
tray_linux.rs      StatusNotifierItem tray (ksni, pure-Rust D-Bus)
update.rs          Self-update from GitHub releases (Windows)
wsl.rs             Shared WSL command execution utility (Windows only)
codex_*.rs         Optional codex controller runtime (Windows only)
```

## Technical Notes

- Rust 2024 edition, `tokio` async runtime; one codebase, `cfg`-gated OS backends
- Windows: HID via `hidapi` (BT CRC validation, USB-priority reconnect loop); input read timeout 5 ms; output refresh 100 ms (static lightbar + mute LED)
- Linux: kernel `hid-playstation` evdev nodes plus udev netlink hotplug, readiness-driven — no polling and no timers while idle; LED output written only on change
- Keystroke/mouse injection: `SendInput` on Windows, `evdev`/`uinput` virtual device on Linux
- Mic mute: Windows Core Audio COM (`IAudioEndpointVolume`); `pactl`/`wpctl` on Linux
- Tray: `tray-icon` on Windows, `ksni` (StatusNotifierItem) on Linux
- Unit/integration tests are hardware-free (mocked tmux, parsers, injectors); the Linux end-to-end harness drives a virtual DualSense through the real kernel driver ([`tools/linux-e2e/`](tools/linux-e2e/README.md))

---

## Linux details

Primary target: Arch / Omarchy (Hyprland + waybar).
Ubuntu 22.04+ is kept in the installer. Verified on a DualSense over USB.

### How it reads the controller

- The kernel driver `hid-playstation` turns the controller into three input
  devices — gamepad, touchpad and motion sensors. omegaG reads those evdev
  nodes and learns about plug/unplug from udev netlink events. Everything is
  readiness-driven: no polling and no timers while idle. USB and Bluetooth
  look identical at this layer.
- The touchpad device is grabbed exclusively while omegaG runs, so Hyprland
  no longer treats it as a second touchpad and the pointer does not move
  twice. It is released when omegaG exits.
- The motion-sensor device is opened only while the gyro cursor is enabled.
- The mute button is consumed by the kernel (it toggles the controller's own
  mic LED) and is readable only through hidraw. A hidraw reader thread runs
  only when `mute` is mapped in an active profile.
- Output (lightbar, player LEDs) is written only when it changes, and only
  those fields: rumble or trigger effects set by other applications are never
  cancelled.

Idle cost, 10 s window, controller untouched:

| Source | v3.2.0 (Linux) | This version |
|---|---|---|
| Real USB DualSense | 839 wakeups/s, 30 ms CPU | ~21 wakeups/s, 0 ms CPU |
| Virtual pad without stick jitter, streaming 250 reports/s | 833 wakeups/s | 0 wakeups/s, 0 ms CPU |

The ~21 wakeups/s on real hardware are the pad's own ±1 stick-jitter events
(the kernel applies no fuzz to these axes); each one is a real input event,
not a timer. The daemon runs on one thread (plus a blocking pool on demand)
in about 8 MB RSS. Measure your own with
`tools/linux-e2e/measure_idle.sh "$(pgrep -x ds4cc)" 10`.

### Install

```bash
cargo build --release
packaging/linux/install.sh
```

`install.sh` is idempotent (re-run it to upgrade) and asks for root only when
something actually changes. It:

1. installs runtime packages — Arch: `libxkbcommon wtype`; Debian/Ubuntu:
   `libxkbcommon0 libudev1 wtype xdotool`;
2. installs the udev rule `/etc/udev/rules.d/70-ds4cc.rules`, removes the old
   `99-ds4cc.rules`, loads `uinput` if needed and re-triggers udev;
3. copies the binary to `~/.local/bin/ds4cc` (atomic replace; set
   `DS4CC_BIN=/path/to/ds4cc` to install another build);
4. installs and enables the `systemd --user` unit `ds4cc.service`, bound to
   `graphical-session.target`, and restarts it if it was running. Without a
   user systemd it falls back to `~/.config/autostart/ds4cc.desktop`.

No groups are created and no user is added to any group, so no re-login is
needed: start it now with `systemctl --user start ds4cc`.

- Logs: `journalctl --user -u ds4cc -f`
- Remove: `packaging/linux/uninstall.sh` (keeps `~/.config/ds4cc`;
  `DS4CC_PURGE=1` removes it too)
- Optional: `tmux` (keybind auto-detection), `pactl` or `wpctl` (`mic:toggle`)

Only one copy runs per user: a lock at `$XDG_RUNTIME_DIR/ds4cc.lock` makes a
second start exit with `ds4cc is already running (pid N)`.

### Permissions (udev)

`70-ds4cc.rules` adds `TAG+="uaccess"`, so systemd-logind gives the user at
the active seat an ACL on:

- the hidraw and evdev nodes of Sony controllers, matched by their HID parent
  (`0003:054C:<PID>.*` USB, `0005:054C:<PID>.*` Bluetooth) for DualSense
  `0CE6`, DualSense Edge `0DF2`, DualShock 4 `05C4` / `09CC`;
- `/dev/uinput` (the virtual keyboard/mouse omegaG types through).

The file must sort before systemd's `73-seat-late.rules`, which turns the tag
into ACLs; the earlier `99-ds4cc.rules` sorted after it and granted nothing,
which is why the installer deletes it. If `/dev/uinput` is not writable the
tray shows *Input injection unavailable (/dev/uinput)* and the daemon keeps
running.

### Command line

| Flag | Effect |
|---|---|
| `-h`, `--help` | Print help and exit |
| `-V`, `--version` | Print version and exit |
| `-v`, `--verbose` | Debug-level logging |
| `--no-tray` | Run without the tray icon |
| `--dry-run` | Log decoded input and resolved actions; never inject, grab the touchpad or write to the controller |
| `--device <HID_ID>` | Use only this controller, e.g. `0003:054C:0CE6.000D` (default: USB first) |

### Mapping grammar

Every button key takes one string, resolved in this order:

| Value | Meaning |
|---|---|
| `""` | unmapped (button does nothing) |
| `"next-window"` | tmux action → prefix + detected key |
| `"chat:cycleMode"` | Claude Code action → detected chord(s) |
| `"launcher:<name>"` | text from `[launchers.<name>]` (+ Enter) |
| `"text:<literal>"` | type literal text |
| `"line:<literal>"` | type literal text, then Enter |
| `"hold:<combo>"` | keys down on press, up on release |
| `"repeat:<combo>"` | fire on press, auto-repeat while held (300 ms delay, then every 100 ms) |
| `"seq:<combo> <combo> …"` | chord sequence (10 ms gap) |
| `"exec:<argv…>"` | spawn a program, no shell |
| `"sh:<command>"` | run through `sh -c` |
| `"hypr:<dispatcher args>"` | `hyprctl dispatch <args>` |
| `"workspace:next\|prev[:MIN-MAX]"` | Hyprland workspace ±1 with wrap inside MIN..MAX (default `1-5`) |
| `"tmux:<args>"` | `tmux <args>` |
| `"mouse:left\|right\|middle"` | click (`hold:mouse:left` = drag) |
| `"rumble:<left>,<right>,<ms>"` | rumble pulse, motors 0–255 |
| `"profile:next\|prev\|1..5"` | switch profile |
| `"mic:toggle"` | toggle the system microphone |
| `"macro:<steps>"` | exact key timeline, see below |
| `"<combo>"` | one chord: `"ctrl+shift+b"`, `"C-b"`, `"&"`, `"vk:0x5B"` |
| `"<combo> <combo> …"` | chord sequence when every token parses |

**Macros.** `macro:` takes whitespace-separated steps and runs them in order,
with exact timing, off the input path:

| Step | Effect |
|---|---|
| `+KEY` | key down (any single key name, e.g. `super`, `alt`, `enter`, `a`, `contextmenu`, `f5`) |
| `-KEY` | key up |
| `~N` | wait N ms (0–5000) |
| `"text"` | type literal text, like `text:` (`\"` and `\\` escape) |

Keys still down when the macro ends are released. Inside a TOML string the
quotes are escaped: `triangle = "macro:\"/switch\" +enter ~15 -enter"`. A
step that does not parse leaves the button unmapped and the log names the
bad token.

**Workspaces.** `workspace:next` / `workspace:prev` read the current
workspace from `hyprctl -j activeworkspace` and switch with
`hyprctl dispatch workspace <n>`, one step up or down, wrapping inside the
range: with `1-5`, next from 5 goes to 1 and prev from 1 goes to 5. From a
workspace outside the range, next goes to MIN and prev to MAX. Linux only
(Windows logs a warning).

**Keys** (case-insensitive) cover the full Windows virtual-key keyboard set:
letters, digits and punctuation; `enter`, `escape`, `tab`, `space`,
`backspace`, `delete`, arrows, `home`/`end`/`pageup`/`pagedown`/`insert`;
`F1`–`F24`; modifiers `ctrl`, `shift`, `alt`, `super` and the right-hand
`rctrl`, `rshift`, `ralt`/`altgr`, `rsuper`; keypad `kp0`–`kp9`, `kpadd`,
`kpsubtract`, `kpmultiply`, `kpdivide`, `kpdecimal`, `kpenter`; media
(`volumeup`, `volumedown`, `volumemute`, `playpause`, `medianext`,
`mediaprev`, `mediastop`); browser (`browserback`, `browserforward`,
`browserrefresh`, `browserhome`, `browsersearch`); `contextmenu` (also
`context`, `menu`, `apps`, `compose`) for the PC context-menu key, the ISO
key `102nd`, the ABNT key `ro`, `printscreen`, `scrolllock`, `pause`,
`capslock`, `numlock`. Windows names work as `VK_NAME` (e.g. `VK_LWIN`), raw
codes as `vk:0xNN`. Shifted characters such as `&` add Shift automatically.

**Keyboard layouts.** Characters are lowered through the active xkb layout
(Hyprland's main keyboard), so punctuation comes out right on non-US layouts
(verified with `br`). Layout switches are followed live through Hyprland's
`activelayout` event. Text (`text:`, `line:`, launchers) is typed on the same
virtual keyboard when every character exists in the layout; otherwise it
falls back to `wtype` (Wayland) or `xdotool` (X11).

### Buttons and defaults

Linux ships two profiles: **P1 "omp"**, built for driving
[omp](https://omp.sh) on Omarchy (`[buttons]`),
and **P2 classic**, the v3.2.0 map (`[profile_1]`). Windows defaults are
unchanged (classic map as P1, touchpad sensitivity 10 without
acceleration).

| Key | P1 "omp" default | P2 classic default | Notes |
|---|---|---|---|
| `cross` | `macro:+enter ~15 -enter` | `enter` | |
| `circle` | `macro:+escape ~15 -escape` | `escape` | |
| `triangle` | `macro:"/switch" +enter ~15 -enter` | `tab` | |
| `square` | `macro:"/restart" +enter ~15 -enter` | `new-window` | classic: tmux |
| `share` | `macro:"/export" +enter ~15 -enter` | `""` | Create button on DualSense |
| `options` | `macro:+super ~5 +alt ~5 +enter ~11 -super ~5 -alt ~5 -enter ~5 "cd projects" +enter ~5 -enter ~5 "omp" +enter ~5 -enter` | `""` | omp: tmux terminal, `cd projects`, `omp` |
| `l1` | `workspace:prev:1-5` | `previous-window` | classic: tmux |
| `r1` | `workspace:next:1-5` | `next-window` | classic: tmux |
| `l2` | `super+alt+space` | `hold:ctrl+super` | omp: Omarchy menu; classic: push-to-talk hold |
| `r2` | `super+space` | `kill-window` | omp: app launcher; classic: tmux |
| `l2_full` | `""` | `""` | L2 pressed to ≥ 250/255; re-arms below 230 |
| `r2_full` | `""` | `""` | R2 pressed to ≥ 250/255; re-arms below 230 |
| `l3` | `macro:+alt ~5 +a ~17 -alt ~5 -a` | `launcher:godspeed` | classic: types `\| godspeed` + Enter |
| `l3_long` | `macro:+super ~5 +a ~5 -super ~5 -a ~17 +super ~5 +c ~5 -super ~5 -c` | — | omp: Super+A, then Super+C (copy) |
| `r3` | `macro:+shift ~5 +alt ~17 -shift ~5 -alt` | `ctrl+u` | |
| `r3_long` | `macro:+super ~5 +v ~5 -super ~5 -v ~17 +enter ~5 -enter` | — | omp: Super+V (paste), then Enter |
| `ps` | `profile:next` | `profile:next` | |
| `touchpad` | `mouse:left` | `new-window -c ~` | physical pad click; omp: left click on release |
| `touchpad_long` | `macro:+contextmenu ~5 -contextmenu` | — | omp: pad clicked and held 750 ms = context menu |
| `mute` | `""` | `""` | mapping it starts the hidraw reader |
| `dpad_up` | `repeat:up` | `repeat:up` | |
| `dpad_down` | `repeat:down` | `repeat:down` | |
| `dpad_left` | `repeat:left` | `repeat:left` | |
| `dpad_right` | `repeat:right` | `repeat:right` | |

Omarchy bindings the omp map relies on: Super+Space app launcher,
Super+Alt+Space Omarchy menu, Super+Alt+Enter tmux terminal, Super+C/V
universal copy/paste.

### Long press

Every button also takes a `<button>_long` key (`cross_long`, `l3_long`,
`touchpad_long`, `dpad_up_long`, …; default `""`), and top-level
`long_press_ms = 750` sets the threshold. When a button has a `_long`
action:

- released before `long_press_ms` → its normal action fires **on release**;
- held to `long_press_ms` → the `_long` action fires once, while still held;
  releasing afterwards does nothing.

Buttons without `_long` keep firing on press. A `_long` key on a button
whose action is `hold:` or `repeat:` is ignored with a warning. With the omp
map, a quick click on the touchpad is a left click (on release) and holding
the click for 750 ms opens the context menu.

### Touchpad

The touchpad moves the cursor like a Magic Trackpad: `[touchpad]
acceleration = true` (Linux default, with `sensitivity = 1.0`) scales each
movement by its speed — slow, small moves are precise (about 0.35 px per pad
unit; the pad is ~33 units/mm), fast flicks travel far (about 1.6 px per
unit), with a smooth curve in between. Speed is measured from the real time
between touch frames and smoothed, sub-pixel motion is accumulated so
nothing is lost and the cursor does not jitter, and the first frame of a new
touch never moves the cursor. `acceleration = false` gives the old linear
motion (`raw × sensitivity`; Windows default `sensitivity = 10.0`).

### Profiles

- `profiles = 2` (top-level key, 1..5) sets how many profiles PS cycles
  through. `[buttons]` is P1; `[profile_1]` .. `[profile_4]` are P2 .. P5 and
  take the same keys. On Linux the built-in P1 is the omp map and every other
  profile is the classic map: an absent `[profile_N]` table is the classic
  map, and keys missing from a present `[profile_N]` take the classic value,
  not the value from `[buttons]`. Keys missing from `[buttons]` take the omp
  value.
- The five white player dots show the active profile — masks P1..P5 =
  `0x04`, `0x0A`, `0x1B`, `0x1F`, `0x15`. The dots are on/off only.
- `profile_lightbar = [[r, g, b], …]` (top-level, P1 first) colours the
  lightbar per profile; profiles without an entry use `[lightbar]`.
- The lightbar is **one** RGB zone: both strips beside the touchpad are a
  single LED group in the controller protocol and in the kernel. Five
  independently coloured edge LEDs do not exist.
- `[rumble] on_profile_switch = true` adds a short rumble on every switch
  (default `false`).

### Rumble

`rumble:<left>,<right>,<ms>` plays through kernel force feedback: left =
heavy motor, right = light motor, each 0–255, for `<ms>` milliseconds.

### Gyro cursor

`[gyro]` moves the pointer from the motion sensors: `enabled`,
`sensitivity` (pixels per degree), `dead_zone` (degrees/second), `activate`
(button name to hold, e.g. `"r1"`; empty = always active), `invert_x`,
`invert_y`. With `enabled = true` the tray gets a *Gyro cursor* toggle.

### Full config reference

All keys with their Linux defaults (`~/.config/ds4cc/config.toml`; every key
is optional). Top-level keys must stay above the first `[table]`. This is
`packaging/linux/config.toml` uncommented.

```toml
profiles      = 2               # 1..5
long_press_ms = 750             # hold time that triggers a _long action
profile_lightbar = []           # e.g. [[255, 140, 0], [0, 120, 255]]

[buttons]                       # P1 "omp" (Omarchy)
cross      = "macro:+enter ~15 -enter"
circle     = "macro:+escape ~15 -escape"
triangle   = "macro:\"/switch\" +enter ~15 -enter"
square     = "macro:\"/restart\" +enter ~15 -enter"
share      = "macro:\"/export\" +enter ~15 -enter"
options    = "macro:+super ~5 +alt ~5 +enter ~11 -super ~5 -alt ~5 -enter ~5 \"cd projects\" +enter ~5 -enter ~5 \"omp\" +enter ~5 -enter"
l1         = "workspace:prev:1-5"
r1         = "workspace:next:1-5"
l2         = "super+alt+space"
r2         = "super+space"
l2_full    = ""
r2_full    = ""
l3         = "macro:+alt ~5 +a ~17 -alt ~5 -a"
l3_long    = "macro:+super ~5 +a ~5 -super ~5 -a ~17 +super ~5 +c ~5 -super ~5 -c"
r3         = "macro:+shift ~5 +alt ~17 -shift ~5 -alt"
r3_long    = "macro:+super ~5 +v ~5 -super ~5 -v ~17 +enter ~5 -enter"
ps         = "profile:next"
touchpad      = "mouse:left"
touchpad_long = "macro:+contextmenu ~5 -contextmenu"
mute       = ""
dpad_up    = "repeat:up"
dpad_down  = "repeat:down"
dpad_left  = "repeat:left"
dpad_right = "repeat:right"
# every other <button>_long = ""

[profile_1]                     # P2 classic v3.2.0 (also [profile_2] .. [profile_4]); same keys as [buttons]
cross      = "enter"
circle     = "escape"
square     = "new-window"
triangle   = "tab"
l1         = "previous-window"
r1         = "next-window"
l2         = "hold:ctrl+super"
r2         = "kill-window"
l2_full    = ""
r2_full    = ""
l3         = "launcher:godspeed"
r3         = "ctrl+u"
share      = ""
options    = ""
ps         = "profile:next"
touchpad   = "new-window -c ~"
mute       = ""
dpad_up    = "repeat:up"
dpad_down  = "repeat:down"
dpad_left  = "repeat:left"
dpad_right = "repeat:right"

[launchers.godspeed]            # built in; define more as [launchers.<name>]
text  = "| godspeed"
enter = true

[lightbar]                      # default lightbar colour
r = 255
g = 140
b = 0

[rumble]
on_profile_switch = false

[gyro]                          # motion-sensor cursor
enabled     = false
sensitivity = 12.0
dead_zone   = 1.5
activate    = ""
invert_x    = false
invert_y    = false

[stick_mouse]                   # left stick = precise cursor
enabled     = true
sensitivity = 7.0
dead_zone   = 6

[touchpad]                      # touchpad = cursor, Magic-Trackpad-like feel
enabled      = true
sensitivity  = 1.0              # Windows default 10.0
acceleration = true             # Windows default false (linear)

[scroll]                        # right stick = scroll
dead_zone   = 20
sensitivity = 1.0
horizontal  = true

[tmux]
auto_detect = true
prefix      = "Ctrl+B"

[voice]                         # adds "Open voice app" to the tray menu
app_command = ""
```

After editing, pick *Reload config* in the tray.

### Tray (waybar)

The tray is a StatusNotifierItem; on Omarchy it shows in waybar's tray. The
icon is dimmed while no controller is connected. Menu:

- status line — e.g. `DualSense · USB · P2 · 80%`, or *Waiting for controller*
  (plus *Input injection unavailable (/dev/uinput)* when that applies)
- *Profile* — radio items P1..Pn
- *Stick cursor*, *Touchpad cursor*, *Gyro cursor* (only with
  `[gyro] enabled = true`) — toggles
- *Open voice app* — only when `[voice] app_command` is set
- *Start on login* — enables/disables the systemd user unit (XDG autostart
  without user systemd)
- *Open config* — creates `~/.config/ds4cc/config.toml` from the commented
  template if missing, then opens it
- *Reload config*
- *Quit*

Omarchy notes: the icon may sit inside waybar's collapsed tray drawer (hover
the expand arrow). omegaG survives waybar restarts and a late waybar start —
it registers again when the tray watcher returns. If the icon disappears, run
`omarchy restart waybar`.

**Desktops without a system battery:** waybar's `battery` module adopts the
controller's battery (`/sys/class/power_supply/ps-controller-battery-*`) and
waybar aborts (SIGABRT) when the controller is unplugged or drops off
Bluetooth after being connected for a while — taking the tray with it.
Reproduced on waybar with a 40 s connect/remove cycle. Fix: remove
`"battery"` from `modules-right` in `~/.config/waybar/config.jsonc`, then
`omarchy restart waybar` (the omegaG tray status line shows the controller
battery instead).

GNOME needs the *AppIndicator and KStatusNotifierItem Support* extension;
without a tray the daemon keeps running.

### Microphone

`mute` is unmapped by default; the kernel then toggles only the controller's
mic LED. `mute = "mic:toggle"` toggles the system microphone through `pactl`
(PipeWire/PulseAudio) or `wpctl`. Deeper microphone integration is not
implemented yet.

### Bluetooth pairing

1. Hold **PS + Create** (Share on DualShock 4) until the lightbar flashes
   rapidly
2. Pair "DualSense Wireless Controller" from your desktop's Bluetooth
   settings

With both connected, USB is used first; `--device` pins one controller.

### Limits and not verified

- Bluetooth input uses the same kernel path as USB but was not tested on
  hardware; Bluetooth LED output framing is unverified.
- DualShock 4 is matched by the udev rule and device code but was not
  verified in this release.
- DualSense Edge back paddles and Fn buttons are not mapped.
- Microphone integration is limited to `mic:toggle`.
- Stick-jitter wakeups on real hardware are input events from the pad.

### Codex runtime is Windows-only

The optional OmegaG Codex controller runtime (`[codex_micro]`) remains a
Windows feature. The config section still parses on Linux (defaults apply),
but if `enabled = true` the daemon logs a warning and ignores it.

### Feature parity

| Feature | Windows | Linux |
|---|:---:|:---:|
| Button → key combo mapping | ✓ | ✓ (evdev/uinput, active xkb layout) |
| D-pad hold-repeat, chords | ✓ | ✓ |
| Macros (`macro:`), long press (`<button>_long`) | ✓ | ✓ |
| Workspace cycling (`workspace:`) | ✗ | ✓ (Hyprland) |
| Touchpad acceleration | opt-in (`acceleration = true`) | ✓ (default) |
| Mouse via touchpad / left stick, scroll | ✓ | ✓ |
| tmux keybind auto-detect | ✓ (via WSL) | ✓ (native) |
| Claude Code keybindings detect | ✓ | ✓ (native) |
| Launcher actions (`launcher:<name>`) | ✓ | ✓ |
| Mic toggle (DualSense mute button) | ✓ (Core Audio) | ✓ (`mic:toggle`, `pactl`/`wpctl`) |
| Tray menu | ✓ | ✓ (own menu, see above) |
| Auto-start toggle | ✓ (registry) | ✓ (systemd --user / XDG autostart) |
| Self-update | ✓ (installer) | ✗ (re-run `install.sh`) |
| Codex controller runtime | ✓ | ✗ (Windows-only) |
| Wispr Flow integration | ✓ | via `[voice] app_command` |

Testing on Linux: [`tools/linux-e2e/README.md`](tools/linux-e2e/README.md).

## Acknowledgments

- **[@Ryochan7](https://github.com/Ryochan7)** / [DS4Windows](https://github.com/Ryochan7/DS4Windows) — DualShock 4 & DualSense HID research and tooling that made this project possible. Full note in [CREDITS.md](CREDITS.md).

## License

MIT

