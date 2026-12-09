//! Linux platform implementations: evdev device session, uinput injection,
//! xkb-aware key lowering, pactl/wpctl mic, systemd-user/XDG autostart,
//! single-instance lock, XDG paths.

pub mod autostart;
pub mod device;
pub mod inject;
pub mod instance;
pub mod keymap;
pub mod mic;
pub mod paths;

pub use autostart::*;
pub use inject::*;
pub use mic::*;
pub use paths::*;
