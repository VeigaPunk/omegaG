#!/bin/sh
# omegaG (ds4cc) Linux uninstaller — reverses install.sh. Idempotent.
#
# Keeps your config (~/.config/ds4cc) unless DS4CC_PURGE=1.
set -eu

BIN="$HOME/.local/bin/ds4cc"
UNIT_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
AUTOSTART="${XDG_CONFIG_HOME:-$HOME/.config}/autostart/ds4cc.desktop"
CONFIG_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/ds4cc"
RULES=/etc/udev/rules.d/70-ds4cc.rules
RULES_OLD=/etc/udev/rules.d/99-ds4cc.rules

SUDO=""
if [ "$(id -u)" -ne 0 ]; then
    if ! command -v sudo >/dev/null 2>&1; then
        echo "error: need root or sudo to remove the udev rule" >&2
        exit 1
    fi
    SUDO="sudo"
fi

# ── 1. Service / autostart ──────────────────────────────────────────────

if command -v systemctl >/dev/null 2>&1 && systemctl --user show-environment >/dev/null 2>&1; then
    echo "==> Stopping and disabling ds4cc.service"
    systemctl --user disable --now ds4cc.service 2>/dev/null || true
    rm -f "$UNIT_DIR/ds4cc.service"
    systemctl --user daemon-reload
    systemctl --user reset-failed ds4cc.service 2>/dev/null || true
else
    rm -f "$UNIT_DIR/ds4cc.service"
fi
rm -f "$AUTOSTART"

# ── 2. Binary ───────────────────────────────────────────────────────────

echo "==> Removing $BIN"
rm -f "$BIN"

# ── 3. udev rule ────────────────────────────────────────────────────────

if [ -e "$RULES" ] || [ -e "$RULES_OLD" ]; then
    echo "==> Removing $RULES"
    $SUDO rm -f "$RULES" "$RULES_OLD"
    $SUDO udevadm control --reload
    $SUDO udevadm trigger --subsystem-match=hidraw --subsystem-match=input --subsystem-match=misc
fi

# ── 4. Config (opt-in) ──────────────────────────────────────────────────

if [ "${DS4CC_PURGE:-0}" = 1 ]; then
    echo "==> Removing $CONFIG_DIR"
    rm -rf "$CONFIG_DIR"
else
    echo "==> Kept $CONFIG_DIR (DS4CC_PURGE=1 removes it)"
fi

echo "==> omegaG (ds4cc) uninstalled."
