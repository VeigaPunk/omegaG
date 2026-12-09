# Recon: Windows shortcut-mapping contract → Omarchy/Arch port

Scope: read-only recon of how the Windows omegaG/DS4CC build maps a DualSense to keys/text/mouse,
and what Linux must reproduce. Revision `428cf99` (worktree `.tower/worktrees/windows-mapping`).
`git diff v3.2.0 HEAD -- src/` is empty, so **HEAD `src/` == release `v3.2.0` (`7b1e939`)**.
All line numbers are against that tree. No code was changed and nothing was built or run against
a device or UI.

Sources: `src/mapper.rs`, `src/keys.rs`, `src/config.rs`, `src/launcher.rs`, `src/detect.rs`,
`src/tmux_detect.rs`, `src/wsl.rs`, `src/native_run.rs`, `src/input.rs`, `src/state.rs`, `src/main.rs`,
`src/tray.rs`, `src/tray_linux.rs`, `src/platform/{mod.rs,win_impl.rs,linux/inject.rs}`, README/HIGHLIGHTS/SPEC,
git history (`v3.1.0`=`f8e7211`, `02700e4`, `340585a`, `7b1e939`), and these primary external sources:
- Win32 VK table: https://learn.microsoft.com/en-us/windows/win32/inputdev/virtual-key-codes
- evdev codes: `/usr/include/linux/input-event-codes.h` (host copy, line numbers cited)
- xkb: `/usr/share/X11/xkb/symbols/br`, `/usr/share/X11/xkb/keycodes/evdev`
- tmux key printing: https://raw.githubusercontent.com/tmux/tmux/master/key-string.c (L350-355)
- wtype v0.4: https://raw.githubusercontent.com/atx/wtype/v0.4/main.c (L160-187, L206-223)
- SDL DualSense Edge bits: https://raw.githubusercontent.com/libsdl-org/SDL/main/src/joystick/hidapi/SDL_hidapi_ps5.c (L1318-1327)

Read-only host facts used: `kb_layout = br` (`~/.config/hypr/input.conf:10`); wtype 0.4-2, xdotool
4.20260303, tmux 3.8 installed; rustup has `x86_64-pc-windows-msvc` installed.

---

## 0. Headline findings (ranked by port impact)

1. **The direct-combo grammar is the legacy `VKey` table, not `keys::parse_combo`.** `ButtonMap::resolve`
   ends in `parse_key_combo(value)` (`mapper.rs:493`), which is `split('+')` + `VKey::from_name`
   (`mapper.rs:177-260`). `keys::parse_combo` (`keys.rs:429-487`) is **dead in production**. Only its own
   tests call it (`grep parse_combo` → no non-test caller). So `"home"`, `"pageup"`, `"backspace"`,
   `"delete"`, `"&"`, `"C-b"`, and `"f13"` are all **unmapped** as `[buttons]` values on both OSes. The keys.rs
   header ("One enum replaces `mapper::VKey`", `keys.rs:3-8`) is aspirational, not true.
2. **On this host's `br` (ABNT2) layout, Linux symbol keys come out wrong.** `Key::to_evdev` emits US
   key *positions* (`keys.rs:236-294`), and the compositor applies `br` (`input.conf:10`). Concretely:
   `;`→`ç`, `[`→dead acute, `]`→`[`, `\`→`]`, `'`→dead tilde, `/`→`;`, `` ` ``→`'`, `^`→dead diaeresis
   (`symbols/br:14-39`). Letters, digits, `& % ! @ # $ * ( ) - _ = + , < . >` are fine. Windows has the same
   class of bug, because `VK_OEM_*` is resolved by the active layout. So "preserve Windows" means
   *same VK/position*, not *same character*. The ship defaults (`Ctrl+B`, then `p/n/c/&`) are safe. Detected
   tmux binds such as `"`, `[` and `;`, Claude `ctrl+]`, and any user combo with OEM punctuation are not.
3. **`Key::Menu` lowers to the wrong evdev key.** `keys.rs:161` maps it to `KEY_MENU` (139). That key is
   xkb `<I147>` = `XF86MenuKB` (`symbols/inet:122`). VK_APPS 0x5D is the PC Menu key, which is
   `KEY_COMPOSE` (127) = `<COMP>`, alias `<MENU>` (`keycodes/evdev:73-74`). It is unreachable today
   (VKey has no Menu), but it is wrong.
4. **The left stick does nothing without a tray.** `mouse_stick_active` starts `false` (`main.rs:228`).
   Only `TrayCmd::SetStickMode(true)` sets it, and that is sent only if a tray exists (`main.rs:306-309`).
   With `--no-tray`, or with no D-Bus (`main.rs:237-244`), the stick never moves the cursor.
   `MapperState::default()` uses `true` (`mapper.rs:563`), so tests do not catch this.
5. **Windows combos are staged, not atomic.** This changed in v3.2.0. `execute_action` → `execute_staged_combo`
   (`mapper.rs:1423-1453`): one `SendInput` per key event, then 19 ms hold, then **release in press
   order**. `WinInjector::combo` (atomic batch, reverse release, `mapper.rs:958-978`) is never called by
   the mapper. The comment at `mapper.rs:20-21` ("Combos are delivered atomically") is stale. v3.1.0 sent one atomic batch with
   reverse release (`git show v3.1.0:src/mapper.rs` L659-683).
6. **The queue can drop button presses.** The action queue admits 28 "ordinary" actions
   (`main.rs:38,46-68`); only `KeyUp` bypasses the limit (`mapper.rs:285-287`). Cursor motion is enqueued
   once per HID frame (~4 ms). During a launcher/wtype action (spawn + 16 + 10 ms) or a tmux sequence (~48 ms), 28 moves fill the queue.
   After that, **button rising edges are dropped** with `"Action queue full — dropping action"`.
7. **Linux text backend selection depends on `XDG_SESSION_TYPE` in the daemon env** (`mapper.rs:1642-1643`).
   The systemd unit (`packaging/linux/ds4cc.service`) is `WantedBy=default.target` with no env import.
   If the var is missing, Wayland falls back to `xdotool` (silent no-op on native Wayland windows). `[INFERENCE]` Needs a runtime check under the service.
8. **Docs disagree with code** (details in §9). README says "no profiles", L3=`ctrl+t`, and touchpad press =
   left-click/unmapped. HIGHLIGHTS says "32 slots" and "no default launcher". Code has 4 profiles, L3 =
   `launcher:godspeed`, touchpad = `new-window -c ~`, a limit of 28, and L3 pre-wired.
9. **Stale unit test.** `mapper::tests::switching_modes_clears_prev_touch` (`mapper.rs:2662-2674`) asserts that
   `prev_touch` clears when stick mode is enabled. `7b1e939` removed that gating from `process_touchpad`
   (`mapper.rs:829-851`), so `[INFERENCE]` this test fails at HEAD. CI runs only on ubuntu (`.github/workflows/ci.yml`).
   No Windows `cfg` code is ever compiled in CI.

---

## 1. Pipeline and ownership boundaries (as built)

```
hid::HidHandle::read (5 ms read_timeout, 4 ms idle sleep)      hid.rs:176-181, main.rs:525/777
 → state::decode_report (BT CRC gate, input::parse)            state.rs:61-66
 → UnifiedInput {left_stick, right_stick, buttons, touchpad[2]} input.rs:250-256
 → MapperState::update  → Vec<Action>                          mapper.rs:640-746
 → enqueue_action (28 ordinary, KeyUp bypass)                  main.rs:46-68
 → serial worker: spawn_blocking(execute_action) one at a time main.rs:496-514 / 748-766
 → Injector (RefcountInjector → WinInjector | UinputInjector)  mapper.rs:1175-1272
   LauncherText → send_launcher_text (SendInput UNICODE | wtype/xdotool)
```

`Action` (`mapper.rs:264-281`) is the cross-platform wire type. Its variants are `KeyCombo(Vec<VKey>)`,
`KeyDown(Vec<VKey>)`, `KeyUp(Vec<VKey>)`, `KeySequence(Vec<Vec<VKey>>)`, `Scroll{horizontal,vertical}` (wheel
units, + = up/right), `MouseMove{dx,dy}`, `MouseClick`, and `LauncherText{text,enter}`. There is **no
command/exec action**. No button runs a shell, tmux, or process command. tmux "commands" in config are
*names* that resolve to key presses.

---

## 2. Every button field: hardware → mapper role

Parse bits are from `input.rs:304-322`. DualSense USB layout with report ID: `[0x01, LX, LY, RX, RY, L2a, R2a, ctr, B0, B1, B2, …]`.
`off+7..9` = B0..B2 (`input.rs:386`).

| Field | Bit | Role (all profiles unless noted) | Configurable? | Ship default (`config.rs:219-239`) |
|---|---|---|---|---|
| cross | B0&0x20 | rising-edge action | yes `[buttons].cross` | `"enter"` → `KeyCombo[Return]` |
| circle | B0&0x40 | rising edge | yes | `"escape"` |
| square | B0&0x10 | rising edge | yes | `"new-window"` → tmux prefix + `c` |
| triangle | B0&0x80 | rising edge | yes | `"tab"` |
| l1 | B1&0x01 | rising edge | yes | `"previous-window"` → prefix + `p` |
| r1 | B1&0x02 | rising edge | yes | `"next-window"` → prefix + `n` |
| **l2** | B1&0x04 | **fixed hold**: `KeyDown[Control,Win]` on press, `KeyUp[Control,Win]` on release (`mapper.rs:666-670`) | **no** | Ctrl+Win (Wispr PTT on Windows) |
| r2 | B1&0x08 | rising edge | yes | `"kill-window"` → prefix + Shift+7 (`&`) |
| share | B1&0x10 | rising edge | yes | `""` unmapped |
| options | B1&0x20 | rising edge | yes | `""` unmapped |
| l3 | B1&0x40 | rising edge | yes | `"launcher:godspeed"` → text `"| godspeed"` + Enter |
| r3 | B1&0x80 | rising edge | yes | `"ctrl+u"` |
| **ps** | B2&0x01 | **fixed**: cycle profile P1→P4 (`mapper.rs:652-659`) | no | — |
| touchpad (click) | B2&0x02 | rising edge; if the active map is `None` and `touchpad.enabled` → `MouseClick` (`mapper.rs:697-703`) | yes | `"new-window -c ~"` → prefix + `c` |
| **mute** | B2&0x04 | **not in the mapper**. Main loop toggles the mic on rising edge, DualSense only (`main.rs:606-610`, `832-836`) | no | mic toggle |
| dpad | B0 low nibble | **fixed** arrows. Two-frame confirm, then 300 ms delay / 100 ms repeat (`mapper.rs:291-340,705-739`). Diagonals fire both axes | no | Up/Down/Left/Right |
| left stick | bytes 1-2 | **fixed** precise cursor, gated by `stick_mouse.enabled && mouse_stick_active` (`mapper.rs:866-918`) | params only | see §7 |
| right stick | bytes 3-4 | **fixed** scroll (`mapper.rs:762-823`) | params only | see §7 |
| touch contact 0 | `off+32..35` | **fixed** fast cursor when `touchpad.enabled` (`mapper.rs:829-851`) | params only | see §7 |
| L2/R2 analog | `off+4`, `off+5` | **not parsed**. `UnifiedInput` has no trigger axes (`input.rs:250-256`) | — | — |
| touch contact 1 | `off+36..39` | parsed, **ignored** by the mapper | — | — |
| Edge Fn L/R, paddles L/R | B2&0x10/0x20/0x40/0x80 (SDL L1324-1327) | **not parsed** | — | — |
| gyro/accel, battery | — | not parsed | — | — |

DS4: buttons are at `off+4..6`, mute is forced false, and touch is not decoded (`input.rs:418-474`).

### Same-frame order (shared, deterministic; lock with a test)
Per `update()`:
1. touchpad move
2. stick move
3. **PS profile switch** (so PS+X in one frame fires X from the **new** profile)
4. L2 down/up
5. mapped buttons in the fixed order `l1, r1, r2, square, share, options, cross, circle, triangle, l3, r3`
6. touchpad press
7. dpad up/down/left/right
8. scroll

### Edge, hold and release semantics
- Every configurable button is **press-only**: one action on the rising edge, nothing on release, no
  repeat, and no long-press/double-tap.
- There are **no controller-button chords** (e.g. L1+X is just two independent actions).
- The only hold is L2. Because Ctrl+Super stay down, L2 acts as a modifier over every other output. For example,
  L2+Cross ⇒ Ctrl+Super+Enter, and L2+L3 ⇒ text typed with Ctrl+Super held.
- `RefcountInjector` (`mapper.rs:1192-1250`) stops nested combos (prefix Ctrl+B) from releasing L2's Ctrl. A `key_up` for a key that was never downed is a no-op, so a dropped L2 `KeyDown` cannot produce a stray up.
- On disconnect, `force_release_holds` (`mapper.rs:752-759`) enqueues `KeyUp[Control,Win]` (bypasses admission, `main.rs:638-640, 855-857`).

### Profiles (actual vs docs)
- **Actual:** `PROFILE_COUNT = 4` (`mapper.rs:35`). PS cycles 0→1→2→3→0. Player LED masks are `[0x04,0x0A,0x1B,0x1F]` (`mapper.rs:45`).
- **Config keys:** P1 = `[buttons]`, P2 = `[profile_1]`, P3 = `[profile_2]`, P4 = `[profile_3]` (`config.rs:14-22`, `mapper.rs:584-587`). The numbering is **off by one** in user-facing terms.
- **Unset profiles:** a missing profile uses `ButtonsConfig::default()` (ship defaults), **not** a copy of the user's `[buttons]`. A user who customises P1 and presses PS gets ship defaults on P2–P4.
- **Fixed in every profile:** L2, PS, mute, dpad, both sticks and touch movement.
- **No persistence:** `MapperState::new` runs on every connection (`main.rs:471, 738`), so the profile resets to P1 on every reconnect and on BT→USB switch.
- **Docs:** README:65 says "no profiles". README/HIGHLIGHTS do not document `[profile_N]`.

---

## 3. Value resolution grammar (`ButtonMap::resolve`, `mapper.rs:411-510`)

Resolution runs once at startup, per button, in this order:
1. `""` → unmapped (`None`).
2. **tmux action**. Lookups, in order:
   1. detected exact command
   2. detected base command (first whitespace token)
   3. `default_key_for_action(value)` (`mapper.rs:374-400`)
   4. `default_key_for_action(base)`

   A hit gives `KeySequence[prefix, key]`. Detection is used only if `tmux.auto_detect` (`mapper.rs:418-422`).
3. **Claude Code action** `detected.claude_binding(value)`. One chord gives `KeyCombo`; several chords give `KeySequence`.
4. **`launcher:<name>`**. User `[launchers]` wins over `launcher::builtin_action` (`launcher.rs:42-51`). Empty text or an unknown name → unmapped with a warn.
5. **Direct combo** `parse_key_combo(value)`. A parse failure is silently unmapped (no log).

**Precedence hazard:** tmux names win over everything. Any detected prefix-table command name (including base
names inserted by `insert_binding`, `tmux_detect.rs:117-131`) shadows a Claude action or combo with the
same string. This is unlikely in practice, but it is the contract.

### Hardcoded tmux defaults (`mapper.rs:374-400`)
| Action string | Key after prefix |
|---|---|
| `previous-window` | `p` |
| `next-window` | `n` |
| `new-window`, `new-window -c ~`, `new-window -c ~/`, `new-window -c $HOME`, `new-window -c "$HOME"` | `c` |
| `kill-window` | Shift+7 |
| `copy-mode` | `[` |
| `resize-pane -Z` | `z` |
| `last-pane` | `;` |
| `select-pane` | `o` |
| `last-window` | `l` |
| `detach-client` | `d` |
| `split-window -h` / `split-window -h -c` | Shift+5 |
| `split-window -v` / `split-window -v -c` | Shift+`'` |

The `-c ~` variants only send prefix+`c`. tmux's default `c` binding does **not** set cwd to `~`, so the default
touchpad action is "new window", not "new window at home", unless the user binds it. Values with extra
arguments that are neither detected nor in this table (e.g. `split-window -h -c '#{pane_current_path}'`) are
**unmapped**.

### tmux prefix
- **Order:** detected → `parse_key_combo(tmux.prefix)` → hardcoded `[Control,B]` (`mapper.rs:423-427`).
- **Pitfall:** `prefix = "C-a"` (tmux notation) in config does not parse via `parse_key_combo`, so it silently becomes **Ctrl+B**. Only `"Ctrl+A"` style works.
- **Override:** a detected prefix overrides an explicit config prefix whenever `auto_detect = true`.

### Direct-combo grammar = `parse_key_combo` (`mapper.rs:256-260`) — exact contract
- `s.split('+')` → each part `trim()` → `VKey::from_name` (ASCII-case-insensitive). Any unknown part makes the whole value unmapped.
- **Order is taken verbatim:** `"b+ctrl"` ⇒ `[B, Control]` ⇒ B↓ Ctrl↓ … (types `b`). There is no modifier normalisation and no dedup. Duplicates are harmless thanks to the refcount.
- **No implicit Shift:** `"A"` ≡ `"a"` ≡ `[A]`. `"Shift+7"` is the only way to get `&`. Shifted symbols (`"&"`, `"|"`, `"?"`) are rejected.
- **Rejected:** `""` (unmapped earlier), `"+"`, `"ctrl+"`, `"ctrl++"`, and tmux notation (`"C-b"`, `"M-x"`).
- **Accepted names (complete):**
  - `return|enter`, `escape|esc`, `tab`
  - `up`, `down`, `left`, `right`
  - `alt`, `shift`, `ctrl|control`, `win|windows|super|meta`
  - `a`–`z`, `0`–`9`
  - `;|semicolon`, `[|leftbracket`, `]|rightbracket`, `\|backslash`, `'|quote`, `/|slash`, `-|minus`, `=|equals`, `,|comma`, `.|period`, `` `|backtick ``
  - `space`
  - `f1`–`f12`

  That is **70 VKey variants** (`mapper.rs:97-173`).
- In config, `meta` means **Win**. In Claude JSON, `meta`/`cmd` are rewritten to `alt` first (`detect.rs:225-234`).

### Claude Code detection (`detect.rs:187-234`)
- **Schema:** `{bindings:[{context, bindings:{"keys":"action"}}]}`. Contexts are read in array order. "First wins" per action.
- **Ordering:** `serde_json` has no `preserve_order` feature (`Cargo.toml:14`), so the map inside a context is a **BTreeMap**. "First" therefore means the lexicographically smallest key string within a context, not file order.
- **Chord syntax:** chords are whitespace-separated (`"ctrl+x ctrl+k"` → `KeySequence`, 10 ms gap). Each chord goes through `parse_key_combo`, so any binding using `pageup`, `home`, `backspace`, `delete`, `f13+`, or shifted symbols is silently dropped. A `null` value (unbind) is skipped.

### tmux detection (`tmux_detect.rs`, `detect.rs`)
- **Probe:**
  - Windows: one constant `wsl -e bash -lc "<4 probes + markers>"` (`detect.rs:58-63`, `wsl.rs:584-594`). No user data is interpolated, and a non-zero exit drops all output (guarded by the trailing `true`).
  - Linux: `native_run` argv, no shell, 2 s timeout each, process-group kill (`detect.rs:113-147`, `native_run.rs`). `~/.tmux.conf` and `~/.claude/keybindings.json` are read directly.
- **Freshness:** detection runs **once at startup** (`main.rs:224`), with no re-probe. If the service starts before the tmux server, only `.tmux.conf` is used.
- **Key parser** `parse_tmux_key` (`tmux_detect.rs:276-316`):
  - Handles `\`-escape, `C-x` (x ∈ a-z/0-9), `M-C-x`, `M-<named|char>`, `S-<named|char>`.
  - Named keys are case-sensitive: `Space Enter Escape Tab Up Down Left Right`.
  - A single ASCII char maps through the US symbol table.
- **Gaps** (tmux prints modifiers in **C-, M-, S-** order; `key-string.c` L350-355):
  - `C-M-x`, `C-S-x` and `M-S-x` are **not parsed**. `M-C-x` is a form tmux never prints.
  - Named keys `BSpace`, `DC`, `IC`, `Home`, `End`, `PPage`, `NPage`, `BTab` and `F1`–`F12` are not parsed (`key-string.c` L48-62).
  - `C-Space` and `C-\` prefixes are not parsed, so a `C-Space` prefix falls back to config/Ctrl+B.
  - `keys.rs` adds `M-S-` and case-insensitive names, but it is unused (finding 1).

---

## 4. Injection contract per action (Windows must stay byte-equivalent)

Constants: `ENTER_DELAY_MS=16` (`mapper.rs:76`), `COMBO_HOLD_MS=19` (`:81`), `COMBO_MAIN_RELEASE_GAP_MS=10` (`:86`),
sequence gap 10 ms literal (`:1474`).

### W1 — VK lowering (Windows), via `to_key` (`mapper.rs:1307-1381`) → `Key::to_win_vk` (`keys.rs:84-115`)

| Keys | VK |
|---|---|
| Control | 0x11 |
| Alt | 0x12 (VK_MENU) |
| Shift | 0x10 |
| Win | 0x5B (VK_LWIN) |
| Return | 0x0D |
| Esc | 0x1B |
| Tab | 0x09 |
| Space | 0x20 |
| Up/Down/Left/Right | 0x26/0x28/0x25/0x27 |
| A–Z | 0x41–0x5A |
| 0–9 | 0x30–0x39 |
| `; [ ] \ ' / - = , . `` ` `` | 0xBA 0xDB 0xDD 0xDC 0xDE 0xBF 0xBD 0xBB 0xBC 0xBE 0xC0 |
| F1–F12 | 0x70–0x7B |

`lower_vk` returns `shifted=false` for every VKey-derived key, because chars are always unshifted.
Implicit-Shift injection in `WinInjector` (`mapper.rs:964-975, 984-996`) is reachable only from `keys::Key::Char`
with a shifted char, which the mapper never produces.

### W2 — `INPUT` fields
- Keys: `wVk=vk, wScan=0, dwFlags∈{0,KEYUP}, time=0, dwExtraInfo=0` (`mapper.rs:1079-1092`). **No `KEYEVENTF_EXTENDEDKEY`** for arrows, Home/End, Ins/Del, PgUp/PgDn, or RWin, and **no scancode**.
- Linux has no such distinction, but the Windows bytes must not change (`[INFERENCE]` some apps read extended/scan bits).

### W3 — `KeyCombo` → staged plan (`staged_combo_plan`, `mapper.rs:1403-1421`; executor `:1423-1441`)
- **Single key:** `K↓, K↑`. These are two separate `SendInput` calls (Linux: two SYN frames), no wait.
- **N>1 keys:** `k1↓ … kN↓` (one call each), sleep 19 ms (mutex released), then `k1↑ … kN↑` **in press order** (Ctrl↑ before n↑).
- Every step goes through `RefcountInjector`.
- `[INFERENCE]` Windows `Sleep(19)` granularity is ~15.6 ms by default, so the real hold is ~16–31 ms. Lock *order*, not wall time.

### W4 — `KeySequence`
Staged combo, 10 ms, staged combo, … (`mapper.rs:1469-1477`).
- tmux prefix+key ≈ 19 + 10 (+19 if the key is multi-key) ms.
- Multi-chord Claude sequences use the same path.

### W5 — `KeyDown`/`KeyUp` (L2 only)
`Ctrl↓, Win↓` (separate calls); release in reverse: `Win↑, Ctrl↑` (`mapper.rs:1455-1467`).

### W6 — `LauncherText` (`mapper.rs:1037-1076`)
- **Windows:**
  1. **One** `SendInput` batch: for each UTF-16 code unit (surrogate pairs = 2 units), `(wVk=0, wScan=cu, UNICODE)` then `(…, UNICODE|KEYUP)`.
  2. If `enter`: sleep 16, `VK_RETURN↓`, sleep 10, `VK_RETURN↑`. These are **raw `SendInput`, bypassing `RefcountInjector`**.
  3. Layout-independent. `\n` inside the text is sent as U+000A, not VK_RETURN. `[INFERENCE]` Its effect is app-dependent.
- **Linux** (`mapper.rs:1641-1664`):
  1. `XDG_SESSION_TYPE`: `wayland` (any case) runs `wtype -- <text>`; otherwise `xdotool type --clearmodifiers --delay 0 -- <text>`. The text is a single argv element, no shell (`:1539-1551`).
  2. Wait for exit. Non-zero or spawn failure ⇒ log error and **no Enter**.
  3. If `enter`: sleep 16, then uinput `Enter↓`, 10 ms, `Enter↑` **through the refcount injector** (`:1577-1602`).
- **Dead code:** `linux_enter_args` (`wtype -k Return` / `xdotool key Return`) is test-only. HIGHLIGHTS:102-103 claims they are used.
- **wtype facts** (v0.4 source): `--` ends options (L212-213). Each code point is mapped to a keysym via `xkb_utf32_to_keysym` into a private keymap, so it is **layout-independent**. `\n`→Return, `\t`→Tab, `\e`→Escape (L166-169). This means **embedded `\n` submits on Linux but not (necessarily) on Windows**: a semantic divergence.
- **Linux-only failures:**
  - Text containing NUL cannot be an argv element, so the spawn errors and nothing is typed.
  - Text larger than `MAX_ARG_STRLEN` (128 KiB) fails.
  - Windows would send both.
- **Held-modifier interaction:**
  - xdotool `--clearmodifiers` lifts physically held modifiers (including L2's Ctrl+Super on the uinput device, `[INFERENCE]`).
  - wtype does not.
  - Windows `KEYEVENTF_UNICODE` with Ctrl held is app-dependent.
  - Decide the policy explicitly; do not change Windows.
- **IME:** `[INFERENCE]` fcitx5 is running on the host, and Wayland virtual-keyboard input can be grabbed by the input method. Needs a runtime check with fcitx5 active.

### W7 — Mouse
- **Move:** `MOUSEEVENTF_MOVE` relative dx/dy (subject to Windows pointer acceleration) vs uinput `REL_X/REL_Y`+SYN (subject to libinput accel on the virtual device).
- **Wheel:**
  - Windows: one batch `WHEEL(vertical)` then `HWHEEL(horizontal)`, **raw fractional deltas** (e.g. 60).
  - Linux: converts to whole clicks with a remainder accumulator (`inject.rs:222-227, 274-289`). Sub-notch deltas scroll *later and coarser* than Windows. Equivalent smooth scrolling needs `REL_WHEEL_HI_RES`/`REL_HWHEEL_HI_RES` (`input-event-codes.h:862-863`; same 120-per-notch unit as Windows).
- **Click:** `LEFTDOWN, LEFTUP` in one batch / `BTN_LEFT 1, 0, SYN` in one frame.

### W8 — Queue and timing (shared)
- Single serial worker. Strict FIFO. Every action runs in `spawn_blocking`, awaited one at a time.
- Ordinary admission limit is 28; `KeyUp` bypasses it but stays in FIFO order (it is not prioritised).

### W9 — Windows-only extras that must stay
- `[codex_micro]` semantic layer can **suppress all mapper input** (`main.rs:555-580`, `suppress_semantic_input` `:72-77`). Config parses on Linux but is ignored (`config.rs:359-364`).
- Wispr tray item.
- `%APPDATA%\ds4cc\config.toml`, falling back to relative `ds4cc.toml` (`config.rs:392-399`, `win_impl.rs:93-98`).

---

## 5. VK domain coverage — gaps, exact lines, Linux representation

The parser domain is **`VKey` (70 variants, `mapper.rs:97-173`)**. `keys::Key` (`keys.rs:27-58`) is a superset
(adds `Backspace Delete Home End PageUp PageDown Insert PrintScreen ScrollLock Pause CapsLock NumLock Menu`),
but those extras are **unreachable** from config, tmux or Claude detection: `VKey::from_name` and `to_key` lack them, and `keys::parse_combo` is unused.
**Neither enum covers the Win32 VK domain.** "Full coverage" claims (e.g. `inject.rs:3-5` "every Key variant",
`keys.rs:296-297` "superset") are about `Key`, not VK.

In the table, **"in Key"** means present in `keys::Key` with lowering (`keys.rs:84-164`), but still unreachable from config.

| Win32 VK (MS doc) | In VKey? | In Key? | Linux representation (evdev, `input-event-codes.h` line) |
|---|---|---|---|
| VK_LBUTTON/RBUTTON/MBUTTON/XBUTTON1/2 0x01-0x06 | no | no | `BTN_LEFT/RIGHT/MIDDLE/SIDE/EXTRA` (L357-361). Only left click exists, as `Action::MouseClick` (touchpad fallback), and it is not configurable |
| VK_BACK 0x08 | **no** | yes | `KEY_BACKSPACE` (L90) |
| VK_CLEAR 0x0C | no | no | `KEY_CLEAR` (L427) |
| VK_PAUSE 0x13, VK_CAPITAL 0x14 | no | yes | `KEY_PAUSE` (L195), `KEY_CAPSLOCK` |
| IME: VK_KANA/HANGUL 0x15, VK_HANJA/KANJI 0x19, VK_CONVERT 0x1C, VK_NONCONVERT 0x1D | no | no | `KEY_HANGEUL` (L199), `KEY_HANJA` (L201), `KEY_HENKAN` (L168), `KEY_MUHENKAN` (L170), `KEY_KATAKANAHIRAGANA` (L169) |
| VK_IME_ON/OFF 0x16/0x1A, VK_JUNJA 0x17, VK_FINAL 0x18, VK_ACCEPT 0x1E, VK_MODECHANGE 0x1F, VK_PROCESSKEY 0xE5 | no | no | **no evdev equivalent**: these are IME-state VKs. On Linux, use fcitx5/IME APIs, not keys |
| VK_PRIOR/NEXT/END/HOME 0x21-0x24 | **no** | yes | `KEY_PAGEUP/PAGEDOWN/END/HOME` |
| VK_SELECT 0x29, VK_PRINT 0x2A | no | no | `KEY_SELECT` (L425), `KEY_PRINT` (L289) |
| VK_EXECUTE 0x2B | no | no | no direct evdev key |
| VK_SNAPSHOT 0x2C, VK_INSERT 0x2D, VK_DELETE 0x2E | **no** | yes | `KEY_SYSRQ` (L175), `KEY_INSERT`, `KEY_DELETE` |
| VK_HELP 0x2F | no | no | `KEY_HELP` (L217) |
| VK_RWIN 0x5C | no | no | `KEY_RIGHTMETA` (L204). Present in `FULL_KEY_SET` (`inject.rs:44`) but unreachable |
| VK_APPS 0x5D | no | yes, **wrong** | must be `KEY_COMPOSE` (L205; xkb `<COMP>`=Menu). `keys.rs:161` uses `KEY_MENU` (L218 → `XF86MenuKB`) |
| VK_SLEEP 0x5F | no | no | `KEY_SLEEP` (L221) |
| VK_NUMPAD0-9 0x60-0x69 | no | no | `KEY_KP0..KP9` (L158/L149 …) |
| VK_MULTIPLY/ADD/SUBTRACT/DECIMAL/DIVIDE 0x6A/6B/6D/6E/6F | no | no | `KEY_KPASTERISK` (L131), `KEY_KPPLUS` (L154), `KEY_KPMINUS` (L150), `KEY_KPDOT` (L159), `KEY_KPSLASH` (L174) |
| VK_SEPARATOR 0x6C | no | no | `KEY_KPCOMMA` (L198) / `KEY_KPJPCOMMA` (L171) |
| Numpad Enter (VK_RETURN + EXTENDEDKEY) | no | no | `KEY_KPENTER` (L172) |
| VK_F13-F24 0x7C-0x87 | **no** (`mapper.rs:238-249`) | **no** (`keys.rs:343` rejects >12; `to_win_vk` → 0 at `:106`) | `KEY_F13..KEY_F24` (L265-276) |
| VK_NUMLOCK 0x90, VK_SCROLL 0x91 | no | yes | `KEY_NUMLOCK`, `KEY_SCROLLLOCK` |
| VK_LSHIFT/RSHIFT/LCONTROL/RCONTROL/LMENU/RMENU 0xA0-0xA5 | no (generic only) | no (generic only, lowered to LEFT; `keys.rs:122-125`) | `KEY_LEFTSHIFT/RIGHTSHIFT(L130)/LEFTCTRL/RIGHTCTRL(L173)/LEFTALT/RIGHTALT(L176)`. **RIGHTALT = AltGr is needed for `br` level-3 chars** |
| Browser 0xA6-0xAC | no | no | `KEY_BACK(L239) FORWARD(L240) REFRESH(L254) STOP(L207) SEARCH(L296) BOOKMARKS(L237) HOMEPAGE(L253)` |
| Volume 0xAD-0xAF | no | no | `KEY_MUTE(L189) VOLUMEDOWN(L190) VOLUMEUP(L191)` |
| Media 0xB0-0xB3 | no | no | `KEY_NEXTSONG(L244) PREVIOUSSONG(L246) STOPCD(L247) PLAYPAUSE(L245)` |
| Launch 0xB4-0xB7 | no | no | `KEY_MAIL(L236)`, `KEY_MEDIA(L305)`, `KEY_COMPUTER(L238)`, `KEY_CALC(L219)`. `[INFERENCE]` APP1/APP2 pairing follows HID AL usages |
| VK_OEM_102 0xE2 | no | no | `KEY_102ND` (L162) = `br` `<LSGT>` `\ |` (`symbols/br:33`) |
| VK_ABNT_C1 0xC1 / C2 0xC2 (kbd.h, not in the MS list) | no | no | `KEY_RO` (L165) = `br` `<AB11>` `/ ?` (`symbols/br:39`) / `KEY_KPDOT`/`KPCOMMA` |
| VK_OEM_8 0xDF, VK_OEM_AX…VK_OEM_CLEAR 0xE1-0xFE (ATTN, CRSEL, EXSEL, EREOF, PLAY, ZOOM, PA1 …) | no | no | mostly none. `KEY_PLAY` (L286), `KEY_ZOOM` (L445). Treat as out of scope |
| VK_PACKET 0xE7 | implicit (UNICODE path) | — | wtype/xdotool text path |
| VK_GAMEPAD_* 0xC3-0xDA | no | no | out of scope |

**Covered and equivalent** (VKey ⇄ evdev, `keys.rs:122-162`): Ctrl/Alt/Shift/Win → LEFT{CTRL,ALT,SHIFT,META};
Enter/Esc/Tab/Space; arrows; A–Z; 0–9; OEM `; [ ] \ ' / - = , . `` ` `` → the same physical US positions;
F1–F12. **Position-equivalent, not character-equivalent**: see finding 2 for the `br` table.

---

## 6. Text insertion contract (Unicode semantics and timing)

| Property | Windows | Linux (Wayland) | Linux (other) |
|---|---|---|---|
| Unit | UTF-16 code unit pairs (down/up) | Unicode scalar → keysym via a private wtype keymap | xdotool keysym lookup / remap |
| Batch | 1 `SendInput` (atomic) | 1 process, no `-d` delay | 1 process, `--delay 0` |
| Layout dependence | none | none | `[INFERENCE]` none for mapped keysyms |
| `\n` `\t` ESC in text | U+000A/09/1B packets (app-defined) | Return/Tab/Escape keys | xdotool maps `\n` to Return |
| Enter submit | +16 ms, Return↓, +10 ms, Return↑ (raw, outside refcount) | +16 ms after exit, uinput Enter↓, +10, Enter↑ (refcount) | same as Wayland |
| Failure | none detected | spawn/exit≠0 → error log, no Enter | same |
| Shell | none | none (`Command::args`, `--`) | none |
| Repeat on hold | no (rising edge) | no | no |
| Empty text | unmapped at resolve (`mapper.rs:480`) | same | same |

Built-in catalog: only `godspeed` = `"| godspeed"`, enter=true (`launcher.rs:42-51`, merged in `config.rs:341-348`).
`|` goes through the text path, so it is layout-safe on `br`. It must **not** be lowered to uinput (Shift+`\`
on `br` = `}`).

## 7. Analog: triggers, cursor, scroll (shared math; lock as numbers)

- **Triggers:** digital bits only (L2 = hold, R2 = mapped action). No analog value, threshold, or hysteresis.
  Raw bytes exist at `off+4/off+5` but are unread.
- **Left stick cursor** (`mapper.rs:866-918`):
  - Per-axis dead zone `|v-128| < dz`.
  - `n = v/127`, clamped ±1.
  - Curve `|n|^1.7·sign`.
  - `× sensitivity` px/frame.
  - Float accumulator; emit the integer part (truncation toward 0), keep the remainder; reset at centre.
  - Gated by `stick_mouse.enabled && mouse_stick_active` (runtime default false, finding 4).
- **Touchpad cursor** (`mapper.rs:829-851`):
  - Contact 0 only.
  - First touch frame = no move; delta × `touchpad.sensitivity`, truncated; lift clears.
  - Not gated by the tray flag (both devices drive the cursor at once since `7b1e939`).
  - Finger IDs are not tracked, so contact-slot reassignment can jump.
- **Scroll** (`mapper.rs:762-823`):
  - Per-axis dead zone; horizontal can be disabled.
  - Interval `200 − 170·maxdefl` ms.
  - `vertical = (dy/−127)·sens·120`, `horizontal = (dx/127)·sens·120`, truncated to i32.
  - The rate timer resets when centred.
- **Effective defaults** (`Config::default`, used by the daemon): scroll dz 20 / sens 1.0 / horizontal on;
  stick enabled / sens **7.0** / dz **6**; touchpad enabled / sens **10.0** (`config.rs:183-309`).
  - `MapperState::default()` (tests) uses 8.0 / 15 / 1.5 (`mapper.rs:555-566`). README:167-176 documents 1.5 / 8.0 / 15.
  - Three different "defaults" exist; the daemon's values are the contract.

## 8. Command and shell safety

- **Buttons never execute commands.** tmux values become prefix+key presses; nothing calls `tmux` at action time.
- Detection subprocesses:
  - Windows: constant `bash -lc` string under WSL. It is a login shell, so it sources the user profile; no config data is interpolated.
  - Linux: fixed argv, no shell, 2 s timeout + process-group kill (`native_run.rs`).
- Text injectors: fixed argv + `--` + a single payload argument. A leading `-` payload is safe (tests `mapper.rs:1779-1784`).
- Voice app (Linux tray): `split_whitespace` argv, no shell (`launcher.rs:66-88`). Paths with spaces are unsupported, and there is no quoting.
- Mic: fixed argv pactl/wpctl (SPEC:158-161).

## 9. Docs vs code (fix docs; do not change behaviour to match docs)

| Doc claim | Code truth |
|---|---|
| README:65 "no profiles" | 4 profiles, PS cycles (`mapper.rs:35, 652-659`) |
| README:115, HIGHLIGHTS:121 touchpad press = left click / unmapped | default `"new-window -c ~"` (`config.rs:231`); click only when the value is empty |
| README:126, HIGHLIGHTS:125 L3 = `ctrl+t` | `launcher:godspeed` (`config.rs:236`) |
| HIGHLIGHTS:128 "no default launcher", test `no_default_button_maps_to_launcher` | L3 is pre-wired. The test is `only_l3_default_maps_to_godspeed_launcher` (`launcher.rs:352`) |
| HIGHLIGHTS:24,86-90 bounded 32-slot `try_send` | unbounded channel + 28 ordinary admission (`main.rs:38`) |
| HIGHLIGHTS:102-103 Enter via `wtype -k Return`/`xdotool key Return` | uinput staged Enter (`mapper.rs:1660-1663`) |
| README:114 "Left stick / Touchpad … mode toggled in tray" | both active at once; the tray only mutes the stick |
| README:136-141 value kinds | omits `launcher:` and the `[profile_N]` tables |
| `mapper.rs:20-21` combos atomic | staged (W3) |
| `mapper.rs:83-86` "staggered release (Options ctrl+\)" | not implemented; release is simultaneous in press order |
| test comment `mapper.rs:1865-1866` "uinput ASCII fallback" | no fallback; returns (`:1651-1657`) |
| `config.rs:272-298` field docs | match the code (7.0/6/10.0) but contradict README |

---

## 10. Invariants to keep byte-equivalent on Windows

1. The VKey name table and the `parse_key_combo` grammar, including the rejections (§3).
2. The VKey→VK numeric table (W1), and `INPUT` field values (W2).
3. The staged combo plan (order, 19 ms, release in press order), the 10 ms sequence gap, and L2 down/up order (W3-W5).
4. The Unicode batch and the Enter staging (16/10 ms), with Enter **outside** `RefcountInjector` on Windows (W6).
5. Wheel raw deltas, the move batch, and the click batch (W7).
6. Mapper semantics: rising edge, same-frame order, profile cycle + LED masks, dpad confirm/repeat, scroll/stick/touch math, and the resolution precedence (§2-3, §7).
7. Detection probe string/markers; config path and fallback.

Any Linux improvement must be added behind `cfg(target_os="linux")` lowering, or as **additive** parser aliases that
only turn currently-rejected strings into valid ones.

## 11. Tests needed to lock current semantics (pure, run on Linux CI)

1. **Resolution golden:** each of the 12 fields × ship defaults → exact `Action` (all 4 profiles identical when no `[profile_N]`). Also `[profile_1]` affects P2 only.
2. **`parse_key_combo` matrix:**
   - accept `"Ctrl+B"`, `" ctrl + b "`, `"Shift+7"`, `"b+ctrl"`→`[B,Control]`, `"A"`→`[A]`
   - reject `"+"`, `"ctrl+"`, `"C-b"`, `"&"`, `"pageup"`, `"f13"`
3. **Prefix fallback:** `tmux.prefix="C-a"` + no detection → `[Control,B]`. Pin it, or decide to fix as an additive alias.
4. **Same-frame order:** every button pressed in one frame → the exact action order (§2), and PS+Cross uses the new profile.
5. **Windows plan extraction:** factor pure `win_key_events(step) -> (vk, flags)` and `win_unicode_batch(text) -> Vec<(u16,u32)>` out of the `cfg(windows)` builders, and assert W1/W2/W6 on Linux. Today none of the Windows bytes are compiled or tested in CI.
6. **`KeySequence` plan:** `[Ctrl,B]` → 19 → ups → 10 → `[P]`. Add a pure `sequence_plan()` mirroring `staged_combo_plan`.
7. **Daemon defaults:** `MapperState::new(&Config::default(), …)` parameters (7.0/6/10.0, dz 20).
8. **Queue:** 28th ordinary admitted, 29th dropped, `KeyUp` always admitted (extends `main.rs:931-945`).
9. **Claude BTreeMap "first wins"** determinism, and silent drop of unsupported chords.
10. **tmux parser gaps** pinned as `None` (`C-M-a`, `BSpace`, `PPage`, `C-Space`), so widening is a visible, deliberate change.
11. **Linux-only:**
    - `Key::Menu.to_evdev()==KEY_COMPOSE` (after the fix).
    - Backend selection uses `WAYLAND_DISPLAY` presence (after the fix).
    - `br`-layout lowering golden once layout-aware lowering exists.
12. **Delete or rewrite** `switching_modes_clears_prev_touch` (stale since `7b1e939`).
13. **CI:** add `cargo check --target x86_64-pc-windows-msvc --all-targets` (target already installed locally).

## 12. Action and interface recommendations (no rewrite)

Ownership slices, each a disjoint set of files:

- **A. Linux key lowering** (`keys.rs`, `platform/linux/inject.rs`)
  - Fix `Menu→KEY_COMPOSE`.
  - Add `REL_WHEEL_HI_RES`/`REL_HWHEEL_HI_RES` (pass the raw 120-unit deltas through; keep `REL_WHEEL` clicks).
  - Add **layout-aware char lowering**: resolve `Key::Char`/OEM keys by keysym through the session keymap (xkbcommon from the compositor's RMLVO, or `hyprctl devices`/`getoption input:kb_layout`) to (evdev keycode, level, needs Shift/AltGr). Fall back to the US position.
  - Rejected alternative: per-combo `wtype -M ctrl -k <keysym> -m ctrl`. It is layout-free, but the modifier state is split from L2's uinput device and costs a process spawn per key.
  - Windows is untouched.
- **B. Parser domain** (`mapper.rs` VKey/`from_name`/`to_key`, `tmux_detect.rs` named keys). Additive aliases only:
  - backspace, delete, home, end, pageup, pagedown, insert
  - f13–f24
  - right-side modifiers
  - numpad
  - media/volume
  - tmux `C-M-`/`C-S-`/`M-S-` and `BSpace DC IC Home End PPage NPage BTab F1-F12 C-Space`

  Each new Windows VK value comes from the MS table. **Retire `keys::parse_combo`** or make it the single grammar, but only behind golden tests proving every currently-accepted string is unchanged.
- **C. Queue/timing** (`main.rs`):
  - Coalesce `MouseMove`/`Scroll` (sum dx/dy/deltas while pending) instead of admitting one per frame.
  - Never drop rising-edge button actions.
  - Optionally give `KeyUp` priority, not just admission.
- **D. Linux text backend** (`mapper.rs` Linux section):
  - Select wtype when `WAYLAND_DISPLAY` is set, then use `XDG_SESSION_TYPE` as a tie-breaker.
  - Document the `\n` divergence.
  - Pick a policy for text while L2 holds Ctrl+Super (Windows: unchanged).
- **E. Startup state** (`main.rs`): set `mouse_stick_active=true` on connect even without a tray, to match Windows behaviour with a tray.
- **F. Docs** (README/HIGHLIGHTS/comments): apply §9; document `[profile_1..3]` = P2..P4 and the "unset = ship defaults" rule.
- **G. Later (not core input):**
  - analog L2/R2 (needs `UnifiedInput` fields, `input.rs`)
  - touch contact 1 / finger IDs
  - Edge buttons (B2 bits 4-7)
  - gyro
  - profile persistence across reconnects

## 13. Gaps, risks, uncertainties

- `[INFERENCE]` Hyprland applies `kb_layout=br` to the uinput virtual keyboard like any other keyboard. Verify with a device-scoped runtime check.
- `[INFERENCE]` The stale test fails. Confirm with `cargo test --lib mapper::tests::switching_modes_clears_prev_touch`.
- `[INFERENCE]` `XDG_SESSION_TYPE`/`WAYLAND_DISPLAY` availability inside `ds4cc.service` depends on session env import (UWSM/Hyprland `exec-once`).
- `[INFERENCE]` fcitx5 interaction with wtype's virtual keyboard.
- Windows timer granularity makes the 19/16/10 ms waits approximate. Behaviour lock is on order only.
- The "near-perfect Windows" baseline is ambiguous between v3.1.0 (atomic combos) and v3.2.0/HEAD (staged). This report treats **HEAD = v3.2.0** as the contract; §4 W3 records the difference.

## 14. Suggested scoped checks (seconds each, run by the integrator)

- `cargo test --lib keys:: mapper::tests:: tmux_detect:: detect::tests launcher::tests config::tests`
- `cargo test --lib mapper::tests::switching_modes_clears_prev_touch` (expected fail, §0.9)
- `cargo check --target x86_64-pc-windows-msvc` (Windows `cfg` compile; target installed)
- `rg -n 'parse_combo\(' src` (confirms that only `keys.rs` tests call it)
