# omegaG Linux refactor — implementation plan and contracts

Integration branch: `tower/dualsense-linux-refactor`. Evidence lives in the four
recon reports next to this file; section numbers below cite them as
`WM` (windows-mapping), `DP` (dualsense-protocol), `LI` (linux-integration),
`CS` (component-support).

## Goals, in priority order

1. USB DualSense on Omarchy/Hyprland: every button mappable to keys, combos,
   chord sequences, held keys, repeating keys, literal text, text+Enter,
   commands (argv, shell, hyprctl dispatch, tmux), mouse buttons, profile
   switching. Touchpad and left stick drive the cursor; right stick scrolls.
2. Zero idle cost: no timers, no polling, no periodic writes while the
   controller is untouched (DP §3: kernel evdev nodes emit 0 events/s idle;
   hidraw emits ~250 reports/s).
3. Visible, minimal tray that survives waybar restarts (LI §1).
4. Idempotent install, single instance, graphical-session service (LI §4).
5. Then: five profiles, per-profile lightbar RGB (one RGB zone — CS §1),
   player-LED profile indicator, rumble, gyro cursor, Bluetooth via the same
   kernel path. Microphone stays last and opt-in.
6. Windows behaviour of existing configs stays identical; Windows must keep
   compiling (`cargo check --target x86_64-pc-windows-gnu`).

## Linux stack decision

- **Input:** the kernel `hid-playstation` driver's evdev nodes, discovered and
  hot-plugged through a udev netlink monitor, read with
  `evdev::EventStream` (tokio `AsyncFd`, readiness-driven). Gamepad node =
  buttons/sticks/triggers/hat; touchpad node = MT slots + click, **grabbed
  exclusively** (EVIOCGRAB) while omegaG runs so Hyprland does not also move
  the pointer (LI §2, CS §5); motion-sensor node opened **only** when gyro is
  enabled. USB and Bluetooth are identical at this layer (kernel does CRC and
  BT extended mode).
- **Analog motion cadence:** the mapper still needs a steady frame while a
  stick is deflected, a D-pad/repeat key is held, or scroll is active. A 4 ms
  `tokio::time::interval` runs **only while** `MapperState::needs_tick` is
  true; it stops as soon as everything is neutral.
- **Output:** change-only writes. Lightbar RGB + player LEDs through the
  device's hidraw node with only the lightbar/player valid-flags set (never
  rumble/trigger flags — DP §4, CS §4). Rumble through evdev `FF_RUMBLE` on
  the gamepad node (kernel merges with other clients).
- **Mute button:** the kernel consumes it (toggles its own mic LED) and emits
  no input event (`hid-playstation.c` ~1520). It is readable only from hidraw.
  A dedicated blocking hidraw reader thread runs **only** when `buttons.mute`
  is mapped or `[mic] enabled = true`.
- **Injection:** one uinput device for keys + pointer; characters lowered
  through the **active xkb layout** (host is `br`, WM §5/LI §2.3); text typed
  on the same device when every character exists in the layout, else
  `wtype` (Wayland, detected by `WAYLAND_DISPLAY`) / `xdotool` fallback.
- **Commands:** argv spawn without a shell (`exec:`), explicit `sh -c`
  (`sh:`), `hyprctl dispatch …` (`hypr:`), `tmux …` (`tmux:`). Children are
  detached and reaped; never block the action worker.

## Mapping grammar (shared, both OSes)

Resolution order per button value (existing order kept; new prefixes are
additive and checked before the direct-combo fallback):

| Value | Action |
|---|---|
| `""` | unmapped |
| tmux action name | prefix + detected key (existing) |
| Claude Code action | detected chord(s) (existing) |
| `launcher:<name>` | configured text (+Enter) (existing) |
| `text:<literal>` | type literal text |
| `line:<literal>` | type literal text, 16 ms, Enter (launcher timing) |
| `hold:<combo>` | keys down on press, up on release (L2 default) |
| `repeat:<combo>` | fire on press, auto-repeat 300 ms / 100 ms while held (D-pad default) |
| `seq:<combo> <combo> …` | chord sequence, 10 ms gap |
| `exec:<argv…>` | spawn argv (shell-words split, no shell) |
| `sh:<command>` | `sh -c` (Windows: `cmd /C`) |
| `hypr:<dispatcher args>` | `hyprctl dispatch <args>` (Linux; warn elsewhere) |
| `tmux:<args>` | `tmux <args>` (Linux; warn elsewhere) |
| `mouse:left\|right\|middle` | click; `hold:mouse:left` = drag |
| `rumble:<left>,<right>,<ms>` | rumble pulse (0–255 each motor) |
| `profile:next\|prev\|1..5` | profile switch |
| `mic:toggle` | system mic toggle |
| `<combo>` | single chord (`ctrl+shift+b`, `C-b`, `&`, `vk:0x5B`) |
| `<combo> <combo> …` | chord sequence when every token parses |

Every physical button is a config key: `cross circle square triangle l1 r1 l2
r2 l2_full r2_full l3 r3 share options ps touchpad mute dpad_up dpad_down
dpad_left dpad_right`. Defaults reproduce v3.2.0 exactly: `l2 =
"hold:ctrl+super"`, `ps = "profile:next"`, `dpad_* = "repeat:<arrow>"`,
`mute = ""`, `l2_full = r2_full = ""` (analog ≥ 250).

## Contracts (owner in brackets)

- `src/input.rs` [parent, done]: `UnifiedInput { left_stick, right_stick,
  l2_analog, r2_analog, buttons, touchpad: [TouchPoint; 2] (index = slot),
  gyro: Option<[f32;3]> deg/s [pitch,yaw,roll] }`.
- `src/platform/mod.rs` [parent, done]: `Injector` gains
  `mouse_button(MouseButton, bool)` and `type_text(&str) -> bool` with
  defaults. Every wrapper (RefcountInjector, NullInjector) must forward them.
- `src/status.rs` [parent, done]: `Status`, `ControllerStatus`, `Transport`,
  `ControlCmd`. Daemon publishes `tokio::sync::watch::Sender<Status>`; tray
  sends `tokio::sync::mpsc::UnboundedSender<ControlCmd>`.
- `src/keys.rs` [A1]: `Key` covers the full Windows VK keyboard domain that
  has a Linux keycode: letters, digits, OEM punctuation incl. ISO `102nd`/
  ABNT `Ro`, F1–F24, navigation, editing, locks, `Menu`→`KEY_COMPOSE`,
  keypad, media/volume/browser keys. `parse_combo(&str) -> Option<Vec<Key>>`
  accepts every existing form plus `vk:0xNN` / `VK_NAME`. `Key::to_win_vk`
  and `Key::to_evdev` are total over the enum (unrepresentable → `0` /
  `KEY_RESERVED`). `Key::Char(c)` = the typed character.
- `src/mapper.rs`, `src/config.rs`, `src/launcher.rs`, new
  `src/commands.rs` [A2]: `VKey` and `parse_key_combo` removed in favour of
  `keys::Key`/`parse_combo` (WM §5: today valid names silently do nothing).
  `MapperState` API used by the daemon:
  `new(cfg, detected, mouse_stick_active)`, `update(&UnifiedInput) ->
  Vec<Action>`, `needs_tick(&UnifiedInput) -> bool`, `profile()`,
  `profile_count() -> u8`, `set_profile(u8)`, `profile_led_mask()`,
  `lightbar() -> [u8;3]`, `set_touchpad_enabled(bool)`,
  `set_gyro_enabled(bool)`, `gyro_configured() -> bool`,
  `force_release_holds() -> Vec<Action>` (every active hold/repeat/mouse
  hold). `Action` adds `Rumble { left, right, ms }` (executed by the device
  layer; `execute_action` ignores it), `Exec`, `Shell`, `Hypr`, `Tmux`,
  `MouseButton { button, pressed }`, `Mic`; `Action::try_merge(&mut self,
  &Action) -> bool` coalesces adjacent `MouseMove`/`Scroll` so motion never
  starves button presses (WM finding 6). PROFILE_PLAYER_LEDS gains P5 =
  `0x15`; `profiles = 1..=5` (default 4); `[profile_4]` configures P5.
- `src/platform/linux/inject.rs`, `src/platform/linux/keymap.rs` [C]:
  layout-aware lowering; virtual key set = every `Key::to_evdev` code + mouse
  buttons + REL_X/Y/WHEEL/HWHEEL (+ hi-res wheel); `type_text`; implicit
  modifiers refcounted so they never release an explicitly held modifier.
- `src/main.rs`, `src/platform/linux/device.rs`, `src/hid.rs`,
  `src/state.rs`, `src/output.rs` [B]: Linux daemon loop per "stack
  decision"; Windows loop keeps behaviour, adapted only to API changes.
- `src/tray.rs`, `src/tray_linux.rs`, `src/platform/linux/autostart.rs`,
  `src/platform/linux/instance.rs`, `packaging/linux/*` [D]: tray on
  `Status`/`ControlCmd`, `platform::linux::instance::acquire() ->
  Result<InstanceLock, AlreadyRunning>`; udev `uaccess` rules for hidraw +
  evdev nodes (USB **and** BT) + uinput; graphical-session unit; idempotent
  installer.

## Verification gates (parent, after integration)

- `cargo check` (Linux) and `cargo check --target x86_64-pc-windows-gnu`.
- Scoped `cargo test` per touched module.
- Real USB DualSense: virtual-device key/combo/text/command readback, cursor
  readback, idle wakeups/CPU with `pidstat`, tray registration via `busctl`
  across `omarchy restart waybar`, unplug/replug reconnect.
