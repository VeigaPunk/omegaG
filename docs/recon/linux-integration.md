# Linux / Omarchy integration recon

Revision inspected: `428cf99`. Worktree: `.tower/worktrees/linux-integration`. The worktree's branch is
`tower/recon/integration`; the brief called it `tower/recon/linux-integration`. The report is committed on
the branch the worktree actually has.
Host: Hyprland 0.56.2 (`efb50993`) under uwsm 0.27.1 and SDDM autologin, waybar 0.15.0, fcitx5 5.1.23,
systemd 262.1, dbus-broker 37, kernel 7.2.11, ksni 0.3.6 / zbus 5.x from `Cargo.lock`.
Read-only throughout. Nothing was injected, no daemon was started or stopped, and no host config was changed.

Lanes: subagent spawning was disabled in this session (`task` reports "Agent spawning is currently
disabled"), so the lead ran all four planned child lanes itself: (1) tray/SNI, (2) uinput and keyboard
layout, (3) text and command actions, (4) packaging, session and lifecycle. Every claim below is backed by a
file and line or by a command that was run. Claims marked `[INFERENCE]` were not observed directly.

---

## 0. Verdicts

| Symptom | Root cause (evidence-backed) | Confidence |
|---|---|---|
| **Invisible tray** | (a) **ksni registers only once.** `tray_linux.rs:35` calls `tray.spawn()` without `assume_sni_available(true)`. In ksni 0.3.6 (`service.rs`, register path), a missing `org.kde.StatusNotifierWatcher` gives `ServiceUnknown`, and that becomes `Err(Error::Watcher)` returned from `spawn()`. Our `run()` then logs and **returns for good** (`tray_linux.rs:37-43`). On this host the only watcher is **waybar itself** (no activatable `.service`), so whenever ds4cc starts before waybar or during a waybar restart, the tray never appears for the rest of the process's life. (b) **The watcher really does disappear.** Waybar PID 1613 crashed with SIGABRT (uncaught C++ exception, `__cxa_throw` → `terminate`) at **15:07:25**, 3 s after the DualSense USB connect and re-enumeration (kernel 15:07:21.3 connect, 15:07:22.17 disconnect, 15:07:22.58 reconnect) and the WirePlumber `spa.alsa … card removed?` lines (15:07:22, 15:07:25). Waybar was not running again until **15:09:07** (PID 608300). For about 100 s there was no SNI watcher. (c) Even when registered, the icon sits inside the collapsed `group/tray-expander` drawer (`~/.config/waybar/config.jsonc:183-193`). | (a) certain from source. (b) crash and gap certain; that the USB plug *caused* the crash is `[INFERENCE]` from timing (waybar is stripped, so the module that threw is unknown). |
| **Parent's "SNI absent" claim** | **Withdrawn.** Fresh inspection: `NameHasOwner(org.kde.StatusNotifierWatcher)` = `true`, owner `:1.412` = `/usr/bin/waybar` PID 608300 (`app-Hyprland-waybar-bb747608.scope`), and `IsStatusNotifierHostRegistered` = `true`. A `org.kde.StatusNotifierHost-608300-0` name is present. `RegisteredStatusNotifierItems` = `[]` (fcitx5 runs `--disable notificationitem`, and no ds4cc is running). The earlier "absent" reading fell inside the 15:07:25 → 15:09:07 waybar-down window; Main's session ran 15:07–15:11. SNI is present but **transient**: it lives only as long as waybar does. | certain |
| **"USB-only mouse"** (the controller acts only as a mouse) | The kernel driver `hid_playstation` (bound, `readlink …/driver` → `playstation`) exposes the touchpad as `event23` with `ID_INPUT_TOUCHPAD=1`. Hyprland/libinput adopts it as a pointer: `hyprctl devices -j` lists `sony-interactive-entertainment-dualsense-wireless-controller-touchpad` under **mice**. With ds4cc not running (no process, no unit, no binary installed), that native touchpad is the *only* controller function the desktop gets: cursor and click, but no buttons, sticks or text. The joystick (`event21`, `ID_INPUT_JOYSTICK`) and motion sensors (`event22`, `ID_INPUT_ACCELEROMETER`) are ignored by the compositor. When ds4cc *does* run, the same touch is **applied twice**: libinput moves the pointer through `event23`, and the ds4cc mapper also emits `Action::MouseMove` from the HID touch report (`mapper.rs:843`), which goes out through uinput. Windows has no native DualSense touchpad pointer, so Windows behavior differs. | Mechanism certain. That this matches the user's exact wording is `[INFERENCE]`. |

---

## 1. Tray / D-Bus (lane 1)

### 1.1 Current code facts (`src/tray_linux.rs`)
- `:33-69` `run()`: `tray.spawn()` → on `Err`, logs "Running without a tray" and returns. Afterwards it
  polls the `rx.try_recv()` loop **every 50 ms** (`:67`), which means 20 wake-ups/s for the life of the
  process, purely to forward the rare `TrayCmd::SetStickMode`.
- `:236-242` `watcher_offline()` returns `true` (it keeps the service alive). That path only fires after a
  *successful* first registration, as the comment at `:238-239` itself says.
- `:77-89` `dbus_session_available()` only checks the bus socket. It cannot see whether a watcher exists.
- `:333-362` icon: 64×64 RGBA → **premultiplied** ARGB32. Waybar 0.15.0 `src/modules/sni/item.cpp:316-363`
  (`extractPixBuf`) only reorders ARGB→RGBA into a `Gdk::Pixbuf` with `has_alpha=true`, and Pixbuf is
  **non-premultiplied**. Premultiplying darkens the antialiased edges (a cosmetic bug).
  ksni's own doc comment says only "ARGB32 binary representation" (`ksni lib.rs:145`).
- ksni defaults: `Status::Active` and `Category::ApplicationStatus` (`ksni lib.rs:104-117`). Waybar hides
  only `Passive` items unless `show-passive-items` (`item.cpp:219-221`), so the status is fine.
- `:316` Exit = `std::process::exit(0)`. It skips `force_release_holds` (`mapper.rs:748-756`), so if L2 is
  held, Ctrl+Super can be left pressed until the uinput device is destroyed at exit. Whether
  Hyprland releases keys on device removal is `[INFERENCE]`.
- `:161-176` Restart = in-place `exec()`. It keeps the PID, which is compatible with systemd `Type=simple`.
- "Open log file" opens `log_dir()/ds4cc.log`, but **nothing writes that file on Linux**: grep shows no
  writer, and env_logger writes to stderr. Under systemd the log goes to the journal.

### 1.2 ksni 0.3.6 behavior that matters (`~/.cargo/registry/src/*/ksni-0.3.6/src/service.rs`)
- Registration: `RegisterStatusNotifierItem(name)`. With `ServiceUnknown` **and** `assume_sni_available`,
  it calls `watcher_offline(Error)` and keeps running. Otherwise it returns `Err`.
- Once running, it subscribes to `NameOwnerChanged(org.kde.StatusNotifierWatcher)`. On a new owner it
  re-registers, so a waybar restart is handled, but **only if the service loop is running**.
- With `assume_sni_available=true`, the `IsStatusNotifierHostRegistered` `WontShow` check is skipped.

### 1.3 Minimal change (D-Bus contract)
1. `Ds4ccTray::new(..).assume_sni_available(true).spawn()` (blocking `TrayMethods` builder,
   `ksni blocking.rs:83`). Then implement `watcher_online()` to log, and keep `watcher_offline() → true`.
   Result: the item registers whenever waybar (re)appears and survives `omarchy-restart-waybar`
   (`pkill -9 -x waybar; setsid uwsm-app -- waybar`) and waybar crashes.
2. Replace the 50 ms `try_recv` poll with blocking `rx.recv()`. `Err` (sender dropped) → `handle.shutdown()`.
   This removes 20 wake-ups/s. `handle.is_closed()` can only become true if `watcher_offline` returns
   false, and it never does.
3. Send straight (non-premultiplied) ARGB. Optionally also set `icon_name()` with an installed hicolor
   icon so themed hosts can scale it.
4. Exit: release holds through the mapper before exiting, by sending the same `force_release_holds`
   actions through the injector.

**D-Bus contract.** A session bus is required, and the address comes from `DBUS_SESSION_BUS_ADDRESS`
(the systemd user env has `unix:path=/run/user/1000/bus`). The service name is
`org.kde.StatusNotifierItem-<pid>-<n>` (ksni default `own_name`), with objects at `/StatusNotifierItem`
and `/MenuBar`. The watcher may be absent at start and may come and go at any time; the item must
re-register on every `NameOwnerChanged` with a new owner. No new daemon or watcher is to be shipped:
waybar's `tray` module is the host on Omarchy.

### 1.4 Not a ds4cc defect but user-visible
- Waybar SIGABRT on DualSense USB hot-plug (coredump `coredumpctl info 1613`, crash thread 85865:
  `__cxa_throw → std::terminate → abort`; a libpulse mainloop thread is present). This is an upstream
  waybar issue `[INFERENCE: pulseaudio/wireplumber module]`. Fix 1.3(1) makes ds4cc recover automatically
  once waybar is back, but waybar itself only comes back when something restarts it.
- The drawer group hides tray icons until you hover the expand glyph. That is host config, so we only
  document it.

---

## 2. Input injection: uinput on Hyprland (lane 2)

### 2.1 Current code (`src/platform/linux/inject.rs`)
- One device, `ds4cc-virtual-input` (`:157-165`): `FULL_KEY_SET` (`:35-134`, letters, digits, 11 US
  punctuation keys, F1–F12, nav and system keys, `BTN_LEFT`) plus `REL_X/REL_Y/REL_WHEEL/REL_HWHEEL`.
  There is no `REL_WHEEL_HI_RES`, no `BTN_RIGHT/MIDDLE`, no keypad and no media keys.
- `Key::Char(c)` → `keys.rs:120-176` `to_evdev()` goes through `unshift_base` (`keys.rs:166-200`),
  which is the **US layout** table, plus an implicit `LEFTSHIFT` (`inject.rs:186-209`).
- The mapper wraps the device in `RefcountInjector` (`mapper.rs:1195-1250`) and issues staged combos
  (`mapper.rs:1404-1442`: Down…, 19 ms, Up… in press order) and the per-action `spawn_blocking` FIFO
  (`main.rs:751-766`). Each `emit` writes the events plus `SYN_REPORT` in one `write`.
- Missing `/dev/uinput` falls back to `NullInjector` (`mapper.rs:1257-1305`), so input is silently
  dropped, logged at debug level.

### 2.2 Host facts
- `/dev/uinput` `crw-rw----+ root root`, with ACL `user:vgpnk:rw-`. The ACL comes from the `uaccess` tag
  in `60-steam-input.rules` (steam-devices). The user is also in `input` (gid 992). `/dev/hidraw10` has
  an ACL from the same file. `event23` is `root:input 0660`, so the user can read it through the
  `input` group.
- Other uinput rules on the host: `80-uinput.rules` (ydotool, `GROUP="input" MODE=0660`) and
  `80-dotool.rules` (`GROUP="input" MODE=0620`).
- **Keyboard layout is `br` (ABNT2), `kb_options=compose:caps`**: `~/.config/hypr/input.conf:10-11`;
  `hyprctl devices`: every keyboard reports `Portuguese (Brazil)`. The **main** keyboard is
  `hl-virtual-keyboard-fcitx5`, so fcitx5's IME grab is active and keys are re-emitted through fcitx5's
  virtual keyboard. The fcitx5 profile is `keyboard-us` (`~/.config/fcitx5/profile`), which does not
  match the compositor layout.

### 2.3 US-lowering versus the active `br` layout (computed with `xkbcli compile-keymap --layout br --options compose:caps`)

| ds4cc wants | sends evdev (US position) | `br` produces | Result |
|---|---|---|---|
| `;` | `KEY_SEMICOLON` (AC10) | `ç` | WRONG |
| `[` / `{` | `KEY_LEFTBRACE` (AD11) | dead_acute / dead_grave | WRONG (dead key) |
| `]` / `}` | `KEY_RIGHTBRACE` (AD12) | `[` / `{` | WRONG |
| `\` / `\|` | `KEY_BACKSLASH` (BKSL) | `]` / `}` | WRONG |
| `'` / `"` | `KEY_APOSTROPHE` (AC11) | dead_tilde / dead_circumflex | WRONG (dead key) |
| `/` / `?` | `KEY_SLASH` (AB10) | `;` / `:` | WRONG (`/` is AB11 = `KEY_RO`, not in the key set) |
| `` ` `` / `~` | `KEY_GRAVE` (TLDE) | `'` / `"` | WRONG |
| `^` | Shift+`KEY_6` (AE06) | dead_diaeresis | WRONG |
| `-` `=` `,` `.` `_` `+` `<` `>` letters, digits, `! @ # $ % & * ( )` | same | same | OK |

Default mappings are **unaffected**. They are tmux `p`, `n`, `c`, `&`=Shift+7, plus `enter`, `escape`,
`tab`, `ctrl+u` and launcher text (`config.rs:220-237`). What breaks is any user or detected binding
using `; [ ] \ ' " / \` ^`. Examples: tmux `"` split-window, `[` copy-mode, `;` last-pane, `/` search,
and Claude bindings. Windows comparison: Windows VK_OEM_* codes are also assigned by the layout DLL, so
the "flawless on Windows" claim may depend on the Windows host's layout. `[INFERENCE]`; we have not
verified the layout on the Windows host.

### 2.4 fcitx5 / Hyprland multi-keyboard constraint (upstream, open)
Hyprland's input-method path calls `IME->setKeyboard()` when a key comes from a different keyboard. It
sends fcitx5 *that* keyboard's keymap and modifiers, which drops modifiers held on another device.
Sources: <https://github.com/omacom/omarchy/issues/5598> (reproduced on Hyprland 0.56.2 by the Omarchy
maintainers' bot; `InputManager.cpp:1661,1690-1719`, `InputMethodV2.cpp:30-56`) and
<https://github.com/hyprwm/Hyprland/discussions/9954>. Consequences for ds4cc:
- **Invariant:** every modifier and key of one chord must come from the **same** device. The current
  single uinput device meets this for combos, KeySequence and the L2 hold.
- L2 (Ctrl+Super held on uinput) combined with a key pressed on the *physical* keyboard will **not**
  combine in Wayland apps while fcitx5 runs. That differs from Windows. It is a host limitation;
  ds4cc should document it, not work around it.
- Each `wtype` call creates and destroys an extra virtual keyboard, causing a keymap and keyboard
  switch for the IME grab. Hyprland #6589 (layout resets when a keyboard is attached or removed) is
  related. Whether it still happens on 0.56.2 is `[INFERENCE]`, unverified.

### 2.5 Pointer
- uinput REL motion goes through libinput with `accel_profile` unset (adaptive) and `sensitivity=0`.
  Windows `SendInput` relative moves are likewise subject to pointer acceleration, so this is broadly
  comparable. A flat profile for `ds4cc-virtual-input` could be documented as an optional
  `device { name = ds4cc-virtual-input … }` snippet, but not applied.
- **Double touchpad (USB-only-mouse root cause).** Minimal, idempotent fix with no host config: while
  connected, the daemon opens the matching `…Touchpad` evdev node (sibling of the hidraw parent:
  `/sys/class/hidraw/hidrawN/device/input/input*/event*` with `ID_INPUT_TOUCHPAD`) and takes `EVIOCGRAB`
  (`evdev::Device::grab()`, already a dependency). libinput then stops receiving it. The kernel drops
  the grab automatically when the fd closes, whether on exit, crash or disconnect, so there is no
  persistent state. This matches Windows, where only ds4cc drives the cursor from the touchpad. Do
  **not** grab `event21` (the joystick): games and Steam must keep it.

### 2.6 Minimal changes (uinput contract)
1. **Layout-aware lowering.** At connect time, build a `char → (evdev keycode, needs Shift/AltGr)` reverse
   table from the active xkb keymap. Use `xkbcommon` (libxkbcommon 1.13.2 is installed) and
   compile from `hyprctl -j devices` main-keyboard `layout/variant/options`, falling back to
   `input:kb_layout` and then `us`. `Key::Char` goes through that table. Characters with no direct key
   (only dead keys or compose) go through the text path (§3), not uinput. Add `KEY_102ND` and `KEY_RO`
   (and AltGr = `KEY_RIGHTALT`) to `FULL_KEY_SET` so ABNT2 `/` `\` `|` can be reached. Layout changes:
   refresh on Hyprland `activelayout>>` (socket2, event-driven and read-only) or simply on reconnect.
2. Keep **one** long-lived uinput device for keys, modifiers and pointer, and never split a chord across
   devices.
3. Touchpad `EVIOCGRAB` as described in §2.5.
4. **Contract:** device name `ds4cc-virtual-input` (stable, so users can target Hyprland `device{}`
   blocks); it is created once per process; every `emit` is a complete frame ending in `SYN_REPORT`;
   releases are never dropped (`is_safety_release`); on HID disconnect or exit,
   `force_release_holds` runs first; there are no auto-repeat events (clients repeat held keys
   themselves using Hyprland's `repeat_rate=40`, `repeat_delay=250`).

---

## 3. Text and command actions (lane 3)

### 3.1 What exists (both OSes)
- **There is no command-execution action.** `Action` (`mapper.rs:264-281`) = KeyCombo, KeyDown, KeyUp,
  KeySequence, Scroll, MouseMove, MouseClick, LauncherText. "Insert command" on Windows means
  `launcher:<name>` text typed into the focused window, plus an optional Enter (`mapper.rs:1038-1076`:
  `SendInput KEYEVENTF_UNICODE` per UTF-16 unit, then 16 ms, Return↓, 10 ms, Return↑). Tmux actions are
  keystrokes (prefix chord, 10 ms, key; `mapper.rs:1468-1478`), not `tmux` CLI calls.
- Linux `send_launcher_text` (`mapper.rs:1640-1666`): it picks the backend from `XDG_SESSION_TYPE`
  (`select_backend`, `:1525`), runs `wtype -- <text>` or `xdotool type --clearmodifiers --delay 0 -- <text>`
  with `.status()` (argv, no shell), then 16 ms, then Enter through **uinput**.
  This matches Windows timing. Differences:
  - The text and the Enter come from **different keyboards** (wtype's virtual keyboard, then uinput),
    which triggers the IME keyboard switch in §2.4. Order is very likely kept, because wtype does a
    roundtrip before exiting `[INFERENCE]`. If L2 is held on uinput, modifiers are **not** applied to
    wtype's characters, whereas on Windows SendInput Unicode with Ctrl held is ambiguous anyway.
  - `XDG_SESSION_TYPE` unset (service started before uwsm imports the env, §4) selects `xdotool`, which
    fails without `DISPLAY`. Better: choose Wayland if `WAYLAND_DISPLAY` is set.
- `launch_voice_app` (`launcher.rs:66-89`): argv split by whitespace, no shell, stdio null, **the child is
  never waited**, so each launch leaves a zombie until ds4cc exits. The same holds for `notify-send` and
  `xdg-open` (`tray_linux.rs:97-103,206`).
- Tmux detection (`detect.rs:101-148`) probes `tmux show-options -g prefix` and `tmux list-keys -T prefix`
  (2 s timeout), then reads `~/.tmux.conf`. It **ignores `~/.config/tmux/tmux.conf`** (tmux ≥3.1 XDG path,
  which exists on this host). Host prefix is `C-Space` (`~/.tmux.conf:21`, `~/.config/tmux/tmux.conf:2`).
  `tmux_detect.rs:276-283` `parse_tmux_key("C-Space")` calls `single_char_to_vkey("Space")`, which
  returns `None`, so the prefix is undetected and falls back to config `Ctrl+B`. That works here only
  because `prefix2 C-b` is set. The parser is shared with Windows, so this is a shared bug, not a
  Linux-port bug. Detection also runs **once at startup**, with no server running at that time (`error
  connecting to /tmp/tmux-1000/default` observed).

### 3.2 Recommended (additive; Windows behavior preserved)
- Keep `launcher:` exactly as it is. On Linux: pick the backend by `WAYLAND_DISPLAY`, and optionally use a
  long-lived in-process `zwp_virtual_keyboard_v1` instead of spawning `wtype` each time (Unicode, no
  keyboard churn). When the text is pure ASCII reachable on the active layout, it could be sent through
  the same uinput device so text and Enter share a device.
- Optional Linux-only action `exec:<argv…>` / `hypr:<dispatcher args>`. Contract: argv only (no `sh -c`);
  `process_group(0)`; stdio null; a reaper thread `wait()`s every child; environment inherited from the
  daemon's session env. For Hyprland, prefer writing `dispatch …` to
  `$XDG_RUNTIME_DIR/hypr/$HYPRLAND_INSTANCE_SIGNATURE/.socket.sock` over spawning `hyprctl`. **Not a
  Windows parity item**: Windows has no exec action, so this must stay opt-in config and never change
  the defaults.
- Detection: also read `$XDG_CONFIG_HOME/tmux/tmux.conf`; parse `C-<named key>` (Space, Enter, …) in both
  `parse_tmux_key` and `keys::tmux_ctrl_char`.

---

## 4. Packaging, session and lifecycle (lane 4)

### 4.1 Facts
- `packaging/linux/ds4cc.service:1-13`: `After=graphical-session.target`, but **`WantedBy=default.target`**.
  `default.target` is reached when `user@1000` starts, *before* uwsm brings up Hyprland and imports
  `WAYLAND_DISPLAY`, `XDG_SESSION_TYPE`, `HYPRLAND_INSTANCE_SIGNATURE` and `DISPLAY`. `After=` only orders
  units within the same transaction; it does not pull the target in. A unit started that way has no
  Wayland env and starts before waybar, which feeds the tray root cause in §0(a). There is no
  `PartOf=graphical-session.target`, so the daemon outlives logout with a stale env.
- `autostart.rs:68-81` writes a **different** unit (no `After=`, `WantedBy=default.target`) when the tray
  "Enable auto start-up" item is toggled, so two generators produce diverging units. `autostart.rs:95`
  runs `systemctl --user enable --now` from inside a manually started daemon, which **starts a second
  instance**.
- **No single-instance guard** (grep for flock, lock, pid or "already running" finds nothing). Two
  processes would both open hidraw (non-exclusive), so every action would be injected twice and
  output frames sent twice.
- `install.sh`: `groupadd -f`, `usermod -aG` and `install` are idempotent, but `enable --now` does **not
  restart** an already running old binary on upgrade. Its `99-ds4cc.rules:4` sets `/dev/uinput`
  `GROUP="uinput"`, which overrides ydotool's and dotool's `GROUP="input"`, so on hosts relying on that
  group it is a host-wide side effect. It also fails to tag uinput with `uaccess`. Its tray text targets
  KDE/GNOME and does not mention waybar.
- Omarchy runs XDG autostart through uwsm as `app-*@autostart.service` units under
  `wayland-session-xdg-autostart@hyprland.desktop.target`, which is session-scoped with the env
  imported. The host already uses this (`walker`, `fcitx5`, 1Password in `~/.config/autostart`).
- Suspend and hibernate: USB re-enumerates on resume. hidraw returns ENODEV, the input loop breaks
  (`hid.rs:176-200`, `main.rs:771-774`), `force_release_holds` runs (`main.rs:855-857`), and the
  2 s rediscovery loop (`main.rs:265-285`) finds the new node. The uinput device survives. There is no
  logind `PrepareForSleep` handling. Holds are released only after resume `[INFERENCE: acceptable]`.
  Idle cost while disconnected is one HID enumeration every 2 s. While connected over BT, there is also
  a 5 s USB-scanner thread (`main.rs:318-358`).

### 4.2 Minimal changes
1. Unit (single source, used by both install.sh and `autostart.rs`):
   ```ini
   [Unit]
   Description=omegaG/DS4CC DualSense shortcut mapper
   PartOf=graphical-session.target
   After=graphical-session.target
   Requisite=graphical-session.target
   [Service]
   Type=simple
   ExecStart=%h/.local/bin/ds4cc
   Restart=on-failure
   RestartSec=2
   [Install]
   WantedBy=graphical-session.target
   ```
   `autostart.rs` must write these same bytes; embed them with `include_str!` from
   `packaging/linux/ds4cc.service`. Enabling should not use `--now` when another instance holds the
   lock (see 2). install.sh: use `restart` instead of `--now` on upgrade.
   Under this ordering waybar may still start after ds4cc, which is why §1.3(1) is required as well.
2. Single instance: `flock(LOCK_EX|LOCK_NB)` on `$XDG_RUNTIME_DIR/ds4cc.lock` (opened with `O_CLOEXEC`,
   so the tray's in-place `exec` restart releases and re-acquires it). A second instance logs
   "already running" and exits 0. With `Restart=on-failure`, exit 0 does not loop. No new daemon and
   no D-Bus name needed.
3. udev rule: remove the `GROUP="uinput"` override, use `TAG+="uaccess"` on both lines, and keep `MODE`.
   Stop creating the `uinput` group.
4. Logging: either write the `ds4cc.log` the tray promises, or change the tray item to
   `journalctl --user -u ds4cc -f` in a terminal (`xdg-terminal-exec`).
5. Event-driven rediscovery (optional; idle axis): a udev netlink monitor for `hidraw` add/remove instead
   of the 2 s and 5 s polls. Coordinate with the HID/protocol lead, which owns that area.

---

## 5. Invariants to preserve (Windows parity)
- Combo staging: Down in order, `COMBO_HOLD_MS`=19, Up in press order; KeySequence gap 10 ms;
  `ENTER_DELAY_MS`=16, `COMBO_MAIN_RELEASE_GAP_MS`=10 (`mapper.rs:76-86`).
- L2 = hold Ctrl+Super (Windows: Ctrl+Win) through the refcounted injector; releases bypass the
  admission limit (`main.rs:46-68`, `ORDINARY_ACTION_LIMIT=28`).
- Launcher text is literal Unicode, never synthesized from US keycodes (`mapper.rs:1626-1639` product rule).
- Tray menu parity table (`tray_linux.rs:9-17`).

## 6. Suggested ownership (small, disjoint)
| Slice | Files | Depends on |
|---|---|---|
| T1 tray robustness | `src/tray_linux.rs` | — |
| T2 single instance and unit | `src/main.rs` (lock at start only), `src/platform/linux/autostart.rs`, `packaging/linux/*` | — |
| T3 layout-aware lowering | `src/keys.rs` (`to_evdev`), `src/platform/linux/inject.rs`, new `src/platform/linux/keymap.rs`, `Cargo.toml` (+`xkbcommon`) | — |
| T4 touchpad grab | new `src/platform/linux/touchpad.rs`; hook in `main.rs` connect and disconnect | HID lead (node discovery) |
| T5 text backend and exec | `src/mapper.rs` (Linux text section `:1500-1666`), `src/launcher.rs` (reaping) | T3 for the ASCII path |
| T6 tmux detection | `src/detect.rs`, `src/tmux_detect.rs`, `src/keys.rs` (`tmux_ctrl_char`) | shared with Windows; needs a parity test |

## 7. Scoped checks (for the implementers; none were run here except `cargo` metadata reads)
- T1: `busctl --user get-property org.kde.StatusNotifierWatcher /StatusNotifierWatcher org.kde.StatusNotifierWatcher RegisteredStatusNotifierItems`
  must list ds4cc after `omarchy-restart-waybar`, and after starting ds4cc *before* waybar
  (do this in a nested/test session, not the user's).
- T2: start the binary twice; the second process exits 0 with "already running".
  `systemd-analyze --user verify packaging/linux/ds4cc.service`.
- T3: unit test over the `xkbcli` table in §2.3 (br and us keymaps compiled in-test; no compositor needed).
- T4: `hyprctl devices -j | jq '.mice[].name'` loses `…dualsense…touchpad` while the daemon runs and
  regains it after exit.
- T5/T6: `cargo test --locked detect tmux_detect keys launcher`.

## 8. Uncertainties
- What exactly made waybar throw (stripped binary). The USB-plug correlation is temporal only.
- Whether Hyprland 0.56.2 still resets the layout on wtype attach/detach (#6589).
- How the Windows host's layout affects "flawless" punctuation combos.
- Whether fcitx5's `keyboard-us` profile, set against compositor `br`, changes forwarded keysyms. Every
  hardware keyboard reports `Portuguese (Brazil)`, and fcitx5's own virtual keyboard reports `br`.

## 9. Installs
None.
