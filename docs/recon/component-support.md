# Recon: extended DualSense component support (Linux port)

Lead: component-support. Base revision `428cf99`. Branch actually checked out in this worktree:
`tower/recon/components`. Scope: feasibility only — no product code changed.

Date: 2026-12-09. Host: Arch, kernel `7.2.11-arch1-1`, Hyprland 0.56.2, real DualSense on USB
(`054c:0ce6`, hidraw10, gamepad `event21`, motion `event22`, touchpad `event23`, headset jack
`event24`, LED class `input29:*`).

## 0. How this was produced

- The `task` tool reports agent spawning disabled in this seat, so the four planned child slices
  (output path, touchpad/stick/gyro, profiles, tests/checkpoints) were executed by the lead
  directly. Every claim below is cited to a file:line, an official source, or a host
  measurement taken in this session.
- No protocol-lead message was needed: the kernel driver and DS4Windows sources settled every
  LED/rumble question for this report.
- External sources (fetched 2026-12-09 into `/fast/scratch/component-support/`):
  - Linux `drivers/hid/hid-playstation.c` (torvalds/linux master, raw GitHub; sha256
    `8f8870b6…5d02b9a`; matches the host module `hid_playstation`, author Sony Interactive
    Entertainment). Cited as `hp.c:<line>`.
  - DS4Windows `DS4Windows/DS4Library/InputDevices/DualSenseDevice.cs` (Ryochan7/DS4Windows
    master, raw GitHub; sha256 `009d067c…4a4952`). Cited as `DSD.cs:<line>`.
- Installs: none.

### Host measurements (taken this session, read-only apart from one no-op write)

| Probe | Result |
|---|---|
| hidraw10 input cadence, idle, 1 s, `poll()` | **253 reports/s**, every report exactly **64 B** (report ID `0x01` included) |
| USB endpoint (`/sys/bus/usb/devices/8-3/8-3:1.3/ep_*`) | IN `0x84` and OUT `0x03`, 64 B, `interval 4ms`, high speed (480) |
| Report descriptor (`/sys/class/hidraw/hidraw10/device/report_descriptor`, 289 B, sha256 `4f487675…08d37994`) | `in:0x01`=64 B, **`out:0x02`=48 B**, feature `0x05`=41, `0x09`=20, `0x20`=64, … |
| Feature `0x20` firmware info | hw `0x0414`, fw `0x0110002a`, **update_version `0x0630`**, build `Jul  4 2025 10:10:32` |
| Feature `0x05` calibration | 41 B returned, non-zero (usable for gyro/accel calibration) |
| Idle frame (center sticks) | sticks `7f 7f 80 80` (LX idles at 127, not 128), gyro ≈ (3,-6,2) noise, accel ≈ (21, 7995, 1350) ≈ 1 g on Y, touch `80000000 80000000` (both inactive), status[0] `0x29` |
| Output write: 48 B, `valid_flag1=0x10`, player mask `0x04` (= the state the kernel already showed, so no visible change) | `os.write` returned 48 in 1.27 ms |
| evdev idle event rate, 1 s | `event21` gamepad **0**, `event23` touchpad **0**, `event22` motion **1380** (sensor noise + `MSC_TIMESTAMP`) |
| Node access | `event21` has a `user:vgpnk` ACL; `event22`/`event23` are `root:input 0660` without the ACL (readable here only because vgpnk is in group `input`); `/dev/uhid` is `root 0600` |
| LED class | exactly one multicolor `input29:rgb:indicator` (`multi_index=red green blue`, max 255), five `input29:white:player-{1..5}` (max_brightness **1**); all files are `root 0644` |
| Hyprland `hyprctl devices` | lists `sony-interactive-entertainment-dualsense-wireless-controller-touchpad` as a **mouse** |
| Battery | `/sys/class/power_supply/ps-controller-battery-bc:c7:46:34:c5:66` → 100 %, Full |

Raw idle USB frame (real hardware, report ID included), useful as a fixture seed:

```
017f7f80800000bc08000000318497a80200faff02000a00561f6305190b45390080000000800000000009090000000000bc1d45392908003d6011642e2f2c29
```

## 1. Current omegaG component surface

### 1.1 Output (lightbar, player LEDs, mute LED, rumble)

- `OutputState` fields: `lightbar_r/g/b`, `rumble_left/right`, `player_leds`, `mute_led`
  (`src/output.rs:49-62`). No trigger-effect, haptic-power, LED-brightness, or audio fields.
- DualSense USB frame (`src/output.rs:88-104`): 48 B, ID `0x02`; `[1]=0x0F` (compatible
  vibration + haptics select + both trigger-effect enables), `[2]=0x15` (mute LED + lightbar +
  player LEDs), `[3]` right motor, `[4]` left motor, `[9]` mute LED, `[39]=0x02` (lightbar setup
  enable), `[42]=0x02` (fade-out), `[43]=0x00` (brightness), `[44]` player mask, `[45..47]` RGB.
  Every offset matches the kernel's common struct (`hp.c:270-299`, ID byte + 47 B) and DS4W
  (`DSD.cs:1049-1145`). The 48 B length matches this unit's descriptor (`out:0x02`=48); the kernel
  sends 63 B (`hp.c:86`, `hp.c:309-314`) and the device accepts both.
- DualSense BT frame (`src/output.rs:108-129`): `[1]=0x02` fixed tag, common section at `[2]`,
  CRC seed `0xA2`. This is DS4W's layout (`DSD.cs:1184-1201`). The kernel instead writes
  `seq_tag` (sequence in the high nibble, incremented every report) at `[1]` and tag `0x10` at
  `[2]`, so its common section starts at `[3]` (`hp.c:300-307`, `hp.c:1256-1269`). Both layouts
  exist in shipping drivers; the Linux BT write path has **not** been tested on hardware (BT is
  out of scope for this USB-first stage).
- Linux writer (`src/main.rs:862-895`): a `tokio::time::interval(100ms)` loop that always sends the
  configured static `[lightbar]` colour, rumble 0/0, the atomic profile mask, and
  `mic::MIC_MUTED`, whether or not anything changed. It costs 10 `spawn_blocking` jobs and 10 Vec
  allocations per second, permanently.
- Windows writer (`src/main.rs:645-722`): the same 100 ms tick plus codex overlays: lightbar from
  `compose_rgb`, voice colours `[180,0,255]` and `[0,220,220]`, rumble left **42** pulsed at 250 ms
  while the selected slot is RequiresInput, rumble right **28** pulsed while Finalizing. Windows
  rumble is therefore codex-only, and the Linux port (codex is Windows-only, SPEC.md §1/§5) has no
  rumble at all.
- Profile LED path: the input loop stores `profile_led_mask()` into an `Arc<AtomicU8>` on change
  (`src/main.rs:807-812`); the output loop reads it on the next tick (≤100 ms + ≤5 ms of lock wait).

### 1.2 Write/read concurrency, lifetimes, lost writes

- One `Arc<Mutex<HidDevice>>` serves both reads and writes (`src/hid.rs:148-219`). `read()` holds
  the mutex inside `spawn_blocking` for up to `read_timeout(5ms)`, so a write waits up to 5 ms.
  Each read allocates a fresh `Vec` and a blocking task; at 253 reports/s that is ~253 tasks plus
  allocations per second, plus a 4 ms sleep on empty reads (`src/main.rs:777`).
- Write errors log at `debug` and are dropped (`src/hid.rs:205-218`). The next 100 ms tick heals
  them, because every frame carries the full state. This is the only reason the current design is
  correct: **the periodic resend is the recovery mechanism.** A change-only writer must keep a
  re-send-on-failure path plus a slow keepalive.
- Last writer wins against the kernel. `hid-playstation` is bound (`DRIVER=playstation`) and
  writes the same output report on its own events: FF rumble from any evdev client
  (`hp.c:1649-1662`), LED-class writes, and **its own mute-button toggle of the mute LED and the
  hardware mic power-save mute** (`hp.c:1505-1520`, `hp.c:1408-1420`). omegaG asserts
  `valid_flag0=0x0F` with zero motors and zero trigger parameters every 100 ms, which **cancels any
  game/Steam rumble or adaptive-trigger effect within 100 ms**, and overwrites the kernel's
  mute-LED state with `MIC_MUTED`.
- On disconnect, `output_task.abort()` (`src/main.rs:428`) cannot cancel a `spawn_blocking` write
  already in flight. It is harmless: the closure owns an `Arc` clone and the device is dropped when
  it finishes.
- History: Windows commit `ed908e1` ("rumble not firing — ticker was overwriting motor values every
  33ms") fixed exactly this lost-write class once already, by sharing motor atomics with the ticker.
  Any rumble feature must route through the single writer's state and never call `write` directly.

### 1.3 Input parse coverage

- Parsed: sticks u8, 15 buttons + hat, two touch points (`active`, x, y) (`src/input.rs:61-75`,
  `175-206`).
- Not parsed: analog triggers (`[4]`,`[5]`, the gamepad's `ABS_Z/ABS_RZ` 0..255, `hp.c:770-775`),
  sequence/counter, **touch contact ID** (bits 0-6) and touch packet counter, gyro/accel
  (`hp.c:254-256`, report bytes 16-27), sensor timestamp, status/battery/jack (`hp.c:262`),
  and the Edge Fn1/Fn2/paddles (`buttons[2]` bits 4-7, `hp.c:116-119`, `hp.c:1499-1507`). The
  mapper's `parse_buttons` reads b2 bits 0-2 only.

## 2. Feature classification

Legend: **Source** = what the protocol and official drivers prove. **Config** = proposed TOML
representation (defaults keep today's behaviour). **Verify** = empirical check.

| # | Feature | Source-supported capability | In Windows mapper today? | Config representation | Empirical verification | Verdict |
|---|---|---|---|---|---|---|
| L1 | Lightbar colour | One RGB triple, 8 bit per channel (`hp.c:295-297`); a single multicolor LED with `num_colors=3` (`hp.c:871-901`); host shows exactly one `input29:rgb:indicator` | Yes, static `[lightbar]` (Windows adds codex overlays) | existing `[lightbar] r g b` | write a frame and watch the bar (HW-05); the kernel LED class is not a reliable readback | **Keep as is** |
| L2 | **Five independently addressable RGB edge LEDs** | **Not supported.** The protocol has one RGB group for both touchpad-side strips (one triple in `hp.c:289-297` and `DSD.cs:1143-1145`; DS4W `valid_flag1` comment "0x04 Toggling LED strips on the sides of the Touchpad", `DSD.cs:1061`). The five addressable LEDs are the **white player LEDs**, on/off only (`max_brightness=1`, host sysfs) | No | none | n/a | **Reject** |
| L3 | Player LEDs (5 white dots) | 5-bit mask `0x00-0x1F` left→right, `0x04` = centre; bit `0x20` = set instantly without fade (`DSD.cs:1139`); enable flag `valid_flag1` bit4 (`hp.c:163`) | Yes, profile indicator | the profile table (§3); optional `[player_leds] mode = "profile"\|"off"` | HW-04 (mask walk, photo per mask) | **Keep; fix the table (§3)** |
| L4 | LED brightness | Byte `[43]` (USB): `0x00` high / `0x01` medium / `0x02` low (`DSD.cs:1136-1137`; kernel names it `led_brightness`, `hp.c:293`, and never sets it). omegaG `0x00`, DS4W `0x02` | Fixed high | optional `[player_leds] brightness = "high"\|"medium"\|"low"` | HW-04 at each level: confirm which LEDs dim | Cheap, optional |
| L5 | Mute LED | `[9]`: 0 off / 1 on / 2 pulse (`src/output.rs:60-61`; `hp.c:282`) | Yes, mirrors system mic mute | none (mic stage) | covered by the mic stage | **Mic deferred** (§5) |
| R1 | Rumble (two motors) | `motor_right` (light/high-frequency) and `motor_left` (heavy/low-frequency), **u8 0–255 each = 256 levels** (`hp.c:274-276`). Kernel FF maps 16-bit magnitudes `/256` (`hp.c:1659-1660`). This firmware (update `0x0630` ≥ `2.21`) supports "vibration v2": set `valid_flag2` bit2 instead of `valid_flag0` bit0 (`hp.c:1334-1338`, `hp.c:1806`; DS4W uses `[39]=0x06`, `DSD.cs:1131`). omegaG sends `[39]=0x02` + `valid_flag0` bit0, i.e. the legacy emulation | Windows: codex-only (L **42**/255 ≈ 16.5 %, R **28**/255 ≈ 11 %, 250 ms pulse). Mapper: **no** | proposed action grammar `rumble:<left 0-255>,<right 0-255>,<ms>`; `[rumble] enabled, intensity_scale` | HW-06: step 0/64/128/255 per motor; HW-07: legacy vs v2 feel; check whether the device times out a held value (DS4W re-sends every 4 s while rumble is set, `DSD.cs:1173-1176` [INFERENCE: a device-side timeout]) | **Feasible; not a Windows-mapper feature** → add only on request (§4 stage 4) |
| R2 | Haptic power reduction | `[37]` low 3 bits: 0..7 = 100 %, 87, 75, 62, 50, 37, 25, 12 % (`DSD.cs:138-148`, `DSD.cs:1123`); needs `valid_flag1` bit6 (DS4W `0x55`, `DSD.cs:1064`) | No | `[rumble] power = 0..7` | HW-06 at two levels | Defer (rides on R1) |
| R3 | Voice-coil "true" haptics | Driven by the USB audio interface, not HID (DS4W/kernel HID paths only do compatible rumble) | No | — | — | **Reject** (out of scope) |
| T1 | Adaptive triggers | Right `[11..20]`, left `[22..31]` (USB), mode plus force parameters, enabled by `valid_flag0` bits 2/3 (`DSD.cs:1096-1120`); semantics partly unknown even in DS4W's own comments | No | — | — | **Reject/defer**. But stop asserting `valid_flag0` bits 2/3 unless the feature owns them (coexistence, §1.2) |
| P1 | Touchpad cursor | 2 contacts, 7-bit contact ID, X 0..1919, Y 0..1079 (`hp.c:139-147`, `177-178`); the kernel exposes an MT `INPUT_PROP_BUTTONPAD` clickpad (`hp.c:948-966`) | Yes (contact 0 only) | existing `[touchpad]` | HW-08 (§2.1) | **Keep; fix tracking (§2.1)** |
| P2 | Touchpad click | `buttons[2]` bit1 (`hp.c:112`); the kernel maps it to `BTN_LEFT` on the touchpad node | Yes (profile map, otherwise `MouseClick`) | existing `[buttons] touchpad` | HW-03 | Keep |
| S1 | Sticks | u8 0..255, kernel `fuzz 0 flat 0` (`hp.c:766-775`) = raw, no kernel deadzone; idle centre measured at (127,127)/(128,128) | Yes (left = cursor, right = scroll) | existing `[stick_mouse] dead_zone`, `[scroll] dead_zone` | HW-09 (§2.2) | Keep; deadzone notes (§2.2) |
| S2 | Analog triggers L2/R2 | u8 0..255 at report `[5]`/`[6]` | No: digital bits only, L2 = held Ctrl+Super | — | — | Not needed for parity |
| G1 | Gyro / accel | s16 ×3 each; the kernel calibrates from feature `0x05` to 1024 units/(°/s) and 8192 units/g (`hp.c:173-176`, `1023-1145`) and publishes `event22` with `MSC_TIMESTAMP` (sensor ticks/3 = µs, `hp.c:1575-1589`); feature `0x05` read OK on this unit | **No** (no gyro in omegaG on any OS) | if added: `[gyro] enabled=false, mode="mouse", hold_button="r1", sensitivity` | HW-10 | **Gap; defer** (§4 stage 5) |
| E1 | Edge Fn1/Fn2/paddles | `buttons[2]` bits 4-7, Edge only (`hp.c:116-119`); the kernel emits `BTN_TRIGGER_HAPPY1-4` | No | `[buttons] fn1 fn2 left_paddle right_paddle` | needs Edge hardware (not on host) | Defer, cheap later |
| E2 | Edge on-device profiles | Not exposed in the documented input report; the kernel exposes only the Fn/paddle buttons | n/a | — | — | **Reject** |
| B1 | Battery | status[0] low nibble = capacity step, high nibble = charge state (`hp.c:122-123`); the kernel already publishes a `power_supply` | No | tray read-only label | compare against sysfs (100 %/Full now) | Optional tray nicety via sysfs; no HID work |
| M1 | Microphone (mute integration, LED) | — | Windows: yes | — | — | **Deferred by name**, lowest priority (§5) |

### 2.1 Touchpad: contact tracking, click, conflicts

Current behaviour (`src/mapper.rs:829-851`): only `touchpad[0]` is used; deltas are computed
against `prev_touch` and reset when slot 0 goes inactive. The contact ID is discarded in the parser
(`src/input.rs:184-200`).

Gaps, each with a deterministic fixture:
1. **Finger handoff.** Finger A lifts while finger B stays: slot 0 goes inactive and slot 1 still
   tracks B. The cursor stops although a finger is down, and when B later migrates to slot 0 the
   motion resumes without a jump only because `prev_touch` was cleared. Fix: track by contact
   ID; the primary finger is the oldest active ID.
2. **ID change inside slot 0 between two frames.** If finger A lifts and finger C lands within one
   4 ms frame, slot 0 stays active with a new ID and a new position, and the cursor **jumps** by the
   full distance. Fix: reset `prev_touch` whenever the contact ID changes.
3. **Click jitter.** Pressing the pad moves the contact a few units; no suppression exists. libinput
   and DS4W both dampen motion around a click. Fix: ignore motion while the click bit rises and for
   N frames after.
4. **Double cursor (Linux-only, high impact).** The kernel touchpad node is a clickpad that
   libinput/Hyprland already drive as a mouse (`hyprctl devices`). With omegaG's touchpad mouse also
   on, every swipe moves the pointer **twice** (libinput + uinput), and a pad press can click twice
   (`BTN_LEFT` from libinput plus the mapped action). Fix options, in order: (a) `EVIOCGRAB` on the
   touchpad evdev node while omegaG runs (hidraw still delivers reports; this hides the pad only
   from libinput); (b) a documented Hyprland `device { name = …-touchpad; enabled = false }`
   rule. (a) needs read access to `event23`, which udev does not grant today (no ACL; group
   `input` only); add a `uaccess` rule in `packaging/linux/99-ds4cc.rules`.
5. **Defaults drift** (no behaviour claim, just inconsistencies to settle): `TouchpadConfig`
   default sensitivity `10.0` (`src/config.rs:303-307`), `MapperState::default` `1.5`
   (`src/mapper.rs:566`), README `1.5` (`README.md:169`). Stick dead zone: config `6`
   (`src/config.rs:283`), mapper default `15` (`src/mapper.rs:560`).

Two-finger scroll and tap-to-click are not Windows features; do not add them.

### 2.2 Sticks: range, deadzone, calibration

- Raw range is 0..255 with no kernel calibration (`hp.c:766`, `flat 0`). The idle centre on this
  unit is LX 127 / LY 127 / RX 128 / RY 128, so `lx-128 = -1`. It is inside every configured dead
  zone, so no drift today.
- The dead zone is a per-axis **square** (`src/mapper.rs:876-886`, `768-777`), not radial: a
  diagonal under the threshold on one axis loses that axis. This is shared Windows behaviour;
  keep it for parity, and record a radial option as a possible later improvement.
- **Stick-mouse is off at boot**: `mouse_stick_active` starts `false` (`src/main.rs:226-228`, comment
  "false = touchpad, true = left stick"), and `process_stick_mouse` returns early when it is false
  (`src/mapper.rs:867`). The mapper comment says "Default true so DualSense gets both"
  (`src/mapper.rs:532-535`). Windows shares this code, so the behaviour is the same on both OSes;
  flag it to the parent as a doc/intent mismatch, not a Linux bug.
- No stick calibration exists in the protocol path (DualSense calibrates its sticks internally);
  calibration is out of scope.

### 2.3 Gyro scope

Not present in any omegaG version, so it is a pure addition. If it is ever wanted, the cheapest
correct source is the kernel `event22` (already calibrated and timestamped, event-driven), not
hidraw re-parsing plus a reimplementation of `hp.c:1023-1145`. Cost: `event22` emits about 1380
events/s even when idle (measured), so a gyro mode must open the node **only while enabled or
while its hold button is down**, or it breaks the idle-resource goal. Access needs a udev rule (no
ACL on `event22` today).

## 3. Profiles: hardware LED patterns vs software mapper

The standard DualSense (`0ce6`) has **no on-device profiles**. "Five hardware profiles" can only
mean the five player-LED positions. The Edge's on-device profiles are not exposed (E2).

| Slot | PS5 / Linux kernel (`hp.c:1722-1728`) | DS4Windows slot mask (`DSD.cs:1377-1402`) | omegaG today (`src/mapper.rs:45`) | Windows v2 history (`a3efded`) |
|---|---|---|---|---|
| 1 | `0x04` `--x--` | `0x04` | P1 `0x04` | Default `0x04` |
| 2 | `0x0A` `-x-x-` | `0x0A` | P2 `0x0A` | Tmux `0x0A` |
| 3 | `0x15` `x-x-x` | `0x15` | P3 **`0x1B`** `xx-xx` | — |
| 4 | `0x1B` `xx-xx` | `0x1B` | P4 **`0x1F`** `xxxxx` | — |
| 5 | `0x1F` `xxxxx` | (slot 5 `0x11`, slot 6 `0x0E`, slot 7 `0x1F`) | — | — |

Findings:
- `PROFILE_PLAYER_LEDS = [0x04, 0x0A, 0x1B, 0x1F]` skips Sony's P3 pattern. The doc comment
  "same bit layout Sony uses for player assignment" (`src/mapper.rs:37-44`) is accurate only for
  P1/P2: omegaG's P3 shows the console's P4 pattern and its P4 shows the console's P5.
- Correcting the masks or adding P5 changes **shared** code and therefore visible Windows behaviour.
  Recommendation: keep `[0x04,0x0A,0x1B,0x1F]` and `PROFILE_COUNT = 4` (Windows parity, all four
  are visually distinct) and fix only the comment. A five-profile mode with the kernel table would
  be a deliberate shared change needing parent/Windows sign-off; it is not done here.
- Transitions and toggles (shared Windows/Linux semantics, preserve them):
  - PS rising edge cycles P1→P2→P3→P4→P1 (`src/mapper.rs:651-659`). Mapped buttons fire on rising
    edge only, so a button held across a switch does not re-fire. L2's Ctrl+Super hold is
    profile-independent and released safely on link loss (`force_release_holds`,
    `src/mapper.rs:752-759`).
  - **Profile resets to P1 on every reconnect, including the BT→USB auto-switch**: `MapperState::new`
    runs per connection (`src/main.rs:738`) and the LED atomic is re-created
    (`src/main.rs:362`). This is the same on Windows; changing it (keeping the profile across
    reconnects) is optional and cheap (hoist the `Profile` out of the per-connection state).
  - P2–P4 fall back to `ButtonsConfig::default()` when `[profile_N]` is absent
    (`src/config.rs:14-21`, `src/mapper.rs:585-587`). Out of the box, all four profiles map
    identically and only the LEDs change.
  - The tray has only `SetStickMode` (`src/tray.rs:14-16`). Windows v2 sent
    `TrayCmd::SetProfile` (visible in `e62224e`'s diff context); that path is gone, so the tray
    no longer shows the active profile on either OS.
  - The PS button also reaches every evdev client as `BTN_MODE` (`hp.c:1497`): Steam or other
    launchers may react while omegaG cycles profiles. This is a coexistence note, not fixable
    without grabbing `event21`, which would break games.
  - Instant switch: `e62224e` removed the blink animation; today's write lands within ≤100 ms. Bit
    `0x20` (instant, no fade) is available (`DSD.cs:1139`) but omegaG's masks do not set it.
    Optional: set `0x20` on profile change for crisper feedback. Low risk; verify on hardware
    (HW-04).

## 4. Feasible staged implementation

Each stage is independently shippable, keeps Windows byte-identical unless stated, and lists its
owner boundary.

**Stage 0: fixtures and checkpoints (no behaviour change).** Owner: `tests/` and a new
`tests/fixtures/dualsense/`.
- Commit captured real frames (idle, each button, touch one/two fingers, ID handoff) as hex
  fixtures; the idle frame from §0 is the seed.
- Add pure tests: `input::parse` on real frames; `output::build_report` golden bytes; mapper
  sequences for §2.1 gaps 1-3 (they fail today, which pins the fix).

**Stage 1: Linux output writer becomes change-driven (USB).** Owner: `src/main.rs`
Linux `run_output_loop` only (`:862-895`), plus a pure `OutputPlanner` in a new Linux-or-shared
module. `build_report` stays as is.
- Write on state change (profile mask, mute, lightbar) and on write failure; keep one slow keepalive
  (≥1 s, or none) after verifying on hardware that the LED state persists (HW-05).
- Only set the valid flags the daemon owns: drop `valid_flag0` (rumble and triggers) from the
  Linux frame while rumble is unused, so kernel FF and game effects survive. This needs a
  `build_report` variant or a flags field; keep the Windows frame identical.
- Idle cost drops from 10 writes/s to ≈0.

**Stage 2: event-driven input and touchpad correctness.** Owner: `src/hid.rs`,
`src/input.rs` (contact ID + counter), and `src/mapper.rs` `process_touchpad` only.
- Replace the 5 ms-timeout read plus 4 ms sleep with a blocking `poll()` read on a dedicated thread
  (one reusable buffer, no per-read task). hidraw still delivers 253 frames/s while the controller
  is connected, so add "drop frame if bytes 1-4, 8-11 and 33-40 are unchanged" before the mapper.
  This is a cheap filter; the alternative is evdev nodes, which are silent at idle (measured 0
  events/s on `event21`/`event23`) but split one frame across three nodes.
- Contact-ID tracking, click damping, `EVIOCGRAB` (or the documented Hyprland rule) on the
  touchpad node, plus a udev rule for `event23`.

**Stage 3: profile polish (shared, needs parent sign-off).** Owner: `src/mapper.rs` constants
and comments plus the `src/tray*.rs` profile label.
- Fix the LED comment; optional instant bit; optional profile persistence across reconnects;
  tray profile display. No five-profile change without sign-off.

**Stage 4: rumble as a mapped action (only if requested; not in the Windows mapper).**
Owner: `src/mapper.rs` (action grammar), `src/output.rs` (v2 flag when `update_version >= 0x0215`),
and the output planner.
- Route the shared motor state through the single writer (the `ed908e1` lesson); set flags only
  while a rumble is active, then release once.

**Stage 5: gyro, Edge buttons, BT (later).** Gyro via `event22` with on-demand open; Edge buttons are
a parser + config addition; the BT output layout question (§1.1) goes to the protocol lead with a
BT hardware checkpoint.

**Mic: deferred** (§5).

## 5. Microphone: deferred by name

Lowest priority; recorded only as a risk for whoever picks it up. On a mute press, both the kernel
(hardware mic power-save mute + mute LED, `hp.c:1505-1520`) and omegaG (`mic::toggle_mute` on
system audio, `src/main.rs:830-835`) act, and omegaG then overwrites the mute LED every 100 ms
from `MIC_MUTED`. No work is proposed in this recon.

## 6. Tests and empirical checkpoints

### 6.1 Headless, no polling

- Pure layers are already headless: `input::parse`, `state::decode_report`, `output::build_report`,
  and `MapperState::update` (74 tests in `src/mapper.rs`, among them
  `ps_cycles_four_profiles_and_leds`, touchpad and stick sets). Extend these with real-frame
  fixtures; no I/O needed.
- `tests/virtual_dualsense.rs` uses `sleep(200ms)` to let udev settle and `fetch_events` + `sleep(10ms)`
  ×100 loops (`tests/virtual_dualsense.rs:152`, `192`, `227`, `254`; evdev 0.13.2 has
  `VirtualDevice::enumerate_dev_nodes_blocking`, `uinput.rs:295`). Replace them with
  `poll(2)` on the evdev fd and a hard deadline (or evdev's tokio `EventStream`), and find the node
  through the uinput device's own sysfs path (`VirtualDevice::enumerate_dev_nodes_blocking`)
  instead of sleeping. The tests become deterministic and wake exactly when events arrive.
- Output-loop timing: make the planner pure (`fn next(&mut self, desired, now) -> Option<Vec<u8>>`)
  and test it with fake `Instant`s. If it stays async, use `#[tokio::test(start_paused = true)]`,
  which needs tokio's `test-util` feature in `[dev-dependencies]`.
- New-driver end-to-end without hardware: a `/dev/uhid` virtual device with this unit's 289-byte
  descriptor and `054c:0ce6` on `BUS_USB` makes `hid-playstation` bind and create the same
  hidraw plus three evdev nodes. The test must answer `UHID_GET_REPORT` for features
  `0x05`/`0x09`/`0x20`, feed fixture frames as `UHID_INPUT2`, and assert on
  `UHID_OUTPUT` what omegaG wrote. `/dev/uhid` is `root 0600` on this host, so mark it
  `#[ignore]` and gate it on access, like the uinput skip. [INFERENCE: kernel bind on a uhid
  device with a matching ID; not run in this recon.]

### 6.2 Hardware-empirical USB checkpoints (opt-in)

Proposed `tests/hw_dualsense.rs`, every test `#[ignore]` and gated on `OMEGAG_HW=1`. Each test
locates the device by VID/PID in `/sys/class/hidraw/*/device/uevent`, uses `poll()` with deadlines
(no sleeps), and prints a one-line PASS record to append to `docs/recon/hw-log.md`.

| ID | Checkpoint | Pass criterion (this host's baseline) |
|---|---|---|
| HW-01 | Enumerate + descriptor | hidraw found; descriptor sha256 = `4f487675…08d37994` (or a recorded new one); `out:0x02`=48 |
| HW-02 | Input cadence | 64 B frames at ≈250/s ±10 % over 1 s |
| HW-03 | Buttons/touch (operator prompts) | each prompted input decoded within 10 s; touch ID/X/Y in range |
| HW-04 | Player-LED walk | write `0x04,0x0A,0x15,0x1B,0x1F` (±`0x20`); operator confirms; restore the kernel mask |
| HW-05 | Persistence | set lightbar once, no keepalive for 60 s, operator confirms it held (decides stage 1 keepalive) |
| HW-06 | Rumble range | each motor at 64/128/255 for 300 ms, then 0; confirm stop |
| HW-07 | Vibration v2 | same as HW-06 with `valid_flag2` bit2; firmware `update_version` ≥ `0x0215` |
| HW-08 | Touchpad double-cursor | with omegaG running: pointer delta from libinput vs uinput; zero libinput delta after the grab |
| HW-09 | Stick centre | idle mean/max over 2 s per axis within the dead zone |
| HW-10 | Gyro (stage 5) | `event22` at rest: |gyro| < 2 °/s after calibration |
| HW-11 | Coexistence | `fftest`-style FF on `event21` survives 1 s while omegaG runs (stage 1 goal) |

## 7. Uncertainties and risks

- BT output header layout (DS4W `[1]=0x02` versus kernel `seq|tag 0x10`): unverified on Linux;
  needs a BT checkpoint.
- What brightness byte `[43]` affects (player LEDs, lightbar, or both): DS4W documents the levels
  only; HW-04 settles it.
- The device-side rumble timeout implied by DS4W's 4 s re-send is [INFERENCE]; HW-06 settles it.
- uhid-based kernel binding is [INFERENCE]; it is not exercised here.
- `EVIOCGRAB` on the touchpad hides it from libinput for the whole session, including when omegaG
  is paused; the tray stick/touch toggle should release the grab when touchpad mode is off.
- Mapper tests exist at 74 functions in this revision; RECON.md's older count (60) is stale.

## 8. Suggested scoped checks for the parent

- `cargo test --bin ds4cc input:: output:: state:: mapper::tests::ps_cycles_four_profiles_and_leds`
  (pure, seconds).
- `cargo test --test virtual_dualsense` (needs `/dev/uinput`; vgpnk has the ACL).
- Re-run the §0 hidraw probe (1 s read + feature `0x20`) before stage 1 to re-baseline cadence and
  firmware.
