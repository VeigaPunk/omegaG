# Controller mapping

Use this guide when omegaG is already running and you want to change what the controller does. Examples are complete TOML configuration fragments: copy the keys you want into your existing configuration rather than pasting the same table twice.

## How mapping works

Each mappable button has one string value in a button table. omegaG reads and resolves those strings at startup. With one important exception—long press—a mapped action fires when you press the control, not when you release it.

| Item | Linux | Windows |
|---|---|---|
| Config directory | `$XDG_CONFIG_HOME/ds4cc/` when `XDG_CONFIG_HOME` is set; otherwise `~/.config/ds4cc/` (or relative `.config/ds4cc/` when neither `HOME` nor XDG is set) | `%APPDATA%\ds4cc\`; if `APPDATA` is unavailable, the legacy relative `ds4cc.toml` fallback is used |
| Normal config file | `config.toml` in that directory | `config.toml` in that directory |
| Open it | Tray → **Open config**. If the file is missing, omegaG creates it from its commented template and opens it with `xdg-open`. | Open `%APPDATA%\ds4cc\config.toml` in a text editor. |
| Apply edits | Tray → **Reload config**. Holds are released, mappings and detected bindings are rebuilt, and the controller session is reopened. Alternatively, restart `ds4cc`. | Restart `ds4cc`. |

Every setting is optional. A missing setting uses its built-in default. Top-level settings such as `profiles` and `long_press_ms` must appear above the first table heading. `[buttons]` is profile P1.

A minimal safe first edit is:

```toml
[buttons]
share = "ctrl+shift+p"
```

All button assignments not shown in that fragment keep their existing defaults. Put an intentionally invalid example in a plain `text` block, not a `toml` block.

### Invalid values

A syntactically valid TOML file can still contain an unrecognized mapping. A bad base action string leaves **that button unmapped**, and omegaG logs `unknown button mapping "..."` (or the more specific macro warning). Other buttons continue to work. An invalid `_long` value is logged and discarded; that button then has no resolved ordinary or long action, so test both values before assigning a long override.

Malformed TOML has a different consequence. The complete file cannot be loaded, so omegaG logs `Failed to parse config file <path>: <error>. Using defaults.` and uses all defaults.

### Test changes without injecting input

On Linux, use `ds4cc --dry-run --verbose` in a development environment where no live user daemon holds the instance lock. Stop a development instance normally before starting another; only one copy can run per user and a second exits with `ds4cc is already running (pid N)`. If you are actively using the installed daemon for this session, inspect its configuration and journal with **Reload config** instead of trying to start a second one.

| Means of testing | What it tells you |
|---|---|
| `--dry-run` | Logs decoded controller input and `Action (dry-run, not executed): ...`; never injects input, grabs the touchpad, or writes controller output. Linux only. |
| `--verbose` | Enables debug logging, including `Action: ...` and tmux resolution details. |
| `journalctl --user -u ds4cc -f` | Follows the Linux user-service log. Look for mapping warnings when reloading. |

Use `--dry-run` to observe bindings in a controlled testing session; do not expect injection to happen in that mode. To check injected behavior, use an otherwise harmless destination such as a text editor and test one changed button at a time.

## The controller

The following 21 base controls are accepted in `[buttons]` and in every profile table. Each has a corresponding `_long` key: for example, `cross_long`, `l2_full_long`, and `dpad_up_long`.

| Physical input | Config key | When it is considered pressed |
|---|---|---|
| L1, R1 shoulder buttons | `l1`, `r1` | Digital button down |
| L2, R2 triggers | `l2`, `r2` | Digital trigger button down |
| L2 fully squeezed | `l2_full` | Analog L2 reaches **250/255**; it re-arms only below **230** |
| R2 fully squeezed | `r2_full` | Analog R2 reaches **250/255**; it re-arms only below **230** |
| Square | `square` | Digital button down |
| Create on DualSense / Share on DS4 | `share` | Digital button down |
| Options | `options` | Digital button down |
| Cross | `cross` | Digital button down |
| Circle | `circle` | Digital button down |
| Triangle | `triangle` | Digital button down |
| Click left stick | `l3` | Digital stick-click down |
| Click right stick | `r3` | Digital stick-click down |
| PlayStation button | `ps` | Digital button down |
| Physically click touchpad | `touchpad` | Touchpad click switch down; this is distinct from finger motion |
| Mute button | `mute` | DualSense mute button down; Linux reads it through hidraw only when an active profile maps it |
| D-pad up, down, left, right | `dpad_up`, `dpad_down`, `dpad_left`, `dpad_right` | Hat direction, including diagonals (up-left activates both `dpad_up` and `dpad_left`) |

`l2_full` and `r2_full` are additional controls, not replacements for `l2` and `r2`. If both are mapped, their digital and full-pull actions can both occur while squeezing the same trigger.

The `_long` suffixes for all 21 controls are therefore `l1_long`, `r1_long`, `l2_long`, `r2_long`, `l2_full_long`, `r2_full_long`, `square_long`, `share_long`, `options_long`, `cross_long`, `circle_long`, `triangle_long`, `l3_long`, `r3_long`, `ps_long`, `touchpad_long`, `mute_long`, `dpad_up_long`, `dpad_down_long`, `dpad_left_long`, and `dpad_right_long`.

### Non-button inputs

| Input | Configure it in | Function |
|---|---|---|
| Finger movement on touchpad | `[touchpad]` | Relative cursor movement, with optional acceleration. The separate `touchpad` button mapping controls the physical click. |
| Left-stick movement | `[stick_mouse]` | Precise relative cursor movement. |
| Right-stick movement | `[scroll]` | Vertical and optional horizontal wheel scrolling. |
| DualSense gyro | `[gyro]` | Linux-only relative cursor movement integrated over time; can require a held button. |

The tray's **Stick cursor**, **Touchpad cursor**, and **Gyro cursor** switches temporarily change those input paths without editing their button mappings. **Gyro cursor** is present only when `[gyro] enabled = true`.

## Default maps

### Linux P1: `omp`

Linux starts in P1. The table below shows the built-in values; an unchanged P1 also inherits `profile:next` for PS, repeating arrows on the D-pad, and empty values for `l2_full`, `r2_full`, `mute`, and every long action not listed.

| Key(s) | Shipped value | Plain meaning |
|---|---|---|
| `cross` | `macro:+enter ~15 -enter` | Hold Enter for 15 ms. |
| `circle` | `macro:+escape ~15 -escape` | Hold Escape for 15 ms. |
| `triangle` | `macro:"/switch" +enter ~15 -enter` | Type `/switch`, then Enter; release Enter after 15 ms. |
| `square` | `macro:"/restart" +enter ~15 -enter` | Type `/restart`, then Enter. |
| `share` | `macro:"/export" +enter ~15 -enter` | Type `/export`, then Enter. |
| `options` | `macro:+super ~5 +alt ~5 +enter ~11 -super ~5 -alt ~5 -enter ~5 "cd projects" +enter ~5 -enter ~5 "omp" +enter ~5 -enter` | Send Super+Alt+Enter, type `cd projects` and Enter, then `omp` and Enter, with the listed staggered waits. |
| `l1` | `workspace:prev:1-5` | Previous Hyprland workspace, wrapping through 1–5. |
| `r1` | `workspace:next:1-5` | Next Hyprland workspace, wrapping through 1–5. |
| `l2` | `super+alt+space` | Send the Omarchy-menu binding. |
| `r2` | `super+space` | Send the Omarchy application-launcher binding. |
| `l2_full`, `r2_full` | `""` | Unmapped. |
| `l3` | `macro:+alt ~5 +a ~17 -alt ~5 -a` | Send Alt, then A with this exact staggered timing. |
| `l3_long` | `macro:+super ~5 +a ~5 -super ~5 -a ~17 +super ~5 +c ~5 -super ~5 -c` | After 750 ms, send Super+A, wait 17 ms, then Super+C. Release before 750 ms instead sends ordinary `l3`. |
| `r3` | `macro:+shift ~5 +alt ~17 -shift ~5 -alt` | Send Shift, then Alt with staggered timing. |
| `r3_long` | `macro:+super ~5 +v ~5 -super ~5 -v ~17 +enter ~5 -enter` | After 750 ms, send Super+V, then Enter. |
| `touchpad` | `mouse:left` | Left-click on release if a short press; see `touchpad_long`. |
| `touchpad_long` | `macro:+contextmenu ~5 -contextmenu` | Hold pad click for 750 ms to send the context-menu key. |
| `ps` | `profile:next` | Cycle to P2 (and back to P1 with the shipped two profiles). |
| `mute` | `""` | No mapped action; the kernel can still toggle the controller's mic LED. |
| D-pad | `repeat:up`, `repeat:down`, `repeat:left`, `repeat:right` | Repeating arrow keys. |

The Omarchy desktop bindings directly relied on by this map are **Super+Alt+Space** (Omarchy menu), **Super+Space** (application launcher), **Super+Alt+Enter** (tmux terminal), and **Super+C/Super+V** (universal copy/paste). The other macros describe input sent by omegaG; their effect in an application depends on that application's bindings.

This is the same map as copyable configuration:

```toml
[buttons]
cross = "macro:+enter ~15 -enter"
circle = "macro:+escape ~15 -escape"
triangle = 'macro:"/switch" +enter ~15 -enter'
square = 'macro:"/restart" +enter ~15 -enter'
share = 'macro:"/export" +enter ~15 -enter'
options = 'macro:+super ~5 +alt ~5 +enter ~11 -super ~5 -alt ~5 -enter ~5 "cd projects" +enter ~5 -enter ~5 "omp" +enter ~5 -enter'
l1 = "workspace:prev:1-5"
r1 = "workspace:next:1-5"
l2 = "super+alt+space"
r2 = "super+space"
l2_full = ""
r2_full = ""
l3 = "macro:+alt ~5 +a ~17 -alt ~5 -a"
l3_long = "macro:+super ~5 +a ~5 -super ~5 -a ~17 +super ~5 +c ~5 -super ~5 -c"
r3 = "macro:+shift ~5 +alt ~17 -shift ~5 -alt"
r3_long = "macro:+super ~5 +v ~5 -super ~5 -v ~17 +enter ~5 -enter"
ps = "profile:next"
touchpad = "mouse:left"
touchpad_long = "macro:+contextmenu ~5 -contextmenu"
mute = ""
dpad_up = "repeat:up"
dpad_down = "repeat:down"
dpad_left = "repeat:left"
dpad_right = "repeat:right"
```

### Linux P2: `classic`

Linux ships `profiles = 2`; P2 uses the following classic v3.2.0 values. A tmux action sends the resolved prefix followed by its key.

| Key | Shipped value | Plain meaning |
|---|---|---|
| `cross` | `enter` | Enter. |
| `circle` | `escape` | Escape. |
| `triangle` | `tab` | Tab. |
| `square` | `new-window` | Tmux prefix, then the key bound to `new-window` (normally `c`). |
| `share`, `options` | `""` | Unmapped. |
| `l1` | `previous-window` | Previous tmux window. |
| `r1` | `next-window` | Next tmux window. |
| `l2` | `hold:ctrl+super` | Ctrl+Super held while L2 is held, for push-to-talk style applications. |
| `r2` | `kill-window` | Tmux prefix, then the key bound to `kill-window` (normally Shift+7, `&`). |
| `l2_full`, `r2_full` | `""` | Unmapped. |
| `l3` | `launcher:godspeed` | Type the built-in text `| godspeed`, then Enter. |
| `r3` | `ctrl+u` | Ctrl+U, typically clear the terminal input line. |
| `touchpad` | `new-window -c ~` | Tmux prefix, then the detected or built-in window key. With no detected binding this is prefix+`c`; the `~` argument is not independently sent to tmux. |
| `ps` | `profile:next` | Cycle profiles. |
| `mute` | `""` | Unmapped. |
| D-pad | `repeat:up`, `repeat:down`, `repeat:left`, `repeat:right` | Repeating arrow keys. |
| Every other `_long` | `""` | No long-press override. |

```toml
[profile_1]
cross = "enter"
circle = "escape"
square = "new-window"
triangle = "tab"
l1 = "previous-window"
r1 = "next-window"
l2 = "hold:ctrl+super"
r2 = "kill-window"
l2_full = ""
r2_full = ""
l3 = "launcher:godspeed"
r3 = "ctrl+u"
share = ""
options = ""
ps = "profile:next"
touchpad = "new-window -c ~"
mute = ""
dpad_up = "repeat:up"
dpad_down = "repeat:down"
dpad_left = "repeat:left"
dpad_right = "repeat:right"
```

### Windows defaults

Windows P1 inherits the same **classic** table shown immediately above, and ships `profiles = 4`; absent `[profile_1]` through `[profile_3]` tables resolve to classic as well. All long actions and both full-trigger actions default to empty. `[buttons]` can override the classic entries.

Windows also has fixed behavior around the mapper:

- A DualSense mute-button edge always toggles the system microphone through Core Audio, independently of the `mute` mapping. If a mapping is also set, both behaviors occur.
- Touchpad cursor sensitivity defaults to `10.0`, acceleration is off, and an empty `touchpad` mapping falls back to left click while the touchpad cursor is enabled.
- `[gyro]`, Linux profile-specific lightbar colors, profile-change rumble, `workspace:`, `hypr:`, and direct `tmux:` commands do not provide their Linux behavior on Windows.

```toml
[buttons]
cross = "enter"
circle = "escape"
square = "new-window"
triangle = "tab"
l1 = "previous-window"
r1 = "next-window"
l2 = "hold:ctrl+super"
r2 = "kill-window"
l2_full = ""
r2_full = ""
l3 = "launcher:godspeed"
r3 = "ctrl+u"
share = ""
options = ""
ps = "profile:next"
touchpad = "new-window -c ~"
mute = ""
dpad_up = "repeat:up"
dpad_down = "repeat:down"
dpad_left = "repeat:left"
dpad_right = "repeat:right"
```

## Action grammar reference

omegaG tries each non-empty value in the implementation order below. Tmux-name lookup and Claude-action lookup come before explicit prefixes. Prefer the explicit `text:`, `line:`, `tmux:`, or `macro:` forms when a literal could be confused with an action name.

Unless a subsection says otherwise, the action fires on controller-button **press**. It is a one-shot action; holding the controller button does not repeat it. A short action with `_long` is the exception and fires on release. Commands and timed work run off the controller input path, preserving queued action order.

### Empty: unmapped

**Syntax:** `""`. **OS:** Linux and Windows. The empty string resolves to no action. There is no warning and no timing.

```toml
[buttons]
share = ""
options = ""
```

A special touchpad fallback remains: an unmapped physical pad click generates a left click when the touchpad cursor is enabled. Disable cursor motion, clear the physical click, and clear the P1 shipped long-click action to make the pad click inert:

```toml
[buttons]
touchpad = ""
touchpad_long = ""

[touchpad]
enabled = false
```

### Tmux action names

**Syntax:** an action name such as `next-window`, or one of the recognized names with arguments. **Fire:** key sequence on press. **Timing:** prefix combo, 19 ms if multi-key, 10 ms between prefix and action combo. **OS:** Linux and Windows, with native tmux detection on Linux and WSL probing on Windows.

Detection reads the running server's prefix and prefix-table bindings, plus tmux configuration as a fallback. With `[tmux] auto_detect = true`, the detected prefix wins over the configured prefix. The configured `[tmux] prefix` is used otherwise; if that value is invalid, Ctrl+B is used.

After detection, the built-in action table supplies these fallbacks:

| Action | Key after prefix |
|---|---|
| `previous-window`, `next-window` | `p`, `n` |
| `new-window`, `new-window -c ~`, `new-window -c ~/`, `new-window -c $HOME`, `new-window -c "$HOME"` | `c` |
| `kill-window` | Shift+7 |
| `copy-mode`, `last-pane`, `last-window`, `detach-client` | `[`, `;`, `l`, `d` |
| `resize-pane -Z`, `select-pane` | `z`, `o` |
| `split-window -h`, `split-window -h -c` | Shift+5 |
| `split-window -v`, `split-window -v -c` | Shift+apostrophe |

A detected exact match wins; for an unrecognized full argument string, the detector can try the first whitespace-delimited command name. An action absent from both sources is unmapped if it is not valid in another grammar form. To execute an arbitrary tmux CLI command rather than send a binding, use `tmux:`.

```toml
[buttons]
l1 = "previous-window"
r1 = "next-window"
square = "copy-mode"
```

### Claude Code action names

**Syntax:** the action-name string found in `~/.claude/keybindings.json`, such as `chat:cycleMode`. **Fire:** its configured one- or multi-chord binding on press. **Timing:** 19 ms per multi-key combo and 10 ms between chords. **OS:** Linux reads the file natively; Windows reads it through WSL.

There is no hardcoded Claude-action fallback. A missing or malformed action cannot resolve and leads to `unknown button mapping "..."`.

```toml
[buttons]
share = "chat:cycleMode"
options = "chat:externalEditor"
```

### `launcher:`

**Syntax:** `launcher:<name>`, with `[launchers.<name>] text` and optional `enter`. **Fire:** text on press, then optional Enter. **Timing:** text first; when `enter = true`, wait **16 ms**, press Enter, wait **10 ms**, release Enter. **OS:** both.

The built-in `godspeed` action is available without configuration and types `| godspeed` followed by Enter. A same-named configured entry in `[launchers.godspeed]` overrides it. A launcher name must exist and its text must be non-empty or the mapping is rejected.

```toml
[buttons]
share = "launcher:review"
l3 = "launcher:godspeed"

[launchers.review]
text = "Review the current changes."
enter = true
```

### `macro:`

**Syntax:** `macro:<steps>`; explicitly sequenced key-down, key-up, sleeps, and literal text. **Fire:** on press unless used as a long action. **Timing:** exactly the listed operations; no implicit waits, and no delay after plain text except a requested `~N`. **OS:** both.

| Step | Effect | Rules |
|---|---|---|
| `+KEY` | Press one key | Exactly one resolved key; `+ctrl+a` is not one step. Use separate `+ctrl +a`. |
| `-KEY` | Release one key | Same one-key rule. |
| `~N` | Sleep N milliseconds | Integer 0 through 5000. |
| `"text"` | Type literal text | Only `\"` and `\\` escapes are accepted in the macro grammar. |

Macro-grammar quotes occur inside a TOML string. TOML literal strings (single quotes) are often easier to read than escaping every double quote. Any keys still down at the end are automatically released in reverse order. A malformed step makes this mapping unmapped and logs the first bad token.

```toml
[buttons]
# F5 down, 100 ms pause, F5 up.
share = "macro:+f5 ~100 -f5"
# Type the exact text, then hold Enter for 15 ms.
options = 'macro:"/model sonnet" +enter ~15 -enter'
# Quotes and a literal backslash in typed text.
r3 = 'macro:"say \"hello\" at C:\\work"'
```

### `workspace:prev|next[:MIN-MAX]`

**Syntax:** `workspace:prev`, `workspace:next`, or either with `:<MIN>-<MAX>`. **Default:** `1-5`. **Fire:** synchronously query Hyprland and dispatch the computed workspace; the queued worker does not process a later action until those calls return. **OS:** Linux with Hyprland only; on Windows it parses but execution logs a warning.

Inside the range, next adds one and prev subtracts one; next at MAX wraps to MIN and prev at MIN wraps to MAX. From any workspace outside it, next goes to MIN and prev goes to MAX. MIN must be positive and MAX must be at least MIN. This moves among numbered workspaces rather than sending a desktop keyboard shortcut.

```toml
[buttons]
l1 = "workspace:prev:1-5"
r1 = "workspace:next:1-5"
l2_full = "workspace:next:2-8"
```

### `text:`

**Syntax:** `text:<literal>`, non-empty. **Fire:** all text on press; no Enter and no 16 ms delay. **OS:** both. Linux uses the active-layout virtual keyboard and a Unicode text helper fallback; Windows sends Unicode input.

```toml
[buttons]
share = "text:Signed-off-by: Ada <ada@example.test>"
options = "text:- leading dashes stay literal"
```

### `line:`

**Syntax:** `line:<literal>`, non-empty. **Fire:** literal text plus Enter on press. **Timing:** **16 ms after text**, then Enter down, **10 ms**, Enter up. **OS:** both.

```toml
[buttons]
triangle = "line:/status"
square = "line:cargo check"
```

### `hold:` and `hold:mouse:`

**Syntax:** `hold:<combo>` or `hold:mouse:left|right|middle`. **Press:** hold every parsed combo key (in listed order) or hold the mouse button. **Release:** release held keyboard keys in reverse order or release the mouse button. **Repeat:** none while held. **OS:** both.

This is push-to-talk and drag behavior, not a toggle. Disconnecting or stopping a session forces outstanding holds to be released. A base `hold:` cannot use a `_long` override.

```toml
[buttons]
l2 = "hold:ctrl+super"
r2 = "hold:mouse:left"
```

### `repeat:`

**Syntax:** `repeat:<combo>`. **Fire:** the first input frame only marks the press pending; if it is still held on the next frame, the combo fires once. It then fires after **300 ms** from the original press and every **100 ms** while held. **Release:** repeating stops. **OS:** both.

The two-frame confirmation filters one-frame D-pad glitches. Ordinary key release follows the usual combo timing at each fire. A base `repeat:` cannot use a `_long` override.

```toml
[buttons]
dpad_up = "repeat:up"
dpad_down = "repeat:down"
dpad_left = "repeat:left"
dpad_right = "repeat:right"
```

### `seq:`

**Syntax:** `seq:<combo> <combo> ...`; at least two valid combos are required. **Fire:** each chord in order on press. **Timing:** each multi-key chord stays down **19 ms**, with a **10 ms gap between chords**. **OS:** both.

```toml
[buttons]
share = "seq:ctrl+k ctrl+c"
options = "seq:ctrl+shift+p enter"
```

### Bare combo

**Syntax:** any one accepted key or `+`-joined chord without a grammar prefix, for example `ctrl+shift+b`, `C-b`, `&`, or `kpenter`. **Fire:** press all listed keys, hold for **19 ms** when there is more than one, release in listed order. A single key goes down then immediately up. **OS:** both.

Modifiers are not reordered for you, so write them first. Key names are documented below.

```toml
[buttons]
square = "ctrl+shift+b"
share = "alt+tab"
r3 = "ctrl+u"
```

### Bare multi-token sequence

**Syntax:** `<combo> <combo> ...` without `seq:`; every whitespace-separated token must resolve as a combo. **Fire and timing:** identical to `seq:`. **OS:** both.

```toml
[buttons]
options = "ctrl+x ctrl+s"
share = "ctrl+shift+p enter"
```

### `exec:`

**Syntax:** `exec:<program> <arguments...>`. Quotes and backslashes split arguments with shell-style quoting, but **no shell runs**: no environment expansion, pipes, redirection, wildcard expansion, or command substitution. **Fire:** spawn detached on press, with null standard I/O; action execution does not wait for program exit. **OS:** both (`CreateProcess` process on Windows, normal program execution on Linux).

```toml
[buttons]
options = "exec:kitty --single-instance"
share = 'exec:notify-send "Controller" "Share pressed"'
```

### `sh:`

**Syntax:** `sh:<command>`, non-empty. **Fire:** a detached shell command on press; not waited on. **OS:** both, using `sh -c` on Linux and `cmd /C` on Windows. Use shell operators here, not in `exec:`.

```toml
[buttons]
options = "sh:notify-send \"omegaG\" \"Screenshot requested\""
share = "sh:printf '%s\\n' \"$HOME\" > /tmp/ds4cc-example.txt"
```

### `hypr:`

**Syntax:** `hypr:<dispatcher args>`. **Fire:** detached `hyprctl dispatch <args>` on press, without a shell. **OS:** Linux with Hyprland; on Windows an action warning is logged instead.

```toml
[buttons]
l1 = "hypr:workspace e-1"
r1 = "hypr:workspace e+1"
r2 = "hypr:killactive"
```

### `tmux:`

**Syntax:** `tmux:<arguments>` split as argv, without a shell. **Fire:** detached `tmux <arguments>` on press. **OS:** Linux; on Windows execution logs an unsupported warning. Use this to run a command directly; use a bare tmux action name to send a prefix-bound keystroke.

```toml
[buttons]
square = "tmux:new-window -c ~"
share = 'tmux:display-message "hello from omegaG"'
```

### `mouse:`

**Syntax:** `mouse:left`, `mouse:right`, or `mouse:middle`. **Fire:** mouse down then immediately up on controller press (no fixed sleep). **OS:** both. Use `hold:mouse:left` for drag instead.

```toml
[buttons]
touchpad = "mouse:left"
share = "mouse:right"
options = "mouse:middle"
```

### `rumble:`

**Syntax:** `rumble:<left>,<right>,<ms>`; exactly two motor strengths of **0–255** and a non-negative millisecond integer. **Fire:** one rumble effect on press. **OS:** Linux kernel force feedback; on Windows `Action::Rumble` performs no feedback. Left is the heavy/strong motor, right the light/weak motor. The Linux kernel effect caps at **65535 ms**.

```toml
[buttons]
r2_full = "rumble:0,96,60"
l2_full = "rumble:160,160,250"
```

### `profile:`

**Syntax:** `profile:next`, `profile:prev`, or `profile:N` where N is one-based. **Fire:** switch on press, wrapping next/prev among the enabled `profiles`. **OS:** both. Selecting the current profile changes nothing and gives no switch rumble. Selecting an unavailable profile logs a warning and does nothing. Profile actions cannot be the `_long` action.

```toml
[buttons]
ps = "profile:next"
share = "profile:1"
options = "profile:2"
```

### `mic:toggle`

**Syntax:** exactly `mic:toggle`. **Fire:** toggle the default capture-source mute on press. **OS:** both; Linux uses `pactl`, falling back to `wpctl`, Windows uses Core Audio. On Windows the physical DualSense mute button already has a fixed toggle, so avoid mapping it to this action or the same press toggles twice.

```toml
[buttons]
mute = "mic:toggle"
```

## Key names

Names are ASCII case-insensitive in `+` combos and ordinary named-key notation. Put modifiers before the final key; names are not rearranged automatically.

### Modifiers, navigation, editing, and system keys

| Meaning | Accepted names/aliases |
|---|---|
| Ctrl (generic/left) | `ctrl`, `control`, `VK_CONTROL`, `VK_LCONTROL` |
| Alt (generic/left) | `alt`, `VK_MENU`, `VK_LMENU` |
| Shift (generic/left) | `shift`, `VK_SHIFT`, `VK_LSHIFT` |
| Super/Windows/Command position | `super`, `win`, `windows`, `meta`, `VK_LWIN` |
| Right Ctrl | `rctrl`, `rightctrl`, `rightcontrol`, `VK_RCONTROL` |
| Right Alt / AltGr | `ralt`, `altgr`, `rightalt`, `rightmenu`, `VK_RMENU` |
| Right Shift | `rshift`, `rightshift`, `VK_RSHIFT` |
| Right Super | `rsuper`, `rwin`, `rightsuper`, `rightwin`, `VK_RWIN` |
| Enter | `enter`, `return`, `VK_RETURN` |
| Escape, Tab, Space | `escape`, `esc`, `VK_ESCAPE`; `tab`, `VK_TAB`; `space`, `VK_SPACE` |
| Backspace, Delete, Clear | `backspace`, `bspace`, `VK_BACK`; `delete`, `del`, `VK_DELETE`; `clear`, `VK_CLEAR` |
| Arrows | `up`, `down`, `left`, `right`; `VK_UP`, `VK_DOWN`, `VK_LEFT`, `VK_RIGHT` |
| Home, End, Page Up, Page Down, Insert | `home`, `VK_HOME`; `end`, `VK_END`; `pageup`, `pgup`, `VK_PRIOR`; `pagedown`, `pgdn`, `VK_NEXT`; `insert`, `ins`, `VK_INSERT` |
| Print Screen, Scroll Lock, Pause | `printscreen`, `prtsc`, `VK_SNAPSHOT`; `scrolllock`, `VK_SCROLL`; `pause`, `VK_PAUSE` |
| Caps Lock, Num Lock | `capslock`, `VK_CAPITAL`; `numlock`, `VK_NUMLOCK` |
| Context menu / Compose position | `contextmenu`, `context`, `menu`, `apps`, `compose`, `VK_APPS` |
| ISO extra key between left Shift and Z | `102nd`, `iso`, `iso102nd`, `oem102`, `lsgt`, `VK_OEM_102` |
| Brazilian ABNT extra key | `ro`, `abnt`, `abntc1`, `VK_ABNT_C1` |
| Sleep | `sleep`, `VK_SLEEP` |

### Function keys and keypad

| Meaning | Accepted names/aliases |
|---|---|
| F1–F24 | `f1`, `f2`, … `f24`; also `VK_F1` through `VK_F24` |
| Keypad 0–9 | `kp0`–`kp9`, `numpad0`–`numpad9`, `VK_NUMPAD0`–`VK_NUMPAD9` |
| Keypad addition | `kpadd`, `numpadadd`, `kpplus`, `VK_ADD` |
| Keypad subtraction | `kpsubtract`, `numpadsubtract`, `kpminus`, `VK_SUBTRACT` |
| Keypad multiplication | `kpmultiply`, `numpadmultiply`, `kpstar`, `VK_MULTIPLY` |
| Keypad division | `kpdivide`, `numpaddivide`, `kpslash`, `VK_DIVIDE` |
| Keypad decimal point | `kpdecimal`, `numpaddecimal`, `kpdot`, `VK_DECIMAL` |
| Keypad Enter | `kpenter`, `numpadenter` (no `VK_RETURN` numeric alias distinguishes keypad Enter) |

`kpenter` has no standalone `VK_KPENTER` alias; Windows distinguishes it from Return with an extended-key flag, not a different raw code. `VK_RETURN` and `vk:0x0D` mean the main Enter key.

### Media, browser, and application keys

| Meaning | Accepted names/aliases |
|---|---|
| Volume up/down/mute | `volumeup`, `volup`, `VK_VOLUME_UP`; `volumedown`, `voldown`, `VK_VOLUME_DOWN`; `volumemute`, `volmute`, `mute`, `VK_VOLUME_MUTE` |
| Play/pause | `playpause`, `play`, `mediaplaypause`, `VK_MEDIA_PLAY_PAUSE` |
| Next/previous media track | `medianext`, `nextsong`, `nexttrack`, `VK_MEDIA_NEXT_TRACK`; `mediaprev`, `previoussong`, `prevtrack`, `VK_MEDIA_PREV_TRACK` |
| Stop media | `mediastop`, `stopcd`, `VK_MEDIA_STOP` |
| Browser back/forward/refresh | `browserback`, `VK_BROWSER_BACK`; `browserforward`, `VK_BROWSER_FORWARD`; `browserrefresh`, `refresh`, `VK_BROWSER_REFRESH` |
| Browser home/search | `browserhome`, `homepage`, `VK_BROWSER_HOME`; `browsersearch`, `search`, `VK_BROWSER_SEARCH` |
| Mail | `launchmail`, `mail`, `VK_LAUNCH_MAIL` |
| Application 1 / My Computer | `launchapp1`, `app1`, `computer`, `mycomputer`, `VK_LAUNCH_APP1` |
| Application 2 / Calculator | `launchapp2`, `app2`, `calculator`, `VK_LAUNCH_APP2` |

### Characters, punctuation, and tmux notation

| Form | Examples and behavior |
|---|---|
| `+` notation | `ctrl+shift+b`, `Ctrl+B`, `Shift+7`, `ralt+q`; each part is trimmed and looked up case-insensitively. |
| tmux Ctrl notation | `C-b`, `C-7`, `C-Space`, `C-Enter`, `C-Tab`, `C-F1`; a letter becomes lowercase and Ctrl is added. The modifier prefix is case-sensitive. `M-C-a` adds Alt+Ctrl. |
| tmux Alt/Shift notation | `M-x`, `S-Left`, `M-Up`, `M-S-7`; Alt and/or Shift is added to a named key or character. |
| Escaped character | `\;` produces the semicolon key; a leading backslash is removed before combo parsing. |
| Ordinary named punctuation | `semicolon`/`VK_OEM_1` (`;`), `leftbracket`/`VK_OEM_4` (`[`), `rightbracket`/`VK_OEM_6` (`]`), `backslash`/`VK_OEM_5` (`\`), `quote`/`VK_OEM_7` (`'`), `slash`/`VK_OEM_2` (`/`), `minus`/`VK_OEM_MINUS` (`-`), `equals`/`VK_OEM_PLUS` (`=`), `comma`/`VK_OEM_COMMA` (`,`), `period`/`VK_OEM_PERIOD` (`.`), `backtick`/`VK_OEM_3` (`` ` ``). |
| Unshifted character | `a`–`z`, `0`–`9`, and `; [ ] \ ' / - = , .` and `` ` `` produce that key. VK codes `VK_0`–`VK_9` and `VK_A`–`VK_Z` are also accepted. A literal space as a whole combo is Space. |
| Uppercase or shifted US character | `A` becomes Shift+A; `&` becomes Shift+7; likewise `! @ # $ % ^ * ( ) { } | : " < > ? _ + ~`. |
| Windows name | `VK_RETURN`, `VK_OEM_1`, etc., case-insensitive. The complete accepted set is the `VK_*` alternative listed in the tables above. |
| Raw Windows VK code | `vk:0x5B` (hex) or `vk:91` (decimal). Only numeric codes represented by omegaG's portable key table resolve. |

A `+` alone is the shifted plus character (`Shift+=`), not a separator. Single-character symbols use their **US-layout base** in the parser. On Linux, the injector first resolves the actual character through the active xkb layout and adds Shift and/or AltGr as needed; the US mapping is only a fallback. In a Claude Code JSON keybinding, `meta+` and `cmd+` are normalized to Alt, unlike a desktop combo where `meta` means Super.

### Linux keyboard-layout resolution

The active layout is discovered from Hyprland's main keyboard, then `XKB_DEFAULT_*`, then `localectl`, with US defaults last. Hyprland layout changes trigger a reload. Directly typed characters are looked up with no modifier, Shift, AltGr, or Shift+AltGr. Dead-key and Compose sequences are not synthesized as a composed character by this lookup.

For a `Key::Char`, Linux tries the active xkb layout first and then the known US key. If neither represents the character, that key event is skipped with `inject: no active-layout or US key for Char(...); skipped`.

For whole literal text (`text:`, a `line:` payload, launcher text, or a macro's quoted text), the virtual keyboard first checks every character in the string. If any character cannot be represented, no partial uinput text is sent; omegaG instead invokes `wtype` when `WAYLAND_DISPLAY` is non-empty or `xdotool type` otherwise. If that path also fails, the log contains `launcher: failed to inject text ... through uinput/wtype/xdotool`. With a successfully injected `line:`, Enter is then sent through uinput after the 16 ms guard.

## Long press

Set `<button>_long` and the top-level `long_press_ms` (default **750**) to give a button separate short- and long-press actions.

| Outcome | Behavior |
|---|---|
| No `_long` value (default `""`) | Ordinary action fires on press. |
| Released before `long_press_ms` | Ordinary action fires **on release**, not on the original press. A click likewise goes down and up on this release. |
| Still held when elapsed time reaches `long_press_ms` | Long action fires once while still held; subsequent release does not also fire the ordinary action. |
| Base is `hold:` or `repeat:` | `_long` is ignored with `_long ignored for hold:/repeat: base mapping "..."`. |
| Requested long action is `hold:`, `repeat:`, or `profile:` | It is ignored with `_long requires a fire-once or mouse mapping; ignored "..."`. |

Valid long actions are fire-once actions (including macros and text) and mouse clicks. Keep base actions fire-once as well. An invalid long action never becomes a fallback short action.

```toml
long_press_ms = 600

[buttons]
cross = "ctrl+c"
cross_long = "ctrl+x"
square = "text:short"
square_long = "line:long action submitted"
```

## Profiles and feedback

### Profiles and fallback

`profiles = N` selects **1–5** active profiles, clamped with a warning if out of range. Linux defaults to 2, Windows to 4.

| Profile | Config table | Missing-table and missing-key fallback |
|---|---|---|
| P1 | `[buttons]` | Linux: omp defaults. Windows: classic defaults. |
| P2 | `[profile_1]` | Classic defaults. A present table starts with every classic key and overlays only supplied fields. |
| P3 | `[profile_2]` | Classic defaults, same overlay rule. |
| P4 | `[profile_3]` | Classic defaults, same overlay rule. |
| P5 | `[profile_4]` | Classic defaults, same overlay rule. |

A present profile does **not** inherit from P1. On Linux, an absent P1 field uses omp; an absent P2 field uses classic.

`PS` ships as `profile:next`. You can also put `profile:prev` or `profile:N` on another control. On Linux, the tray **Profile** radio items select directly.

```toml
profiles = 3
profile_lightbar = [[255, 140, 0], [40, 140, 255], [150, 70, 240]]

[buttons]
ps = "profile:next"

[profile_1]
ps = "profile:next"

[profile_2]
ps = "profile:prev"
```

### Player LEDs and lightbar

The five player-indicator dots use these shipped masks, indexed P1–P5:

| Profile | LED mask | Visible pattern |
|---|---|---|
| P1 | `0x04` | Center dot |
| P2 | `0x0A` | Inner pair |
| P3 | `0x1B` | Outer four |
| P4 | `0x1F` | All five |
| P5 | `0x15` | Alternating `x-x-x` |

The dots are on/off indicators, not colored zones. Linux `profile_lightbar = [[R,G,B], ...]` supplies zero-based profile order (P1 first). Missing entries fall back to `[lightbar] r/g/b`, default orange `[255,140,0]`. Components are integers 0–255. The two strips beside the touchpad are one RGB lightbar group, not independently addressable LEDs. Linux writes output only when it changes; profile changes update LED and color. `profile_lightbar` does not drive the Windows lightbar loop.

```toml
profile_lightbar = [[255, 80, 0], [0, 100, 255]]

[lightbar]
r = 255
g = 140
b = 0
```

### Rumble on profile switching

```toml
[rumble]
on_profile_switch = true
```

The default is `false`. On Linux, every actual profile switch—including direct tray selection—adds `left=0, right=96, ms=60` feedback. A same-profile selection does not. On Windows, this configured switch feedback is not played through the generic action executor. The separate `rumble:` button action follows the same Linux-only feedback limitation.

## Cursor, scroll, and gyro

All these tables and keys are optional. Sensitivities multiply movement; larger values generally move or scroll farther per input frame. Dead zones suppress small sensor values; lowering one makes small motions count sooner and increases susceptibility to drift.

### `[touchpad]`

| Key | Default | Units/effect |
|---|---|---|
| `enabled` | `true` | Enables cursor motion from touch coordinates. The physical click mapping is separate; an empty click falls back to left click while enabled. Touch-coordinate motion is DualSense-only; DS4 touch coordinates are not supported. |
| `sensitivity` | Linux `1.0`; Windows `10.0` | Gain on raw pad deltas before acceleration (or the linear multiplier when acceleration is off). Higher means a swipe travels farther. |
| `acceleration` | Linux `true`; Windows `false` | Enables speed-dependent gain and sub-pixel accumulation. |

With Linux acceleration, measured swipe speed is smoothed. The multiplier transitions smoothly from **0.35× sensitivity** at or below 300 raw pad units/second to **1.6× sensitivity** at or above 4000 units/second. In plain terms: slow gestures are precise, fast flicks cover more screen. Fractional pixel remainders carry forward; the first contact frame, and click-suppressed frames, do not move the cursor. Physical clicking suppresses motion for that frame and the next two frames. Even with acceleration, the speed estimate can remain nonzero for a brief handoff after the last touch frame, so a fresh slow contact is not guaranteed to reset the speed immediately.

Without acceleration, each raw delta is simply multiplied by sensitivity and truncated to an integer delta.

```toml
[touchpad]
enabled = true
sensitivity = 1.0
acceleration = true
```

### `[stick_mouse]`

| Key | Default (both OS) | Units/effect |
|---|---|---|
| `enabled` | `true` | Left stick runs the precision cursor path; tray can toggle its activity. |
| `sensitivity` | `7.0` | Maximum nominal pixels per input frame at full deflection after the precision curve. Higher is faster. |
| `dead_zone` | `6` | Stick-axis units around center (0–255 reports, nominally centered at 128). Each axis with `abs(value-128) < 6` is zeroed. |

Outside the dead zone, normalized deflection \(a\) produces \(\operatorname{sign}(a)\,|a|^{1.7}\), multiplied by sensitivity. The exponent makes the middle of the range deliberately slow for precision, with faster motion near full deflection. Fractional pixels accumulate rather than disappearing.

```toml
[stick_mouse]
enabled = true
sensitivity = 5.0
dead_zone = 8
```

### `[scroll]`

| Key | Default (both OS) | Units/effect |
|---|---|---|
| `dead_zone` | `20` | Raw stick-axis units; an axis is ignored when `abs(value-128) < 20`. |
| `sensitivity` | `1.0` | Multiplier on wheel amount, with `2.0` roughly doubling it. Positive is conventional wheel up/right. |
| `horizontal` | `true` | Enables right-stick X-axis horizontal scrolling; `false` leaves only vertical scrolling. |

At a deflection exactly at the dead-zone edge, one scroll is emitted about every **170 ms**, approaching **200 ms** just inside the dead zone; at full deflection, about every **30 ms**. Vertical amount is based on inverted Y (push up = wheel up) multiplied by normalized deflection, sensitivity, and a standard wheel delta of 120. Sub-notch deltas can therefore scroll gently instead of immediately producing a full legacy detent.

```toml
[scroll]
dead_zone = 20
sensitivity = 1.4
horizontal = false
```

### `[gyro]`

Linux only: the Windows HID input path does not supply gyro updates to the mapper.

| Key | Default | Units/effect |
|---|---|---|
| `enabled` | `false` | Configures the gyro and exposes the tray **Gyro cursor** toggle. Motion inputs are opened only while configured and enabled. |
| `sensitivity` | `12.0` | Pixels per degree of rotation. Higher moves farther for the same turn. |
| `dead_zone` | `1.5` | Degrees/second; pitch and yaw below this magnitude do not generate motion. Lower is more responsive but allows more sensor drift. |
| `activate` | `""` | Empty means always active; otherwise hold one of the 21 control names, including `r2_full`. An unknown name warns and behaves as always active. |
| `invert_x` / `invert_y` | `false` / `false` | Reverse horizontal/yaw or vertical/pitch cursor direction. Default physical rightward yaw moves right. |

Movement integrates angular rate over elapsed time, not frame count, so total distance follows the angle turned. Axis fractional pixels accumulate. Releasing an activation button resets gyro integration and starts fresh on the next activation. The `roll` component is not used for cursor movement.

```toml
[gyro]
enabled = true
sensitivity = 14.0
dead_zone = 1.8
activate = "r2"
invert_x = false
invert_y = true
```

## Recipes

These fragments intentionally override only relevant fields. Copy one recipe's keys at a time; do not define the same table twice.

### tmux window navigation

Use detected prefix/keybindings when available, with the documented fallbacks otherwise.

```toml
[buttons]
l1 = "previous-window"
r1 = "next-window"
square = "new-window"
r2 = "kill-window"

[tmux]
auto_detect = true
prefix = "Ctrl+B"
```

### Hyprland workspace and window control

```toml
[buttons]
l1 = "workspace:prev:1-5"
r1 = "workspace:next:1-5"
square = "hypr:togglefloating"
r2 = "hypr:killactive"
options = "hypr:fullscreen 1"
```

### Type a slash command and submit it

```toml
[buttons]
triangle = "line:/status"
square = 'macro:"/model sonnet" +enter ~15 -enter'
share = "launcher:review"

[launchers.review]
text = "/review current changes"
enter = true
```

### Push-to-talk hold

Ctrl+Super remains down only while L2 remains down. Do not add `l2_long`; base holds reject long overrides.

```toml
[buttons]
l2 = "hold:ctrl+super"
```

### Copy on short press, cut on long press

```toml
long_press_ms = 450

[buttons]
cross = "ctrl+c"
cross_long = "ctrl+x"
```

### Drag with a held mouse button

Hold R2 and move via touchpad, left stick, or enabled gyro. Releasing R2 releases the virtual left mouse button.

```toml
[buttons]
r2 = "hold:mouse:left"
```

### A media-key profile

With `profiles = 2`, P2 receives these keys, P1 remains unchanged, and PS cycles between them. Missing fields in P2 still come from classic; assigning a group explicitly can make the profile easier to predict.

```toml
profiles = 2
profile_lightbar = [[255, 140, 0], [40, 130, 255]]

[buttons]
ps = "profile:next"

[profile_1]
ps = "profile:next"
cross = "playpause"
circle = "mediastop"
triangle = "medianext"
square = "mediaprev"
dpad_up = "repeat:volumeup"
dpad_down = "repeat:volumedown"
dpad_left = "browserback"
dpad_right = "browserforward"
share = "volumemute"
options = "profile:1"
```

### Launch an application

Use `exec:` with an argv form; no shell is needed.

```toml
[buttons]
options = "exec:kitty"
share = 'exec:firefox --new-window https://ds4cc.com/omegag/'
```

### A timed macro and leftover-key safety

The first mapping explicitly presses Ctrl, waits, presses K, and releases both. If you remove the two closing releases, the macro still releases any keys left down at its end, in reverse order.

```toml
[buttons]
options = "macro:+ctrl ~20 +k ~30 -k -ctrl"
square = 'macro:"build started" ~20 +enter ~15 -enter'
```

### A shifted symbol on a non-US layout

`&` parses as a shifted character. On Linux, the virtual keyboard resolves its actual active-layout key rather than assuming the physical US Shift+7 position. Using a character that only exists through dead-key composition requires the literal-text fallback rather than a bare key combo.

```toml
[buttons]
share = "&"
options = "ralt+q"
```

### Direct tmux commands without injecting a prefix

```toml
[buttons]
square = "tmux:new-window -c ~"
share = "tmux:split-window -h -c ~"
options = "tmux:resize-pane -Z"
```

### Per-profile colors and a profile-specific action

P1 and P2 have distinct lights. P2's Share mapping is profile-local; P1's mapping stays unchanged.

```toml
profiles = 2
profile_lightbar = [[200, 70, 10], [20, 120, 230]]

[buttons]
ps = "profile:next"

[profile_1]
ps = "profile:next"
share = "line:tmux-profile-action"
```

### Gyro aim while a trigger is held

Enable gyro cursor in the tray once, then R2 becomes its hold gate while keeping its normal mapped action. If that is undesirable, clear the ordinary R2 mapping as shown.

```toml
[buttons]
r2 = ""

[gyro]
enabled = true
sensitivity = 10.0
dead_zone = 1.5
activate = "r2"
invert_x = false
invert_y = false
```

## Troubleshooting

The literal messages below come from the program. `{...}` denotes data substituted by the logger, not output to type literally.

| Symptom | Relevant exact log/message | Cause | Fix |
|---|---|---|---|
| One button does nothing after reload | `unknown button mapping "..."` | Its entire value failed to resolve. | Check spelling, combo notation, grammar prefix, and whether detected action exists. |
| Macro button does nothing | `mapping "{...}" unmapped: invalid macro token "{...}"` | Bad step, unclosed quote, unsupported escape, non-single key, or wait over 5000 ms. | Correct the reported token (`+ctrl +a`, not `+ctrl+a`). |
| Launcher button does nothing | `launcher:{name} — no such non-empty action` | Missing launcher or empty text. | Add `[launchers.<name>]` with non-empty `text`; optionally `enter = true`. |
| Long press never occurs | `_long ignored for hold:/repeat: base mapping "..."` | Base hold/repeat rejects `_long`. | Make the base a fire-once action or remove `_long`. |
| Long press never occurs | `_long requires a fire-once or mouse mapping; ignored "..."` | Long action itself is hold, repeat, or profile. | Use a fire-once macro/combo/text action or a mouse click. |
| All custom edits disappear | `Failed to parse config file {path}: {error}. Using defaults.` | TOML syntax/type failure rejects the whole file. | Fix TOML quoting/table structure; reload again. |
| A configured PS/profile number does not switch | `ignoring unavailable profile:{N}` | Requested P is greater than enabled `profiles`, or zero. | Set 1–5 and enable enough profiles. `ignoring out-of-range profile {index}` is the direct-selection equivalent. |
| Gyro activation button is ignored | `unknown gyro activation button "..."` | Name is not one of the 21 controls. | Use e.g. `r2`, `r2_full`, or `l1`, with exact lowercase config key spelling. |
| Text is missing on Wayland | `launcher: could not run '{program}': {error} (is it installed and on PATH?)` | xkb/uinput could not type the whole string and helper execution failed. | Install `wtype` for Wayland or `xdotool` for X11 and ensure it is on the service's PATH. |
| Text helper started but output was not accepted | `launcher: '{program}' exited with {status} — text injection may have failed` | Helper exited unsuccessfully. | Test the backend's protocol in the same graphical session; confirm Wayland/X11 environment. |
| No literal text appears after fallback | `launcher: failed to inject text {text:?} through uinput/wtype/xdotool` | Both virtual-keyboard and fallback paths failed. | Check uinput, active layout, backend installation, and session. |
| One shifted character does not appear in a combo | `inject: no active-layout or US key for {key:?}; skipped` | That character has no direct active-layout or supported US key. | Use a direct active-layout character or `text:`/`line:` Unicode fallback. Dead/Compose chords are not synthesized by the key lookup. |
| Options/`exec:` app does not start | `could not spawn {program:?}: {error}` | Detached program could not be started. | Use a valid executable and correct argv; test the executable on the daemon's PATH. |
| `hypr:`/`tmux:`/`workspace:` does nothing on Windows | `hypr: is only supported on Linux; action ignored`, `tmux: commands are only supported on Linux; action ignored`, or `workspace: is only supported on Linux; action ignored` | Running a Linux-only command action on Windows. | Use combos, text, launchers, `exec:`, `sh:`, mouse, or profile actions instead. |
| Workspace switching fails | `could not run hyprctl activeworkspace: {error}` or `hyprctl activeworkspace exited with {status}` | Hyprland query failed. | Run in Hyprland with `hyprctl` available and working; correct the environment. |
| Workspace response is unexpected | `hyprctl activeworkspace returned no integer .id` | Query output did not contain a usable numeric `.id`. | Check the installed `hyprctl -j activeworkspace` JSON output/version. |
| Workspace target dispatch fails | `hyprctl dispatch workspace exited with {status}` or `could not run hyprctl dispatch workspace: {error}` | The workspace command could not be executed or was rejected. | Confirm `hyprctl dispatch workspace <n>` works in that session. |
| No LED, player indicator, or Linux mute mapping | `Cannot open {path} ({error}): lightbar, player LEDs and mute are unavailable. Install the ds4cc udev rule (uaccess on hidraw).` | Controller hidraw node cannot be opened. | Re-run the supplied installer/udev setup and reconnect appropriately. |
| Cursor moves twice on Linux | `Touchpad grab failed (pointer may move twice): {error}` | Kernel touchpad could not be exclusively grabbed. | Check evdev access/udev installation; resolve the error and reload. |
| Gyro cannot be enabled | `{hid_id}: no motion-sensor node; gyro unavailable` | No usable motion-sensor node was found. | Confirm DualSense motion-sensor evdev access and device support. |
| Rumble button/switch fails | `Rumble failed: {error}` | Gamepad lacks force feedback or effect upload/play failed. | Confirm the kernel force-feedback device and permissions; a device with no `FF_RUMBLE` cannot rumble. |
| No injected controller input at all | `open /dev/uinput failed: {error}. run: sudo modprobe uinput; install packaging/linux/70-ds4cc.rules (udev); add your user to the 'uinput' group; re-login` | uinput could not be opened/configured; injection is feature-degraded. | Install the supplied udev rule/permissions. The packaged installer normally configures uaccess without an added group. |
| `--dry-run` does not type anything | `--dry-run: input is decoded and logged; nothing is injected or grabbed` and `Action (dry-run, not executed): {action:?}` | This is the intentional safety behavior. | Inspect decoded input/resolved actions, then test normally in a harmless destination. |

## Windows vs Linux

| Behavior | Windows | Linux |
|---|---|---|
| P1 built-in map | Classic | omp |
| Other profile defaults | Classic, `profiles = 4` | Classic P2, `profiles = 2` |
| Per-profile fallback | Classic | Classic; never omp for `[profile_N]` |
| Profile LEDs / direct profile action | Yes | Yes, plus tray profile selection |
| `profile_lightbar` switch colors | Not used by Windows output loop | Yes; fallback `[lightbar]` |
| Rumble (`rumble:`, switch feedback) | No played feedback from generic executor | Kernel force feedback; profile pulse 0/96/60 |
| Physical DualSense mute | Always fixed system-mic toggle, regardless of mapping | Mapping required to read hidraw button; `mic:toggle` uses `pactl`/`wpctl` |
| Tmux action-name detection | WSL probe of tmux and config | Native tmux/config probe |
| Claude Code binding detection | Via WSL | Native `~/.claude/keybindings.json` read |
| Direct `tmux:` command | Parses but logs unsupported at execution | Executes directly |
| `workspace:` / `hypr:` | Parses but execution logs unsupported | Hyprland only |
| Cursor from left stick and right-stick scroll | Yes | Yes |
| Touchpad acceleration default | Off; sensitivity 10 | On; sensitivity 1 |
| Gyro cursor | Not supplied by Windows input path | Configurable with tray toggle/hold gate |
| Character injection | US VK lowering; Unicode for literal text | Active xkb layout with US fallback; Unicode helper fallback for text |
| `exec:` / `sh:` | Detached Windows process / `cmd /C` | Detached Linux process / `sh -c` |
| Config application | Restart daemon | **Reload config** or restart |
| `--dry-run` | Not provided | Provided; logs without injection/grab/controller writes |
| Optional Codex semantic controller runtime | Available under `[codex_micro]` | Parsed but not run; warning if enabled |
