//! Linux input injection via evdev/uinput.
//!
//! One virtual device, `ds4cc-virtual-input`, carries the complete evdev
//! keyboard range, three mouse buttons, relative pointer axes, and both
//! low-resolution and high-resolution wheels. Characters are lowered through
//! the active xkb layout, with the legacy US table as a fallback.
//!
//! Combo semantics mirror the legacy Windows SendInput ordering: press keys
//! in order, release in reverse, SYN after each phase. Holds (d-pad repeat)
//! use `key_down`/`key_up` without auto-release. Physical key presses are
//! refcounted, so temporary Shift/AltGr used by a character never releases an
//! explicitly held modifier.
//!
//! Scroll uses Windows wheel-delta units (120/notch, positive = up/right).
//! Every delta is emitted on REL_*WHEEL_HI_RES; an independent remainder
//! accumulator emits accumulated /120 notches on REL_*WHEEL for legacy
//! clients. Sub-notch deltas therefore remain visible to smooth-scroll
//! clients without producing phantom legacy notches.
//!
//! Never panics: a missing/unwritable /dev/uinput yields
//! [`InjectError::UinputUnavailable`] and every emit failure is logged.

use std::collections::HashMap;

use evdev::{AttributeSet, EventType, InputEvent, KeyCode, RelativeAxisCode};

use super::keymap::{ActiveKeymap, CharMap, Mods};
use crate::keys::Key;
use crate::platform::{InjectError, Injector, MouseButton};

/// Windows wheel delta for one notch; the mapper emits multiples of this.
const WHEEL_DELTA: i64 = 120;

const UINPUT_REMEDIATION: &str = "run: sudo modprobe uinput; \
    install packaging/linux/99-ds4cc.rules (udev); \
    add your user to the 'uinput' group; re-login";

/// Every keyboard-range key known to evdev, including ISO 102nd, ABNT Ro,
/// Compose, F13–F24, media/browser keys and mic mute. Reserved holes in the
/// contiguous range are harmless capability bits and keep this table total as
/// `Key` grows. Mouse buttons live in their separate evdev range.
fn full_key_set() -> AttributeSet<KeyCode> {
    let mut keys = AttributeSet::<KeyCode>::new();
    for raw in KeyCode::KEY_ESC.0..=KeyCode::KEY_MICMUTE.0 {
        keys.insert(KeyCode::new(raw));
    }
    // KEY_CLEAR (0x163) lives above the legacy keyboard range but is part of
    // the portable `Key` domain.
    keys.insert(KeyCode::KEY_CLEAR);
    keys.insert(KeyCode::BTN_LEFT);
    keys.insert(KeyCode::BTN_RIGHT);
    keys.insert(KeyCode::BTN_MIDDLE);
    keys
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ResolvedKey {
    code: KeyCode,
    mods: Mods,
}

fn lower_key(map: &CharMap, key: Key) -> Option<ResolvedKey> {
    if let Key::Char(c) = key {
        if let Some((code, mods)) = map.get(c) {
            return Some(ResolvedKey { code, mods });
        }
    }

    let code = key.to_evdev();
    if code == KeyCode::KEY_RESERVED {
        return None;
    }
    Some(ResolvedKey {
        code,
        mods: Mods {
            shift: matches!(key, Key::Char(_)) && key.needs_shift(),
            altgr: false,
        },
    })
}

/// Pure event planner. `held` counts logical presses per physical key; only
/// zero→one and one→zero transitions produce key events. Unmatched releases
/// are still emitted as safety releases.
#[derive(Default)]
struct EventPlanner {
    held: HashMap<KeyCode, u32>,
}

impl EventPlanner {
    fn press_code(&mut self, code: KeyCode, out: &mut Vec<InputEvent>) {
        let count = self.held.entry(code).or_insert(0);
        *count = count.saturating_add(1);
        if *count == 1 {
            out.push(key_event(code, 1));
        }
    }

    fn release_code(&mut self, code: KeyCode, out: &mut Vec<InputEvent>) {
        match self.held.get_mut(&code) {
            Some(count) if *count > 1 => *count -= 1,
            Some(_) => {
                self.held.remove(&code);
                out.push(key_event(code, 0));
            }
            None => out.push(key_event(code, 0)),
        }
    }

    fn press_resolved(&mut self, key: ResolvedKey, out: &mut Vec<InputEvent>) {
        if key.mods.shift {
            self.press_code(KeyCode::KEY_LEFTSHIFT, out);
        }
        if key.mods.altgr {
            self.press_code(KeyCode::KEY_RIGHTALT, out);
        }
        self.press_code(key.code, out);
    }

    fn release_resolved(&mut self, key: ResolvedKey, out: &mut Vec<InputEvent>) {
        self.release_code(key.code, out);
        if key.mods.altgr {
            self.release_code(KeyCode::KEY_RIGHTALT, out);
        }
        if key.mods.shift {
            self.release_code(KeyCode::KEY_LEFTSHIFT, out);
        }
    }

    fn key_down(&mut self, map: &CharMap, key: Key) -> Vec<InputEvent> {
        let mut out = Vec::with_capacity(5);
        if let Some(key) = lower_key(map, key) {
            self.press_resolved(key, &mut out);
        } else {
            log::warn!("inject: no active-layout or US key for {key:?}; skipped");
        }
        out.push(syn_event());
        out
    }

    fn key_up(&mut self, map: &CharMap, key: Key) -> Vec<InputEvent> {
        let mut out = Vec::with_capacity(5);
        if let Some(key) = lower_key(map, key) {
            self.release_resolved(key, &mut out);
        }
        out.push(syn_event());
        out
    }

    fn combo(&mut self, map: &CharMap, keys: &[Key]) -> Vec<InputEvent> {
        if keys.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(keys.len() * 2 + 5);
        for &key in keys {
            if let Some(key) = lower_key(map, key) {
                self.press_resolved(key, &mut out);
            } else {
                log::warn!("inject: no active-layout or US key for {key:?}; skipped");
            }
        }
        for &key in keys.iter().rev() {
            if let Some(key) = lower_key(map, key) {
                self.release_resolved(key, &mut out);
            }
        }
        out.push(syn_event());
        out
    }

    fn code_down(&mut self, code: KeyCode) -> Vec<InputEvent> {
        let mut out = Vec::with_capacity(2);
        self.press_code(code, &mut out);
        out.push(syn_event());
        out
    }

    fn code_up(&mut self, code: KeyCode) -> Vec<InputEvent> {
        let mut out = Vec::with_capacity(2);
        self.release_code(code, &mut out);
        out.push(syn_event());
        out
    }

    fn click(&mut self, code: KeyCode) -> Vec<InputEvent> {
        let mut out = Vec::with_capacity(3);
        self.press_code(code, &mut out);
        self.release_code(code, &mut out);
        out.push(syn_event());
        out
    }

    /// Plan one independent SYN-terminated frame per character. The preflight
    /// pass makes an unmappable character atomic: no events and no refcount
    /// changes are produced for any part of the string.
    fn text_frames(&mut self, map: &CharMap, text: &str) -> Option<Vec<Vec<InputEvent>>> {
        if !text.chars().all(|c| lower_key(map, Key::Char(c)).is_some()) {
            return None;
        }
        let mut frames = Vec::new();
        for c in text.chars() {
            let Some(key) = lower_key(map, Key::Char(c)) else {
                return None;
            };
            let mut out = Vec::with_capacity(8);
            self.press_resolved(key, &mut out);
            self.release_resolved(key, &mut out);
            out.push(syn_event());
            frames.push(out);
        }
        Some(frames)
    }
}

/// evdev/uinput-backed [`Injector`].
pub struct UinputInjector {
    dev: evdev::uinput::VirtualDevice,
    keymap: ActiveKeymap,
    planner: EventPlanner,
    /// Remainder accumulators converting Windows wheel deltas to clicks.
    vwheel_acc: i64,
    hwheel_acc: i64,
}

impl UinputInjector {
    pub fn new() -> Result<Self, InjectError> {
        let keys = full_key_set();
        let mut rel = AttributeSet::<RelativeAxisCode>::new();
        rel.insert(RelativeAxisCode::REL_X);
        rel.insert(RelativeAxisCode::REL_Y);
        rel.insert(RelativeAxisCode::REL_WHEEL);
        rel.insert(RelativeAxisCode::REL_HWHEEL);
        rel.insert(RelativeAxisCode::REL_WHEEL_HI_RES);
        rel.insert(RelativeAxisCode::REL_HWHEEL_HI_RES);

        // VirtualDevice::builder() == VirtualDeviceBuilder::new() (non-deprecated).
        let dev = evdev::uinput::VirtualDevice::builder()
            .map_err(|e| uinput_unavailable("open /dev/uinput", e))?
            .name("ds4cc-virtual-input")
            .with_keys(&keys)
            .map_err(|e| uinput_unavailable("configure keys", e))?
            .with_relative_axes(&rel)
            .map_err(|e| uinput_unavailable("configure relative axes", e))?
            .build()
            .map_err(|e| uinput_unavailable("create virtual device", e))?;

        Ok(Self {
            dev,
            keymap: ActiveKeymap::new(),
            planner: EventPlanner::default(),
            vwheel_acc: 0,
            hwheel_acc: 0,
        })
    }

    /// Re-detect and compile the active keyboard layout. Capabilities already
    /// cover every evdev keyboard key, so the virtual device stays alive.
    pub fn reload(&mut self) {
        self.keymap.reload();
    }

    /// Convert one axis of Windows wheel delta to whole clicks, keeping the
    /// remainder so slow scrolling doesn't starve.
    fn delta_to_clicks(acc: &mut i64, delta: i32) -> i32 {
        *acc += i64::from(delta);
        let clicks = *acc / WHEEL_DELTA;
        *acc -= clicks * WHEEL_DELTA;
        clicks as i32
    }

    /// Pure planners include SYN so tests can assert complete frames. evdev's
    /// `VirtualDevice::emit` appends SYN itself, so strip our marker before
    /// handing it the payload; every wire write still ends in exactly one SYN.
    fn emit(&mut self, events: &[InputEvent]) {
        let payload = match events.last() {
            Some(event)
                if event.event_type() == EventType::SYNCHRONIZATION
                    && event.code() == 0
                    && event.value() == 0 =>
            {
                &events[..events.len() - 1]
            }
            _ => events,
        };
        if payload.is_empty() {
            return;
        }
        if let Err(e) = self.dev.emit(payload) {
            log::warn!("inject: uinput emit failed: {e}");
        }
    }

    fn wheel_events(&mut self, vertical: i32, horizontal: i32) -> Vec<InputEvent> {
        plan_wheel(
            &mut self.vwheel_acc,
            &mut self.hwheel_acc,
            vertical,
            horizontal,
        )
    }
}

fn plan_wheel(vacc: &mut i64, hacc: &mut i64, vertical: i32, horizontal: i32) -> Vec<InputEvent> {
    let vclicks = UinputInjector::delta_to_clicks(vacc, vertical);
    let hclicks = UinputInjector::delta_to_clicks(hacc, horizontal);
    if vertical == 0 && horizontal == 0 {
        return Vec::new();
    }
    let mut events = Vec::with_capacity(5);
    if vertical != 0 {
        events.push(rel_event(RelativeAxisCode::REL_WHEEL_HI_RES, vertical));
    }
    if vclicks != 0 {
        events.push(rel_event(RelativeAxisCode::REL_WHEEL, vclicks));
    }
    if horizontal != 0 {
        events.push(rel_event(RelativeAxisCode::REL_HWHEEL_HI_RES, horizontal));
    }
    if hclicks != 0 {
        events.push(rel_event(RelativeAxisCode::REL_HWHEEL, hclicks));
    }
    events.push(syn_event());
    events
}

impl Injector for UinputInjector {
    /// Press in order, release in reverse, SYN after the batch (legacy
    /// SendInput combo ordering: modifiers held, main key tapped).
    fn combo(&mut self, keys: &[Key]) {
        let events = self.planner.combo(self.keymap.map(), keys);
        self.emit(&events);
    }

    fn key_down(&mut self, key: Key) {
        let events = self.planner.key_down(self.keymap.map(), key);
        self.emit(&events);
    }

    fn key_up(&mut self, key: Key) {
        let events = self.planner.key_up(self.keymap.map(), key);
        self.emit(&events);
    }

    fn mouse_rel(&mut self, dx: i32, dy: i32) {
        if dx == 0 && dy == 0 {
            return;
        }
        let events = [
            rel_event(RelativeAxisCode::REL_X, dx),
            rel_event(RelativeAxisCode::REL_Y, dy),
            syn_event(),
        ];
        self.emit(&events);
    }

    fn wheel(&mut self, vertical: i32, horizontal: i32) {
        let events = self.wheel_events(vertical, horizontal);
        self.emit(&events);
    }

    fn click(&mut self) {
        let events = self.planner.click(KeyCode::BTN_LEFT);
        self.emit(&events);
    }

    fn mouse_button(&mut self, button: MouseButton, pressed: bool) {
        let code = match button {
            MouseButton::Left => KeyCode::BTN_LEFT,
            MouseButton::Right => KeyCode::BTN_RIGHT,
            MouseButton::Middle => KeyCode::BTN_MIDDLE,
        };
        let events = if pressed {
            self.planner.code_down(code)
        } else {
            self.planner.code_up(code)
        };
        self.emit(&events);
    }

    /// Type literal text on this same virtual keyboard, with one SYN per
    /// character. No Enter is added automatically; an explicit `\n` in `text`
    /// is lowered to KEY_ENTER. If any character is unmappable, return false
    /// before emitting any events so the caller can use its Unicode fallback.
    fn type_text(&mut self, text: &str) -> bool {
        let Some(frames) = self.planner.text_frames(self.keymap.map(), text) else {
            return false;
        };
        for events in frames {
            self.emit(&events);
        }
        true
    }
}

fn key_event(code: KeyCode, value: i32) -> InputEvent {
    InputEvent::new(EventType::KEY.0, code.0, value)
}

fn rel_event(code: RelativeAxisCode, value: i32) -> InputEvent {
    InputEvent::new(EventType::RELATIVE.0, code.0, value)
}

fn syn_event() -> InputEvent {
    InputEvent::new(EventType::SYNCHRONIZATION.0, 0, 0)
}

fn uinput_unavailable(phase: &str, err: std::io::Error) -> InjectError {
    InjectError::UinputUnavailable(format!("{phase} failed: {err}. {UINPUT_REMEDIATION}"))
}

/// Create the platform injector.
///
/// On failure this logs the precise remediation and returns
/// [`InjectError::UinputUnavailable`]; the caller (daemon startup) must treat
/// that as feature-degraded and keep running with injection disabled.
pub fn new_injector() -> Result<Box<dyn Injector>, InjectError> {
    match UinputInjector::new() {
        Ok(injector) => {
            log::info!("inject: virtual input device 'ds4cc-virtual-input' ready");
            Ok(Box::new(injector))
        }
        Err(e) => {
            log::warn!("inject: {e}");
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::linux::keymap::build_map;

    fn key(code: KeyCode, value: i32) -> InputEvent {
        key_event(code, value)
    }

    #[test]
    fn wheel_delta_accumulates_sub_notch_amounts() {
        let mut acc = 0;
        assert_eq!(UinputInjector::delta_to_clicks(&mut acc, 40), 0);
        assert_eq!(UinputInjector::delta_to_clicks(&mut acc, 40), 0);
        assert_eq!(UinputInjector::delta_to_clicks(&mut acc, 40), 1);
        assert_eq!(acc, 0);
    }

    #[test]
    fn wheel_delta_negative_accumulates() {
        let mut acc = 0;
        assert_eq!(UinputInjector::delta_to_clicks(&mut acc, -60), 0);
        assert_eq!(UinputInjector::delta_to_clicks(&mut acc, -60), -1);
        assert_eq!(acc, 0);
    }

    #[test]
    fn wheel_delta_full_notches_passthrough() {
        let mut acc = 0;
        assert_eq!(UinputInjector::delta_to_clicks(&mut acc, 120), 1);
        assert_eq!(UinputInjector::delta_to_clicks(&mut acc, 240), 2);
        assert_eq!(UinputInjector::delta_to_clicks(&mut acc, -120), -1);
        assert_eq!(acc, 0);
    }

    #[test]
    fn wheel_plan_emits_every_hi_res_delta_and_accumulated_legacy_notches() {
        let (mut vacc, mut hacc) = (0, 0);
        assert_eq!(
            plan_wheel(&mut vacc, &mut hacc, 40, -120),
            vec![
                rel_event(RelativeAxisCode::REL_WHEEL_HI_RES, 40),
                rel_event(RelativeAxisCode::REL_HWHEEL_HI_RES, -120),
                rel_event(RelativeAxisCode::REL_HWHEEL, -1),
                syn_event(),
            ]
        );
        assert_eq!(
            plan_wheel(&mut vacc, &mut hacc, 80, 0),
            vec![
                rel_event(RelativeAxisCode::REL_WHEEL_HI_RES, 80),
                rel_event(RelativeAxisCode::REL_WHEEL, 1),
                syn_event(),
            ]
        );
        assert_eq!((vacc, hacc), (0, 0));
        assert!(plan_wheel(&mut vacc, &mut hacc, 0, 0).is_empty());
    }

    #[test]
    fn full_key_set_covers_keyboard_mouse_and_special_keys() {
        let keys = full_key_set();
        for raw in KeyCode::KEY_ESC.0..=KeyCode::KEY_MICMUTE.0 {
            assert!(keys.contains(KeyCode::new(raw)), "missing evdev key {raw}");
        }
        for code in [
            KeyCode::KEY_102ND,
            KeyCode::KEY_RO,
            KeyCode::KEY_COMPOSE,
            KeyCode::KEY_F13,
            KeyCode::KEY_F24,
            KeyCode::KEY_WWW,
            KeyCode::KEY_PLAYPAUSE,
            KeyCode::BTN_LEFT,
            KeyCode::BTN_RIGHT,
            KeyCode::BTN_MIDDLE,
        ] {
            assert!(keys.contains(code), "missing {code:?}");
        }
    }

    #[test]
    fn full_key_set_covers_every_portable_key_variant() {
        let keys = full_key_set();
        let variants = [
            Key::Ctrl,
            Key::Alt,
            Key::Shift,
            Key::Super,
            Key::RightCtrl,
            Key::RightAlt,
            Key::RightShift,
            Key::RightSuper,
            Key::Enter,
            Key::Escape,
            Key::Tab,
            Key::Space,
            Key::Backspace,
            Key::Delete,
            Key::Clear,
            Key::Up,
            Key::Down,
            Key::Left,
            Key::Right,
            Key::Home,
            Key::End,
            Key::PageUp,
            Key::PageDown,
            Key::Insert,
            Key::PrintScreen,
            Key::ScrollLock,
            Key::Pause,
            Key::CapsLock,
            Key::NumLock,
            Key::Compose,
            Key::Iso102nd,
            Key::Ro,
            Key::Kp0,
            Key::Kp1,
            Key::Kp2,
            Key::Kp3,
            Key::Kp4,
            Key::Kp5,
            Key::Kp6,
            Key::Kp7,
            Key::Kp8,
            Key::Kp9,
            Key::KpAdd,
            Key::KpSubtract,
            Key::KpMultiply,
            Key::KpDivide,
            Key::KpDecimal,
            Key::KpEnter,
            Key::VolumeUp,
            Key::VolumeDown,
            Key::VolumeMute,
            Key::MediaPlayPause,
            Key::MediaNext,
            Key::MediaPrev,
            Key::MediaStop,
            Key::BrowserBack,
            Key::BrowserForward,
            Key::BrowserRefresh,
            Key::BrowserHome,
            Key::BrowserSearch,
            Key::Sleep,
            Key::LaunchMail,
            Key::LaunchApp1,
            Key::LaunchApp2,
        ];
        for key in variants {
            let code = key.to_evdev();
            assert_ne!(code, KeyCode::KEY_RESERVED, "unmapped {key:?}");
            assert!(keys.contains(code), "missing capability for {key:?}");
        }
        for n in 1..=24 {
            let key = Key::F(n);
            assert!(keys.contains(key.to_evdev()), "missing capability for {key:?}");
        }
        for c in "abcdefghijklmnopqrstuvwxyz0123456789;[]\\'/-=,.`!@#$%^&*(){}|:\"<>?_+~".chars() {
            let key = Key::Char(c);
            assert!(keys.contains(key.to_evdev()), "missing capability for {key:?}");
        }
    }

    #[test]
    fn character_without_map_entry_uses_legacy_us_lowering() {
        let empty = CharMap::default();
        assert_eq!(
            lower_key(&empty, Key::Char('&')),
            Some(ResolvedKey {
                code: KeyCode::KEY_7,
                mods: Mods { shift: true, altgr: false },
            })
        );
        assert_eq!(lower_key(&empty, Key::Char('ã')), None);
    }

    #[test]
    fn implicit_shift_never_releases_explicit_shift_hold() {
        let us = build_map("us", "", "");
        let mut planner = EventPlanner::default();
        assert_eq!(
            planner.key_down(&us, Key::Shift),
            vec![key(KeyCode::KEY_LEFTSHIFT, 1), syn_event()]
        );
        assert_eq!(
            planner.combo(&us, &[Key::Char('&')]),
            vec![key(KeyCode::KEY_7, 1), key(KeyCode::KEY_7, 0), syn_event()],
            "Shift remains held throughout and after the shifted character"
        );
        assert_eq!(
            planner.key_up(&us, Key::Shift),
            vec![key(KeyCode::KEY_LEFTSHIFT, 0), syn_event()]
        );
    }

    #[test]
    fn implicit_shift_without_hold_surrounds_character() {
        let us = build_map("us", "", "");
        let mut planner = EventPlanner::default();
        assert_eq!(
            planner.combo(&us, &[Key::Char('&')]),
            vec![
                key(KeyCode::KEY_LEFTSHIFT, 1),
                key(KeyCode::KEY_7, 1),
                key(KeyCode::KEY_7, 0),
                key(KeyCode::KEY_LEFTSHIFT, 0),
                syn_event(),
            ]
        );
    }

    #[test]
    fn implicit_altgr_never_releases_explicit_right_alt_hold() {
        let br = build_map("br", "", "compose:caps");
        let mut planner = EventPlanner::default();
        assert_eq!(
            planner.key_down(&br, Key::RightAlt),
            vec![key(KeyCode::KEY_RIGHTALT, 1), syn_event()]
        );
        assert_eq!(
            planner.combo(&br, &[Key::Char('~')]),
            vec![
                key(KeyCode::KEY_APOSTROPHE, 1),
                key(KeyCode::KEY_APOSTROPHE, 0),
                syn_event(),
            ]
        );
        assert_eq!(
            planner.key_up(&br, Key::RightAlt),
            vec![key(KeyCode::KEY_RIGHTALT, 0), syn_event()]
        );
    }

    #[test]
    fn text_plan_is_atomic_and_has_one_frame_per_character() {
        let br = build_map("br", "", "compose:caps");
        let mut planner = EventPlanner::default();
        assert!(planner.text_frames(&br, "okãno").is_none());
        assert!(planner.held.is_empty(), "failed preflight changed key state");

        let frames = planner.text_frames(&br, "aç\n").unwrap();
        assert_eq!(frames.len(), 3);
        assert_eq!(
            frames[0],
            vec![key(KeyCode::KEY_A, 1), key(KeyCode::KEY_A, 0), syn_event()]
        );
        assert_eq!(
            frames[1],
            vec![
                key(KeyCode::KEY_SEMICOLON, 1),
                key(KeyCode::KEY_SEMICOLON, 0),
                syn_event(),
            ]
        );
        assert_eq!(
            frames[2],
            vec![key(KeyCode::KEY_ENTER, 1), key(KeyCode::KEY_ENTER, 0), syn_event()]
        );
        assert!(planner.held.is_empty());
    }

    #[test]
    fn text_does_not_add_enter_implicitly() {
        let us = build_map("us", "", "");
        let mut planner = EventPlanner::default();
        assert_eq!(planner.text_frames(&us, "abc").unwrap().len(), 3);
        assert!(planner.text_frames(&us, "\r").is_none());
    }

    #[test]
    fn mouse_click_does_not_release_an_existing_button_hold() {
        let mut planner = EventPlanner::default();
        assert_eq!(
            planner.code_down(KeyCode::BTN_RIGHT),
            vec![key(KeyCode::BTN_RIGHT, 1), syn_event()]
        );
        assert_eq!(
            planner.code_up(KeyCode::BTN_RIGHT),
            vec![key(KeyCode::BTN_RIGHT, 0), syn_event()]
        );
        planner.press_code(KeyCode::BTN_LEFT, &mut Vec::new());
        assert_eq!(planner.click(KeyCode::BTN_LEFT), vec![syn_event()]);
        let mut release = Vec::new();
        planner.release_code(KeyCode::BTN_LEFT, &mut release);
        assert_eq!(release, vec![key(KeyCode::BTN_LEFT, 0)]);
    }

    #[test]
    fn uinput_capability_round_trip_without_emitting_events() {
        let mut injector = match UinputInjector::new() {
            Ok(injector) => injector,
            Err(error) => {
                eprintln!("skipping uinput capability test: {error}");
                return;
            }
        };
        fn has_bit(bitmap: &str, bit: u16) -> bool {
            let words: Vec<u64> = bitmap
                .split_whitespace()
                .map(|word| u64::from_str_radix(word, 16).expect("kernel hexadecimal bitmap"))
                .collect();
            let index = usize::from(bit / 64);
            words
                .iter()
                .rev()
                .nth(index)
                .is_some_and(|word| word & (1_u64 << (bit % 64)) != 0)
        }

        // Sysfs reads the newly created device's capabilities directly from
        // the kernel, without opening its event node or waiting for udev ACLs.
        let syspath = injector.dev.get_syspath().expect("virtual device syspath");
        let keys = std::fs::read_to_string(syspath.join("capabilities/key"))
            .expect("kernel key capabilities");
        for code in [
            KeyCode::KEY_ESC,
            KeyCode::KEY_102ND,
            KeyCode::KEY_RO,
            KeyCode::KEY_COMPOSE,
            KeyCode::KEY_F24,
            KeyCode::KEY_MICMUTE,
            KeyCode::KEY_CLEAR,
            KeyCode::BTN_LEFT,
            KeyCode::BTN_RIGHT,
            KeyCode::BTN_MIDDLE,
        ] {
            assert!(has_bit(&keys, code.0), "kernel did not report {code:?}");
        }
        let axes = std::fs::read_to_string(syspath.join("capabilities/rel"))
            .expect("kernel relative-axis capabilities");
        for axis in [
            RelativeAxisCode::REL_X,
            RelativeAxisCode::REL_Y,
            RelativeAxisCode::REL_WHEEL,
            RelativeAxisCode::REL_HWHEEL,
            RelativeAxisCode::REL_WHEEL_HI_RES,
            RelativeAxisCode::REL_HWHEEL_HI_RES,
        ] {
            assert!(has_bit(&axes, axis.0), "kernel did not report {axis:?}");
        }
        // No events are emitted while the device is attached to the session.
        drop(injector);
    }
}
