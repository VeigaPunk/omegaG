/// Shortcut **mapper**: [`UnifiedInput`] → [`Action`] (then OS inject).
///
/// **Does not** open HID, validate BT CRC, or know USB vs Bluetooth. That
/// lives in `crate::state` + `crate::input` + `crate::hid`. The only contract
/// from the controller is [`crate::input::UnifiedInput`].
///
/// ## Profiles
/// One to five slots (default four). P1 = `[buttons]`; `[profile_1]`–`[profile_4]`
/// configure P2–P5. Combos retain the legacy staged timing.
use crate::config::{ButtonsConfig, LauncherAction, TmuxConfig};
use crate::detect::Detected;
use crate::input::{DPad, UnifiedInput};
use crate::keys::Key;
use crate::platform::{Injector, MouseButton};
use std::collections::HashMap;
use std::sync::{
    Arc, LazyLock, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Instant;

/// Maximum number of configurable input profiles.
pub const PROFILE_COUNT: usize = 5;

/// omegaG's profile indicator masks, indexed P1–P5.
///
/// Deliberately not Sony's console player-number table: P3/P4/P5 are
/// `0x1B` (outer four), `0x1F` (all five) and `0x15` (`x-x-x`).
pub const PROFILE_PLAYER_LEDS: [u8; PROFILE_COUNT] = [0x04, 0x0A, 0x1B, 0x1F, 0x15];

/// Active zero-based profile (displayed as P1–P5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Profile(pub u8);

impl Profile {
    pub const P1: Self = Self(0);
    pub fn index(self) -> usize {
        self.0 as usize % PROFILE_COUNT
    }
}

impl std::fmt::Display for Profile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "P{}", self.index() + 1)
    }
}

/// Milliseconds to wait after the full launcher text has been injected, before
/// pressing Return. Direct clone of claude-launcher's two-phase submit: the text
/// is delivered as one instantaneous batch (zero per-character delay), then—after
/// this guard—Return fires, so the focused app never sees the text and Enter
/// racing. Shared verbatim by the Windows `SendInput` and Linux `wtype`/`xdotool`
/// paths so submit timing is identical on every platform.
pub const ENTER_DELAY_MS: u64 = 16;

/// After all keys in a multi-key combo are down, hold before releasing.
/// Example for Triangle → `ctrl+n`:
/// `Ctrl↓` + `n↓` → 19 ms → `Ctrl↑` + `n↑`.
pub const COMBO_HOLD_MS: u64 = 19;

/// Gap between releasing modifiers and releasing the main key when a combo
/// uses staggered release (e.g. Options `ctrl+\`: mods up, wait, main up).
/// Enter after launcher text also reuses this (10 ms).
pub const COMBO_MAIN_RELEASE_GAP_MS: u64 = 10;

#[cfg(windows)]
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE,
    MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN,
    MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
    MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput, VK_SHIFT,
};

/// An action produced by the mapper or executed by the device layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    KeyCombo(Vec<Key>),
    KeyDown(Vec<Key>),
    KeyUp(Vec<Key>),
    KeySequence(Vec<Vec<Key>>),
    Scroll { horizontal: i32, vertical: i32 },
    MouseMove { dx: i32, dy: i32 },
    MouseClick,
    MouseButton { button: MouseButton, pressed: bool },
    LauncherText { text: String, enter: bool },
    Rumble { left: u8, right: u8, ms: u32 },
    Exec(Vec<String>),
    Shell(String),
    Hypr(Vec<String>),
    Tmux(Vec<String>),
    Mic,
}

impl Action {
    /// Releases must never compete with droppable motion/repeat traffic.
    pub fn is_safety_release(&self) -> bool {
        matches!(
            self,
            Self::KeyUp(_) | Self::MouseButton { pressed: false, .. }
        )
    }

    /// Coalesce adjacent motion/scroll without delaying button key events.
    pub fn try_merge(&mut self, next: &Action) -> bool {
        match (self, next) {
            (Self::MouseMove { dx, dy }, Self::MouseMove { dx: nx, dy: ny }) => {
                *dx = dx.saturating_add(*nx);
                *dy = dy.saturating_add(*ny);
                true
            }
            (
                Self::Scroll {
                    horizontal,
                    vertical,
                },
                Self::Scroll {
                    horizontal: nh,
                    vertical: nv,
                },
            ) => {
                *horizontal = horizontal.saturating_add(*nh);
                *vertical = vertical.saturating_add(*nv);
                true
            }
            _ => false,
        }
    }
}

/// Key repeat timing.
const REPEAT_DELAY_MS: u64 = 300; // hold before repeating
const REPEAT_RATE_MS: u64 = 100; // interval between repeats

/// Scroll timing.
const SCROLL_MIN_INTERVAL_MS: u64 = 30; // fastest scroll at full deflection
const SCROLL_MAX_INTERVAL_MS: u64 = 200; // slowest scroll near dead zone edge
const WHEEL_DELTA: i32 = 120; // Windows standard per notch

/// Per-button repeat tracking with two-frame confirmation.
/// First frame of a new press is "pending" — only fires if still held next frame.
/// Filters single-frame hat switch glitches (~8ms latency, unnoticeable).
#[derive(Clone, Default)]
struct RepeatTimer {
    pending_since: Option<Instant>,
    pressed_at: Option<Instant>,
    last_fired: Option<Instant>,
}

impl RepeatTimer {
    fn on_press(&mut self, now: Instant) {
        self.pending_since = Some(now);
    }

    fn on_hold(&mut self, now: Instant) -> bool {
        if let Some(pending) = self.pending_since.take() {
            self.pressed_at = Some(pending);
            self.last_fired = Some(now);
            return true;
        }
        let pressed_at = match self.pressed_at {
            Some(t) => t,
            None => return false,
        };
        let held_ms = now.duration_since(pressed_at).as_millis() as u64;
        if held_ms < REPEAT_DELAY_MS {
            return false;
        }
        let last = self.last_fired.unwrap_or(pressed_at);
        if now.duration_since(last).as_millis() as u64 >= REPEAT_RATE_MS {
            self.last_fired = Some(now);
            return true;
        }
        false
    }

    fn on_release(&mut self) {
        self.pressed_at = None;
        self.pending_since = None;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Control {
    L1,
    R1,
    L2,
    R2,
    Square,
    Share,
    Options,
    Cross,
    Circle,
    Triangle,
    L3,
    R3,
    Ps,
    Touchpad,
    Mute,
    L2Full,
    R2Full,
    DpadUp,
    DpadDown,
    DpadLeft,
    DpadRight,
}

impl Control {
    const ALL: [Self; 21] = [
        Self::L1,
        Self::R1,
        Self::L2,
        Self::R2,
        Self::Square,
        Self::Share,
        Self::Options,
        Self::Cross,
        Self::Circle,
        Self::Triangle,
        Self::L3,
        Self::R3,
        Self::Ps,
        Self::Touchpad,
        Self::Mute,
        Self::L2Full,
        Self::R2Full,
        Self::DpadUp,
        Self::DpadDown,
        Self::DpadLeft,
        Self::DpadRight,
    ];

    fn index(self) -> usize {
        self as usize
    }

    fn down(self, input: &UnifiedInput) -> bool {
        use DPad::*;
        match self {
            Self::L1 => input.buttons.l1,
            Self::R1 => input.buttons.r1,
            Self::L2 => input.buttons.l2,
            Self::R2 => input.buttons.r2,
            Self::Square => input.buttons.square,
            Self::Share => input.buttons.share,
            Self::Options => input.buttons.options,
            Self::Cross => input.buttons.cross,
            Self::Circle => input.buttons.circle,
            Self::Triangle => input.buttons.triangle,
            Self::L3 => input.buttons.l3,
            Self::R3 => input.buttons.r3,
            Self::Ps => input.buttons.ps,
            Self::Touchpad => input.buttons.touchpad,
            Self::Mute => input.buttons.mute,
            Self::L2Full => input.l2_analog >= 250,
            Self::R2Full => input.r2_analog >= 250,
            Self::DpadUp => matches!(input.buttons.dpad, Up | UpLeft | UpRight),
            Self::DpadDown => matches!(input.buttons.dpad, Down | DownLeft | DownRight),
            Self::DpadLeft => matches!(input.buttons.dpad, Left | UpLeft | DownLeft),
            Self::DpadRight => matches!(input.buttons.dpad, Right | UpRight | DownRight),
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        Some(match name.to_ascii_lowercase().as_str() {
            "l1" => Self::L1,
            "r1" => Self::R1,
            "l2" => Self::L2,
            "r2" => Self::R2,
            "square" => Self::Square,
            "share" => Self::Share,
            "options" => Self::Options,
            "cross" => Self::Cross,
            "circle" => Self::Circle,
            "triangle" => Self::Triangle,
            "l3" => Self::L3,
            "r3" => Self::R3,
            "ps" => Self::Ps,
            "touchpad" => Self::Touchpad,
            "mute" => Self::Mute,
            "l2_full" => Self::L2Full,
            "r2_full" => Self::R2Full,
            "dpad_up" => Self::DpadUp,
            "dpad_down" => Self::DpadDown,
            "dpad_left" => Self::DpadLeft,
            "dpad_right" => Self::DpadRight,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy)]
enum ProfileChange {
    Next,
    Previous,
    Select(u8),
}

#[derive(Clone)]
enum Hold {
    Keys(Vec<Key>),
    Mouse(MouseButton),
}

#[derive(Clone)]
enum ResolvedAction {
    Fire(Action),
    Click(MouseButton),
    Hold(Hold),
    Repeat(Vec<Key>),
    Profile(ProfileChange),
}

/// Resolved configurable mappings (computed once at startup).
#[derive(Clone)]
struct ButtonMap {
    actions: Vec<Option<ResolvedAction>>,
}

/// Well-known tmux action → default key mapping (tmux defaults).
/// Used as fallback when auto-detection is unavailable.
fn default_key_for_action(action: &str) -> Option<Vec<Key>> {
    let key = match action {
        "previous-window" => Key::Char('p'),
        "next-window" => Key::Char('n'),
        // `new-window -c ~` variants share the default `c` bind; a detected
        // bind still wins and may carry the requested working directory.
        "new-window"
        | "new-window -c ~"
        | "new-window -c ~/"
        | "new-window -c $HOME"
        | "new-window -c \"$HOME\"" => Key::Char('c'),
        "kill-window" => return Some(vec![Key::Shift, Key::Char('7')]),
        "copy-mode" => Key::Char('['),
        "resize-pane -Z" => Key::Char('z'),
        "last-pane" => Key::Char(';'),
        "select-pane" => Key::Char('o'),
        "last-window" => Key::Char('l'),
        "detach-client" => Key::Char('d'),
        "split-window -h" | "split-window -h -c" => {
            return Some(vec![Key::Shift, Key::Char('5')]);
        }
        "split-window -v" | "split-window -v -c" => {
            return Some(vec![Key::Shift, Key::Char('\'')]);
        }
        _ => return None,
    };
    Some(vec![key])
}

fn parse_mouse_button(value: &str) -> Option<MouseButton> {
    match value {
        "left" => Some(MouseButton::Left),
        "right" => Some(MouseButton::Right),
        "middle" => Some(MouseButton::Middle),
        _ => None,
    }
}

fn resolve_grammar(value: &str) -> Option<ResolvedAction> {
    if let Some(text) = value.strip_prefix("text:") {
        return (!text.is_empty()).then(|| {
            ResolvedAction::Fire(Action::LauncherText {
                text: text.into(),
                enter: false,
            })
        });
    }
    if let Some(text) = value.strip_prefix("line:") {
        return (!text.is_empty()).then(|| {
            ResolvedAction::Fire(Action::LauncherText {
                text: text.into(),
                enter: true,
            })
        });
    }
    if let Some(value) = value.strip_prefix("hold:") {
        if let Some(button) = value.strip_prefix("mouse:").and_then(parse_mouse_button) {
            return Some(ResolvedAction::Hold(Hold::Mouse(button)));
        }
        return crate::keys::parse_combo(value).map(|keys| ResolvedAction::Hold(Hold::Keys(keys)));
    }
    if let Some(value) = value.strip_prefix("repeat:") {
        return crate::keys::parse_combo(value).map(ResolvedAction::Repeat);
    }
    if let Some(value) = value.strip_prefix("seq:") {
        let sequence = crate::keys::parse_sequence(value)?;
        return (sequence.len() > 1).then(|| ResolvedAction::Fire(Action::KeySequence(sequence)));
    }
    if let Some(value) = value.strip_prefix("exec:") {
        let argv = crate::commands::parse_argv(value)?;
        return (!argv.is_empty()).then(|| ResolvedAction::Fire(Action::Exec(argv)));
    }
    if let Some(command) = value.strip_prefix("sh:") {
        return (!command.is_empty()).then(|| ResolvedAction::Fire(Action::Shell(command.into())));
    }
    if let Some(value) = value.strip_prefix("hypr:") {
        return crate::commands::parse_argv(value)
            .map(|args| ResolvedAction::Fire(Action::Hypr(args)));
    }
    if let Some(value) = value.strip_prefix("tmux:") {
        return crate::commands::parse_argv(value)
            .map(|args| ResolvedAction::Fire(Action::Tmux(args)));
    }
    if let Some(button) = value.strip_prefix("mouse:").and_then(parse_mouse_button) {
        return Some(ResolvedAction::Click(button));
    }
    if let Some(value) = value.strip_prefix("rumble:") {
        let mut values = value.split(',');
        let left = values.next()?.parse().ok()?;
        let right = values.next()?.parse().ok()?;
        let ms = values.next()?.parse().ok()?;
        if values.next().is_some() {
            return None;
        }
        return Some(ResolvedAction::Fire(Action::Rumble { left, right, ms }));
    }
    if let Some(value) = value.strip_prefix("profile:") {
        let change = match value {
            "next" => ProfileChange::Next,
            "prev" => ProfileChange::Previous,
            _ => ProfileChange::Select(value.parse().ok()?),
        };
        return Some(ResolvedAction::Profile(change));
    }
    if value == "mic:toggle" {
        return Some(ResolvedAction::Fire(Action::Mic));
    }
    let sequence = crate::keys::parse_sequence(value)?;
    Some(ResolvedAction::Fire(if sequence.len() == 1 {
        Action::KeyCombo(sequence.into_iter().next().unwrap())
    } else {
        Action::KeySequence(sequence)
    }))
}

impl ButtonMap {
    /// Resolve in the existing order (empty, tmux binding, Claude binding,
    /// launcher) before the additive command/hold/repeat grammar.
    fn resolve(
        buttons: &ButtonsConfig,
        tmux: &TmuxConfig,
        detected: &Detected,
        launchers: &std::collections::HashMap<String, LauncherAction>,
    ) -> Self {
        let tmux_detected = if tmux.auto_detect {
            detected.tmux.as_ref()
        } else {
            None
        };
        let prefix = tmux_detected
            .and_then(|d| d.prefix.clone())
            .unwrap_or_else(|| {
                crate::keys::parse_combo(&tmux.prefix)
                    .unwrap_or_else(|| vec![Key::Ctrl, Key::Char('b')])
            });
        log::info!("Tmux prefix resolved to: {prefix:?}");

        let resolve = |value: &str| -> Option<ResolvedAction> {
            if value.is_empty() {
                return None;
            }
            if let Some(keys) = tmux_detected
                .and_then(|d| d.key_for_action(value).cloned())
                .or_else(|| {
                    let base = value.split_whitespace().next().unwrap_or(value);
                    (base != value)
                        .then(|| tmux_detected.and_then(|d| d.key_for_action(base).cloned()))
                        .flatten()
                })
                .or_else(|| default_key_for_action(value))
                .or_else(|| {
                    let base = value.split_whitespace().next().unwrap_or(value);
                    (base != value)
                        .then(|| default_key_for_action(base))
                        .flatten()
                })
            {
                log::debug!("Resolved '{value}' as tmux action");
                return Some(ResolvedAction::Fire(Action::KeySequence(vec![
                    prefix.clone(),
                    keys,
                ])));
            }
            if let Some(seq) = detected.claude_binding(value) {
                log::debug!("Resolved '{value}' as Claude Code action");
                return Some(ResolvedAction::Fire(if seq.len() == 1 {
                    Action::KeyCombo(seq[0].clone())
                } else {
                    Action::KeySequence(seq.clone())
                }));
            }
            if let Some(name) = value.strip_prefix("launcher:") {
                let action = launchers
                    .get(name)
                    .cloned()
                    .or_else(|| crate::launcher::builtin_action(name));
                return match action {
                    Some(action) if !action.text.is_empty() => {
                        Some(ResolvedAction::Fire(Action::LauncherText {
                            text: action.text,
                            enter: action.enter,
                        }))
                    }
                    _ => {
                        log::warn!("launcher:{name} — no such non-empty action");
                        None
                    }
                };
            }
            let resolved = resolve_grammar(value);
            if resolved.is_none() {
                log::warn!("unknown button mapping {value:?}");
            }
            resolved
        };

        let fields = [
            &buttons.l1,
            &buttons.r1,
            &buttons.l2,
            &buttons.r2,
            &buttons.square,
            &buttons.share,
            &buttons.options,
            &buttons.cross,
            &buttons.circle,
            &buttons.triangle,
            &buttons.l3,
            &buttons.r3,
            &buttons.ps,
            &buttons.touchpad,
            &buttons.mute,
            &buttons.l2_full,
            &buttons.r2_full,
            &buttons.dpad_up,
            &buttons.dpad_down,
            &buttons.dpad_left,
            &buttons.dpad_right,
        ];
        Self {
            actions: fields.into_iter().map(|value| resolve(value)).collect(),
        }
    }

    fn get(&self, control: Control) -> Option<&ResolvedAction> {
        self.actions[control.index()].as_ref()
    }
}

#[derive(Clone, Default)]
struct SlotState {
    down: bool,
    hold: Option<Hold>,
    repeat: Option<Action>,
    repeat_timer: RepeatTimer,
}

/// Main mapper state.
pub struct MapperState {
    slots: Vec<SlotState>,
    l2_full_down: bool,
    r2_full_down: bool,
    last_scroll_at: Option<Instant>,
    scroll_dead_zone: i16,
    scroll_sensitivity: f32,
    scroll_horizontal: bool,
    stick_mouse_enabled: bool,
    stick_mouse_sensitivity: f32,
    stick_mouse_dead_zone: i16,
    stick_acc_x: f32,
    stick_acc_y: f32,
    mouse_stick_active: Arc<AtomicBool>,
    prev_touch: Option<(usize, u16, u16)>,
    touch_suppression_frames: u8,
    touchpad_enabled: bool,
    touchpad_sensitivity: f32,
    gyro_configured: bool,
    gyro_enabled: bool,
    gyro_sensitivity: f32,
    gyro_dead_zone: f32,
    gyro_activate: Option<Control>,
    gyro_invert_x: bool,
    gyro_invert_y: bool,
    gyro_acc_x: f64,
    gyro_acc_y: f64,
    gyro_last: Option<Instant>,
    profiles: Vec<ButtonMap>,
    profile_count: u8,
    active_profile: Profile,
    default_lightbar: [u8; 3],
    profile_lightbar: Vec<[u8; 3]>,
    rumble_on_profile_switch: bool,
    profile_feedback_pending: bool,
}

impl Default for MapperState {
    fn default() -> Self {
        Self::new(
            &crate::config::Config::default(),
            &Detected::default(),
            Arc::new(AtomicBool::new(true)),
        )
    }
}

impl MapperState {
    /// Create a mapper with config-driven settings and detected keybinds.
    pub fn new(
        cfg: &crate::config::Config,
        detected: &Detected,
        mouse_stick_active: Arc<AtomicBool>,
    ) -> Self {
        let resolve =
            |b: &ButtonsConfig| ButtonMap::resolve(b, &cfg.tmux, detected, &cfg.launchers);
        let profiles = vec![
            resolve(&cfg.buttons),
            resolve(cfg.profile_1.as_ref().unwrap_or(&ButtonsConfig::default())),
            resolve(cfg.profile_2.as_ref().unwrap_or(&ButtonsConfig::default())),
            resolve(cfg.profile_3.as_ref().unwrap_or(&ButtonsConfig::default())),
            resolve(cfg.profile_4.as_ref().unwrap_or(&ButtonsConfig::default())),
        ];
        if !(1..=5).contains(&cfg.profiles) {
            log::warn!("profiles must be 1..=5; clamping {}", cfg.profiles);
        }
        let gyro_activate = if cfg.gyro.activate.is_empty() {
            None
        } else {
            match Control::from_name(&cfg.gyro.activate) {
                Some(control) => Some(control),
                None => {
                    log::warn!("unknown gyro activation button {:?}", cfg.gyro.activate);
                    None
                }
            }
        };
        Self {
            slots: vec![SlotState::default(); Control::ALL.len()],
            l2_full_down: false,
            r2_full_down: false,
            last_scroll_at: None,
            scroll_dead_zone: cfg.scroll.dead_zone as i16,
            scroll_sensitivity: cfg.scroll.sensitivity,
            scroll_horizontal: cfg.scroll.horizontal,
            stick_mouse_enabled: cfg.stick_mouse.enabled,
            stick_mouse_sensitivity: cfg.stick_mouse.sensitivity,
            stick_mouse_dead_zone: cfg.stick_mouse.dead_zone as i16,
            stick_acc_x: 0.0,
            stick_acc_y: 0.0,
            mouse_stick_active,
            prev_touch: None,
            touch_suppression_frames: 0,
            touchpad_enabled: cfg.touchpad.enabled,
            touchpad_sensitivity: cfg.touchpad.sensitivity,
            gyro_configured: cfg.gyro.enabled,
            gyro_enabled: cfg.gyro.enabled,
            gyro_sensitivity: cfg.gyro.sensitivity,
            gyro_dead_zone: cfg.gyro.dead_zone,
            gyro_activate,
            gyro_invert_x: cfg.gyro.invert_x,
            gyro_invert_y: cfg.gyro.invert_y,
            gyro_acc_x: 0.0,
            gyro_acc_y: 0.0,
            gyro_last: None,
            profiles,
            profile_count: cfg.profiles.clamp(1, 5),
            active_profile: Profile::P1,
            default_lightbar: [cfg.lightbar.r, cfg.lightbar.g, cfg.lightbar.b],
            profile_lightbar: cfg.profile_lightbar.clone(),
            rumble_on_profile_switch: cfg.rumble.on_profile_switch,
            profile_feedback_pending: false,
        }
        // Log one compact summary, not a per-profile poll message.
        .log_profiles()
    }

    fn log_profiles(self) -> Self {
        log::info!(
            "Profiles ready: {} slots; LEDs {:02X?}",
            self.profile_count,
            &PROFILE_PLAYER_LEDS[..self.profile_count as usize]
        );
        self
    }

    pub fn profile(&self) -> Profile {
        self.active_profile
    }

    pub fn profile_count(&self) -> u8 {
        self.profile_count
    }

    /// Select a zero-based profile. Out-of-range requests are ignored.
    pub fn set_profile(&mut self, index: u8) {
        if self.apply_profile(index) {
            self.profile_feedback_pending = true;
        }
    }

    fn apply_profile(&mut self, index: u8) -> bool {
        if index >= self.profile_count {
            log::warn!("ignoring out-of-range profile {index}");
            return false;
        }
        if self.active_profile.index() == index as usize {
            return false;
        }
        self.active_profile = Profile(index);
        log::info!("Profile → {}", self.active_profile);
        true
    }

    pub fn profile_led_mask(&self) -> u8 {
        PROFILE_PLAYER_LEDS[self
            .active_profile
            .index()
            .min(self.profile_count as usize - 1)]
    }

    pub fn lightbar(&self) -> [u8; 3] {
        self.profile_lightbar
            .get(self.active_profile.index())
            .copied()
            .unwrap_or(self.default_lightbar)
    }

    pub fn set_touchpad_enabled(&mut self, enabled: bool) {
        self.touchpad_enabled = enabled;
        self.prev_touch = None;
    }

    pub fn set_gyro_enabled(&mut self, enabled: bool) {
        self.gyro_enabled = self.gyro_configured && enabled;
        self.gyro_acc_x = 0.0;
        self.gyro_acc_y = 0.0;
        self.gyro_last = None;
    }

    pub fn gyro_configured(&self) -> bool {
        self.gyro_configured
    }

    fn active_map(&self) -> &ButtonMap {
        &self.profiles[self
            .active_profile
            .index()
            .min(self.profile_count as usize - 1)]
    }

    #[cfg(test)]
    fn clear_touchpad_maps(&mut self) {
        for p in &mut self.profiles {
            p.actions[Control::Touchpad.index()] = None;
        }
    }

    fn change_profile(&mut self, change: ProfileChange, actions: &mut Vec<Action>) {
        let current = self.active_profile.index();
        let index = match change {
            ProfileChange::Next => (current + 1) % self.profile_count as usize,
            ProfileChange::Previous => {
                (current + self.profile_count as usize - 1) % self.profile_count as usize
            }
            ProfileChange::Select(profile) => {
                let Some(index) = profile.checked_sub(1).filter(|i| *i < self.profile_count) else {
                    log::warn!("ignoring unavailable profile:{profile}");
                    return;
                };
                index as usize
            }
        };
        if self.apply_profile(index as u8) && self.rumble_on_profile_switch {
            actions.push(Action::Rumble {
                left: 0,
                right: 96,
                ms: 60,
            });
        }
    }

    fn process_control(
        &mut self,
        control: Control,
        down: bool,
        mapped: Option<&ResolvedAction>,
        now: Instant,
        actions: &mut Vec<Action>,
    ) {
        let index = control.index();
        let was_down = self.slots[index].down;
        if down && !was_down {
            if let Some(ResolvedAction::Profile(change)) = mapped {
                self.change_profile(*change, actions);
            } else {
                let slot = &mut self.slots[index];
                match mapped {
                    Some(ResolvedAction::Fire(action)) => actions.push(action.clone()),
                    Some(ResolvedAction::Click(button)) => {
                        actions.push(Action::MouseButton {
                            button: *button,
                            pressed: true,
                        });
                        actions.push(Action::MouseButton {
                            button: *button,
                            pressed: false,
                        });
                    }
                    Some(ResolvedAction::Hold(hold)) => {
                        match hold {
                            Hold::Keys(keys) => actions.push(Action::KeyDown(keys.clone())),
                            Hold::Mouse(button) => actions.push(Action::MouseButton {
                                button: *button,
                                pressed: true,
                            }),
                        }
                        slot.hold = Some(hold.clone());
                    }
                    Some(ResolvedAction::Repeat(keys)) => {
                        slot.repeat = Some(Action::KeyCombo(keys.clone()));
                        slot.repeat_timer.on_press(now);
                    }
                    None | Some(ResolvedAction::Profile(_)) => {}
                }
                if control == Control::Touchpad && mapped.is_none() && self.touchpad_enabled {
                    // Legacy fallback: the physical pad click is a left click
                    // only when it has no configured action.
                    actions.push(Action::MouseClick);
                }
            }
        } else if down {
            let slot = &mut self.slots[index];
            if slot.repeat_timer.on_hold(now)
                && let Some(action) = &slot.repeat
            {
                actions.push(action.clone());
            }
        } else if was_down {
            Self::release_slot(&mut self.slots[index], actions);
        }
        self.slots[index].down = down;
    }

    fn release_slot(slot: &mut SlotState, actions: &mut Vec<Action>) {
        match slot.hold.take() {
            Some(Hold::Keys(keys)) => actions.push(Action::KeyUp(keys)),
            Some(Hold::Mouse(button)) => actions.push(Action::MouseButton {
                button,
                pressed: false,
            }),
            None => {}
        }
        slot.repeat = None;
        slot.repeat_timer.on_release();
    }

    fn handle_control(
        &mut self,
        control: Control,
        down: bool,
        now: Instant,
        actions: &mut Vec<Action>,
    ) {
        let index = control.index();
        let was_down = self.slots[index].down;
        if down == was_down {
            let repeating = self.slots[index].repeat.is_some()
                || self.slots[index].repeat_timer.pending_since.is_some();
            if down && repeating {
                self.process_control(control, true, None, now, actions);
            }
            return;
        }
        let mapping = self.active_map().get(control).cloned();
        self.process_control(control, down, mapping.as_ref(), now, actions);
    }

    /// Given current input, return actions for changed controls and analog motion.
    pub fn update(&mut self, input: &UnifiedInput) -> Vec<Action> {
        let mut actions = Vec::new();
        if self.profile_feedback_pending {
            self.profile_feedback_pending = false;
            if self.rumble_on_profile_switch {
                actions.push(Action::Rumble {
                    left: 0,
                    right: 96,
                    ms: 60,
                });
            }
        }
        let now = Instant::now();
        self.process_touchpad(input, &mut actions);
        self.process_stick_mouse(input, &mut actions);

        if input.l2_analog >= 250 {
            self.l2_full_down = true;
        } else if input.l2_analog < 230 {
            self.l2_full_down = false;
        }
        if input.r2_analog >= 250 {
            self.r2_full_down = true;
        } else if input.r2_analog < 230 {
            self.r2_full_down = false;
        }
        self.handle_control(Control::Ps, input.buttons.ps, now, &mut actions);
        self.handle_control(Control::L2, input.buttons.l2, now, &mut actions);
        for control in Control::ALL {
            if matches!(control, Control::Ps | Control::L2) {
                continue;
            }
            let down = match control {
                Control::L2Full => self.l2_full_down,
                Control::R2Full => self.r2_full_down,
                _ => control.down(input),
            };
            self.handle_control(control, down, now, &mut actions);
        }
        self.process_gyro(input, now, &mut actions);
        self.process_scroll(input.right_stick, now, &mut actions);
        actions
    }

    /// True only while readiness ticks are needed by active analog motion or
    /// a pending/held repeat. Neutral inputs have no timer work.
    pub fn needs_tick(&self, input: &UnifiedInput) -> bool {
        if self.stick_mouse_enabled
            && self.mouse_stick_active.load(Ordering::Relaxed)
            && self.stick_outside_dead_zone(input.left_stick)
        {
            return true;
        }
        let (rx, ry) = input.right_stick;
        let scroll_x = rx as i16 - 128;
        let scroll_y = ry as i16 - 128;
        if (scroll_y != 0 && scroll_y.abs() >= self.scroll_dead_zone)
            || (self.scroll_horizontal && scroll_x != 0 && scroll_x.abs() >= self.scroll_dead_zone)
        {
            return true;
        }
        for &control in &Control::ALL {
            let slot = &self.slots[control.index()];
            let down = match control {
                Control::L2Full => self.l2_full_down,
                Control::R2Full => self.r2_full_down,
                _ => control.down(input),
            };
            if down && (slot.repeat.is_some() || slot.repeat_timer.pending_since.is_some()) {
                return true;
            }
        }
        self.gyro_active(input)
    }

    /// Release every held keyboard/mouse mapping and clear all repeat state.
    pub fn force_release_holds(&mut self) -> Vec<Action> {
        let mut actions = Vec::new();
        for slot in &mut self.slots {
            Self::release_slot(slot, &mut actions);
            slot.down = false;
        }
        self.l2_full_down = false;
        self.r2_full_down = false;
        self.gyro_last = None;
        self.gyro_acc_x = 0.0;
        self.gyro_acc_y = 0.0;
        actions
    }

    /// Process right stick into scroll actions with dead zone and rate limiting.
    fn process_scroll(&mut self, stick: (u8, u8), now: Instant, actions: &mut Vec<Action>) {
        let (rx, ry) = stick;
        let dx = rx as i16 - 128;
        let dy = ry as i16 - 128;
        let dx = if dx.abs() < self.scroll_dead_zone {
            0
        } else {
            dx
        };
        let dy = if dy.abs() < self.scroll_dead_zone {
            0
        } else {
            dy
        };
        let dx = if self.scroll_horizontal { dx } else { 0 };
        if dx == 0 && dy == 0 {
            self.last_scroll_at = None;
            return;
        }
        let max_deflection = (dx.abs().max(dy.abs()) as f32 / 127.0).min(1.0);
        let interval_ms = SCROLL_MAX_INTERVAL_MS
            - ((SCROLL_MAX_INTERVAL_MS - SCROLL_MIN_INTERVAL_MS) as f32 * max_deflection) as u64;
        if let Some(last) = self.last_scroll_at
            && now.duration_since(last).as_millis() < interval_ms as u128
        {
            return;
        }
        let vertical = if dy != 0 {
            let norm = (dy as f32 / -127.0).clamp(-1.0, 1.0);
            (norm * self.scroll_sensitivity * WHEEL_DELTA as f32) as i32
        } else {
            0
        };
        let horizontal = if dx != 0 {
            let norm = (dx as f32 / 127.0).clamp(-1.0, 1.0);
            (norm * self.scroll_sensitivity * WHEEL_DELTA as f32) as i32
        } else {
            0
        };
        if vertical != 0 || horizontal != 0 {
            actions.push(Action::Scroll {
                horizontal,
                vertical,
            });
            self.last_scroll_at = Some(now);
        }
    }

    /// Track a single active MT slot, replacing it without applying a delta
    /// when a finger hands off to another slot. Physical clicks suppress
    /// motion for the press frame and the following two frames.
    fn process_touchpad(&mut self, input: &UnifiedInput, actions: &mut Vec<Action>) {
        if !self.touchpad_enabled {
            self.prev_touch = None;
            self.touch_suppression_frames = 0;
            return;
        }
        if input.buttons.touchpad {
            self.touch_suppression_frames = 3;
        } else {
            self.touch_suppression_frames = self.touch_suppression_frames.saturating_sub(1);
        }
        let tracked = self.prev_touch.map(|(slot, _, _)| slot);
        let selected = tracked
            .filter(|slot| input.touchpad[*slot].active)
            .map(|slot| (slot, input.touchpad[slot]))
            .or_else(|| {
                input
                    .touchpad
                    .iter()
                    .enumerate()
                    .find(|(_, point)| point.active)
                    .map(|(slot, point)| (slot, *point))
            });
        let Some((slot, point)) = selected else {
            self.prev_touch = None;
            return;
        };
        if let Some((previous_slot, px, py)) = self.prev_touch
            && previous_slot == slot
            && self.touch_suppression_frames == 0
        {
            let raw_dx = point.x as i32 - px as i32;
            let raw_dy = point.y as i32 - py as i32;
            let dx = (raw_dx as f32 * self.touchpad_sensitivity) as i32;
            let dy = (raw_dy as f32 * self.touchpad_sensitivity) as i32;
            if dx != 0 || dy != 0 {
                log::debug!("TouchpadMove raw=({raw_dx},{raw_dy}) scaled=({dx},{dy})");
                actions.push(Action::MouseMove { dx, dy });
            }
        }
        self.prev_touch = Some((slot, point.x, point.y));
    }

    #[inline]
    fn stick_precision_curve(norm: f32) -> f32 {
        let a = norm.abs().clamp(0.0, 1.0);
        a.powf(1.7) * norm.signum()
    }

    fn stick_outside_dead_zone(&self, stick: (u8, u8)) -> bool {
        let dx = stick.0 as i16 - 128;
        let dy = stick.1 as i16 - 128;
        (dx != 0 && dx.abs() >= self.stick_mouse_dead_zone)
            || (dy != 0 && dy.abs() >= self.stick_mouse_dead_zone)
    }

    fn process_stick_mouse(&mut self, input: &UnifiedInput, actions: &mut Vec<Action>) {
        if !self.stick_mouse_enabled || !self.mouse_stick_active.load(Ordering::Relaxed) {
            return;
        }
        let (lx, ly) = input.left_stick;
        let dx_raw = lx as i16 - 128;
        let dy_raw = ly as i16 - 128;
        let dx_raw = if dx_raw.abs() < self.stick_mouse_dead_zone {
            0
        } else {
            dx_raw
        };
        let dy_raw = if dy_raw.abs() < self.stick_mouse_dead_zone {
            0
        } else {
            dy_raw
        };
        if dx_raw == 0 && dy_raw == 0 {
            self.stick_acc_x = 0.0;
            self.stick_acc_y = 0.0;
            return;
        }
        let nx = (dx_raw as f32 / 127.0).clamp(-1.0, 1.0);
        let ny = (dy_raw as f32 / 127.0).clamp(-1.0, 1.0);
        self.stick_acc_x += Self::stick_precision_curve(nx) * self.stick_mouse_sensitivity;
        self.stick_acc_y += Self::stick_precision_curve(ny) * self.stick_mouse_sensitivity;
        let dx = self.stick_acc_x as i32;
        let dy = self.stick_acc_y as i32;
        if dx != 0 || dy != 0 {
            self.stick_acc_x -= dx as f32;
            self.stick_acc_y -= dy as f32;
            actions.push(Action::MouseMove { dx, dy });
        }
    }

    fn gyro_active(&self, input: &UnifiedInput) -> bool {
        self.gyro_enabled
            && input.gyro.is_some_and(|[pitch, yaw, _]| {
                (pitch != 0.0 && pitch.abs() >= self.gyro_dead_zone)
                    || (yaw != 0.0 && yaw.abs() >= self.gyro_dead_zone)
            })
            && self.gyro_activate.is_none_or(|control| match control {
                Control::L2Full => self.l2_full_down,
                Control::R2Full => self.r2_full_down,
                _ => control.down(input),
            })
    }

    fn process_gyro(&mut self, input: &UnifiedInput, now: Instant, actions: &mut Vec<Action>) {
        // yaw sign is inverted: negative physical yaw turns right. The two
        // config switches additionally invert their respective output axis.
        let active = self.gyro_active(input);
        let Some([pitch, yaw, _]) = active.then_some(input.gyro).flatten() else {
            self.gyro_last = None;
            self.gyro_acc_x = 0.0;
            self.gyro_acc_y = 0.0;
            return;
        };
        let Some(previous) = self.gyro_last.replace(now) else {
            return;
        };
        let dt = now.duration_since(previous).as_secs_f64();
        let yaw = if yaw.abs() < self.gyro_dead_zone {
            0.0
        } else {
            yaw
        };
        let pitch = if pitch.abs() < self.gyro_dead_zone {
            0.0
        } else {
            pitch
        };
        let sign_x = if self.gyro_invert_x { 1.0 } else { -1.0 };
        let sign_y = if self.gyro_invert_y { -1.0 } else { 1.0 };
        self.gyro_acc_x += f64::from(yaw) * dt * f64::from(self.gyro_sensitivity) * sign_x;
        self.gyro_acc_y += f64::from(pitch) * dt * f64::from(self.gyro_sensitivity) * sign_y;
        let dx = self.gyro_acc_x.trunc() as i32;
        let dy = self.gyro_acc_y.trunc() as i32;
        if dx != 0 || dy != 0 {
            self.gyro_acc_x -= f64::from(dx);
            self.gyro_acc_y -= f64::from(dy);
            actions.push(Action::MouseMove { dx, dy });
        }
    }
}

// ── Windows injector: platform::Injector over the original SendInput logic ──

/// Submit one atomic SendInput batch (shared by every WinInjector method).
#[cfg(windows)]
fn send_inputs(inputs: &[INPUT]) {
    if inputs.is_empty() {
        return;
    }
    unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        );
    }
}

/// Lower a portable [`Key`] to a Windows VK code plus whether Shift must be
/// held for it (e.g. a shifted character like '&' → VK_7 + Shift).
#[cfg(windows)]
fn lower_vk(key: Key) -> (u16, bool) {
    let (vk, shift) = key.to_win_vk();
    (vk, shift.is_some())
}

/// Windows [`Injector`] wrapping the exact SendInput behavior this mapper has
/// always had. Constructed directly by [`injector`] on Windows (no uinput
/// involved); also re-exportable by `platform::win_impl` if desired.
#[cfg(windows)]
pub struct WinInjector;

#[cfg(windows)]
impl Injector for WinInjector {
    /// Press every key in order, release in reverse — for `[modifiers…, main]`
    /// this is exactly the legacy `send_key_combo`: modifiers held, main key
    /// pressed+released, modifiers released. All events go out in one atomic
    /// SendInput batch, as before.
    fn combo(&mut self, keys: &[Key]) {
        if keys.is_empty() {
            return;
        }
        let mut inputs: Vec<INPUT> = Vec::with_capacity(keys.len() * 2 + 2);
        for &k in keys {
            let (vk, shifted) = lower_vk(k);
            if shifted {
                inputs.push(make_key_input(VK_SHIFT, 0));
            }
            inputs.push(make_key_input(vk, 0));
        }
        for &k in keys.iter().rev() {
            let (vk, shifted) = lower_vk(k);
            inputs.push(make_key_input(vk, KEYEVENTF_KEYUP));
            if shifted {
                inputs.push(make_key_input(VK_SHIFT, KEYEVENTF_KEYUP));
            }
        }
        send_inputs(&inputs);
    }

    /// Press a key down (hold). Pair with [`Injector::key_up`] to release.
    fn key_down(&mut self, k: Key) {
        let (vk, shifted) = lower_vk(k);
        let mut inputs: Vec<INPUT> = Vec::with_capacity(2);
        if shifted {
            inputs.push(make_key_input(VK_SHIFT, 0));
        }
        inputs.push(make_key_input(vk, 0));
        send_inputs(&inputs);
    }

    fn key_up(&mut self, k: Key) {
        let (vk, shifted) = lower_vk(k);
        let mut inputs: Vec<INPUT> = Vec::with_capacity(2);
        inputs.push(make_key_input(vk, KEYEVENTF_KEYUP));
        if shifted {
            inputs.push(make_key_input(VK_SHIFT, KEYEVENTF_KEYUP));
        }
        send_inputs(&inputs);
    }

    /// Move the mouse cursor by a relative offset.
    fn mouse_rel(&mut self, dx: i32, dy: i32) {
        let input = make_mouse_move_input(dx, dy);
        send_inputs(&[input]);
    }

    /// Scroll. `vertical`: positive = up; `horizontal`: positive = right
    /// (mapper's wheel-delta convention, unchanged).
    fn wheel(&mut self, vertical: i32, horizontal: i32) {
        let mut inputs: Vec<INPUT> = Vec::new();
        if vertical != 0 {
            inputs.push(make_mouse_input(MOUSEEVENTF_WHEEL, vertical));
        }
        if horizontal != 0 {
            inputs.push(make_mouse_input(MOUSEEVENTF_HWHEEL, horizontal));
        }
        send_inputs(&inputs);
    }

    /// Left mouse button click (down + up).
    fn click(&mut self) {
        let inputs = [
            make_mouse_flag_input(MOUSEEVENTF_LEFTDOWN),
            make_mouse_flag_input(MOUSEEVENTF_LEFTUP),
        ];
        send_inputs(&inputs);
    }

    fn mouse_button(&mut self, button: MouseButton, pressed: bool) {
        let flags = match (button, pressed) {
            (MouseButton::Left, true) => MOUSEEVENTF_LEFTDOWN,
            (MouseButton::Left, false) => MOUSEEVENTF_LEFTUP,
            (MouseButton::Right, true) => MOUSEEVENTF_RIGHTDOWN,
            (MouseButton::Right, false) => MOUSEEVENTF_RIGHTUP,
            (MouseButton::Middle, true) => MOUSEEVENTF_MIDDLEDOWN,
            (MouseButton::Middle, false) => MOUSEEVENTF_MIDDLEUP,
        };
        send_inputs(&[make_mouse_flag_input(flags)]);
    }
}

/// Inject Unicode text into the active window, then optionally press Enter.
///
/// Matches claude-launcher's proven approach:
///   1. Build down+up KEYEVENTF_UNICODE pairs for all UTF-16 code units.
///   2. Send all characters in a single `SendInput` call (atomic to Windows,
///      zero per-character delay).
///   3. If `submit_enter`, sleep `ENTER_DELAY_MS` so the text lands before Enter.
#[cfg(windows)]
pub fn send_launcher_text(text: &str, submit_enter: bool) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_RETURN;

    let mut inputs: Vec<INPUT> = Vec::with_capacity(text.len() * 4);
    for cu in text.encode_utf16() {
        inputs.push(make_unicode_input(cu, KEYEVENTF_UNICODE));
        inputs.push(make_unicode_input(cu, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
    }

    if !inputs.is_empty() {
        unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            );
        }
    }

    if submit_enter {
        // 16 ms settle, then staged Return: down → 10 ms → up (same as Linux).
        std::thread::sleep(std::time::Duration::from_millis(ENTER_DELAY_MS));
        unsafe {
            SendInput(
                1,
                &make_key_input(VK_RETURN, 0),
                std::mem::size_of::<INPUT>() as i32,
            );
        }
        std::thread::sleep(std::time::Duration::from_millis(COMBO_MAIN_RELEASE_GAP_MS));
        unsafe {
            SendInput(
                1,
                &make_key_input(VK_RETURN, KEYEVENTF_KEYUP),
                std::mem::size_of::<INPUT>() as i32,
            );
        }
    }
}

#[cfg(windows)]
fn make_key_input(vk: u16, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: windows_sys::Win32::UI::Input::KeyboardAndMouse::INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

#[cfg(windows)]
fn make_unicode_input(ch: u16, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: windows_sys::Win32::UI::Input::KeyboardAndMouse::INPUT_0 {
            ki: KEYBDINPUT {
                wVk: 0,
                wScan: ch,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

#[cfg(windows)]
fn make_mouse_input(flags: u32, wheel_delta: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: windows_sys::Win32::UI::Input::KeyboardAndMouse::INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: wheel_delta as u32,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// Build a relative mouse-move INPUT struct.
#[cfg(windows)]
fn make_mouse_move_input(dx: i32, dy: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: windows_sys::Win32::UI::Input::KeyboardAndMouse::INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: 0,
                dwFlags: MOUSEEVENTF_MOVE,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// Build a mouse button INPUT struct (no dx/dy, no wheel data).
#[cfg(windows)]
fn make_mouse_flag_input(flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: windows_sys::Win32::UI::Input::KeyboardAndMouse::INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

// ── Injector plumbing (shared) ───────────────────────────────────────

/// Process-wide injector, created lazily on first use.
///
/// Windows: [`WinInjector`] over the original SendInput code — always
/// available, behavior-identical to the pre-port mapper.
/// Linux: C1's evdev/uinput injector via [`crate::platform::new_injector`];
/// if /dev/uinput is unavailable the daemon keeps running with a logged
/// no-op injector (feature-degraded, never fatal — SPEC §4).
///
/// Both platforms wrap the OS injector in [`RefcountInjector`] so L2 hold
/// (Ctrl+Super) survives nested `combo` releases that also press Ctrl.
static INJECTOR: LazyLock<Mutex<Box<dyn Injector>>> =
    LazyLock::new(|| Mutex::new(create_injector()));
static INJECTOR_OK: AtomicBool = AtomicBool::new(false);

fn injector() -> &'static Mutex<Box<dyn Injector>> {
    &INJECTOR
}

/// Eagerly create the process-wide injector at startup so permission errors
/// (and their remediation logs) surface immediately instead of on first key.
/// Never fails: on error the injector is a logged no-op (SPEC §4).
pub fn init_injector() -> bool {
    let _ = injector();
    INJECTOR_OK.load(Ordering::Relaxed)
}

/// Whether the process-wide virtual input device exists.
pub fn injector_ok() -> bool {
    INJECTOR_OK.load(Ordering::Relaxed)
}

/// Reference-counted key holds around an inner [`Injector`].
///
/// Without this, `combo(&[Ctrl, B])` while L2 holds Ctrl would emit Ctrl↑
/// and leave the OS with only Super held — breaking L2-as-PTT/mod chord.
struct RefcountInjector {
    inner: Box<dyn Injector>,
    counts: HashMap<Key, u32>,
}

impl RefcountInjector {
    fn wrap(inner: Box<dyn Injector>) -> Box<dyn Injector> {
        Box::new(Self {
            inner,
            counts: HashMap::new(),
        })
    }
}

impl Injector for RefcountInjector {
    fn combo(&mut self, keys: &[Key]) {
        if keys.is_empty() {
            return;
        }
        for &k in keys {
            self.key_down(k);
        }
        for &k in keys.iter().rev() {
            self.key_up(k);
        }
    }

    fn key_down(&mut self, k: Key) {
        let n = self.counts.entry(k).or_insert(0);
        if *n == 0 {
            self.inner.key_down(k);
        }
        *n = n.saturating_add(1);
    }

    fn key_up(&mut self, k: Key) {
        let Some(n) = self.counts.get_mut(&k) else {
            // Already released (or never held) — do not emit a spurious OS up.
            return;
        };
        *n = n.saturating_sub(1);
        if *n == 0 {
            self.counts.remove(&k);
            self.inner.key_up(k);
        }
    }

    fn mouse_rel(&mut self, dx: i32, dy: i32) {
        self.inner.mouse_rel(dx, dy);
    }

    fn wheel(&mut self, vertical: i32, horizontal: i32) {
        self.inner.wheel(vertical, horizontal);
    }

    fn click(&mut self) {
        self.inner.click();
    }

    fn mouse_button(&mut self, button: MouseButton, pressed: bool) {
        self.inner.mouse_button(button, pressed);
    }

    fn type_text(&mut self, text: &str) -> bool {
        self.inner.type_text(text)
    }
}

#[cfg(windows)]
fn create_injector() -> Box<dyn Injector> {
    INJECTOR_OK.store(true, Ordering::Relaxed);
    RefcountInjector::wrap(Box::new(WinInjector))
}

#[cfg(not(windows))]
fn create_injector() -> Box<dyn Injector> {
    let raw: Box<dyn Injector> = match crate::platform::new_injector() {
        Ok(inj) => {
            INJECTOR_OK.store(true, Ordering::Relaxed);
            inj
        }
        Err(e) => {
            log::error!("input injection unavailable: {e}");
            #[cfg(target_os = "linux")]
            log::error!(
                "remediation: modprobe uinput; install packaging/linux/99-ds4cc.rules; \
                 add user to uinput group; re-login"
            );
            Box::new(NullInjector)
        }
    };
    RefcountInjector::wrap(raw)
}

/// No-op injector used when the platform injector cannot be created.
/// Every call is a logged no-op so the daemon keeps running (and keeps
/// reading the controller) even without injection permissions.
#[cfg(not(windows))]
struct NullInjector;

#[cfg(not(windows))]
impl Injector for NullInjector {
    fn combo(&mut self, keys: &[Key]) {
        log::debug!("injector unavailable; dropping {}-key combo", keys.len());
    }
    fn key_down(&mut self, _k: Key) {
        log::debug!("injector unavailable; dropping key_down");
    }
    fn key_up(&mut self, _k: Key) {
        log::debug!("injector unavailable; dropping key_up");
    }
    fn mouse_rel(&mut self, _dx: i32, _dy: i32) {
        log::trace!("injector unavailable; dropping mouse move");
    }
    fn wheel(&mut self, _vertical: i32, _horizontal: i32) {
        log::trace!("injector unavailable; dropping scroll");
    }
    fn click(&mut self) {
        log::debug!("injector unavailable; dropping mouse click");
    }
    fn mouse_button(&mut self, _button: MouseButton, _pressed: bool) {
        log::debug!("injector unavailable; dropping mouse button");
    }
    fn type_text(&mut self, _text: &str) -> bool {
        log::debug!("injector unavailable; dropping text");
        false
    }
}

/// One step of a staged multi-key combo inject plan (pure; used by tests + executor).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComboStep {
    Down(Key),
    Up(Key),
    WaitMs(u64),
}

/// Build the inject plan for a key combo.
///
/// Multi-key chord (e.g. Triangle → `Ctrl+n`):
/// ```text
/// Ctrl↓ + n↓ → COMBO_HOLD_MS (19) → Ctrl↑ + n↑  (same order as press, no gap)
/// ```
/// Single key: `K↓` then immediately `K↑`.
/// Empty: no steps.
pub fn staged_combo_plan(keys: &[Key]) -> Vec<ComboStep> {
    if keys.is_empty() {
        return Vec::new();
    }
    let mut steps = Vec::with_capacity(keys.len() * 2 + 2);
    for &k in keys {
        steps.push(ComboStep::Down(k));
    }
    if keys.len() == 1 {
        steps.push(ComboStep::Up(keys[0]));
        return steps;
    }
    steps.push(ComboStep::WaitMs(COMBO_HOLD_MS));
    // Release in press order with no inter-key gap (Ctrl↑ then n↑ for ctrl+n).
    for &k in keys {
        steps.push(ComboStep::Up(k));
    }
    steps
}

fn execute_staged_combo(keys: &[Key]) {
    for step in staged_combo_plan(keys) {
        match step {
            ComboStep::Down(k) => {
                injector().lock().expect("injector poisoned").key_down(k);
            }
            ComboStep::Up(k) => {
                injector().lock().expect("injector poisoned").key_up(k);
            }
            // Sleep without holding the injector mutex.
            ComboStep::WaitMs(ms) => {
                std::thread::sleep(std::time::Duration::from_millis(ms));
            }
        }
    }
}

/// Execute an action (send keystrokes, scroll, or mouse movement/click).
///
/// All key/mouse actions go through the shared [`Injector`] trait object.
/// `LauncherText` (arbitrary Unicode) is not representable in the Injector
/// trait surface, so it keeps its platform-specific text path: SendInput
/// KEYEVENTF_UNICODE on Windows, wtype/xdotool on Linux.
pub fn execute_action(action: &Action) {
    match action {
        Action::KeyCombo(keys) => execute_staged_combo(keys),
        Action::KeyDown(keys) => {
            let mut inj = injector().lock().expect("injector poisoned");
            for &key in keys {
                inj.key_down(key);
            }
        }
        Action::KeyUp(keys) => {
            let mut inj = injector().lock().expect("injector poisoned");
            for &key in keys.iter().rev() {
                inj.key_up(key);
            }
        }
        Action::KeySequence(combos) => {
            for (i, keys) in combos.iter().enumerate() {
                execute_staged_combo(keys);
                if i < combos.len() - 1 {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            }
        }
        Action::Scroll {
            horizontal,
            vertical,
        } => injector()
            .lock()
            .expect("injector poisoned")
            .wheel(*vertical, *horizontal),
        Action::MouseMove { dx, dy } => injector()
            .lock()
            .expect("injector poisoned")
            .mouse_rel(*dx, *dy),
        Action::MouseClick => injector().lock().expect("injector poisoned").click(),
        Action::MouseButton { button, pressed } => injector()
            .lock()
            .expect("injector poisoned")
            .mouse_button(*button, *pressed),
        Action::LauncherText { text, enter } => send_launcher_text(text, *enter),
        Action::Rumble { .. } => {}
        Action::Exec(argv) => {
            crate::commands::spawn_argv(argv);
        }
        Action::Shell(command) => {
            crate::commands::shell(command);
        }
        Action::Hypr(args) => {
            crate::commands::hypr(args);
        }
        Action::Tmux(args) => {
            crate::commands::tmux(args);
        }
        Action::Mic => crate::mic::toggle_mute(),
    }
}

/// Linux text-injection backend, chosen per session type.
///
/// Wayland-first: `wtype` speaks the Wayland virtual-keyboard protocol and works
/// natively on compositors (Hyprland, Sway, GNOME, KDE) where the legacy X11
/// `xdotool` path is a silent no-op. `xdotool` remains the explicit fallback for
/// real X11 / XWayland-only sessions.
#[cfg(target_os = "linux")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinuxBackend {
    /// Wayland compositors — `wtype` (virtual keyboard protocol).
    Wayland,
    /// X11 sessions — `xdotool` (XTest).
    X11,
}

#[cfg(target_os = "linux")]
impl LinuxBackend {
    /// Executable resolved via `PATH` for this backend.
    pub fn program(self) -> &'static str {
        match self {
            LinuxBackend::Wayland => "wtype",
            LinuxBackend::X11 => "xdotool",
        }
    }
}

/// Select the external text backend from `WAYLAND_DISPLAY`.
///
/// Any non-empty display selects `wtype`; X11 and headless sessions use
/// `xdotool`. Passing the value in keeps selection pure and testable.
#[cfg(target_os = "linux")]
pub fn select_backend(wayland_display: Option<&str>) -> LinuxBackend {
    if wayland_display.is_some_and(|value| !value.is_empty()) {
        LinuxBackend::Wayland
    } else {
        LinuxBackend::X11
    }
}

/// Exact argv (after the program name) to type `text` without submitting.
///
/// Both backends receive `text` as a single discrete argument after a `--`
/// end-of-options separator, so it is typed literally — no shell interpolation
/// and no option injection even when the payload begins with `-`.
#[cfg(target_os = "linux")]
pub fn linux_text_args(backend: LinuxBackend, text: &str) -> Vec<String> {
    match backend {
        LinuxBackend::Wayland => vec!["--".to_string(), text.to_string()],
        LinuxBackend::X11 => vec![
            "type".to_string(),
            "--clearmodifiers".to_string(),
            "--delay".to_string(),
            "0".to_string(),
            "--".to_string(),
            text.to_string(),
        ],
    }
}

/// Staged Return after launcher text: `Enter↓` → [`COMBO_MAIN_RELEASE_GAP_MS`] → `Enter↑`.
pub fn staged_enter_plan() -> Vec<ComboStep> {
    vec![
        ComboStep::Down(Key::Enter),
        ComboStep::WaitMs(COMBO_MAIN_RELEASE_GAP_MS),
        ComboStep::Up(Key::Enter),
    ]
}

fn submit_enter_via_injector() {
    for step in staged_enter_plan() {
        match step {
            ComboStep::Down(k) => {
                injector().lock().expect("injector poisoned").key_down(k);
            }
            ComboStep::Up(k) => {
                injector().lock().expect("injector poisoned").key_up(k);
            }
            ComboStep::WaitMs(ms) => {
                std::thread::sleep(std::time::Duration::from_millis(ms));
            }
        }
    }
}

/// Spawn `prog` with `args` as discrete process arguments (never a shell string).
///
/// Returns `true` if the process was spawned **and exited successfully** (exit code 0),
/// `false` if it could not be started (e.g. the backend executable is not installed)
/// or exited with a non-zero status (e.g. compositor rejected injection).
#[cfg(target_os = "linux")]
fn run_injector(prog: &str, args: &[String]) -> bool {
    match std::process::Command::new(prog).args(args).status() {
        Ok(status) => {
            if !status.success() {
                log::warn!(
                    "launcher: '{prog}' exited with {status} — text injection may have failed"
                );
            }
            status.success()
        }
        Err(e) => {
            log::warn!("launcher: could not run '{prog}': {e} (is it installed and on PATH?)");
            false
        }
    }
}

/// Inject **literal** text on Linux, then optionally press Enter.
///
/// Text first goes through [`Injector::type_text`]: the Linux virtual keyboard
/// lowers characters through the active xkb layout, so text and Enter share one
/// device. When the injector cannot represent a character, fall back to
/// `wtype` on Wayland (detected by `WAYLAND_DISPLAY`) or `xdotool type` on X11;
/// neither path fakes characters through the US layout.
///
/// Enter (when `submit_enter`): after [`ENTER_DELAY_MS`] (16), stage
/// `Enter↓` → [`COMBO_MAIN_RELEASE_GAP_MS`] (10) → `Enter↑` via the virtual
/// keyboard (Return is layout-stable; text is not).
#[cfg(target_os = "linux")]
pub fn send_launcher_text(text: &str, submit_enter: bool) {
    let text_ok = injector()
        .lock()
        .expect("injector poisoned")
        .type_text(text);
    let text_ok = text_ok || {
        let backend = select_backend(std::env::var("WAYLAND_DISPLAY").ok().as_deref());
        let program = backend.program();
        run_injector(program, &linux_text_args(backend, text))
    };
    if !text_ok {
        log::error!("launcher: failed to inject text {text:?} through uinput/wtype/xdotool");
        return;
    }
    if submit_enter {
        std::thread::sleep(std::time::Duration::from_millis(ENTER_DELAY_MS));
        submit_enter_via_injector();
    }
}

/// Text-injection stub for platforms with no launcher-text backend.
#[cfg(not(any(windows, target_os = "linux")))]
pub fn send_launcher_text(_text: &str, _submit_enter: bool) {}

// ── Linux injection backend tests ─────────────────────────────────────
//
// These cover the Wayland-first (wtype) / X11-fallback (xdotool) backend:
// selection from WAYLAND_DISPLAY, exact argv construction, Unicode payload,
// optional Enter, graceful missing-executable behavior, and FIFO queue
// preservation across a batch of queued launcher actions.
#[cfg(all(test, target_os = "linux"))]
mod linux_inject_tests {
    use super::{
        COMBO_MAIN_RELEASE_GAP_MS, ComboStep, ENTER_DELAY_MS, LinuxBackend, linux_text_args,
        run_injector, select_backend, staged_enter_plan,
    };
    use crate::keys::Key;

    // ── Two-phase submit timing / ordering ────────────────────────────

    #[test]
    fn enter_delay_is_exactly_16ms() {
        // Post-text submit guard: exactly 16 ms after the text batch, before Return.
        assert_eq!(ENTER_DELAY_MS, 16);
    }

    #[test]
    fn text_is_external_only_and_enter_is_injector_staged() {
        assert_eq!(
            linux_text_args(LinuxBackend::Wayland, "| godspeed"),
            vec!["--".to_string(), "| godspeed".to_string()]
        );
        assert_eq!(
            linux_text_args(LinuxBackend::X11, "abc"),
            vec![
                "type".to_string(),
                "--clearmodifiers".to_string(),
                "--delay".to_string(),
                "0".to_string(),
                "--".to_string(),
                "abc".to_string(),
            ],
        );
        assert!(
            !linux_text_args(LinuxBackend::Wayland, "abc")
                .iter()
                .any(|a| a == "-d" || a == "--delay"),
            "Wayland text phase must carry no per-character delay flag"
        );
        assert_eq!(
            staged_enter_plan(),
            vec![
                ComboStep::Down(Key::Enter),
                ComboStep::WaitMs(COMBO_MAIN_RELEASE_GAP_MS),
                ComboStep::Up(Key::Enter),
            ]
        );
    }

    // ── Backend selection ─────────────────────────────────────────────

    #[test]
    fn selects_wayland_only_when_wayland_display_exists() {
        assert_eq!(select_backend(Some("wayland-0")), LinuxBackend::Wayland);
        assert_eq!(select_backend(Some(":1")), LinuxBackend::Wayland);
        assert_eq!(select_backend(Some("")), LinuxBackend::X11);
        assert_eq!(select_backend(None), LinuxBackend::X11);
    }

    #[test]
    fn backend_program_names_are_stable() {
        assert_eq!(LinuxBackend::Wayland.program(), "wtype");
        assert_eq!(LinuxBackend::X11.program(), "xdotool");
    }

    // ── Exact argument construction ───────────────────────────────────

    #[test]
    fn wtype_text_args_use_end_of_options_separator() {
        // `--` MUST precede the text so payloads starting with '-' are typed
        // literally instead of being parsed as wtype flags.
        assert_eq!(
            linux_text_args(LinuxBackend::Wayland, "hello"),
            vec!["--".to_string(), "hello".to_string()],
        );
    }

    #[test]
    fn wtype_text_args_pass_leading_dash_payload_literally() {
        assert_eq!(
            linux_text_args(LinuxBackend::Wayland, "-rf /"),
            vec!["--".to_string(), "-rf /".to_string()],
        );
    }

    #[test]
    fn xdotool_text_args_match_shipped_x11_form() {
        assert_eq!(
            linux_text_args(LinuxBackend::X11, "hi"),
            vec![
                "type".to_string(),
                "--clearmodifiers".to_string(),
                "--delay".to_string(),
                "0".to_string(),
                "--".to_string(),
                "hi".to_string(),
            ],
        );
    }

    // ── Unicode payload ───────────────────────────────────────────────

    #[test]
    fn unicode_payload_preserved_in_args_both_backends() {
        let payload = "🌊 héllo wörld 😀 | godspeed";
        // Payload is passed as a single discrete arg (no shell), byte-for-byte.
        assert_eq!(
            linux_text_args(LinuxBackend::Wayland, payload)
                .last()
                .unwrap(),
            payload,
        );
        assert_eq!(
            linux_text_args(LinuxBackend::X11, payload).last().unwrap(),
            payload,
        );
    }

    // ── Missing executable behavior ───────────────────────────────────

    #[test]
    fn missing_executable_is_graceful_not_panic() {
        // A non-existent program must return false (spawn failed) rather than
        // panicking, so a missing wtype/xdotool never crashes the worker.
        let ok = run_injector(
            "ds4cc-nonexistent-injector-binary-zzz",
            &["--".to_string(), "x".to_string()],
        );
        assert!(!ok, "missing executable must report failure, not spawn");
    }

    // ── Non-zero exit behavior (regression for blocker: Ok(_) => true) ───

    #[test]
    fn run_injector_nonzero_exit_returns_false() {
        // Regression: before the fix, Ok(_) => true swallowed non-zero exit codes.
        // `false` is a standard POSIX program that always exits with status 1.
        // run_injector must now return false so the early-exit guard in
        // send_launcher_text fires and Return is not emitted.
        let result = run_injector("false", &[]);
        assert!(
            !result,
            "`false` exits 1 — run_injector must return false to suppress spurious Return"
        );
    }

    #[test]
    fn text_tool_failure_is_detectable_before_enter() {
        // External text tool failure returns false. In production the injector
        // (`type_text`) is always attempted first; this is the fallback path.
        assert!(
            !run_injector(
                "false",
                &linux_text_args(LinuxBackend::Wayland, "test payload")
            ),
            "failed text tool must report false so caller can skip or fall back"
        );
    }

    // ── Queue preservation ────────────────────────────────────────────

    #[test]
    fn fifo_queue_preserves_order_and_payloads() {
        // Simulate the bounded FIFO worker draining queued LauncherText actions:
        // argv construction is pure, so a batch maps 1:1 in order with no reorder,
        // drop, or payload mutation.
        let queued = [("first", false), ("séçond 🎮", true), ("-third", false)];
        let built: Vec<Vec<String>> = queued
            .iter()
            .map(|(t, _)| linux_text_args(LinuxBackend::Wayland, t))
            .collect();
        assert_eq!(built.len(), queued.len(), "no queued action dropped");
        for (built_args, (text, _)) in built.iter().zip(queued.iter()) {
            assert_eq!(
                built_args.last().unwrap(),
                text,
                "payload preserved in order"
            );
        }
    }
}

// ── Tests ────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::TouchPoint;

    fn input_with(f: impl FnOnce(&mut UnifiedInput)) -> UnifiedInput {
        let mut input = UnifiedInput::default();
        f(&mut input);
        input
    }

    fn cfg_with(field: &str, value: &str) -> crate::config::Config {
        let mut cfg = crate::config::Config::default();
        match field {
            "cross" => cfg.buttons.cross = value.into(),
            "circle" => cfg.buttons.circle = value.into(),
            "l1" => cfg.buttons.l1 = value.into(),
            "l2_full" => cfg.buttons.l2_full = value.into(),
            "ps" => cfg.buttons.ps = value.into(),
            "mute" => cfg.buttons.mute = value.into(),
            _ => panic!("unsupported test button {field}"),
        }
        cfg
    }

    fn mapper_for(field: &str, value: &str) -> MapperState {
        MapperState::new(
            &cfg_with(field, value),
            &Detected::default(),
            Arc::new(AtomicBool::new(true)),
        )
    }

    fn press(mapper: &mut MapperState) -> Vec<Action> {
        mapper.update(&input_with(|i| i.buttons.cross = true))
    }

    fn mapped_grammar(value: &str) -> Option<ResolvedAction> {
        resolve_grammar(value)
    }

    #[test]
    fn all_new_grammar_prefixes_resolve() {
        assert!(matches!(
            mapped_grammar("text:hello world"),
            Some(ResolvedAction::Fire(Action::LauncherText { text, enter: false }))
                if text == "hello world"
        ));
        assert!(matches!(
            mapped_grammar("line:hello"),
            Some(ResolvedAction::Fire(Action::LauncherText {
                enter: true,
                ..
            }))
        ));
        assert!(matches!(
            mapped_grammar("hold:ctrl+shift+b"),
            Some(ResolvedAction::Hold(Hold::Keys(keys)))
                if keys == vec![Key::Ctrl, Key::Shift, Key::Char('b')]
        ));
        assert!(matches!(
            mapped_grammar("hold:mouse:right"),
            Some(ResolvedAction::Hold(Hold::Mouse(MouseButton::Right)))
        ));
        assert!(matches!(
            mapped_grammar("repeat:pageup"),
            Some(ResolvedAction::Repeat(keys)) if keys == vec![Key::PageUp]
        ));
        assert!(matches!(
            mapped_grammar("seq:C-b n"),
            Some(ResolvedAction::Fire(Action::KeySequence(seq)))
                if seq == vec![vec![Key::Ctrl, Key::Char('b')], vec![Key::Char('n')]]
        ));
        assert!(matches!(
            mapped_grammar("exec:notify-send 'hello world'"),
            Some(ResolvedAction::Fire(Action::Exec(argv)))
                if argv == ["notify-send", "hello world"]
        ));
        assert!(matches!(
            mapped_grammar("sh:echo hi | wc -c"),
            Some(ResolvedAction::Fire(Action::Shell(command))) if command == "echo hi | wc -c"
        ));
        assert!(matches!(
            mapped_grammar("hypr:workspace 3"),
            Some(ResolvedAction::Fire(Action::Hypr(args))) if args == ["workspace", "3"]
        ));
        assert!(matches!(
            mapped_grammar("tmux:new-window -c '~/code dir'"),
            Some(ResolvedAction::Fire(Action::Tmux(args)))
                if args == ["new-window", "-c", "~/code dir"]
        ));
        assert!(matches!(
            mapped_grammar("mouse:middle"),
            Some(ResolvedAction::Click(MouseButton::Middle))
        ));
        assert!(matches!(
            mapped_grammar("rumble:0,96,60"),
            Some(ResolvedAction::Fire(Action::Rumble {
                left: 0,
                right: 96,
                ms: 60
            }))
        ));
        assert!(matches!(
            mapped_grammar("profile:prev"),
            Some(ResolvedAction::Profile(ProfileChange::Previous))
        ));
        assert!(matches!(
            mapped_grammar("profile:5"),
            Some(ResolvedAction::Profile(ProfileChange::Select(5)))
        ));
        assert!(matches!(
            mapped_grammar("mic:toggle"),
            Some(ResolvedAction::Fire(Action::Mic))
        ));
    }

    #[test]
    fn bare_combo_and_chord_sequence_share_key_parser() {
        assert!(matches!(
            mapped_grammar("home"),
            Some(ResolvedAction::Fire(Action::KeyCombo(keys))) if keys == [Key::Home]
        ));
        assert!(matches!(
            mapped_grammar("C-b"),
            Some(ResolvedAction::Fire(Action::KeyCombo(keys)))
                if keys == [Key::Ctrl, Key::Char('b')]
        ));
        assert!(matches!(
            mapped_grammar("&"),
            Some(ResolvedAction::Fire(Action::KeyCombo(keys)))
                if keys == [Key::Shift, Key::Char('7')]
        ));
        assert!(matches!(
            mapped_grammar("ctrl+x ctrl+k"),
            Some(ResolvedAction::Fire(Action::KeySequence(seq)))
                if seq == [vec![Key::Ctrl, Key::Char('x')], vec![Key::Ctrl, Key::Char('k')]]
        ));
        assert!(mapped_grammar("seq:not-a-key").is_none());
        assert!(mapped_grammar("rumble:256,0,10").is_none());
    }

    #[test]
    fn legacy_resolution_precedes_new_grammar() {
        // A configured launcher still wins over treating the same string as argv.
        let mut cfg = cfg_with("cross", "launcher:hello");
        cfg.launchers.insert(
            "hello".into(),
            LauncherAction {
                text: "hello".into(),
                enter: true,
            },
        );
        let mut mapper =
            MapperState::new(&cfg, &Detected::default(), Arc::new(AtomicBool::new(true)));
        assert!(matches!(
            press(&mut mapper).as_slice(),
            [Action::LauncherText { text, enter: true }] if text == "hello"
        ));
    }

    #[test]
    fn hold_key_and_mouse_release_exactly_once() {
        let mut mapper = mapper_for("circle", "hold:ctrl+super");
        let down = mapper.update(&input_with(|i| i.buttons.circle = true));
        assert_eq!(down, vec![Action::KeyDown(vec![Key::Ctrl, Key::Super])]);
        assert!(
            mapper
                .update(&input_with(|i| i.buttons.circle = true))
                .is_empty()
        );
        let up = mapper.update(&UnifiedInput::default());
        assert_eq!(up, vec![Action::KeyUp(vec![Key::Ctrl, Key::Super])]);
        assert!(up[0].is_safety_release());
        assert!(mapper.update(&UnifiedInput::default()).is_empty());

        let mut mapper = mapper_for("circle", "hold:mouse:middle");
        assert_eq!(
            mapper.update(&input_with(|i| i.buttons.circle = true)),
            vec![Action::MouseButton {
                button: MouseButton::Middle,
                pressed: true
            }]
        );
        let up = mapper.update(&UnifiedInput::default());
        assert_eq!(
            up,
            vec![Action::MouseButton {
                button: MouseButton::Middle,
                pressed: false
            }]
        );
        assert!(up[0].is_safety_release());
    }

    #[test]
    fn click_emits_down_up_in_order() {
        let mut mapper = mapper_for("circle", "mouse:right");
        assert_eq!(
            mapper.update(&input_with(|i| i.buttons.circle = true)),
            vec![
                Action::MouseButton {
                    button: MouseButton::Right,
                    pressed: true
                },
                Action::MouseButton {
                    button: MouseButton::Right,
                    pressed: false
                },
            ]
        );
    }

    #[test]
    fn repeat_has_two_frame_confirm_then_rate_limit() {
        let mut mapper = mapper_for("circle", "repeat:tab");
        let held = input_with(|i| i.buttons.circle = true);
        assert!(mapper.update(&held).is_empty(), "first frame confirms");
        assert_eq!(mapper.update(&held), vec![Action::KeyCombo(vec![Key::Tab])]);
        assert!(mapper.update(&held).is_empty(), "inside 300 ms delay");
        let slot = &mut mapper.slots[Control::Circle.index()].repeat_timer;
        slot.pressed_at = Some(Instant::now() - std::time::Duration::from_millis(301));
        slot.last_fired = slot.pressed_at;
        assert_eq!(mapper.update(&held), vec![Action::KeyCombo(vec![Key::Tab])]);
        let slot = &mut mapper.slots[Control::Circle.index()].repeat_timer;
        slot.pressed_at = Some(Instant::now() - std::time::Duration::from_millis(301));
        slot.last_fired = Some(Instant::now() - std::time::Duration::from_millis(101));
        assert_eq!(mapper.update(&held), vec![Action::KeyCombo(vec![Key::Tab])]);
    }

    #[test]
    fn default_l2_and_dpad_are_exact_legacy_mappings() {
        let mut mapper = MapperState::default();
        assert_eq!(
            mapper.update(&input_with(|i| i.buttons.l2 = true)),
            vec![Action::KeyDown(vec![Key::Ctrl, Key::Super])]
        );
        assert_eq!(
            mapper.update(&UnifiedInput::default()),
            vec![Action::KeyUp(vec![Key::Ctrl, Key::Super])]
        );

        let up = input_with(|i| i.buttons.dpad = DPad::Up);
        assert!(mapper.update(&up).is_empty());
        assert_eq!(mapper.update(&up), vec![Action::KeyCombo(vec![Key::Up])]);
        assert!(mapper.needs_tick(&up), "holding D-pad requires frames");
        assert!(mapper.update(&UnifiedInput::default()).is_empty());

        let left = input_with(|i| i.buttons.dpad = DPad::Left);
        assert!(mapper.update(&left).is_empty());
        assert_eq!(
            mapper.update(&left),
            vec![Action::KeyCombo(vec![Key::Left])]
        );

        let cfg = crate::config::Config::default();
        assert_eq!(cfg.buttons.l2, "hold:ctrl+super");
        assert_eq!(cfg.buttons.ps, "profile:next");
        assert_eq!(cfg.buttons.dpad_up, "repeat:up");
        assert_eq!(cfg.buttons.dpad_down, "repeat:down");
        assert_eq!(cfg.buttons.dpad_left, "repeat:left");
        assert_eq!(cfg.buttons.dpad_right, "repeat:right");
        assert_eq!(cfg.buttons.mute, "");
        assert_eq!(cfg.buttons.l2_full, "");
        assert_eq!(cfg.buttons.r2_full, "");
    }

    #[test]
    fn analog_full_trigger_uses_250_230_hysteresis() {
        let mut mapper = mapper_for("l2_full", "enter");
        let at = |value| {
            input_with(|i| {
                i.l2_analog = value;
            })
        };
        assert!(mapper.update(&at(249)).is_empty());
        assert_eq!(
            mapper.update(&at(250)),
            vec![Action::KeyCombo(vec![Key::Enter])]
        );
        assert!(
            mapper.update(&at(230)).is_empty(),
            "still inside hysteresis"
        );
        assert!(mapper.update(&at(249)).is_empty());
        assert!(mapper.update(&at(229)).is_empty(), "released below 230");
        assert_eq!(
            mapper.update(&at(250)),
            vec![Action::KeyCombo(vec![Key::Enter])]
        );
    }

    #[test]
    fn five_profiles_cycle_with_correct_leds_and_lightbar() {
        let mut cfg = cfg_with("ps", "profile:next");
        cfg.profiles = 5;
        cfg.profile_lightbar = vec![[1, 2, 3], [4, 5, 6], [7, 8, 9], [10, 11, 12], [13, 14, 15]];
        let mut mapper =
            MapperState::new(&cfg, &Detected::default(), Arc::new(AtomicBool::new(true)));
        assert_eq!(mapper.profile_count(), 5);
        for expected in 0..5 {
            assert_eq!(mapper.profile().0, expected);
            assert_eq!(
                mapper.profile_led_mask(),
                PROFILE_PLAYER_LEDS[expected as usize]
            );
            assert_eq!(mapper.lightbar(), cfg.profile_lightbar[expected as usize]);
            assert!(
                mapper
                    .update(&input_with(|i| i.buttons.ps = true))
                    .is_empty()
            );
            let _ = mapper.update(&UnifiedInput::default());
        }
        assert_eq!(mapper.profile().0, 0);
        assert_eq!(PROFILE_PLAYER_LEDS, [0x04, 0x0A, 0x1B, 0x1F, 0x15]);

        cfg.profile_lightbar.truncate(2);
        let mut mapper =
            MapperState::new(&cfg, &Detected::default(), Arc::new(AtomicBool::new(true)));
        mapper.set_profile(2);
        assert_eq!(
            mapper.lightbar(),
            [cfg.lightbar.r, cfg.lightbar.g, cfg.lightbar.b]
        );
        mapper.set_profile(4);
        assert_eq!(mapper.profile().0, 4);
        mapper.set_profile(5);
        assert_eq!(mapper.profile().0, 4, "out-of-range selection ignored");
    }

    #[test]
    fn profile_grammar_cycles_selection_and_optional_rumble() {
        let mut cfg = cfg_with("cross", "profile:5");
        cfg.profiles = 5;
        cfg.rumble.on_profile_switch = true;
        let mut mapper =
            MapperState::new(&cfg, &Detected::default(), Arc::new(AtomicBool::new(true)));
        assert_eq!(
            press(&mut mapper),
            vec![Action::Rumble {
                left: 0,
                right: 96,
                ms: 60
            }]
        );
        assert_eq!(mapper.profile().0, 4);
        let _ = mapper.update(&UnifiedInput::default());
        cfg.buttons.cross = "profile:prev".into();
        let mut mapper =
            MapperState::new(&cfg, &Detected::default(), Arc::new(AtomicBool::new(true)));
        let _ = press(&mut mapper);
        assert_eq!(mapper.profile().0, 4);
        assert_eq!(PROFILE_PLAYER_LEDS[4], 0x15);

        let mut mapper =
            MapperState::new(&cfg, &Detected::default(), Arc::new(AtomicBool::new(true)));
        mapper.set_profile(1);
        assert_eq!(
            mapper.update(&UnifiedInput::default()),
            vec![Action::Rumble {
                left: 0,
                right: 96,
                ms: 60
            }]
        );
        assert!(mapper.update(&UnifiedInput::default()).is_empty());
    }

    #[test]
    fn mouse_and_scroll_actions_merge_without_touching_keys() {
        let mut motion = Action::MouseMove { dx: 1, dy: -2 };
        assert!(motion.try_merge(&Action::MouseMove { dx: 3, dy: 4 }));
        assert_eq!(motion, Action::MouseMove { dx: 4, dy: 2 });
        let mut scroll = Action::Scroll {
            horizontal: 0,
            vertical: 120,
        };
        assert!(scroll.try_merge(&Action::Scroll {
            horizontal: 5,
            vertical: 120
        }));
        assert_eq!(
            scroll,
            Action::Scroll {
                horizontal: 5,
                vertical: 240
            }
        );
        assert!(!motion.try_merge(&scroll));
        assert!(!scroll.try_merge(&Action::KeyCombo(vec![Key::Enter])));
    }

    #[test]
    fn needs_tick_tracks_sticks_repeat_and_gyro_only() {
        let mut mapper = MapperState::default();
        assert!(!mapper.needs_tick(&UnifiedInput::default()));
        mapper.update(&input_with(|i| i.right_stick = (200, 128)));
        assert!(mapper.needs_tick(&input_with(|i| i.right_stick = (200, 128))));
        mapper.mouse_stick_active.store(true, Ordering::Relaxed);
        assert!(!mapper.needs_tick(&input_with(|i| i.left_stick = (130, 128))));
        assert!(mapper.needs_tick(&input_with(|i| i.left_stick = (200, 128))));

        let mut mapper = mapper_for("cross", "repeat:tab");
        let held = input_with(|i| i.buttons.cross = true);
        let _ = mapper.update(&held);
        assert!(
            mapper.needs_tick(&held),
            "pending repeat needs second frame"
        );
        let _ = mapper.update(&UnifiedInput::default());
        assert!(!mapper.needs_tick(&UnifiedInput::default()));

        let mut cfg = crate::config::Config::default();
        cfg.gyro.enabled = true;
        let mut mapper =
            MapperState::new(&cfg, &Detected::default(), Arc::new(AtomicBool::new(true)));
        assert!(mapper.gyro_configured());
        assert!(!mapper.needs_tick(&UnifiedInput::default()));
        assert!(!mapper.needs_tick(&input_with(|i| i.gyro = Some([0.0, 0.0, 0.0]))));
        assert!(mapper.needs_tick(&input_with(|i| i.gyro = Some([0.0, 20.0, 0.0]))));
        mapper.set_gyro_enabled(false);
        assert!(!mapper.needs_tick(&input_with(|i| i.gyro = Some([0.0, 20.0, 0.0]))));
    }

    #[test]
    fn touchpad_handoff_starts_fresh_without_jump() {
        let mut mapper = MapperState::default();
        mapper.clear_touchpad_maps();
        let touch = |slot0: Option<(u16, u16)>, slot1: Option<(u16, u16)>| {
            input_with(|i| {
                i.touchpad[0] = slot0.map_or(TouchPoint::default(), |(x, y)| TouchPoint {
                    active: true,
                    x,
                    y,
                });
                i.touchpad[1] = slot1.map_or(TouchPoint::default(), |(x, y)| TouchPoint {
                    active: true,
                    x,
                    y,
                });
            })
        };
        let _ = mapper.update(&touch(Some((100, 100)), None));
        assert!(
            mapper
                .update(&touch(Some((110, 100)), None))
                .iter()
                .any(|a| matches!(a, Action::MouseMove { dx, .. } if *dx > 0))
        );
        // Slot 0 lifts while slot 1 carries the continuing finger: first
        // frame on slot 1 is a fresh contact, not a jump from slot 0.
        let handoff = mapper.update(&touch(None, Some((900, 500))));
        assert!(
            !handoff
                .iter()
                .any(|a| matches!(a, Action::MouseMove { .. }))
        );
        assert!(
            mapper
                .update(&touch(None, Some((910, 500))))
                .iter()
                .any(|a| matches!(a, Action::MouseMove { dx, .. } if *dx > 0))
        );
        assert_eq!(mapper.prev_touch.map(|contact| contact.0), Some(1));
        // A second finger landing in the lower slot must not steal tracking
        // from the contact this gesture has been following.
        let both = mapper.update(&touch(Some((800, 400)), Some((920, 500))));
        assert!(
            both.iter()
                .any(|a| matches!(a, Action::MouseMove { dx, .. } if *dx > 0))
        );
        assert_eq!(mapper.prev_touch.map(|contact| contact.0), Some(1));
    }

    #[test]
    fn touchpad_click_suppresses_press_frame_and_two_after() {
        let mut mapper = MapperState::default();
        mapper.clear_touchpad_maps();
        let frame = |x: u16, click: bool| {
            input_with(|i| {
                i.buttons.touchpad = click;
                i.touchpad[0] = TouchPoint {
                    active: true,
                    x,
                    y: 300,
                };
            })
        };
        let moved = |actions: &[Action]| {
            actions
                .iter()
                .any(|a| matches!(a, Action::MouseMove { .. }))
        };
        let _ = mapper.update(&frame(500, false));
        assert!(!moved(&mapper.update(&frame(510, true))));
        assert!(!moved(&mapper.update(&frame(520, false))));
        assert!(!moved(&mapper.update(&frame(530, false))));
        assert!(moved(&mapper.update(&frame(540, false))));
    }

    #[test]
    fn touchpad_toggle_starts_a_fresh_gesture_without_jump() {
        let mut mapper = MapperState::default();
        mapper.clear_touchpad_maps();
        let first = input_with(|i| {
            i.touchpad[0] = TouchPoint {
                active: true,
                x: 500,
                y: 300,
            }
        });
        let _ = mapper.update(&first);
        mapper.set_touchpad_enabled(true);
        let second = input_with(|i| {
            i.touchpad[0] = TouchPoint {
                active: true,
                x: 510,
                y: 300,
            }
        });
        // Explicitly toggling does clear the tracked position: next contact is
        // a fresh gesture and must not jump. This replaces the stale WM test.
        assert!(
            !mapper
                .update(&second)
                .iter()
                .any(|a| matches!(a, Action::MouseMove { .. }))
        );
        assert_eq!(mapper.prev_touch, Some((0, 510, 300)));
    }

    #[test]
    fn gyro_dead_zone_and_real_time_integration() {
        let mut cfg = crate::config::Config::default();
        cfg.gyro.enabled = true;
        cfg.gyro.sensitivity = 10.0;
        cfg.gyro.dead_zone = 2.0;
        let mut mapper =
            MapperState::new(&cfg, &Detected::default(), Arc::new(AtomicBool::new(true)));
        mapper.gyro_last = Some(Instant::now() - std::time::Duration::from_millis(100));
        let moving = input_with(|i| i.gyro = Some([0.0, -10.0, 0.0]));
        assert!(mapper.gyro_active(&moving));
        assert!(mapper.needs_tick(&moving));
        let actions = mapper.update(&moving);
        assert!(
            actions
                .iter()
                .any(|a| matches!(a, Action::MouseMove { dx, .. } if *dx == 10)),
            "negative yaw must move right: {actions:?}"
        );
        mapper.gyro_last = Some(Instant::now() - std::time::Duration::from_millis(100));
        let still = input_with(|i| i.gyro = Some([0.0, 1.0, 0.0]));
        assert!(
            !mapper
                .update(&still)
                .iter()
                .any(|a| matches!(a, Action::MouseMove { .. }))
        );
        assert!(!mapper.needs_tick(&UnifiedInput::default()));
    }

    #[test]
    fn gyro_activation_button_and_inversion() {
        let mut cfg = crate::config::Config::default();
        cfg.gyro.enabled = true;
        cfg.gyro.activate = "r1".into();
        cfg.gyro.invert_x = true;
        cfg.gyro.sensitivity = 10.0;
        let mut mapper =
            MapperState::new(&cfg, &Detected::default(), Arc::new(AtomicBool::new(true)));
        let inactive = input_with(|i| i.gyro = Some([0.0, -10.0, 0.0]));
        assert!(!mapper.gyro_active(&inactive));
        assert!(!mapper.needs_tick(&inactive));
        let active = input_with(|i| {
            i.buttons.r1 = true;
            i.gyro = Some([0.0, -10.0, 0.0]);
        });
        assert!(mapper.gyro_active(&active));
        mapper.gyro_last = Some(Instant::now() - std::time::Duration::from_millis(100));
        assert!(
            mapper
                .update(&active)
                .iter()
                .any(|a| matches!(a, Action::MouseMove { dx, .. } if *dx < 0))
        );
    }

    #[test]
    fn force_release_covers_keyboard_mouse_and_repeat_state() {
        let mut cfg = crate::config::Config::default();
        cfg.buttons.circle = "hold:mouse:right".into();
        cfg.buttons.cross = "repeat:tab".into();
        let mut mapper =
            MapperState::new(&cfg, &Detected::default(), Arc::new(AtomicBool::new(true)));
        let held = input_with(|i| {
            i.buttons.l2 = true;
            i.buttons.circle = true;
            i.buttons.cross = true;
        });
        let _ = mapper.update(&held);
        let _ = mapper.update(&held);
        let released = mapper.force_release_holds();
        assert_eq!(
            released,
            vec![
                Action::KeyUp(vec![Key::Ctrl, Key::Super]),
                Action::MouseButton {
                    button: MouseButton::Right,
                    pressed: false
                },
            ]
        );
        assert!(released.iter().all(Action::is_safety_release));
        assert!(mapper.force_release_holds().is_empty());
    }

    #[test]
    fn staged_combo_and_enter_timing_are_unchanged() {
        assert_eq!(
            staged_combo_plan(&[Key::Ctrl, Key::Char('n')]),
            vec![
                ComboStep::Down(Key::Ctrl),
                ComboStep::Down(Key::Char('n')),
                ComboStep::WaitMs(19),
                ComboStep::Up(Key::Ctrl),
                ComboStep::Up(Key::Char('n')),
            ]
        );
        assert_eq!(
            staged_enter_plan(),
            vec![
                ComboStep::Down(Key::Enter),
                ComboStep::WaitMs(10),
                ComboStep::Up(Key::Enter),
            ]
        );
        assert_eq!(ENTER_DELAY_MS, 16);
    }
}
