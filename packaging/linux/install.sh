#!/bin/sh
# omegaG (ds4cc) Linux installer — Arch/Omarchy first, Debian/Ubuntu kept.
# Idempotent: safe to re-run (upgrade = re-run with a new binary).
#
#   1. Runtime dependencies (pacman --needed / apt)
#   2. udev rule: seat-user ACLs (uaccess) for the controller and /dev/uinput
#   3. Binary → ~/.local/bin/ds4cc (atomic replace)
#   4. systemd --user unit bound to graphical-session.target, enabled;
#      restarted only if it was already running (XDG autostart fallback)
#
# No groups are created and no user is added to any group.
#
# Usage:
#   ./install.sh                     # finds target/release/ds4cc or ./ds4cc
#   DS4CC_BIN=/path/to/ds4cc ./install.sh
set -eu

SCRIPT_DIR=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
BIN_DIR="$HOME/.local/bin"
UNIT_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
AUTOSTART_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/autostart"
# Must sort before systemd's 73-seat-late.rules, which turns the uaccess tag
# into ACLs; a later file tags too late and no ACL is ever applied.
RULES_DST=/etc/udev/rules.d/70-ds4cc.rules
# Name used by earlier releases (applied no ACLs: sorted after 73-seat-late).
RULES_OLD=/etc/udev/rules.d/99-ds4cc.rules

SUDO=""
if [ "$(id -u)" -ne 0 ]; then
    if ! command -v sudo >/dev/null 2>&1; then
        echo "error: need root or sudo to install the udev rule" >&2
        exit 1
    fi
    SUDO="sudo"
fi

# ── 0. Locate the binary first (fail before touching the system) ────────

if [ -n "${DS4CC_BIN:-}" ]; then
    BIN="$DS4CC_BIN"
elif [ -f "$SCRIPT_DIR/../../target/release/ds4cc" ]; then
    BIN="$SCRIPT_DIR/../../target/release/ds4cc"
elif [ -f "$SCRIPT_DIR/ds4cc" ]; then
    BIN="$SCRIPT_DIR/ds4cc"
else
    echo "error: ds4cc binary not found." >&2
    echo "       Build it with 'cargo build --release' or set DS4CC_BIN=/path/to/ds4cc" >&2
    exit 1
fi

# ── 1. Runtime dependencies ─────────────────────────────────────────────

if command -v pacman >/dev/null 2>&1; then
    echo "==> Runtime dependencies (pacman)"
    # libxkbcommon: layout-aware key lowering; wtype: Wayland text fallback.
    if pacman -Q libxkbcommon wtype >/dev/null 2>&1; then
        echo "    already installed"
    else
        $SUDO pacman -S --needed --noconfirm libxkbcommon wtype
    fi
elif command -v apt-get >/dev/null 2>&1; then
    echo "==> Runtime dependencies (apt)"
    # libxkbcommon0: layout-aware key lowering; wtype/xdotool: text fallback.
    if dpkg -s libxkbcommon0 libudev1 wtype xdotool >/dev/null 2>&1; then
        echo "    already installed"
    else
        $SUDO apt-get install -y libxkbcommon0 libudev1 wtype xdotool
    fi
else
    echo "warning: unknown package manager; install libxkbcommon and wtype yourself" >&2
fi

# ── 2. udev rule + uinput module ────────────────────────────────────────
# Root is only needed when something actually changes, so a re-run on an
# up-to-date system touches nothing and asks for no password.

echo "==> udev rule $RULES_DST"
RULES_CHANGED=0
if ! cmp -s "$SCRIPT_DIR/70-ds4cc.rules" "$RULES_DST" 2>/dev/null; then
    $SUDO install -m 0644 "$SCRIPT_DIR/70-ds4cc.rules" "$RULES_DST"
    RULES_CHANGED=1
fi
if [ -e "$RULES_OLD" ]; then
    $SUDO rm -f "$RULES_OLD"
    RULES_CHANGED=1
fi
if [ ! -c /dev/uinput ]; then
    $SUDO modprobe uinput
    RULES_CHANGED=1
fi
if [ "$RULES_CHANGED" = 1 ]; then
    $SUDO udevadm control --reload
    $SUDO udevadm trigger --subsystem-match=hidraw --subsystem-match=input --subsystem-match=misc
else
    echo "    unchanged"
fi

# ── 3. Binary → ~/.local/bin (atomic: temp file in the same dir + mv) ──

echo "==> $BIN → $BIN_DIR/ds4cc"
mkdir -p "$BIN_DIR"
TMP_BIN="$BIN_DIR/.ds4cc.install.$$"
trap 'rm -f "$TMP_BIN"' EXIT
install -m 0755 "$BIN" "$TMP_BIN"
mv -f "$TMP_BIN" "$BIN_DIR/ds4cc"
trap - EXIT

# ── 4. Autostart: systemd --user unit (XDG autostart fallback) ──────────

if command -v systemctl >/dev/null 2>&1 && systemctl --user show-environment >/dev/null 2>&1; then
    echo "==> systemd user unit $UNIT_DIR/ds4cc.service"
    mkdir -p "$UNIT_DIR"
    install -m 0644 "$SCRIPT_DIR/ds4cc.service" "$UNIT_DIR/ds4cc.service"
    systemctl --user daemon-reload
    systemctl --user enable ds4cc.service
    if systemctl --user is-active --quiet ds4cc.service; then
        echo "==> Restarting the running ds4cc on the new binary"
        systemctl --user restart ds4cc.service
    else
        echo "    (not running; it starts with your next login, or now: systemctl --user start ds4cc)"
    fi
    # A stale XDG entry would start a second copy alongside the unit.
    rm -f "$AUTOSTART_DIR/ds4cc.desktop"
else
    echo "==> systemctl --user unavailable — using XDG autostart"
    mkdir -p "$AUTOSTART_DIR"
    install -m 0644 "$SCRIPT_DIR/ds4cc.desktop" "$AUTOSTART_DIR/ds4cc.desktop"
fi

cat <<'EOF'

==> omegaG (ds4cc) installed.

  * Plug in the DualSense (USB) or pair it over Bluetooth
    (hold PS + Create until the light bar flashes, then pair
    "DualSense Wireless Controller").
  * The tray icon appears in waybar's tray; on Omarchy it may sit in the
    tray drawer (hover the expand arrow).
  * Config: ~/.config/ds4cc/config.toml — tray menu → "Open config".
  * Logs:   journalctl --user -u ds4cc -f
  * Remove: packaging/linux/uninstall.sh
EOF
