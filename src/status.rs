//! Daemon ↔ tray contract (Linux).
//!
//! The daemon publishes [`Status`] on a `tokio::sync::watch` channel and the
//! tray sends [`ControlCmd`] back on a `tokio::sync::mpsc::UnboundedSender`.
//! Neither side polls: the tray wakes on `watch` changes, the daemon on
//! commands. See `docs/recon/IMPLEMENTATION-PLAN.md` §Contracts.

/// Physical link of the connected controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    Usb,
    Bluetooth,
}

impl std::fmt::Display for Transport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Transport::Usb => "USB",
            Transport::Bluetooth => "Bluetooth",
        })
    }
}

/// The controller currently driving the mapper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControllerStatus {
    /// Human name, e.g. "DualSense".
    pub name: String,
    pub transport: Transport,
    /// Battery percentage when the kernel exposes it.
    pub battery: Option<u8>,
}

/// Everything the tray shows. Published whole on every change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub controller: Option<ControllerStatus>,
    /// Active profile, 0-based.
    pub profile: u8,
    /// Number of configured profiles (1..=5).
    pub profile_count: u8,
    pub stick_mouse: bool,
    pub touchpad_mouse: bool,
    /// `None` when gyro is not configured; `Some(enabled)` otherwise.
    pub gyro_mouse: Option<bool>,
    /// False when the virtual input device could not be created.
    pub injector_ok: bool,
}

impl Default for Status {
    fn default() -> Self {
        Self {
            controller: None,
            profile: 0,
            profile_count: 4,
            stick_mouse: true,
            touchpad_mouse: true,
            gyro_mouse: None,
            injector_ok: true,
        }
    }
}

/// Commands from the tray to the daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlCmd {
    /// Switch to profile index (0-based); out-of-range is ignored.
    SelectProfile(u8),
    SetStickMouse(bool),
    SetTouchpadMouse(bool),
    SetGyroMouse(bool),
    /// Re-read config.toml and re-run keybind detection.
    ReloadConfig,
    /// Release every held key, then exit cleanly.
    Quit,
}
