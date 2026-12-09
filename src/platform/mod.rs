//! Platform abstraction layer.
//!
//! Linux implements uinput/evdev injection, pactl/wpctl mic, systemd user +
//! XDG autostart, and XDG paths; Windows has no platform adapter surface.
//! Unicode text goes through [`Injector::type_text`] first on Linux, with the
//! mapper's platform text path as fallback.

use crate::keys::Key;
#[cfg(any(target_os = "linux", test))]
use std::fmt;

#[cfg(windows)]
mod win_impl;
#[cfg(windows)]
pub use win_impl::*;

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;

/// Synthetic input device (keyboard + mouse) used by the mapper to emit
/// resolved shortcut actions.
/// Key combos are executed as staged presses/releases by the mapper.
/// `key_down`/`key_up` hold keys without auto-release (d-pad hold-repeat).
/// `wheel(vertical, horizontal)` takes wheel-delta units (positive = up/right),
/// the same convention the mapper uses for Windows SendInput.
pub trait Injector: Send {
    /// Re-read the active keyboard layout (Linux: rebuild the xkb char map).
    /// Platforms without layout caching need not do anything.
    #[cfg(any(target_os = "linux", test))]
    fn reload_layout(&mut self) {}
    /// Hold a key down (no auto-release).
    fn key_down(&mut self, k: Key);
    /// Release a held key.
    fn key_up(&mut self, k: Key);
    /// Relative mouse movement in pixels.
    fn mouse_rel(&mut self, dx: i32, dy: i32);
    /// Scroll, in Windows wheel-delta units (120 = one notch;
    /// positive = up/right).
    fn wheel(&mut self, vertical: i32, horizontal: i32);
    /// Left mouse button press + release.
    fn click(&mut self);
    /// Press (`pressed = true`) or release one mouse button. Default: no-op,
    /// so platforms without a backend degrade instead of failing to build.
    fn mouse_button(&mut self, _button: MouseButton, _pressed: bool) {}
    /// Type literal text. Returns `true` only when every character was
    /// emitted; `false` (default) tells the caller to use its fallback path.
    /// Windows never calls it: SendInput KEYEVENTF_UNICODE types any text.
    #[cfg(any(target_os = "linux", test))]
    fn type_text(&mut self, _text: &str) -> bool {
        false
    }
}

/// Mouse buttons addressable from mappings (`mouse:left`, `hold:mouse:right`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}
#[cfg(any(target_os = "linux", test))]
/// Failure to create an [`Injector`]. Recoverable: the daemon keeps running
/// with injection disabled (feature-degraded, not fatal).
#[derive(Debug)]
pub enum InjectError {
    UinputUnavailable(String),
}

#[cfg(any(target_os = "linux", test))]
impl fmt::Display for InjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InjectError::UinputUnavailable(msg) => write!(f, "uinput unavailable: {msg}"),
        }
    }
}

#[cfg(any(target_os = "linux", test))]
impl std::error::Error for InjectError {}
