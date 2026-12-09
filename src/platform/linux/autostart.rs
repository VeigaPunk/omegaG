//! Linux "start on login": systemd user unit (preferred) with an XDG
//! autostart `.desktop` fallback for sessions without a user manager.
//!
//! - Unit: `~/.config/systemd/user/ds4cc.service`, the exact bytes of
//!   `packaging/linux/ds4cc.service` (shared with `install.sh`), with
//!   `ExecStart` pointed at the running executable when it is not the
//!   installed `~/.local/bin/ds4cc`. Bound to `graphical-session.target`,
//!   so it starts with the compositor's environment and stops on logout.
//! - Toggle: `systemctl --user enable|disable` **without** `--now`. The only
//!   caller is the tray inside the running daemon: `--now` would start a
//!   second instance (enable) or kill this one (disable).
//! - No reachable `systemctl --user`: `~/.config/autostart/ds4cc.desktop`.
//! - `autostart_is_enabled()`: unit enabled OR desktop file present.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::platform::linux::paths::config_dir;

const UNIT_NAME: &str = "ds4cc.service";
const DESKTOP_NAME: &str = "ds4cc.desktop";

/// The unit shipped in `packaging/linux/` (installed verbatim by install.sh).
const UNIT_TEMPLATE: &str = include_str!("../../../packaging/linux/ds4cc.service");
/// `ExecStart` line of [`UNIT_TEMPLATE`], replaced for non-standard installs.
const EXEC_START_DEFAULT: &str = "ExecStart=%h/.local/bin/ds4cc";

pub fn autostart_is_enabled() -> bool {
    systemd_unit_enabled() || desktop_file_path().is_some_and(|p| p.exists())
}

pub fn autostart_set(enabled: bool) -> Result<(), String> {
    if systemctl_user_available() {
        set_systemd(enabled)
    } else {
        set_xdg(enabled)
    }
}

// ── systemd user unit ────────────────────────────────────────────────

/// `$XDG_CONFIG_HOME` (the parent of `config_dir()`).
fn xdg_config_home() -> Option<PathBuf> {
    config_dir().parent().map(Path::to_path_buf)
}

fn unit_path() -> Option<PathBuf> {
    xdg_config_home().map(|d| d.join("systemd").join("user").join(UNIT_NAME))
}

/// `systemctl --user <args>`, output discarded (only the status matters).
fn systemctl(args: &[&str]) -> Result<std::process::ExitStatus, String> {
    Command::new("systemctl")
        .arg("--user")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("systemctl failed to start: {e}"))
}

/// True when a systemd user manager is reachable.
fn systemctl_user_available() -> bool {
    systemctl(&["show", "--property=Version", "--value"]).is_ok_and(|s| s.success())
}

fn systemd_unit_enabled() -> bool {
    systemctl_user_available() && systemctl(&["is-enabled", UNIT_NAME]).is_ok_and(|s| s.success())
}

/// The shipped unit, with `ExecStart` set to `exe` unless `exe` is the
/// standard install location `$HOME/.local/bin/ds4cc` (kept as `%h/…`).
fn unit_contents(exe: &Path, home: Option<&Path>) -> String {
    let standard = home.is_some_and(|h| exe == h.join(".local").join("bin").join("ds4cc"));
    if standard {
        return UNIT_TEMPLATE.to_string();
    }
    let exec_start = format!("ExecStart={}", systemd_quote(&exe.to_string_lossy()));
    UNIT_TEMPLATE.replacen(EXEC_START_DEFAULT, &exec_start, 1)
}

/// Quote a path for a systemd `ExecStart=` command line: `%` specifiers and
/// `$` expansion are escaped; paths with whitespace, quotes or backslashes
/// are double-quoted with C-style escapes.
fn systemd_quote(path: &str) -> String {
    let escaped = path.replace('%', "%%").replace('$', "$$");
    if escaped
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '\\'))
    {
        format!("\"{}\"", escaped.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        escaped
    }
}

fn set_systemd(enabled: bool) -> Result<(), String> {
    if enabled {
        let exe = std::env::current_exe()
            .map_err(|e| format!("cannot determine exe path for start on login: {e}"))?;
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let unit_path = unit_path().ok_or("cannot resolve systemd user unit dir")?;
        let contents = unit_contents(&exe, home.as_deref());
        if std::fs::read_to_string(&unit_path).ok().as_deref() != Some(contents.as_str()) {
            if let Some(parent) = unit_path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("create {}: {e}", parent.display()))?;
            }
            std::fs::write(&unit_path, contents)
                .map_err(|e| format!("write {}: {e}", unit_path.display()))?;
            systemctl_ok(&["daemon-reload"])?;
        }
        systemctl_ok(&["enable", UNIT_NAME])?;
        log::info!("Start on login enabled (systemd user unit)");
    } else {
        // A missing unit is not an error: the goal state is "not enabled".
        match systemctl(&["disable", UNIT_NAME])? {
            s if s.success() => log::info!("Start on login disabled (systemd user unit)"),
            s => log::debug!("systemctl disable exited with {s} (unit may not exist)"),
        }
    }
    Ok(())
}

fn systemctl_ok(args: &[&str]) -> Result<(), String> {
    match systemctl(args)? {
        s if s.success() => Ok(()),
        s => Err(format!("systemctl --user {} failed ({s})", args.join(" "))),
    }
}

// ── XDG autostart fallback ───────────────────────────────────────────

fn desktop_file_path() -> Option<PathBuf> {
    xdg_config_home().map(|d| d.join("autostart").join(DESKTOP_NAME))
}

fn desktop_contents(exe: &Path) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=ds4cc\n\
         Comment=DualSense/DS4 controller shortcut daemon\n\
         Exec={}\n\
         Terminal=false\n\
         X-GNOME-Autostart-enabled=true\n",
        exe.display()
    )
}

fn set_xdg(enabled: bool) -> Result<(), String> {
    let path = desktop_file_path().ok_or("cannot resolve XDG autostart dir")?;
    if enabled {
        let exe = std::env::current_exe()
            .map_err(|e| format!("cannot determine exe path for auto-start: {e}"))?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
        std::fs::write(&path, desktop_contents(&exe))
            .map_err(|e| format!("write {}: {e}", path.display()))?;
        log::info!("Auto-start enabled (XDG autostart)");
        Ok(())
    } else {
        match std::fs::remove_file(&path) {
            Ok(()) => {
                log::info!("Auto-start disabled (XDG autostart)");
                Ok(())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("remove {}: {e}", path.display())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_unit_binds_to_graphical_session() {
        let lines: Vec<&str> = UNIT_TEMPLATE.lines().collect();
        for want in [
            "PartOf=graphical-session.target",
            "After=graphical-session.target",
            "WantedBy=graphical-session.target",
            "Restart=on-failure",
            EXEC_START_DEFAULT,
        ] {
            assert!(lines.contains(&want), "unit lacks {want}");
        }
        assert!(!UNIT_TEMPLATE.contains("default.target"));
    }

    #[test]
    fn standard_install_writes_shipped_unit_verbatim() {
        let unit = unit_contents(
            Path::new("/home/u/.local/bin/ds4cc"),
            Some(Path::new("/home/u")),
        );
        assert_eq!(unit, UNIT_TEMPLATE);
    }

    #[test]
    fn other_exe_only_changes_exec_start() {
        let unit = unit_contents(
            Path::new("/opt/omega g/ds4cc%1"),
            Some(Path::new("/home/u")),
        );
        assert_eq!(
            unit,
            UNIT_TEMPLATE.replace(EXEC_START_DEFAULT, "ExecStart=\"/opt/omega g/ds4cc%%1\"")
        );
        let plain = unit_contents(Path::new("/usr/bin/ds4cc"), None);
        assert!(plain.lines().any(|l| l == "ExecStart=/usr/bin/ds4cc"));
    }

    #[test]
    fn desktop_file_has_required_keys() {
        let desktop = desktop_contents(Path::new("/usr/bin/ds4cc"));
        assert!(desktop.contains("[Desktop Entry]"));
        assert!(desktop.contains("Type=Application"));
        assert!(desktop.contains("Exec=/usr/bin/ds4cc"));
        assert!(desktop.contains("Terminal=false"));
    }
}
