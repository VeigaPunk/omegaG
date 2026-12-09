# DualSense protocol recon (Linux port, USB-first)

Revision under study: `428cf99`. Host: Arch, kernel `7.2.11-arch1-1`, Hyprland 0.56.2, libinput 1.32.0.
Scope: protocol, kernel interaction, readiness-driven I/O and discovery, profile semantics. No product
code changed. Microphone behaviour is out of scope; it appears below only where it touches LED bytes.

Nothing was sent to the controller. No output reports, force feedback or LED writes, no grab, no
replayed input. The only host actions were read-only sysfs/udev/lsusb queries and two-second
non-exclusive reads of `hidraw10`, `event21`, `event22` and `event23`.

## 0. Sources and provenance

| Tag | Source | Pin |
|---|---|---|
| **K** | Official stable kernel `drivers/hid/hid-playstation.c` at tag `v7.2.11` (the running kernel): <https://git.kernel.org/pub/scm/linux/kernel/git/stable/linux.git/tree/drivers/hid/hid-playstation.c?h=v7.2.11> | sha256 `48a08ddd…c896`, 2990 lines. Byte-identical to `v7.2`. Scratch copy at `/fast/scratch/ds-protocol/` |
| **HC** | `drivers/hid/hid-core.c` at v7.2.11: <https://git.kernel.org/pub/scm/linux/kernel/git/stable/linux.git/tree/drivers/hid/hid-core.c?h=v7.2.11> | sha256 `d39dd0f3…e96b` |
| **HR** | `drivers/hid/hidraw.c` + `include/uapi/linux/hidraw.h` at v7.2.11 | sha256 `6b76a509…f9e9`, `9bca623c…d345` |
| **IN** | `drivers/input/input.c`, `drivers/input/evdev.c` at v7.2.11 | sha256 `b3ecf6d1…7a5`, `20368803…c5c` |
| **HA** | hidapi 2.6.6 crate (locked), vendored C backend `etc/hidapi/linux/hid.c` (`linux-static-hidraw` feature in use) | `~/.cargo/registry/src/index.crates.io-*/hidapi-2.6.6` |
| **DW** | DS4Windows `DualSenseDevice.cs` (the fork the repo documents, <https://github.com/ds4windowsapp/DS4Windows>), copy provided by Main | `/fast/scratch/omegag/DualSenseDevice.cs` sha256 `009d067c…4952`. Community/reverse-engineered evidence, **not** primary |
| **SONY** | Sony DualSense Edge PC manual: <https://controller.dl.playstation.net/controller/lang/en/2100005.html> | official vendor document |
| **HOST** | Read-only capture on this machine (§1) | 2026-12-09 |

Main's `/fast/scratch/omegag/hid-playstation.c` (sha256 `8f8870b6…`) differs from v7.2.11 only in
an allocator helper (`devm_kmalloc_objs` vs `devm_kmalloc_array`, line 880). It is a mainline
snapshot. It has no protocol differences, but line numbers below follow **K** (v7.2.11).

**Delegation note:** in this session the `task` tool reported "Agent spawning is currently
disabled", so no `flash-worker` children ran. I covered all four requested lanes myself:
(1) input layout, (2) output layout, (3) readiness design, (4) profile semantics. Each finding below
cites its primary source.

## 1. Host facts (read-only capture)

- USB: `054c:0ce6`, High Speed, `bcdDevice 1.00`. Interfaces: audio control/streaming (0,1,2) and
  HID (3). HID interrupt EP `0x84 IN` / `0x03 OUT`, 64 B, `bInterval 6` (2^5 microframes = 4 ms).
- `hidraw10` → `/sys/.../8-3:1.3/0003:054C:0CE6.000D`, `DRIVER=playstation`, `HID_UNIQ=bc:c7:46:34:c5:66`.
  `firmware_version=0x0110002a`, `hardware_version=0x00000414`.
- The input devices are all children of one HID device (`input29..32`):
  `event21` gamepad (`js0`), `event22` Motion Sensors, `event23` Touchpad (`mouse2`,
  `PROP=5` = POINTER|BUTTONPAD), `event24` Headset Jack.
- LED class: `input29:rgb:indicator` (one multicolor lightbar) and `input29:white:player-1..5`
  (five single-colour player dots). Sysfs nodes are `root:root 0644`, so the user cannot write them.
  The kernel's sysfs cache is not authoritative: `multi_intensity` reads `0 0 0` although probe set
  the lightbar to blue through the output worker.
- `power_supply/ps-controller-battery-bc:c7:46:34:c5:66`: `Full`, capacity 100.
- Access:
  - `hidraw10` user ACL comes from **steam-devices' `60-steam-input.rules`** (lines 41/44, which
    match both USB `ATTRS` and BT `KERNELS=="*054C:0CE6*"`), not from the repo rule. The repo rule
    `packaging/linux/99-ds4cc.rules` is not installed (`/etc/udev/rules.d` is empty).
  - `event21` gets its ACL from uaccess (`ID_INPUT_JOYSTICK`).
  - `event22`/`event23` have no user ACL, but the user is in group `input` (gid 992), so they are
    readable. `/dev/uinput` has a user ACL.
- Report descriptor (289 B, decoded): `IN 0x01` 64 B total; `OUT 0x02` 48 B total;
  `FEATURE` 0x05(41) 0x08(48) 0x09(20) 0x0A(27) 0x0B(42) 0x0C(42) 0x20(64) 0x21(5) 0x22(64)
  0x80–0x84(64/64/10/64/64) 0x85(3) 0xA0(2) 0xE0/F0/F1(64) 0xF2(16) 0xF4(64) 0xF5(4).
  Top-level collection is Generic Desktop / Game Pad (`05 01 09 05`), which is what
  `hid::find_all_controllers` filters on.
- **Measured idle rates (2 s, controller untouched):**

| Node | Events / reads | Wakeups |
|---|---|---|
| `hidraw10` | 501 reports (all 64 B) | 501 ⇒ **250 Hz always** |
| `event21` (gamepad) | **0** | **0** |
| `event23` (touchpad) | **0** | **0** |
| `event22` (sensors) | 2663 | 501 (250 Hz; gyro/accel/`MSC_TIMESTAMP` change every frame) |

- **Hyprland already consumes the DualSense touchpad as a pointer.** `hyprctl devices` lists the mouse
  `sony-interactive-entertainment-dualsense-wireless-controller-touchpad`. udev marks
  `ID_INPUT_TOUCHPAD=1`, and libinput 1.32 has no Sony quirk for it (`50-system-sony.quirks` covers
  only a Vaio). See §8 for the consequence.

## 2. USB input report 0x01: byte-accurate map

hidraw returns the report **with** the ID byte, so read buffers are 64 B and `buf[0]==0x01`.
Struct `dualsense_input_report` is in **K** [L245-L267](https://git.kernel.org/pub/scm/linux/kernel/git/stable/linux.git/tree/drivers/hid/hid-playstation.c?h=v7.2.11#n245)
(`static_assert` size 63). USB uses `&data[1]`
([L1453-L1455](https://git.kernel.org/pub/scm/linux/kernel/git/stable/linux.git/tree/drivers/hid/hid-playstation.c?h=v7.2.11#n1453)).

| USB byte | Field (K name) | Semantics (K unless marked) | Host sample |
|---|---|---|---|
| 0 | report ID | `0x01` | `01` |
| 1,2 | `x,y` | left stick, u8, rest 128 (L766-774) | `7f 7f` |
| 3,4 | `rx,ry` | right stick | `80 80` |
| 5,6 | `z,rz` | L2 / R2 analog 0–255 | `00 00` |
| 7 | `seq_number` | frame counter | `b1` |
| 8 | `buttons[0]` | bits0-3 hat (0=N … 7=NW, ≥8 centre, L579-581/L1479-1483); b4 □ b5 ✕ b6 ○ b7 △ (L98-102) | `08` |
| 9 | `buttons[1]` | b0 L1 b1 R1 b2 L2 b3 R2 b4 Create b5 Options b6 L3 b7 R3 (L103-110) | `00` |
| 10 | `buttons[2]` | b0 PS b1 touchpad-click b2 mic-mute (L111-113). **Edge only:** b4 Fn1(left) b5 Fn2(right) b6 left paddle b7 right paddle (L116-119, reported only if `is_edge`, L1499-1508). DW names b4/b5 `FnL`/`FnR` | `00` |
| 11 | `buttons[3]` | unused by K | `00` |
| 12–15 | `reserved[4]` | unused by K | `26 70 97 a8` |
| 16–21 | `gyro[3]` | le16 signed x(pitch),y(yaw),z(roll) → `ABS_RX/RY/RZ` after calibration | `0004 fffb 0003` |
| 22–27 | `accel[3]` | le16 signed x,y,z → `ABS_X/Y/Z` | `000e 1f4e 056c` (≈1 g on Y) |
| 28–31 | `sensor_timestamp` | le32, **units of 1/3 µs**, wraps at u32 (L1574-1589) | `0x35998204` |
| 32 | `reserved2` | — | `00` |
| 33–36 | `points[0]` | `contact` b7=1 inactive, b0-6 id; `x_lo`; `x_hi:4 \| y_lo:4`; `y_hi` → X=`x_hi<<8\|x_lo` (0–1919), Y=`y_hi<<4\|y_lo` (0–1079) (L236-242, L139-147, L177-178) | `80 00 00 00` |
| 37–40 | `points[1]` | same | `80 00 00 00` |
| 41–52 | `reserved3[12]` | unused by K. DW/community: trigger-feedback status at 42/43 and a second timestamp. **Unverified** | `00 09 09 00 00 00 00 00 1c 9a 99 35` |
| 53 | `status[0]` | low nibble battery 0–10 (×10 +5, capped 100); high nibble 0 discharging, 1 charging, 2 full, 0xA/0xB not-charging error, 0xF error (L122-123, L1610-1639) | `29` ⇒ 9 / full (matches power_supply) |
| 54 | `status[1]` | b0 headphone, b1 mic plugged, b2 mic-mute state (L124-127). DW additionally reads b3 as "charging" (**community only**) | `08` |
| 55 | `status[2]` | unused by K | `00` |
| 56–63 | `reserved4[8]` | — | `9f 27 e1 6d eb 52 d8 9c` |

Calibration (K L1023-1148): feature `0x05` (41 B) provides le16 at byte offsets
1..33 (gyro bias/plus/minus pitch-yaw-roll, gyro speed ±, accel ±x/y/z). The normalised outputs are:

- gyro: `raw * (speed_plus+speed_minus)*1024 / (|plus-bias|+|minus-bias|)`, giving 1/1024 °/s;
  range ±2048 °/s.
- accel: `(raw - (plus - range/2)) * 2*8192 / range`, giving 1/8192 g; range ±4 g.

A zero denominator falls back to identity scaling. Note that the kernel applies **no bias to gyro**
(`bias = 0`).

Current parser check (`src/input.rs`):

- USB `off=1` when `len==64 && data[0]==0x01`. Sticks at `off+0..3`, buttons at `off+7..9`,
  touch at `off+32/36`. All match K.
- It **ignores** triggers (5,6), gyro/accel/timestamp, `buttons[2]` b4-b7 (Edge), and battery/jack
  `status`. Gyro, battery and Edge support need new fields in `UnifiedInput` (a state-module change).

## 3. Bluetooth input report 0x31, and the CRC caveats

- Size 78. `data[0]=0x31`, `data[1]` is a BT header byte, `data[2..65]` is the same 63-B payload,
  so **BT byte = USB byte + 1**. `data[74..78]` is a le32 CRC (K L1456-1466).
- CRC is standard CRC-32 (reflected, poly 0xEDB88320, init 0xFFFFFFFF, final xor) over
  `[seed] ++ data[0..len-4]`. Seeds: input `0xA1`, output `0xA2`, feature `0xA3` (K L76-79,
  `ps_check_crc32` L742-750). `src/crc32.rs` matches for 0xA1/0xA2. It has no 0xA3 constant;
  feature-CRC is only needed if feature reports are validated on BT.
- **Kernel filtering caveat (HC L2174-2178):** when `hid-playstation` is bound, its `raw_event`
  runs *before* `hid_report_raw_event` → `hidraw_report_event`. A negative return `goto unlock`s.
  Consequences:
  - BT frames with a bad CRC (`-EILSEQ`) **never reach hidraw**.
  - Any report ID other than 0x01 on USB, or 0x31 on BT, also never reaches hidraw (`"Unhandled
    reportID"` returns -1, L1467-1469). On BT this includes the 10-B minimal `0x01` report.
  - Userspace BT CRC validation is therefore redundant (but cheap and correct) under
    hid-playstation. It matters only when the device is on `hid-generic` (driver unbound/blacklisted).
- **Extended-mode caveat:** K's probe already issues `GET_FEATURE 0x09` (pairing),
  `0x20` (firmware) and `0x05` (calibration) (L1783-1820). This is the same trigger
  `hid::activate_bt_extended_mode` uses, so under hid-playstation the pad is already in 0x31 mode.
  The extra 0x05 read is harmless.
- Lengths are fixed: K accepts only `size == 78` on BT and `== 64` on USB. The parser should match
  on exact length + ID instead of the current `data[0]==0x31` heuristic with a fallback offset of 1.
- No BT controller was available to exercise BT this session (USB-only host link). Everything on BT
  here is source-derived.

## 4. Output report: 0x02 USB / 0x31 BT

Common block `dualsense_output_report_common` is 47 B (K L270-299). USB = `[0x02] + common + 15
reserved` = 63 B in K. The descriptor declares 48 B, and omegaG/DW send 48 B (both are accepted;
hidraw forwards the caller's length, HR `hidraw_send_report` L113-161).

| common off | USB byte | Field | Notes |
|---|---|---|---|
| 0 | 1 | `valid_flag0` | b0 compatible vibration, b1 haptics select, b5 speaker vol, b6 mic vol, b7 audio control (K L154-158). DW: b2 right-trigger effect, b3 left-trigger effect (**community**) |
| 1 | 2 | `valid_flag1` | b0 mic-mute LED, b1 power-save (mic mute), b2 lightbar, b3 release LEDs, b4 player indicator, b7 audio control2 (K L159-164). DW also sets b6 "motor power level" (0x55) |
| 2,3 | 3,4 | `motor_right`, `motor_left` | compatible rumble |
| 4–7 | 5–8 | headphone/speaker/mic volume, audio_control | |
| 8 | 9 | `mute_button_led` | K writes 0/1. DW: 1 solid, 2 pulse |
| 9 | 10 | `power_save_control` | b4 mic mute |
| 10–36 | 11–37 | reserved (K) | **Adaptive triggers live here:** DW R2 at 11–17,20 and L2 at 22–28,31, haptic power 37. Not in the kernel; there is no official Linux API for adaptive triggers |
| 37 | 38 | `audio_control2` | |
| 38 | 39 | `valid_flag2` | b1 lightbar setup, b2 compatible vibration v2 (fw ≥ 2.21, K L1796-1810) |
| 41 | 42 | `lightbar_setup` | b1 = light out (fade) |
| 42 | 43 | `led_brightness` | player-LED brightness |
| 43 | 44 | `player_leds` | bits 0–4 = the five white dots. K's player-id patterns `0x04, 0x0A, 0x15, 0x1B, 0x1F` (L1722-1728). Bit 5 "instant/no-fade" is **DW only** |
| 44–46 | 45–47 | `lightbar_red/green/blue` | **one** RGB zone |

**LED topology (lane 2 acceptance):** K registers exactly one multicolour `rgb:indicator` (three
subLEDs R/G/B, L871-908) plus five single-colour `white:player-N` LEDs (L1744-1755, max_brightness 1)
and a mute LED bit.

- The two light strips beside the touchpad are a **single RGB lightbar**; there is no per-strip or
  per-segment addressing in the report.
- The five independently addressable LEDs are the **white player dots**, each on/off only (one bit,
  plus a global brightness byte). They cannot show colour.
- "Five independently addressable edge LEDs" and per-LED colour are not achievable. The closest
  substitutes are one RGB colour + brightness, plus five monochrome on/off dots.

**Haptics:**

- K exposes only `FF_RUMBLE` on the gamepad evdev (L783-790, L1649-1665): strong→`motor_left`,
  weak→`motor_right` (/256).
- True voice-coil haptics on Linux go through the USB **audio** interface (4-channel 48 kHz OUT,
  §1). That is out of scope with the microphone work.

**BT output framing: conflicting evidence, verify on hardware before shipping BT output.**

- K (L1251-1276, L301-309): `[0]=0x31`, `[1]=seq<<4 | tag(0)` (seq 0–15 incremented per report),
  `[2]=0x10`, common at `[3]`, CRC (seed 0xA2) at `[74..78]`.
- DW (L989-1014) and omegaG `build_dualsense_bt`: `[1]=0x02`, common at `[2]` (one byte earlier),
  no sequence.

The two framings disagree by one byte. Both are reported to work in the field, and no BT device was
present to settle it. The kernel layout is the primary-source default.

**What the current omegaG Linux frame does (src/output.rs:89-105, sent every 100 ms from main.rs:879-894):**

1. `valid_flag0=0x0F` with zero motors and zero trigger params. Every 100 ms this stops kernel
   `FF_RUMBLE` (games via SDL/evdev) and resets any adaptive-trigger effect another client set over
   hidraw (Steam).
2. `valid_flag1=0x15` rewrites the mute LED from PipeWire state. The kernel independently toggles
   `mic_muted` and sends its own mute-LED frame on every mute press (L1517-1527, L1412-1430), so the
   two race and can disagree for up to 100 ms or permanently (hardware mute vs desktop mute).
3. `valid_flag2` + `lightbar_setup=0x02` re-runs the "light out" fade every frame.
4. It writes `player_leds` over the kernel's player-id pattern. This is intended, but the kernel's
   LED class cache keeps reporting its own values (stale sysfs).

## 5. Kernel → userspace delivery semantics (what readiness must honour)

- Every open `hidraw` fd gets its **own copy** of each report (HR `hidraw_report_event` L570-596).
  Each list is a ring of `HIDRAW_BUFFER_SIZE = 64` (uapi hidraw.h L56). **When full, new reports
  are silently dropped** (`new_head == tail → continue`): the oldest are kept and the newest lost.
  At 250 Hz a reader stalled for ~256 ms resumes on stale input. After a stall, drain the queue and
  keep only the last frame before computing edges.
- `poll`: always `EPOLLOUT`; `EPOLLIN` if queued; **`EPOLLERR|EPOLLHUP` once the device is gone**
  (HR `hidraw_poll` L263-274). Blocking `read` then returns `-EIO` (L68), and nonblocking returns
  `-EAGAIN` while empty.
- hidapi C `hid_read_timeout` (HA hid.c L1108-1158) does `poll(timeout)` and maps
  `POLLERR|POLLHUP|POLLNVAL` to the error string
  **`"hid_read_timeout: unexpected poll error (device disconnected)"`**. hidapi-rs renders it as
  `"hidapi error: …"`. With `set_blocking_mode(false)`, `hid_read` = `read_timeout(0)`.
- evdev: input core drops unchanged `EV_KEY`/`EV_ABS` values (IN `input_get_disposition` L208+,
  `input_handle_abs_event` L156+). That is why `event21`/`event23` are silent at idle while hidraw
  streams at 250 Hz. `EV_MSC` always passes, which keeps `event22` hot.
- `EVIOCGRAB` gives one client exclusive evdev delivery. The kernel auto-ungrabs on fd release /
  process death (IN evdev.c L442, L950, L1089-1093). This makes it crash-safe.
- Mute button: K consumes it into hardware mic mute + LED; it is **not** exposed on any evdev node.
  Only hidraw `buttons[2]` b2 shows it.

## 6. Readiness-driven design (lane 3)

**Current loop (main.rs:768-789, hid.rs:176-199):**

- Each iteration does `spawn_blocking` → `read_timeout(5 ms)` → `Vec` alloc, then `sleep(4 ms)` when
  empty. That is a fresh blocking-pool task and heap allocation per report at 250 Hz.
- Discovery uses `refresh_devices` (libudev enumerate) every 2 s, plus a BT→USB scanner every 5 s.
- Output is a 10 Hz interval.

**Disconnect bug (source-derived, not unplug-tested):** `is_disconnect_error` (hid.rs:31-34) matches
`"1167"`, `"not connected"` or `"no such device"`. The Linux hidapi C backend reports unplug as
`"…unexpected poll error (device disconnected)"` (HA hid.c L1141-1144), which matches none of them.

- On USB unplug the loop logs `HID read error` and returns `Ok(empty)` every ~4 ms forever, never
  reaching the reconnect path.
- The unit test `disconnect_detection_covers_windows_and_linux` (hid.rs:278-287) pins strings that
  the Linux C backend does not produce.

Fix: treat any `read` `Err` on Linux as terminal for the fd, or better, key off `POLLHUP`/`EIO`/
`ENODEV` directly (below).

**Crates on hand (no dependency was changed):**

| Need | Available now | Notes |
|---|---|---|
| fd readiness in tokio | `tokio` 1.53.1 (`rt-multi-thread,time,macros,sync`); `mio` 1.2.2 locked | `tokio::io::unix::AsyncFd` requires adding tokio feature **`net`**. That is a feature flag on an existing dep, no new crate |
| raw hidraw fd | `std::fs::File` + `libc` (direct dep) | hidapi `linux-static-hidraw` exposes no fd. hidapi `linux-native` (pure Rust, `udev` 0.9 + `nix` 0.30) uses `poll` internally but also exposes no fd publicly |
| evdev | `evdev` 0.13.2 (direct dep) | `Device` is `AsRawFd`; `fetch_events`; feature `tokio` → `EventStream` (AsyncFd-based). Not enabled |
| hotplug | `libc` | `inotify_init1`/`inotify_add_watch("/dev", IN_CREATE\|IN_ATTRIB)` or a `NETLINK_KOBJECT_UEVENT` socket. No `udev`/`tokio-udev`/`inotify` crate is in the lock. `nix` 0.29 / `rustix` 1.1.4 are transitive (zbus), so don't rely on them |

**Recommended design (smallest change that is event-driven and idle-cheap):**

1. **One dedicated input thread per connection** owns the hidraw fd: `std::fs::File` opened
   `O_RDWR|O_CLOEXEC`, blocking `read` into a reused `[u8; 128]`.
   - No timeout, no `spawn_blocking`, no per-read `Vec`. It wakes only when the kernel queues a
     report.
   - For the 250 Hz stream that is inherent: hidraw has no change filter, and the measurement shows
     it.
   - Decode in place, diff against the previous `UnifiedInput`, and push to the async side only on
     change (`tokio::sync::mpsc` / `watch`).
   - Exit on `read` → `EIO`/`ENODEV`/`0`. Alternatively use `AsyncFd` with `Interest::READABLE` and
     treat `HUP|ERR` as disconnect.
2. Optional idle saving beyond the hidraw floor: read buttons/sticks/touch from **evdev `event21` +
   `event23`**, which are silent at idle (measured 0 wakeups). Use hidraw for output and for the
   mute bit only.
   - Cost: two more fds, MT-slot decoding, no mute/Edge bits on non-Edge, and `event23` needs group
     `input` (present) or a uaccess rule.
   - Keep hidraw-only as the default to preserve Windows parity. Treat evdev as a measured
     optimisation.
3. **Output on change only**, not every 100 ms. Send one full frame after (re)connect, then on any
   profile/LED/colour change. Also send after an observed mute-button rising edge, because K's
   worker writes its own mute-LED frame asynchronously.
   - On Linux, send `valid_flag0 = 0` unless omegaG itself rumbles or drives triggers. This keeps the
     Windows bytes on Windows only.
   - Set `lightbar_setup` only once per connection.
4. **Discovery without timers:**
   - At start and on change, scan `/sys/class/hidraw/*/device/uevent` for `HID_ID=0003|0005:…054C:…0CE6|0DF2`.
     `HID_ID` bus gives USB vs BT for free.
   - Wake on an inotify watch of `/dev` (`IN_CREATE` for `hidraw*`; `IN_ATTRIB` because the
     udev/uaccess ACL lands *after* node creation, so retry `EACCES` on `IN_ATTRIB`).
   - Prefer USB: when connected over BT, the same inotify event replaces the 5 s scanner thread.
   - This removes the 2 s and 5 s polls. A kobject-uevent netlink socket is equivalent but races the
     ACL; inotify on `/dev` observes the final state.

## 7. Disconnect and release invariants

1. Disconnect is fd-level: `POLLHUP`/`EIO`/`ENODEV` on hidraw (and `ENODEV` on evdev). Never infer it
   from error-string text on Linux.
2. On any exit from the input loop (disconnect, BT→USB switch, shutdown, panic unwind):
   - `force_release_holds()` must emit key-ups for every held modifier/key and mouse button. It
     already exists at main.rs:854-857 and is correct.
   - Additionally, centre the virtual stick/cursor state.
3. Drop the uinput device last, after releases are flushed (the kernel releases keys still held on
   uinput destroy, but don't depend on it for modifiers).
4. Abort the output task before closing the fd. Never write to a stale fd; a new `hidrawN` may reuse
   the minor.
5. Re-key identity on reconnect by `HID_UNIQ` (MAC) + bus, not by `/dev/hidrawN`.
6. After reconnect, the first frame establishes the baseline: no edges fire from it. This prevents a
   button held across replug from re-triggering.
7. If `EVIOCGRAB` is used on the touchpad (§8), the grab dies with the fd automatically. Ungrab
   explicitly when the tray disables touchpad mode.

## 8. Nonblocking / tray / desktop coexistence

- **Touchpad double cursor:** Hyprland/libinput already drives the cursor from `event23` (host
  evidence §1). A hidraw→uinput touchpad cursor (Windows parity) would move the pointer twice.
  Choose one:
  - `EVIOCGRAB` `event23` while omegaG touchpad mode is on. libinput stops receiving events, hidraw
    is unaffected, and the grab auto-releases on exit. This is the preferred, idempotent,
    crash-safe option.
  - Document a Hyprland `device { name = sony-interactive-entertainment-dualsense-wireless-controller-touchpad; enabled = false }`.
    This changes the user's desktop, so recommend it but don't apply it.
- The tray (ksni/zbus) must run on its own thread/runtime and never share the HID thread. HID input
  must never block on D-Bus. The current `TrayCmd` channel shape is fine.
- Other hidraw clients (Steam, SDL games) receive their own copies of input. Output frames from all
  writers interleave at the device, and the last writer wins per *valid-flag* field. Hence §6.3:
  only set flags for fields omegaG owns.
- Kernel LED/FF users (`/sys/class/leds/*`, `FF_RUMBLE`) still work alongside if omegaG stops
  claiming `valid_flag0` and the trigger bytes.

## 9. Profiles (lane 4): hardware Fn profiles vs software P1–P4

| | Controller hardware profiles | omegaG software profiles |
|---|---|---|
| Device | **DualSense Edge only** (PID `0x0DF2`). The standard DualSense `0x0CE6` on this host has **no Fn buttons and no on-controller profiles** | any DualSense/DS4 |
| Count | **Up to 4**: Default (Fn+△, immutable) + 3 custom (Fn+○/✕/□) (SONY) | 4: P1–P4 (`mapper.rs:34-45`) |
| Storage | in controller flash; edited on PS5 or the Windows *PlayStation Accessories* app (SONY). No Linux editor | `config.toml` |
| Switch | hold Fn + face button. Controller vibrates; player indicator flashes 1–4× (SONY) | PS rising edge cycles P1→P4 |
| Effect | firmware remaps buttons, stick curves/dead-zones, trigger dead-zone, vibration intensity *before* the HID report | mapper changes button→action map after decode |
| Visible on Linux | Fn1/Fn2/paddles as `buttons[2]` b4–b7 (K L116-119, L1499-1508). Profile index is **not exposed** in any K-parsed field | player-LED mask `0x04, 0x0A, 0x1B, 0x1F` |

**Reframing the reported "hidden five profiles":** there is no fifth or hidden profile in either
primary source.

- The number five comes from the **five player-indicator dots**, which are output LEDs. Kernel
  player-id patterns 1–5 are `0x04, 0x0A, 0x15, 0x1B, 0x1F`.
- omegaG's P1–P4 deliberately skip pattern 3 (`0x15`).
- A fifth software profile is achievable using mask `0x15`. It would be a software feature, not
  hidden hardware.

Safe-semantics rules for a port:

- Never claim to read or switch Edge hardware profiles; the protocol for that lives in undocumented
  feature reports (0x60+/0x80+ range unverified here). **Do not probe feature reports.** Some write
  flash.
- On Edge, Fn+face is consumed by firmware for profile switching. The mapper should suppress
  face-button edges while Fn (b4/b5) is held.
  - Suppression is **[INFERENCE]**. Third-party reports say holding Fn disables the other buttons'
    normal functions; this isn't in the Sony page.
- omegaG writes `player_leds` on its own schedule, which can overwrite the Edge firmware's
  profile-switch flash. Reasserting only on change (§6.3) reduces this.

## 10. Gaps and risks found in the current code (ranked)

1. **Linux unplug never detected** (hid.rs:31-34 vs HA hid.c:1143). The result is an error-log loop
   with no reconnect. High.
2. **Output clobbers others' state every 100 ms** (output.rs:92-98): stops FF rumble, resets
   adaptive triggers, fights the kernel mute LED. High for coexistence; harmless when omegaG is the
   only client.
3. **Double touchpad cursor** with libinput (§8). High as soon as the touchpad cursor ships.
4. Idle cost: 250 `spawn_blocking` + 250 allocs/s + 4 ms sleeps, 2 s/5 s rescans, 10 Hz writes.
   Medium.
5. The repo udev rule matches only USB `ATTRS{idVendor}`, so BT hidraw gets no ACL from it. It works
   here only because steam-devices is installed. Add a `KERNELS=="*054C:0CE6*"` / `*054C:0DF2*`
   line. Medium.
6. BT output framing conflicts with K by one byte (§4). Unverified; blocks BT output parity. Medium.
7. Parser lacks triggers, gyro/accel/timestamp, battery/charging, Edge Fn/paddles; it uses lenient
   length heuristics. Low–medium (feature gaps).
8. hidraw ring overflow keeps stale frames after stalls (§5); drain to the latest. Low.

## 11. Suggested small ownership boundaries

| Slice | Files | Contract |
|---|---|---|
| A. Linux hidraw transport | `src/hid.rs` (Linux cfg), new `src/platform/linux/hidraw.rs` | `open(path)->File`, blocking reader thread, `Disconnected` on HUP/EIO/ENODEV, reused buffer, latest-frame drain |
| B. Discovery | new `src/platform/linux/discover.rs` | sysfs uevent scan + `/dev` inotify (IN_CREATE/IN_ATTRIB), USB-first, MAC-keyed |
| C. Report decode | `src/input.rs`, `src/state.rs` | exact-length/ID match; add `l2/r2`, `gyro/accel/ts`, `battery`, `edge{fn1,fn2,lp,rp}` to `UnifiedInput`; table §2 as tests |
| D. Output policy | `src/output.rs`, Linux `run_output_loop` | change-driven; Linux `valid_flag0=0` unless owned; one-shot lightbar setup; re-assert after mute edge; BT framing behind a hardware-verified flag |
| E. Touchpad coexistence | touchpad mapper glue | `EVIOCGRAB event23` while touchpad mode is active |

## 12. Suggested scoped checks

- `cargo test --lib input:: state:: output:: hid::`. Add table-driven tests from the §2 sample
  frame, plus a disconnect-string test for the real hidapi message.
- Idle-cost probe: `pidstat -w -p $(pgrep ds4cc) 5 1` (context switches/s ≈ report rate only),
  before and after.
- Manual on hardware (owner-approved): unplug/replug USB and confirm reconnect plus key releases.
  Then run `evtest event21` + a rumble game while omegaG runs, to confirm rumble is no longer
  cancelled.

## Uncertainties

- BT output header layout (K vs DW). No BT link was available to test.
- Meaning of `reserved*` bytes 12–15 and 41–52, and `status[1]` b3. These are community-only.
- Edge firmware swallowing face buttons under Fn: inferred, not observed (no Edge on host).
- Whether libinput keeps the touchpad as a pointer under every Hyprland config. Observed in the
  current session only.

Installs: none.
