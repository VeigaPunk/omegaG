//! Portable key abstraction shared by the Windows and Linux input paths.
//!
//! One enum, [`Key`], replaces the Windows-only `mapper::VKey` at OS
//! boundaries. It covers the full Win32 virtual-key keyboard domain that has a
//! Linux evdev keycode: letters, digits, OEM punctuation (including the ISO
//! `102nd` and Brazilian ABNT `Ro` keys), F1–F24, navigation, editing, locks,
//! the PC context-menu key (`VK_APPS` → `KEY_COMPOSE`), the keypad, media,
//! volume, browser and launch keys.
//!
//! All combo-string parsing (`"ctrl+shift+b"`, `"Shift+7"`, tmux notation
//! `"C-b"` / `"M-x"` / `"S-Left"`, escaped `"\;"`, single symbols like `"&"`,
//! Windows names like `"VK_RETURN"` and raw codes like `"vk:0x5B"`) funnels
//! through [`parse_combo`], preserving the exact semantics of the legacy
//! `mapper::parse_key_combo` and `tmux_detect::parse_tmux_key` parsers:
//!
//! - `'+'`-separated parts are looked up case-insensitively (`"Ctrl+B"`).
//! - tmux modifier prefixes `C-`, `M-C-`, `M-`, `S-` (plus the `M-S-`
//!   extension tmux actually emits for Alt+Shift bindings).
//! - A lone uppercase letter or shifted symbol expands to `[Shift, base]`
//!   on the US layout (`"&"` → `[Shift, Char('7')]`), matching the legacy
//!   `[Shift, D7]` combos.
//!
//! Lowering: [`Key::to_win_vk`] (pure numeric table, no Windows headers, so
//! it is unit-testable on every OS) and [`Key::to_evdev`] (Linux only). Both
//! are total over the enum; keys with no representation lower to `0` /
//! `KEY_RESERVED`.

#[cfg(target_os = "linux")]
use evdev::KeyCode;

/// A layout-neutral key. `Char` holds the *typed* character; lowering maps it
/// to the US-layout base key plus an implicit Shift when [`Key::needs_shift`]
/// is true. Layout-aware lowering is the platform injector's job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    Ctrl,
    Alt,
    Shift,
    Super,
    RightCtrl,
    /// AltGr on layouts that have a level-3 AltGr key (`br` included).
    RightAlt,
    RightShift,
    RightSuper,
    Enter,
    Escape,
    Tab,
    Space,
    Backspace,
    Delete,
    /// `VK_CLEAR` (0x0C) → `KEY_CLEAR`.
    Clear,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    /// Function key F1..=F24.
    F(u8),
    /// Letter / digit / punctuation, layout-neutral (US layout assumed when
    /// lowering, same as every Linux hotkey tool and the legacy VK table).
    Char(char),
    PrintScreen,
    ScrollLock,
    Pause,
    CapsLock,
    NumLock,
    /// The PC context-menu key: `VK_APPS` (0x5D) → `KEY_COMPOSE`.
    Compose,
    /// The ISO extra key between left Shift and Z: `VK_OEM_102` → `KEY_102ND`.
    Iso102nd,
    /// Brazilian ABNT2 `/?` key: `VK_ABNT_C1` → `KEY_RO`.
    Ro,
    Kp0,
    Kp1,
    Kp2,
    Kp3,
    Kp4,
    Kp5,
    Kp6,
    Kp7,
    Kp8,
    Kp9,
    KpAdd,
    KpSubtract,
    KpMultiply,
    KpDivide,
    KpDecimal,
    /// Keypad Enter: `VK_RETURN` with the extended flag → `KEY_KPENTER`.
    KpEnter,
    VolumeUp,
    VolumeDown,
    VolumeMute,
    MediaPlayPause,
    MediaNext,
    MediaPrev,
    MediaStop,
    BrowserBack,
    BrowserForward,
    BrowserRefresh,
    BrowserHome,
    BrowserSearch,
    Sleep,
    LaunchMail,
    LaunchApp1,
    LaunchApp2,
}

impl Key {
    /// True if producing this key on a US layout requires holding Shift
    /// (uppercase letters and shifted symbols). Callers that emit raw key
    /// events should hold Shift around this key when it appears without an
    /// explicit `Key::Shift` in the combo.
    pub fn needs_shift(self) -> bool {
        match self {
            Key::Char(c) => {
                unshift_base(c).is_some_and(|base| base != c.to_ascii_lowercase())
                    || c.is_ascii_uppercase()
            }
            _ => false,
        }
    }

    #[cfg(any(windows, test))]
    /// Lower to a Windows virtual-key code.
    ///
    /// Returns `(vk, shift_base)`:
    /// - `vk` is the VK code (0 when the key cannot be represented).
    /// - `shift_base` is `Some(base_char)` when Shift must be held to produce
    ///   the character (e.g. `Char('&')` → `(0x37, Some('7'))`), `None`
    ///   otherwise.
    ///
    /// Generic modifiers lower to their left-hand codes (`VK_CONTROL` et al.),
    /// exactly like the legacy `mapper::VKey`. [`Key::KpEnter`] lowers to
    /// `VK_RETURN` (0x0D); Win32 distinguishes it only by the extended-key
    /// flag, which is not part of the numeric VK.
    pub fn to_win_vk(self) -> (u16, Option<char>) {
        match self {
            Key::Ctrl => (0x11, None),       // VK_CONTROL
            Key::Alt => (0x12, None),        // VK_MENU
            Key::Shift => (0x10, None),      // VK_SHIFT
            Key::Super => (0x5B, None),      // VK_LWIN
            Key::RightCtrl => (0xA3, None),  // VK_RCONTROL
            Key::RightAlt => (0xA5, None),   // VK_RMENU
            Key::RightShift => (0xA2, None), // VK_RSHIFT
            Key::RightSuper => (0x5C, None), // VK_RWIN
            Key::Enter => (0x0D, None),      // VK_RETURN
            Key::Escape => (0x1B, None),     // VK_ESCAPE
            Key::Tab => (0x09, None),        // VK_TAB
            Key::Space => (0x20, None),      // VK_SPACE
            Key::Backspace => (0x08, None),  // VK_BACK
            Key::Delete => (0x2E, None),     // VK_DELETE
            Key::Clear => (0x0C, None),      // VK_CLEAR
            Key::Up => (0x26, None),         // VK_UP
            Key::Down => (0x28, None),       // VK_DOWN
            Key::Left => (0x25, None),       // VK_LEFT
            Key::Right => (0x27, None),      // VK_RIGHT
            Key::Home => (0x24, None),       // VK_HOME
            Key::End => (0x23, None),        // VK_END
            Key::PageUp => (0x21, None),     // VK_PRIOR
            Key::PageDown => (0x22, None),   // VK_NEXT
            Key::Insert => (0x2D, None),     // VK_INSERT
            Key::F(n) if (1..=24).contains(&n) => (0x70 + n as u16 - 1, None), // VK_F1..F24
            Key::F(_) => (0, None),
            Key::PrintScreen => (0x2C, None), // VK_SNAPSHOT
            Key::ScrollLock => (0x91, None),  // VK_SCROLL
            Key::Pause => (0x13, None),       // VK_PAUSE
            Key::CapsLock => (0x14, None),    // VK_CAPITAL
            Key::NumLock => (0x90, None),     // VK_NUMLOCK
            Key::Compose => (0x5D, None),     // VK_APPS
            Key::Iso102nd => (0xE2, None),    // VK_OEM_102
            Key::Ro => (0xC1, None),          // VK_ABNT_C1
            Key::Kp0 => (0x60, None),         // VK_NUMPAD0
            Key::Kp1 => (0x61, None),
            Key::Kp2 => (0x62, None),
            Key::Kp3 => (0x63, None),
            Key::Kp4 => (0x64, None),
            Key::Kp5 => (0x65, None),
            Key::Kp6 => (0x66, None),
            Key::Kp7 => (0x67, None),
            Key::Kp8 => (0x68, None),
            Key::Kp9 => (0x69, None),            // VK_NUMPAD9
            Key::KpMultiply => (0x6A, None),     // VK_MULTIPLY
            Key::KpAdd => (0x6B, None),          // VK_ADD
            Key::KpSubtract => (0x6D, None),     // VK_SUBTRACT
            Key::KpDecimal => (0x6E, None),      // VK_DECIMAL
            Key::KpDivide => (0x6F, None),       // VK_DIVIDE
            Key::KpEnter => (0x0D, None),        // VK_RETURN + extended flag
            Key::VolumeUp => (0xAF, None),       // VK_VOLUME_UP
            Key::VolumeDown => (0xAE, None),     // VK_VOLUME_DOWN
            Key::VolumeMute => (0xAD, None),     // VK_VOLUME_MUTE
            Key::MediaPlayPause => (0xB3, None), // VK_MEDIA_PLAY_PAUSE
            Key::MediaNext => (0xB0, None),      // VK_MEDIA_NEXT_TRACK
            Key::MediaPrev => (0xB1, None),      // VK_MEDIA_PREV_TRACK
            Key::MediaStop => (0xB2, None),      // VK_MEDIA_STOP
            Key::BrowserBack => (0xA6, None),    // VK_BROWSER_BACK
            Key::BrowserForward => (0xA7, None), // VK_BROWSER_FORWARD
            Key::BrowserRefresh => (0xA8, None), // VK_BROWSER_REFRESH
            Key::BrowserHome => (0xAC, None),    // VK_BROWSER_HOME
            Key::BrowserSearch => (0xAA, None),  // VK_BROWSER_SEARCH
            Key::Sleep => (0x5F, None),          // VK_SLEEP
            Key::LaunchMail => (0xB4, None),     // VK_LAUNCH_MAIL
            Key::LaunchApp1 => (0xB6, None),     // VK_LAUNCH_APP1 (usually "My Computer")
            Key::LaunchApp2 => (0xB7, None),     // VK_LAUNCH_APP2 (usually Calculator)
            Key::Char(c) => char_win_vk(c),
        }
    }

    /// Lower to an evdev key code (US layout). Returns `KeyCode::KEY_RESERVED`
    /// for characters that have no US-layout key; emitters must skip those.
    #[cfg(target_os = "linux")]
    pub fn to_evdev(self) -> KeyCode {
        match self {
            Key::Ctrl => KeyCode::KEY_LEFTCTRL,
            Key::Alt => KeyCode::KEY_LEFTALT,
            Key::Shift => KeyCode::KEY_LEFTSHIFT,
            Key::Super => KeyCode::KEY_LEFTMETA,
            Key::RightCtrl => KeyCode::KEY_RIGHTCTRL,
            Key::RightAlt => KeyCode::KEY_RIGHTALT,
            Key::RightShift => KeyCode::KEY_RIGHTSHIFT,
            Key::RightSuper => KeyCode::KEY_RIGHTMETA,
            Key::Enter => KeyCode::KEY_ENTER,
            Key::Escape => KeyCode::KEY_ESC,
            Key::Tab => KeyCode::KEY_TAB,
            Key::Space => KeyCode::KEY_SPACE,
            Key::Backspace => KeyCode::KEY_BACKSPACE,
            Key::Delete => KeyCode::KEY_DELETE,
            Key::Clear => KeyCode::KEY_CLEAR,
            Key::Up => KeyCode::KEY_UP,
            Key::Down => KeyCode::KEY_DOWN,
            Key::Left => KeyCode::KEY_LEFT,
            Key::Right => KeyCode::KEY_RIGHT,
            Key::Home => KeyCode::KEY_HOME,
            Key::End => KeyCode::KEY_END,
            Key::PageUp => KeyCode::KEY_PAGEUP,
            Key::PageDown => KeyCode::KEY_PAGEDOWN,
            Key::Insert => KeyCode::KEY_INSERT,
            Key::F(n) => match n {
                1 => KeyCode::KEY_F1,
                2 => KeyCode::KEY_F2,
                3 => KeyCode::KEY_F3,
                4 => KeyCode::KEY_F4,
                5 => KeyCode::KEY_F5,
                6 => KeyCode::KEY_F6,
                7 => KeyCode::KEY_F7,
                8 => KeyCode::KEY_F8,
                9 => KeyCode::KEY_F9,
                10 => KeyCode::KEY_F10,
                11 => KeyCode::KEY_F11,
                12 => KeyCode::KEY_F12,
                13 => KeyCode::KEY_F13,
                14 => KeyCode::KEY_F14,
                15 => KeyCode::KEY_F15,
                16 => KeyCode::KEY_F16,
                17 => KeyCode::KEY_F17,
                18 => KeyCode::KEY_F18,
                19 => KeyCode::KEY_F19,
                20 => KeyCode::KEY_F20,
                21 => KeyCode::KEY_F21,
                22 => KeyCode::KEY_F22,
                23 => KeyCode::KEY_F23,
                24 => KeyCode::KEY_F24,
                _ => KeyCode::KEY_RESERVED,
            },
            Key::PrintScreen => KeyCode::KEY_SYSRQ,
            Key::ScrollLock => KeyCode::KEY_SCROLLLOCK,
            Key::Pause => KeyCode::KEY_PAUSE,
            Key::CapsLock => KeyCode::KEY_CAPSLOCK,
            Key::NumLock => KeyCode::KEY_NUMLOCK,
            Key::Compose => KeyCode::KEY_COMPOSE,
            Key::Iso102nd => KeyCode::KEY_102ND,
            Key::Ro => KeyCode::KEY_RO,
            Key::Kp0 => KeyCode::KEY_KP0,
            Key::Kp1 => KeyCode::KEY_KP1,
            Key::Kp2 => KeyCode::KEY_KP2,
            Key::Kp3 => KeyCode::KEY_KP3,
            Key::Kp4 => KeyCode::KEY_KP4,
            Key::Kp5 => KeyCode::KEY_KP5,
            Key::Kp6 => KeyCode::KEY_KP6,
            Key::Kp7 => KeyCode::KEY_KP7,
            Key::Kp8 => KeyCode::KEY_KP8,
            Key::Kp9 => KeyCode::KEY_KP9,
            Key::KpAdd => KeyCode::KEY_KPPLUS,
            Key::KpSubtract => KeyCode::KEY_KPMINUS,
            Key::KpMultiply => KeyCode::KEY_KPASTERISK,
            Key::KpDivide => KeyCode::KEY_KPSLASH,
            Key::KpDecimal => KeyCode::KEY_KPDOT,
            Key::KpEnter => KeyCode::KEY_KPENTER,
            Key::VolumeUp => KeyCode::KEY_VOLUMEUP,
            Key::VolumeDown => KeyCode::KEY_VOLUMEDOWN,
            Key::VolumeMute => KeyCode::KEY_MUTE,
            Key::MediaPlayPause => KeyCode::KEY_PLAYPAUSE,
            Key::MediaNext => KeyCode::KEY_NEXTSONG,
            Key::MediaPrev => KeyCode::KEY_PREVIOUSSONG,
            Key::MediaStop => KeyCode::KEY_STOPCD,
            Key::BrowserBack => KeyCode::KEY_BACK,
            Key::BrowserForward => KeyCode::KEY_FORWARD,
            Key::BrowserRefresh => KeyCode::KEY_REFRESH,
            Key::BrowserHome => KeyCode::KEY_HOMEPAGE,
            Key::BrowserSearch => KeyCode::KEY_SEARCH,
            Key::Sleep => KeyCode::KEY_SLEEP,
            Key::LaunchMail => KeyCode::KEY_MAIL,
            Key::LaunchApp1 => KeyCode::KEY_COMPUTER,
            Key::LaunchApp2 => KeyCode::KEY_CALC,
            Key::Char(c) => char_evdev(c),
        }
    }
}

/// US-layout base character for `c` (the key that produces `c`, ignoring
/// Shift). Returns `None` for characters with no US-layout key.
fn unshift_base(c: char) -> Option<char> {
    Some(match c {
        'a'..='z' | '0'..='9' => c,
        'A'..='Z' => c.to_ascii_lowercase(),
        // Unshifted punctuation
        ';' | '[' | ']' | '\\' | '\'' | '/' | '-' | '=' | ',' | '.' | '`' => c,
        // Shifted digit symbols (US layout)
        '!' => '1',
        '@' => '2',
        '#' => '3',
        '$' => '4',
        '%' => '5',
        '^' => '6',
        '&' => '7',
        '*' => '8',
        '(' => '9',
        ')' => '0',
        // Shifted punctuation
        '{' => '[',
        '}' => ']',
        '|' => '\\',
        ':' => ';',
        '"' => '\'',
        '<' => ',',
        '>' => '.',
        '?' => '/',
        '_' => '-',
        '+' => '=',
        '~' => '`',
        _ => return None,
    })
}

#[cfg(any(windows, test))]
/// VK code for a character key, mirroring the legacy `VKey` OEM table.
fn char_win_vk(c: char) -> (u16, Option<char>) {
    if c == ' ' {
        return (0x20, None); // VK_SPACE
    }
    let Some(base) = unshift_base(c) else {
        return (0, None);
    };
    let vk = match base {
        'a'..='z' => (base as u16) - 0x20, // 'A'..='Z' VK codes
        '0'..='9' => base as u16,
        ';' => 0xBA,  // VK_OEM_1
        '[' => 0xDB,  // VK_OEM_4
        ']' => 0xDD,  // VK_OEM_6
        '\\' => 0xDC, // VK_OEM_5
        '\'' => 0xDE, // VK_OEM_7
        '/' => 0xBF,  // VK_OEM_2
        '-' => 0xBD,  // VK_OEM_MINUS
        '=' => 0xBB,  // VK_OEM_PLUS (unshifted =)
        ',' => 0xBC,  // VK_OEM_COMMA
        '.' => 0xBE,  // VK_OEM_PERIOD
        '`' => 0xC0,  // VK_OEM_3
        _ => return (0, None),
    };
    let shift = if Key::Char(c).needs_shift() {
        Some(base)
    } else {
        None
    };
    (vk, shift)
}

/// evdev code for a character key (US layout).
#[cfg(target_os = "linux")]
fn char_evdev(c: char) -> KeyCode {
    let base = match c {
        ' ' => return KeyCode::KEY_SPACE,
        _ => match unshift_base(c) {
            Some(b) => b,
            None => return KeyCode::KEY_RESERVED,
        },
    };
    match base {
        'a' => KeyCode::KEY_A,
        'b' => KeyCode::KEY_B,
        'c' => KeyCode::KEY_C,
        'd' => KeyCode::KEY_D,
        'e' => KeyCode::KEY_E,
        'f' => KeyCode::KEY_F,
        'g' => KeyCode::KEY_G,
        'h' => KeyCode::KEY_H,
        'i' => KeyCode::KEY_I,
        'j' => KeyCode::KEY_J,
        'k' => KeyCode::KEY_K,
        'l' => KeyCode::KEY_L,
        'm' => KeyCode::KEY_M,
        'n' => KeyCode::KEY_N,
        'o' => KeyCode::KEY_O,
        'p' => KeyCode::KEY_P,
        'q' => KeyCode::KEY_Q,
        'r' => KeyCode::KEY_R,
        's' => KeyCode::KEY_S,
        't' => KeyCode::KEY_T,
        'u' => KeyCode::KEY_U,
        'v' => KeyCode::KEY_V,
        'w' => KeyCode::KEY_W,
        'x' => KeyCode::KEY_X,
        'y' => KeyCode::KEY_Y,
        'z' => KeyCode::KEY_Z,
        '1' => KeyCode::KEY_1,
        '2' => KeyCode::KEY_2,
        '3' => KeyCode::KEY_3,
        '4' => KeyCode::KEY_4,
        '5' => KeyCode::KEY_5,
        '6' => KeyCode::KEY_6,
        '7' => KeyCode::KEY_7,
        '8' => KeyCode::KEY_8,
        '9' => KeyCode::KEY_9,
        '0' => KeyCode::KEY_0,
        ';' => KeyCode::KEY_SEMICOLON,
        '[' => KeyCode::KEY_LEFTBRACE,
        ']' => KeyCode::KEY_RIGHTBRACE,
        '\\' => KeyCode::KEY_BACKSLASH,
        '\'' => KeyCode::KEY_APOSTROPHE,
        '/' => KeyCode::KEY_SLASH,
        '-' => KeyCode::KEY_MINUS,
        '=' => KeyCode::KEY_EQUAL,
        ',' => KeyCode::KEY_COMMA,
        '.' => KeyCode::KEY_DOT,
        '`' => KeyCode::KEY_GRAVE,
        _ => KeyCode::KEY_RESERVED,
    }
}

/// Win32 VK table: `(vk, Windows name without the "VK_" prefix, key)`.
///
/// The single source of truth for both name parsing (`"VK_RETURN"`) and raw
/// code parsing (`"vk:0x0D"`). Every [`Key`] that has a Windows VK appears
/// here; `VK_LSHIFT`/`VK_LCONTROL`/`VK_LMENU` are aliases for the generic
/// left-hand modifiers. `KpEnter` is absent by design: its VK is `VK_RETURN`
/// plus the extended-key flag, so the numeric code alone cannot distinguish
/// it from [`Key::Enter`].
const WIN_VK_TABLE: &[(u16, &str, Key)] = &[
    (0x08, "BACK", Key::Backspace),
    (0x09, "TAB", Key::Tab),
    (0x0C, "CLEAR", Key::Clear),
    (0x0D, "RETURN", Key::Enter),
    (0x10, "SHIFT", Key::Shift),
    (0x11, "CONTROL", Key::Ctrl),
    (0x12, "MENU", Key::Alt),
    (0x13, "PAUSE", Key::Pause),
    (0x14, "CAPITAL", Key::CapsLock),
    (0x1B, "ESCAPE", Key::Escape),
    (0x20, "SPACE", Key::Space),
    (0x21, "PRIOR", Key::PageUp),
    (0x22, "NEXT", Key::PageDown),
    (0x23, "END", Key::End),
    (0x24, "HOME", Key::Home),
    (0x25, "LEFT", Key::Left),
    (0x26, "UP", Key::Up),
    (0x27, "RIGHT", Key::Right),
    (0x28, "DOWN", Key::Down),
    (0x2C, "SNAPSHOT", Key::PrintScreen),
    (0x2D, "INSERT", Key::Insert),
    (0x2E, "DELETE", Key::Delete),
    (0x30, "0", Key::Char('0')),
    (0x31, "1", Key::Char('1')),
    (0x32, "2", Key::Char('2')),
    (0x33, "3", Key::Char('3')),
    (0x34, "4", Key::Char('4')),
    (0x35, "5", Key::Char('5')),
    (0x36, "6", Key::Char('6')),
    (0x37, "7", Key::Char('7')),
    (0x38, "8", Key::Char('8')),
    (0x39, "9", Key::Char('9')),
    (0x41, "A", Key::Char('a')),
    (0x42, "B", Key::Char('b')),
    (0x43, "C", Key::Char('c')),
    (0x44, "D", Key::Char('d')),
    (0x45, "E", Key::Char('e')),
    (0x46, "F", Key::Char('f')),
    (0x47, "G", Key::Char('g')),
    (0x48, "H", Key::Char('h')),
    (0x49, "I", Key::Char('i')),
    (0x4A, "J", Key::Char('j')),
    (0x4B, "K", Key::Char('k')),
    (0x4C, "L", Key::Char('l')),
    (0x4D, "M", Key::Char('m')),
    (0x4E, "N", Key::Char('n')),
    (0x4F, "O", Key::Char('o')),
    (0x50, "P", Key::Char('p')),
    (0x51, "Q", Key::Char('q')),
    (0x52, "R", Key::Char('r')),
    (0x53, "S", Key::Char('s')),
    (0x54, "T", Key::Char('t')),
    (0x55, "U", Key::Char('u')),
    (0x56, "V", Key::Char('v')),
    (0x57, "W", Key::Char('w')),
    (0x58, "X", Key::Char('x')),
    (0x59, "Y", Key::Char('y')),
    (0x5A, "Z", Key::Char('z')),
    (0x5B, "LWIN", Key::Super),
    (0x5C, "RWIN", Key::RightSuper),
    (0x5D, "APPS", Key::Compose),
    (0x5F, "SLEEP", Key::Sleep),
    (0x60, "NUMPAD0", Key::Kp0),
    (0x61, "NUMPAD1", Key::Kp1),
    (0x62, "NUMPAD2", Key::Kp2),
    (0x63, "NUMPAD3", Key::Kp3),
    (0x64, "NUMPAD4", Key::Kp4),
    (0x65, "NUMPAD5", Key::Kp5),
    (0x66, "NUMPAD6", Key::Kp6),
    (0x67, "NUMPAD7", Key::Kp7),
    (0x68, "NUMPAD8", Key::Kp8),
    (0x69, "NUMPAD9", Key::Kp9),
    (0x6A, "MULTIPLY", Key::KpMultiply),
    (0x6B, "ADD", Key::KpAdd),
    (0x6D, "SUBTRACT", Key::KpSubtract),
    (0x6E, "DECIMAL", Key::KpDecimal),
    (0x6F, "DIVIDE", Key::KpDivide),
    (0x70, "F1", Key::F(1)),
    (0x71, "F2", Key::F(2)),
    (0x72, "F3", Key::F(3)),
    (0x73, "F4", Key::F(4)),
    (0x74, "F5", Key::F(5)),
    (0x75, "F6", Key::F(6)),
    (0x76, "F7", Key::F(7)),
    (0x77, "F8", Key::F(8)),
    (0x78, "F9", Key::F(9)),
    (0x79, "F10", Key::F(10)),
    (0x7A, "F11", Key::F(11)),
    (0x7B, "F12", Key::F(12)),
    (0x7C, "F13", Key::F(13)),
    (0x7D, "F14", Key::F(14)),
    (0x7E, "F15", Key::F(15)),
    (0x7F, "F16", Key::F(16)),
    (0x80, "F17", Key::F(17)),
    (0x81, "F18", Key::F(18)),
    (0x82, "F19", Key::F(19)),
    (0x83, "F20", Key::F(20)),
    (0x84, "F21", Key::F(21)),
    (0x85, "F22", Key::F(22)),
    (0x86, "F23", Key::F(23)),
    (0x87, "F24", Key::F(24)),
    (0x90, "NUMLOCK", Key::NumLock),
    (0x91, "SCROLL", Key::ScrollLock),
    (0xA0, "LSHIFT", Key::Shift),
    (0xA1, "LCONTROL", Key::Ctrl),
    (0xA2, "RSHIFT", Key::RightShift),
    (0xA3, "RCONTROL", Key::RightCtrl),
    (0xA4, "LMENU", Key::Alt),
    (0xA5, "RMENU", Key::RightAlt),
    (0xA6, "BROWSER_BACK", Key::BrowserBack),
    (0xA7, "BROWSER_FORWARD", Key::BrowserForward),
    (0xA8, "BROWSER_REFRESH", Key::BrowserRefresh),
    (0xAA, "BROWSER_SEARCH", Key::BrowserSearch),
    (0xAC, "BROWSER_HOME", Key::BrowserHome),
    (0xAD, "VOLUME_MUTE", Key::VolumeMute),
    (0xAE, "VOLUME_DOWN", Key::VolumeDown),
    (0xAF, "VOLUME_UP", Key::VolumeUp),
    (0xB0, "MEDIA_NEXT_TRACK", Key::MediaNext),
    (0xB1, "MEDIA_PREV_TRACK", Key::MediaPrev),
    (0xB2, "MEDIA_STOP", Key::MediaStop),
    (0xB3, "MEDIA_PLAY_PAUSE", Key::MediaPlayPause),
    (0xB4, "LAUNCH_MAIL", Key::LaunchMail),
    (0xB6, "LAUNCH_APP1", Key::LaunchApp1),
    (0xB7, "LAUNCH_APP2", Key::LaunchApp2),
    (0xBA, "OEM_1", Key::Char(';')),
    (0xBB, "OEM_PLUS", Key::Char('=')),
    (0xBC, "OEM_COMMA", Key::Char(',')),
    (0xBD, "OEM_MINUS", Key::Char('-')),
    (0xBE, "OEM_PERIOD", Key::Char('.')),
    (0xBF, "OEM_2", Key::Char('/')),
    (0xC0, "OEM_3", Key::Char('`')),
    (0xC1, "ABNT_C1", Key::Ro),
    (0xDB, "OEM_4", Key::Char('[')),
    (0xDC, "OEM_5", Key::Char('\\')),
    (0xDD, "OEM_6", Key::Char(']')),
    (0xDE, "OEM_7", Key::Char('\'')),
    (0xE2, "OEM_102", Key::Iso102nd),
];

/// Reverse lookup for `vk:NN` / `vk:0xNN`: a raw VK code → [`Key`].
///
/// `0x0D` resolves to [`Key::Enter`]; `KpEnter` can only be named.
fn key_from_win_vk(vk: u16) -> Option<Key> {
    WIN_VK_TABLE
        .iter()
        .find(|(code, _, _)| *code == vk)
        .map(|(_, _, key)| *key)
}

/// Lookup for `VK_NAME` (the part after the `vk_` prefix, case-insensitive).
fn key_from_win_vk_name(name: &str) -> Option<Key> {
    WIN_VK_TABLE
        .iter()
        .find(|(_, vk_name, _)| vk_name.eq_ignore_ascii_case(name))
        .map(|(_, _, key)| *key)
}

/// Parse a raw `vk:0xNN` / `vk:NN` code (hex with `0x`, else decimal).
fn key_from_raw_vk(s: &str) -> Option<Key> {
    let (radix, digits) = match s.strip_prefix("0x") {
        Some(hex) => (16, hex),
        None => (10, s),
    };
    if digits.is_empty() {
        return None;
    }
    let vk = u16::from_str_radix(digits, radix).ok()?;
    key_from_win_vk(vk)
}

/// Case-insensitive key-name lookup (superset of legacy `VKey::from_name`:
/// adds navigation/system keys, right-hand modifiers, keypad, media and the
/// Win32 VK names). Single characters resolve to their unshifted base
/// (e.g. `";"` → `Char(';')`), exactly like the legacy table.
fn key_from_name(s: &str) -> Option<Key> {
    let lower = s.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("vk:") {
        return key_from_raw_vk(rest);
    }
    if let Some(rest) = lower.strip_prefix("vk_") {
        return key_from_win_vk_name(rest);
    }
    Some(match lower.as_str() {
        "return" | "enter" => Key::Enter,
        "escape" | "esc" => Key::Escape,
        "tab" => Key::Tab,
        "space" => Key::Space,
        "backspace" | "bspace" => Key::Backspace,
        "delete" | "del" => Key::Delete,
        "clear" => Key::Clear,
        "up" => Key::Up,
        "down" => Key::Down,
        "left" => Key::Left,
        "right" => Key::Right,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" | "pgup" => Key::PageUp,
        "pagedown" | "pgdn" => Key::PageDown,
        "insert" | "ins" => Key::Insert,
        "alt" => Key::Alt,
        "shift" => Key::Shift,
        "ctrl" | "control" => Key::Ctrl,
        "win" | "windows" | "super" | "meta" => Key::Super,
        "rctrl" | "rightctrl" | "rightcontrol" => Key::RightCtrl,
        "ralt" | "altgr" | "rightalt" | "rightmenu" => Key::RightAlt,
        "rshift" | "rightshift" => Key::RightShift,
        "rsuper" | "rwin" | "rightsuper" | "rightwin" => Key::RightSuper,
        "printscreen" | "prtsc" => Key::PrintScreen,
        "scrolllock" => Key::ScrollLock,
        "pause" => Key::Pause,
        "capslock" => Key::CapsLock,
        "numlock" => Key::NumLock,
        "menu" | "apps" | "compose" | "context" | "contextmenu" => Key::Compose,
        "102nd" | "iso" | "iso102nd" | "oem102" | "lsgt" => Key::Iso102nd,
        "ro" | "abnt" | "abntc1" => Key::Ro,
        "kp0" | "numpad0" => Key::Kp0,
        "kp1" | "numpad1" => Key::Kp1,
        "kp2" | "numpad2" => Key::Kp2,
        "kp3" | "numpad3" => Key::Kp3,
        "kp4" | "numpad4" => Key::Kp4,
        "kp5" | "numpad5" => Key::Kp5,
        "kp6" | "numpad6" => Key::Kp6,
        "kp7" | "numpad7" => Key::Kp7,
        "kp8" | "numpad8" => Key::Kp8,
        "kp9" | "numpad9" => Key::Kp9,
        "kpadd" | "numpadadd" | "kpplus" => Key::KpAdd,
        "kpsubtract" | "numpadsubtract" | "kpminus" => Key::KpSubtract,
        "kpmultiply" | "numpadmultiply" | "kpstar" => Key::KpMultiply,
        "kpdivide" | "numpaddivide" | "kpslash" => Key::KpDivide,
        "kpdecimal" | "numpaddecimal" | "kpdot" => Key::KpDecimal,
        "kpenter" | "numpadenter" => Key::KpEnter,
        "volumeup" | "volup" => Key::VolumeUp,
        "volumedown" | "voldown" => Key::VolumeDown,
        "volumemute" | "volmute" | "mute" => Key::VolumeMute,
        "playpause" | "play" | "mediaplaypause" => Key::MediaPlayPause,
        "medianext" | "nextsong" | "nexttrack" => Key::MediaNext,
        "mediaprev" | "previoussong" | "prevtrack" => Key::MediaPrev,
        "mediastop" | "stopcd" => Key::MediaStop,
        "browserback" => Key::BrowserBack,
        "browserforward" => Key::BrowserForward,
        "browserrefresh" | "refresh" => Key::BrowserRefresh,
        "browserhome" | "homepage" => Key::BrowserHome,
        "browsersearch" | "search" => Key::BrowserSearch,
        "sleep" => Key::Sleep,
        "launchmail" | "mail" => Key::LaunchMail,
        "launchapp1" | "app1" | "computer" | "mycomputer" => Key::LaunchApp1,
        "launchapp2" | "app2" | "calculator" => Key::LaunchApp2,
        "semicolon" => Key::Char(';'),
        "leftbracket" => Key::Char('['),
        "rightbracket" => Key::Char(']'),
        "backslash" => Key::Char('\\'),
        "quote" => Key::Char('\''),
        "slash" => Key::Char('/'),
        "minus" => Key::Char('-'),
        "equals" => Key::Char('='),
        "comma" => Key::Char(','),
        "period" => Key::Char('.'),
        "backtick" => Key::Char('`'),
        fkey if fkey.len() >= 2
            && fkey.starts_with('f')
            && fkey[1..].chars().all(|c| c.is_ascii_digit()) =>
        {
            let n: u8 = fkey[1..].parse().ok()?;
            if (1..=24).contains(&n) {
                Key::F(n)
            } else {
                return None;
            }
        }
        single if single.chars().count() == 1 => {
            let c = single.chars().next().unwrap();
            match c {
                'a'..='z' | '0'..='9' => Key::Char(c),
                ';' | '[' | ']' | '\\' | '\'' | '/' | '-' | '=' | ',' | '.' | '`' => Key::Char(c),
                _ => return None,
            }
        }
        _ => return None,
    })
}

/// Single character → combo, expanding Shift-required symbols
/// (exact legacy `symbol_to_vkeys` table).
fn symbol_to_keys(c: char) -> Option<Vec<Key>> {
    let shifted = |base: char| vec![Key::Shift, Key::Char(base)];
    Some(match c {
        'a'..='z' | '0'..='9' => vec![Key::Char(c)],
        'A'..='Z' => vec![Key::Shift, Key::Char(c.to_ascii_lowercase())],
        '!' => shifted('1'),
        '@' => shifted('2'),
        '#' => shifted('3'),
        '$' => shifted('4'),
        '%' => shifted('5'),
        '^' => shifted('6'),
        '&' => shifted('7'),
        '*' => shifted('8'),
        '(' => shifted('9'),
        ')' => shifted('0'),
        '[' | ']' | '\\' | ';' | '\'' | ',' | '.' | '/' | '-' | '=' | '`' => vec![Key::Char(c)],
        ' ' => vec![Key::Space],
        '{' => shifted('['),
        '}' => shifted(']'),
        '|' => shifted('\\'),
        ':' => shifted(';'),
        '"' => shifted('\''),
        '<' => shifted(','),
        '>' => shifted('.'),
        '?' => shifted('/'),
        '_' => shifted('-'),
        '+' => shifted('='),
        '~' => shifted('`'),
        _ => return None,
    })
}

/// tmux `C-`/`M-C-` rest: a single letter or digit (letters lowercased, no
/// Shift) or a named key (`C-Space`, `C-Enter`, `C-Tab`, `C-F1`).
fn tmux_ctrl_key(s: &str) -> Option<Key> {
    if s.chars().count() == 1 {
        let c = s.chars().next().unwrap();
        return match c {
            'a'..='z' | 'A'..='Z' => Some(Key::Char(c.to_ascii_lowercase())),
            '0'..='9' => Some(Key::Char(c)),
            _ => None,
        };
    }
    key_from_name(s)
}

/// tmux `M-`/`S-` rest: named key (legacy case-sensitive tmux names,
/// extended via the shared name table) or a single character.
fn tmux_modified_key(s: &str) -> Option<Vec<Key>> {
    if s.chars().count() == 1 {
        return symbol_to_keys(s.chars().next().unwrap());
    }
    key_from_name(s).map(|k| vec![k])
}

/// Prepend `modifier` unless the tail already starts with it (tmux `S-A`
/// expands `A` to `[Shift, a]`; the prefix must not duplicate the Shift).
fn with_modifier(modifier: Key, mut tail: Vec<Key>) -> Vec<Key> {
    if tail.first() != Some(&modifier) {
        tail.insert(0, modifier);
    }
    tail
}

/// Parse a key-combo string into an ordered list of keys (modifiers first,
/// main key last), or `None` if any part is unrecognized.
///
/// Accepted forms (legacy-compatible):
/// - `'+'`-separated names, case-insensitive: `"ctrl+shift+b"`, `"Shift+7"`,
///   `"Ctrl+B"`, `"alt+f4"`.
/// - tmux notation: `"C-b"`, `"M-x"`, `"M-C-a"`, `"S-Left"`, `"M-Up"`,
///   `"M-S-7"`, escaped `"\\;"`, named keys after `C-` (`"C-Space"`,
///   `"C-Enter"`, `"C-Tab"`, `"C-F1"`).
/// - Named keys: `"enter"`, `"Space"`, `"Tab"`, `"f12"`, `"f24"`,
///   `"pageup"`, `"kp1"`, `"volup"`, `"altgr"`, `"102nd"`, `"ro"`, ...
/// - Win32 names (`"VK_RETURN"`, `"VK_LWIN"`, `"VK_OEM_1"`, `"VK_NUMPAD0"`,
///   case-insensitive) and raw codes (`"vk:0x5B"`, `"vk:91"`).
/// - A single character, with Shift expansion for uppercase letters and
///   shifted symbols: `"p"`, `"A"`, `"&"` → `[Shift, Char('7')]`.
pub fn parse_combo(s: &str) -> Option<Vec<Key>> {
    // No whole-string trim (legacy parsers don't trim either; '+'-separated
    // parts are trimmed individually). A bare " " is the Space key.
    let s = s;
    if s.is_empty() {
        return None;
    }
    // tmux escape prefix: "\;" → ";". A lone "\" stays a backslash key.
    let s = if s.len() > 1 {
        s.strip_prefix('\\').unwrap_or(s)
    } else {
        s
    };
    if s.is_empty() {
        return None;
    }

    // '+'-separated notation ("ctrl+shift+b"). A lone "+" is the plus symbol.
    if s.contains('+') && s != "+" {
        return s
            .split('+')
            .map(|part| key_from_name(part.trim()))
            .collect();
    }

    // tmux modifier prefixes.
    if let Some(rest) = s.strip_prefix("C-") {
        return Some(vec![Key::Ctrl, tmux_ctrl_key(rest)?]);
    }
    if let Some(rest) = s.strip_prefix("M-C-") {
        return Some(vec![Key::Alt, Key::Ctrl, tmux_ctrl_key(rest)?]);
    }
    if let Some(rest) = s.strip_prefix("M-S-") {
        // Extension beyond the legacy parser: tmux emits M-S- for Alt+Shift.
        let tail = tmux_modified_key(rest)?;
        return Some(with_modifier(Key::Alt, with_modifier(Key::Shift, tail)));
    }
    if let Some(rest) = s.strip_prefix("M-") {
        let tail = tmux_modified_key(rest)?;
        return Some(with_modifier(Key::Alt, tail));
    }
    if let Some(rest) = s.strip_prefix("S-") {
        let tail = tmux_modified_key(rest)?;
        return Some(with_modifier(Key::Shift, tail));
    }

    // Single character → combo (may include Shift for symbols/uppercase).
    if s.chars().count() == 1 {
        return symbol_to_keys(s.chars().next().unwrap());
    }

    // Multi-character key name ("enter", "F12", "pageup", "VK_RETURN", ...).
    key_from_name(s).map(|k| vec![k])
}

/// Parse a whitespace-separated sequence of chords (the mapper's `seq:`
/// grammar and bare multi-token button values).
///
/// Returns `Some` only when there is at least one token and every token
/// parses as a [`parse_combo`] chord.
pub fn parse_sequence(s: &str) -> Option<Vec<Vec<Key>>> {
    let tokens: Vec<&str> = s.split_whitespace().collect();
    if tokens.is_empty() {
        return None;
    }
    tokens.into_iter().map(parse_combo).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> Vec<Key> {
        parse_combo(s).unwrap_or_else(|| panic!("expected {s:?} to parse"))
    }

    // ── '+' notation (legacy mapper::parse_key_combo semantics) ────────

    #[test]
    fn plus_ctrl_b_case_insensitive() {
        assert_eq!(parse("Ctrl+B"), vec![Key::Ctrl, Key::Char('b')]);
        assert_eq!(parse("ctrl+b"), vec![Key::Ctrl, Key::Char('b')]);
        assert_eq!(
            parse("ctrl+shift+b"),
            vec![Key::Ctrl, Key::Shift, Key::Char('b')]
        );
    }

    #[test]
    fn plus_shift_7() {
        // "Shift+7" stays an explicit Shift + unshifted digit (legacy [Shift, D7]).
        assert_eq!(parse("Shift+7"), vec![Key::Shift, Key::Char('7')]);
    }

    #[test]
    fn plus_single_letters_and_names() {
        assert_eq!(parse("p"), vec![Key::Char('p')]);
        assert_eq!(parse("enter"), vec![Key::Enter]);
        assert_eq!(parse("escape"), vec![Key::Escape]);
        assert_eq!(parse("esc"), vec![Key::Escape]);
        assert_eq!(parse("tab"), vec![Key::Tab]);
        assert_eq!(parse("space"), vec![Key::Space]);
        assert_eq!(parse("up"), vec![Key::Up]);
        assert_eq!(parse("f1"), vec![Key::F(1)]);
        assert_eq!(parse("F12"), vec![Key::F(12)]);
        assert_eq!(parse("pageup"), vec![Key::PageUp]);
        assert_eq!(parse("pagedown"), vec![Key::PageDown]);
        assert_eq!(parse("ctrl+g"), vec![Key::Ctrl, Key::Char('g')]);
        assert_eq!(parse("ctrl+u"), vec![Key::Ctrl, Key::Char('u')]);
    }

    #[test]
    fn plus_punctuation_parts() {
        assert_eq!(parse("ctrl+;"), vec![Key::Ctrl, Key::Char(';')]);
        assert_eq!(parse("ctrl+\\"), vec![Key::Ctrl, Key::Char('\\')]);
        assert_eq!(parse("semicolon"), vec![Key::Char(';')]);
        assert_eq!(parse("backtick"), vec![Key::Char('`')]);
    }

    #[test]
    fn plus_invalid_rejected() {
        assert_eq!(parse_combo(""), None);
        assert_eq!(parse_combo("ctrl+"), None);
        assert_eq!(parse_combo("ctrl+nosuchkey"), None);
        assert_eq!(parse_combo("f25"), None);
        assert_eq!(parse_combo("f0"), None);
    }

    // ── tmux notation (legacy tmux_detect::parse_tmux_key semantics) ───

    #[test]
    fn tmux_ctrl_prefix() {
        assert_eq!(parse("C-b"), vec![Key::Ctrl, Key::Char('b')]);
        assert_eq!(parse("C-a"), vec![Key::Ctrl, Key::Char('a')]);
    }

    #[test]
    fn tmux_alt_prefixes() {
        assert_eq!(parse("M-n"), vec![Key::Alt, Key::Char('n')]);
        assert_eq!(parse("M-C-a"), vec![Key::Alt, Key::Ctrl, Key::Char('a')]);
        assert_eq!(parse("M-Up"), vec![Key::Alt, Key::Up]);
        assert_eq!(parse("M-S-7"), vec![Key::Alt, Key::Shift, Key::Char('7')]);
    }

    #[test]
    fn tmux_shift_prefix_named() {
        assert_eq!(parse("S-Left"), vec![Key::Shift, Key::Left]);
    }

    #[test]
    fn tmux_named_keys() {
        assert_eq!(parse("Space"), vec![Key::Space]);
        assert_eq!(parse("Enter"), vec![Key::Enter]);
        assert_eq!(parse("Escape"), vec![Key::Escape]);
        assert_eq!(parse("Tab"), vec![Key::Tab]);
        assert_eq!(parse("Down"), vec![Key::Down]);
        assert_eq!(parse("Right"), vec![Key::Right]);
    }

    #[test]
    fn tmux_escape_prefix() {
        assert_eq!(parse("\\;"), vec![Key::Char(';')]);
        assert_eq!(parse("\\#"), vec![Key::Shift, Key::Char('3')]);
    }

    #[test]
    fn tmux_single_symbols_expand_shift() {
        // Exact legacy symbol table (kill-window = "&" → [Shift, D7]).
        assert_eq!(parse("&"), vec![Key::Shift, Key::Char('7')]);
        assert_eq!(parse("%"), vec![Key::Shift, Key::Char('5')]);
        assert_eq!(parse("\""), vec![Key::Shift, Key::Char('\'')]);
        assert_eq!(parse("~"), vec![Key::Shift, Key::Char('`')]);
        assert_eq!(parse("{"), vec![Key::Shift, Key::Char('[')]);
        assert_eq!(parse("|"), vec![Key::Shift, Key::Char('\\')]);
        assert_eq!(parse("_"), vec![Key::Shift, Key::Char('-')]);
        assert_eq!(parse("+"), vec![Key::Shift, Key::Char('=')]);
        assert_eq!(parse("!"), vec![Key::Shift, Key::Char('1')]);
        assert_eq!(parse(")"), vec![Key::Shift, Key::Char('0')]);
    }

    #[test]
    fn tmux_single_chars() {
        assert_eq!(parse("c"), vec![Key::Char('c')]);
        assert_eq!(parse("7"), vec![Key::Char('7')]);
        assert_eq!(parse("A"), vec![Key::Shift, Key::Char('a')]);
        assert_eq!(parse("["), vec![Key::Char('[')]);
        assert_eq!(parse("\\"), vec![Key::Char('\\')]);
        assert_eq!(parse(" "), vec![Key::Space]);
    }

    // ── extended names (new domain) ────────────────────────────────────

    #[test]
    fn extended_names_parse() {
        assert_eq!(parse("f13"), vec![Key::F(13)]);
        assert_eq!(parse("F24"), vec![Key::F(24)]);
        assert_eq!(parse("kp1"), vec![Key::Kp1]);
        assert_eq!(parse("numpad1"), vec![Key::Kp1]);
        assert_eq!(parse("kpenter"), vec![Key::KpEnter]);
        assert_eq!(parse("volup"), vec![Key::VolumeUp]);
        assert_eq!(parse("volumeup"), vec![Key::VolumeUp]);
        assert_eq!(parse("playpause"), vec![Key::MediaPlayPause]);
        assert_eq!(parse("play"), vec![Key::MediaPlayPause]);
        assert_eq!(parse("altgr"), vec![Key::RightAlt]);
        assert_eq!(parse("ralt"), vec![Key::RightAlt]);
        assert_eq!(parse("rctrl"), vec![Key::RightCtrl]);
        assert_eq!(parse("rshift"), vec![Key::RightShift]);
        assert_eq!(parse("rsuper"), vec![Key::RightSuper]);
        assert_eq!(parse("102nd"), vec![Key::Iso102nd]);
        assert_eq!(parse("iso"), vec![Key::Iso102nd]);
        assert_eq!(parse("ro"), vec![Key::Ro]);
        assert_eq!(parse("abnt"), vec![Key::Ro]);
        assert_eq!(parse("clear"), vec![Key::Clear]);
        assert_eq!(parse("sleep"), vec![Key::Sleep]);
        assert_eq!(parse("browserback"), vec![Key::BrowserBack]);
        assert_eq!(parse("launchapp2"), vec![Key::LaunchApp2]);
    }

    #[test]
    fn compose_aliases_resolve_to_context_menu_key() {
        for name in [
            "menu",
            "apps",
            "compose",
            "context",
            "contextmenu",
            "ContextMenu",
        ] {
            assert_eq!(parse(name), vec![Key::Compose], "{name}");
            assert_eq!(Key::Compose.to_win_vk(), (0x5D, None), "{name}");
        }
    }

    #[test]
    fn vk_names_parse() {
        assert_eq!(parse("VK_RETURN"), vec![Key::Enter]);
        assert_eq!(parse("vk_lwin"), vec![Key::Super]);
        assert_eq!(parse("VK_OEM_1"), vec![Key::Char(';')]);
        assert_eq!(parse("VK_OEM_102"), vec![Key::Iso102nd]);
        assert_eq!(parse("VK_ABNT_C1"), vec![Key::Ro]);
        assert_eq!(parse("VK_NUMPAD7"), vec![Key::Kp7]);
        assert_eq!(parse("VK_F13"), vec![Key::F(13)]);
        assert_eq!(parse("VK_VOLUME_UP"), vec![Key::VolumeUp]);
        assert_eq!(parse("VK_BROWSER_BACK"), vec![Key::BrowserBack]);
        assert_eq!(parse("VK_APPS"), vec![Key::Compose]);
        assert_eq!(parse("VK_RCONTROL"), vec![Key::RightCtrl]);
        assert_eq!(parse_combo("VK_NO_SUCH_KEY"), None);
    }

    #[test]
    fn raw_vk_codes_parse() {
        assert_eq!(parse("vk:0x5B"), vec![Key::Super]);
        assert_eq!(parse("vk:0X5b"), vec![Key::Super]);
        assert_eq!(parse("vk:91"), vec![Key::Super]); // decimal 91 = 0x5B
        assert_eq!(parse("vk:0x0D"), vec![Key::Enter]); // KpEnter is extended-flag only
        assert_eq!(parse("vk:0x0C"), vec![Key::Clear]);
        assert_eq!(parse("vk:0xE2"), vec![Key::Iso102nd]);
        assert_eq!(parse("vk:0x41"), vec![Key::Char('a')]);
        assert_eq!(parse("vk:0xBA"), vec![Key::Char(';')]);
        assert_eq!(parse_combo("vk:0xFF"), None);
        assert_eq!(parse_combo("vk:0x"), None);
        assert_eq!(parse_combo("vk:nothex"), None);
        assert_eq!(parse("ctrl+vk:0xA5"), vec![Key::Ctrl, Key::RightAlt]);
    }

    #[test]
    fn vk_table_round_trips() {
        let keys = [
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
        for key in keys {
            let (vk, _) = key.to_win_vk();
            assert_ne!(vk, 0, "{key:?} has no VK");
            assert_eq!(key_from_win_vk(vk), Some(key), "{key:?} via {vk:#04x}");
            assert_eq!(parse(&format!("vk:0x{vk:02X}")), vec![key], "{key:?}");
        }
        for n in 1..=24u8 {
            let key = Key::F(n);
            let (vk, _) = key.to_win_vk();
            assert_ne!(vk, 0, "F{n} has no VK");
            assert_eq!(key_from_win_vk(vk), Some(key), "F{n} via {vk:#04x}");
        }
        for c in ['a', 'z', '0', '9', ';', '[', '/', '`'] {
            let key = Key::Char(c);
            let (vk, _) = key.to_win_vk();
            assert_ne!(vk, 0, "{c:?} has no VK");
            assert_eq!(key_from_win_vk(vk), Some(key), "{c:?} via {vk:#04x}");
        }
        // KpEnter's numeric VK is VK_RETURN: it cannot round-trip by code.
        assert_eq!(Key::KpEnter.to_win_vk(), (0x0D, None));
        assert_eq!(key_from_win_vk(0x0D), Some(Key::Enter));
    }

    // ── parse_sequence ────────────────────────────────────────────────

    #[test]
    fn sequence_parses_whitespace_separated_chords() {
        assert_eq!(
            parse_sequence("C-b p"),
            Some(vec![vec![Key::Ctrl, Key::Char('b')], vec![Key::Char('p')]])
        );
        assert_eq!(
            parse_sequence("ctrl+x  ctrl+k"),
            Some(vec![
                vec![Key::Ctrl, Key::Char('x')],
                vec![Key::Ctrl, Key::Char('k')]
            ])
        );
        assert_eq!(parse_sequence("f13"), Some(vec![vec![Key::F(13)]]));
    }

    #[test]
    fn sequence_rejects_empty_or_invalid() {
        assert_eq!(parse_sequence(""), None);
        assert_eq!(parse_sequence("   "), None);
        assert_eq!(parse_sequence("C-b nosuchkey"), None);
    }

    // ── lowering ───────────────────────────────────────────────────────

    #[test]
    fn win_vk_matches_legacy_codes() {
        assert_eq!(Key::Enter.to_win_vk(), (0x0D, None)); // VK_RETURN
        assert_eq!(Key::Escape.to_win_vk(), (0x1B, None));
        assert_eq!(Key::Tab.to_win_vk(), (0x09, None));
        assert_eq!(Key::Up.to_win_vk(), (0x26, None));
        assert_eq!(Key::Down.to_win_vk(), (0x28, None));
        assert_eq!(Key::Left.to_win_vk(), (0x25, None));
        assert_eq!(Key::Right.to_win_vk(), (0x27, None));
        assert_eq!(Key::Alt.to_win_vk(), (0x12, None)); // VK_MENU
        assert_eq!(Key::Shift.to_win_vk(), (0x10, None));
        assert_eq!(Key::Ctrl.to_win_vk(), (0x11, None)); // VK_CONTROL
        assert_eq!(Key::Super.to_win_vk(), (0x5B, None)); // VK_LWIN
        assert_eq!(Key::Space.to_win_vk(), (0x20, None));
        assert_eq!(Key::Char('b').to_win_vk(), (0x42, None));
        assert_eq!(Key::Char('7').to_win_vk(), (0x37, None));
        assert_eq!(Key::Char(';').to_win_vk(), (0xBA, None)); // VK_OEM_1
        assert_eq!(Key::Char('[').to_win_vk(), (0xDB, None)); // VK_OEM_4
        assert_eq!(Key::Char(']').to_win_vk(), (0xDD, None)); // VK_OEM_6
        assert_eq!(Key::Char('\\').to_win_vk(), (0xDC, None)); // VK_OEM_5
        assert_eq!(Key::Char('\'').to_win_vk(), (0xDE, None)); // VK_OEM_7
        assert_eq!(Key::Char('/').to_win_vk(), (0xBF, None)); // VK_OEM_2
        assert_eq!(Key::Char('-').to_win_vk(), (0xBD, None)); // VK_OEM_MINUS
        assert_eq!(Key::Char('=').to_win_vk(), (0xBB, None)); // VK_OEM_PLUS
        assert_eq!(Key::Char(',').to_win_vk(), (0xBC, None));
        assert_eq!(Key::Char('.').to_win_vk(), (0xBE, None));
        assert_eq!(Key::Char('`').to_win_vk(), (0xC0, None));
        assert_eq!(Key::F(1).to_win_vk(), (0x70, None));
        assert_eq!(Key::F(12).to_win_vk(), (0x7B, None));
        assert_eq!(Key::F(13).to_win_vk(), (0x7C, None));
        assert_eq!(Key::F(24).to_win_vk(), (0x87, None));
        assert_eq!(Key::F(25).to_win_vk(), (0, None));
    }

    #[test]
    fn win_vk_matches_ms_table_for_extended_domain() {
        assert_eq!(Key::RightCtrl.to_win_vk(), (0xA3, None)); // VK_RCONTROL
        assert_eq!(Key::RightAlt.to_win_vk(), (0xA5, None)); // VK_RMENU
        assert_eq!(Key::RightShift.to_win_vk(), (0xA2, None)); // VK_RSHIFT
        assert_eq!(Key::RightSuper.to_win_vk(), (0x5C, None)); // VK_RWIN
        assert_eq!(Key::Compose.to_win_vk(), (0x5D, None)); // VK_APPS
        assert_eq!(Key::Clear.to_win_vk(), (0x0C, None)); // VK_CLEAR
        assert_eq!(Key::Iso102nd.to_win_vk(), (0xE2, None)); // VK_OEM_102
        assert_eq!(Key::Ro.to_win_vk(), (0xC1, None)); // VK_ABNT_C1
        assert_eq!(Key::Kp0.to_win_vk(), (0x60, None));
        assert_eq!(Key::Kp9.to_win_vk(), (0x69, None));
        assert_eq!(Key::KpMultiply.to_win_vk(), (0x6A, None));
        assert_eq!(Key::KpAdd.to_win_vk(), (0x6B, None));
        assert_eq!(Key::KpSubtract.to_win_vk(), (0x6D, None));
        assert_eq!(Key::KpDecimal.to_win_vk(), (0x6E, None));
        assert_eq!(Key::KpDivide.to_win_vk(), (0x6F, None));
        assert_eq!(Key::VolumeMute.to_win_vk(), (0xAD, None));
        assert_eq!(Key::VolumeDown.to_win_vk(), (0xAE, None));
        assert_eq!(Key::VolumeUp.to_win_vk(), (0xAF, None));
        assert_eq!(Key::MediaNext.to_win_vk(), (0xB0, None));
        assert_eq!(Key::MediaPrev.to_win_vk(), (0xB1, None));
        assert_eq!(Key::MediaStop.to_win_vk(), (0xB2, None));
        assert_eq!(Key::MediaPlayPause.to_win_vk(), (0xB3, None));
        assert_eq!(Key::BrowserBack.to_win_vk(), (0xA6, None));
        assert_eq!(Key::BrowserForward.to_win_vk(), (0xA7, None));
        assert_eq!(Key::BrowserRefresh.to_win_vk(), (0xA8, None));
        assert_eq!(Key::BrowserSearch.to_win_vk(), (0xAA, None));
        assert_eq!(Key::BrowserHome.to_win_vk(), (0xAC, None));
        assert_eq!(Key::Sleep.to_win_vk(), (0x5F, None));
        assert_eq!(Key::LaunchMail.to_win_vk(), (0xB4, None));
        assert_eq!(Key::LaunchApp1.to_win_vk(), (0xB6, None));
        assert_eq!(Key::LaunchApp2.to_win_vk(), (0xB7, None));
    }

    #[test]
    fn win_vk_shifted_chars_report_shift_base() {
        assert_eq!(Key::Char('&').to_win_vk(), (0x37, Some('7')));
        assert_eq!(Key::Char('!').to_win_vk(), (0x31, Some('1')));
        assert_eq!(Key::Char('B').to_win_vk(), (0x42, Some('b')));
        assert_eq!(Key::Char('"').to_win_vk(), (0xDE, Some('\'')));
        assert_eq!(Key::Char('+').to_win_vk(), (0xBB, Some('=')));
    }

    #[test]
    fn needs_shift_table() {
        assert!(Key::Char('&').needs_shift());
        assert!(Key::Char('A').needs_shift());
        assert!(Key::Char('~').needs_shift());
        assert!(!Key::Char('a').needs_shift());
        assert!(!Key::Char('7').needs_shift());
        assert!(!Key::Char(';').needs_shift());
        assert!(!Key::Shift.needs_shift());
        assert!(!Key::Enter.needs_shift());
        assert!(!Key::RightShift.needs_shift());
    }

    #[test]
    fn unmappable_chars_lower_to_zero() {
        assert_eq!(Key::Char('🚀').to_win_vk(), (0, None));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn evdev_lowering_us_layout() {
        use evdev::KeyCode;
        assert_eq!(Key::Ctrl.to_evdev(), KeyCode::KEY_LEFTCTRL);
        assert_eq!(Key::Enter.to_evdev(), KeyCode::KEY_ENTER);
        assert_eq!(Key::Escape.to_evdev(), KeyCode::KEY_ESC);
        assert_eq!(Key::Char('a').to_evdev(), KeyCode::KEY_A);
        assert_eq!(Key::Char('A').to_evdev(), KeyCode::KEY_A);
        assert_eq!(Key::Char('7').to_evdev(), KeyCode::KEY_7);
        assert_eq!(Key::Char('&').to_evdev(), KeyCode::KEY_7);
        assert_eq!(Key::Char(';').to_evdev(), KeyCode::KEY_SEMICOLON);
        assert_eq!(Key::Char('[').to_evdev(), KeyCode::KEY_LEFTBRACE);
        assert_eq!(Key::Char('`').to_evdev(), KeyCode::KEY_GRAVE);
        assert_eq!(Key::F(5).to_evdev(), KeyCode::KEY_F5);
        assert_eq!(Key::PrintScreen.to_evdev(), KeyCode::KEY_SYSRQ);
        assert_eq!(Key::Char('🚀').to_evdev(), KeyCode::KEY_RESERVED);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn evdev_lowering_extended_domain() {
        use evdev::KeyCode;
        assert_eq!(Key::RightCtrl.to_evdev(), KeyCode::KEY_RIGHTCTRL);
        assert_eq!(Key::RightAlt.to_evdev(), KeyCode::KEY_RIGHTALT);
        assert_eq!(Key::RightShift.to_evdev(), KeyCode::KEY_RIGHTSHIFT);
        assert_eq!(Key::RightSuper.to_evdev(), KeyCode::KEY_RIGHTMETA);
        assert_eq!(Key::Compose.to_evdev(), KeyCode::KEY_COMPOSE);
        assert_eq!(Key::Clear.to_evdev(), KeyCode::KEY_CLEAR);
        assert_eq!(Key::Iso102nd.to_evdev(), KeyCode::KEY_102ND);
        assert_eq!(Key::Ro.to_evdev(), KeyCode::KEY_RO);
        assert_eq!(Key::Kp0.to_evdev(), KeyCode::KEY_KP0);
        assert_eq!(Key::Kp9.to_evdev(), KeyCode::KEY_KP9);
        assert_eq!(Key::KpAdd.to_evdev(), KeyCode::KEY_KPPLUS);
        assert_eq!(Key::KpSubtract.to_evdev(), KeyCode::KEY_KPMINUS);
        assert_eq!(Key::KpMultiply.to_evdev(), KeyCode::KEY_KPASTERISK);
        assert_eq!(Key::KpDivide.to_evdev(), KeyCode::KEY_KPSLASH);
        assert_eq!(Key::KpDecimal.to_evdev(), KeyCode::KEY_KPDOT);
        assert_eq!(Key::KpEnter.to_evdev(), KeyCode::KEY_KPENTER);
        assert_eq!(Key::VolumeUp.to_evdev(), KeyCode::KEY_VOLUMEUP);
        assert_eq!(Key::VolumeDown.to_evdev(), KeyCode::KEY_VOLUMEDOWN);
        assert_eq!(Key::VolumeMute.to_evdev(), KeyCode::KEY_MUTE);
        assert_eq!(Key::MediaPlayPause.to_evdev(), KeyCode::KEY_PLAYPAUSE);
        assert_eq!(Key::MediaNext.to_evdev(), KeyCode::KEY_NEXTSONG);
        assert_eq!(Key::MediaPrev.to_evdev(), KeyCode::KEY_PREVIOUSSONG);
        assert_eq!(Key::MediaStop.to_evdev(), KeyCode::KEY_STOPCD);
        assert_eq!(Key::BrowserBack.to_evdev(), KeyCode::KEY_BACK);
        assert_eq!(Key::BrowserForward.to_evdev(), KeyCode::KEY_FORWARD);
        assert_eq!(Key::BrowserRefresh.to_evdev(), KeyCode::KEY_REFRESH);
        assert_eq!(Key::BrowserHome.to_evdev(), KeyCode::KEY_HOMEPAGE);
        assert_eq!(Key::BrowserSearch.to_evdev(), KeyCode::KEY_SEARCH);
        assert_eq!(Key::Sleep.to_evdev(), KeyCode::KEY_SLEEP);
        assert_eq!(Key::LaunchMail.to_evdev(), KeyCode::KEY_MAIL);
        assert_eq!(Key::LaunchApp1.to_evdev(), KeyCode::KEY_COMPUTER);
        assert_eq!(Key::LaunchApp2.to_evdev(), KeyCode::KEY_CALC);
        assert_eq!(Key::F(13).to_evdev(), KeyCode::KEY_F13);
        assert_eq!(Key::F(24).to_evdev(), KeyCode::KEY_F24);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn every_variant_has_a_desired_lowering() {
        // Named keys must lower to a real evdev code (Char may not).
        let named = [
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
        for key in named {
            assert_ne!(
                key.to_evdev(),
                evdev::KeyCode::KEY_RESERVED,
                "{key:?} has no evdev code"
            );
        }
        for n in 1..=24u8 {
            assert_ne!(
                Key::F(n).to_evdev(),
                evdev::KeyCode::KEY_RESERVED,
                "F{n} has no evdev code"
            );
        }
    }
}
