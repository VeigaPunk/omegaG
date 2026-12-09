//! Active-xkb-layout lowering of typed characters to evdev keycodes.
//!
//! The reverse map contains only characters produced directly by one key with
//! Shift and/or AltGr. Dead keys and compose sequences are deliberately not
//! expanded: typing a dead keysym is not typing the composed character.

use std::cell::OnceCell;
use std::collections::HashMap;
use std::env;
use std::process::Command;

use evdev::KeyCode;
use serde_json::Value;
use xkbcommon::xkb;

/// Modifiers required to produce a character on its physical key.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub altgr: bool,
}

impl Mods {
    fn rank(self) -> (u8, u8) {
        (
            u8::from(self.shift) + u8::from(self.altgr),
            u8::from(self.altgr),
        )
    }
}

fn is_keypad(code: KeyCode) -> bool {
    (KeyCode::KEY_KP7..=KeyCode::KEY_KPDOT).contains(&code)
        || matches!(
            code,
            KeyCode::KEY_KPASTERISK
                | KeyCode::KEY_KPJPCOMMA
                | KeyCode::KEY_KPENTER
                | KeyCode::KEY_KPSLASH
                | KeyCode::KEY_KPEQUAL
                | KeyCode::KEY_KPPLUSMINUS
                | KeyCode::KEY_KPCOMMA
                | KeyCode::KEY_KPLEFTPAREN
                | KeyCode::KEY_KPRIGHTPAREN
        )
}

/// Reverse mapping from a Unicode scalar to a physical key and its modifiers.
#[derive(Debug, Default, Clone)]
pub struct CharMap {
    chars: HashMap<char, (KeyCode, Mods)>,
}

impl CharMap {
    pub fn get(&self, c: char) -> Option<(KeyCode, Mods)> {
        self.chars.get(&c).copied()
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.chars.len()
    }

    fn offer(&mut self, c: char, code: KeyCode, mods: Mods) {
        // Application-keypad mode changes KP keys from characters into escape
        // sequences. Always prefer a main-keyboard source, even when it needs
        // more modifiers; KP keys remain a last resort for KP-only characters.
        let candidate_rank = (is_keypad(code), mods.rank());
        let replace = self.chars.get(&c).is_none_or(|(current_code, current)| {
            candidate_rank < (is_keypad(*current_code), current.rank())
        });
        if replace {
            self.chars.insert(c, (code, mods));
        }
    }

    fn insert_controls(&mut self) {
        self.chars
            .insert(' ', (KeyCode::KEY_SPACE, Mods::default()));
        self.chars.insert('\t', (KeyCode::KEY_TAB, Mods::default()));
        self.chars
            .insert('\n', (KeyCode::KEY_ENTER, Mods::default()));
    }
}

/// RMLVO names used to compile the active keymap. Empty rules/model names ask
/// libxkbcommon for its compiled-in defaults.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutSpec {
    pub rules: String,
    pub model: String,
    pub layout: String,
    pub variant: String,
    pub options: String,
}

impl Default for LayoutSpec {
    fn default() -> Self {
        Self {
            rules: String::new(),
            model: String::new(),
            layout: "us".to_owned(),
            variant: String::new(),
            options: String::new(),
        }
    }
}

/// Build a direct-character reverse map for one layout.
///
/// Invalid RMLVO data produces a map containing only Space, Tab and Return;
/// callers can still apply their normal US-key fallback for other characters.
#[cfg(test)]
pub fn build_map(layout: &str, variant: &str, options: &str) -> CharMap {
    build_map_rmlvo(&LayoutSpec {
        layout: layout.to_owned(),
        variant: variant.to_owned(),
        options: options.to_owned(),
        ..LayoutSpec::default()
    })
}

fn build_map_rmlvo(spec: &LayoutSpec) -> CharMap {
    let mut map = CharMap::default();
    map.insert_controls();
    if [
        &spec.rules,
        &spec.model,
        &spec.layout,
        &spec.variant,
        &spec.options,
    ]
    .into_iter()
    .any(|name| name.contains('\0'))
    {
        log::warn!("keymap: RMLVO names may not contain NUL bytes");
        return map;
    }

    // Do not let process-global XKB_DEFAULT_* values alter a pure, explicit
    // compilation. Detection is the only layer that consults the environment.
    let context = xkb::Context::new(xkb::CONTEXT_NO_ENVIRONMENT_NAMES);
    let Some(keymap) = xkb::Keymap::new_from_names(
        &context,
        &spec.rules,
        &spec.model,
        &spec.layout,
        &spec.variant,
        Some(spec.options.clone()),
        xkb::KEYMAP_COMPILE_NO_FLAGS,
    ) else {
        log::warn!(
            "keymap: failed to compile rules={:?} model={:?} layout={:?} variant={:?} options={:?}",
            spec.rules,
            spec.model,
            spec.layout,
            spec.variant,
            spec.options
        );
        return map;
    };

    let shift = modifier_mask(&keymap, xkb::MOD_NAME_SHIFT);
    let altgr = modifier_mask(&keymap, xkb::MOD_NAME_ISO_LEVEL3_SHIFT);
    let both = match (shift, altgr) {
        (Some(shift), Some(altgr)) => Some(shift | altgr),
        _ => None,
    };
    let masks = [
        (Mods::default(), Some(0)),
        (
            Mods {
                shift: true,
                altgr: false,
            },
            shift,
        ),
        (
            Mods {
                shift: false,
                altgr: true,
            },
            altgr,
        ),
        (
            Mods {
                shift: true,
                altgr: true,
            },
            both,
        ),
    ];

    let mut state = xkb::State::new(&keymap);
    for raw in keymap.min_keycode().raw()..=keymap.max_keycode().raw() {
        // Linux input-event keycodes are xkb keycodes minus eight.
        let Some(evdev_raw) = raw.checked_sub(8) else {
            continue;
        };
        if evdev_raw == 0 || evdev_raw > u32::from(KeyCode::KEY_MICMUTE.0) {
            continue;
        }
        let key = xkb::Keycode::new(raw);
        // The range check above proves this conversion lossless.
        let code = KeyCode::new(evdev_raw as u16);
        for level in 0..keymap.num_levels_for_key(key, 0) {
            for &(mods, mask) in &masks {
                let Some(mask) = mask else {
                    continue;
                };
                state.update_mask(mask, 0, 0, 0, 0, 0);
                // A level is usable with this modifier mask only when xkb's
                // own state machine selects it. This handles layouts whose
                // level ordering differs from the usual Shift/AltGr order.
                if state.key_get_level(key, 0) != level {
                    continue;
                }
                let syms = keymap.key_get_syms_by_level(key, 0, level);
                if syms.len() != 1 {
                    continue;
                }
                let scalar = xkb::keysym_to_utf32(syms[0]);
                let Some(c) = char::from_u32(scalar) else {
                    // Dead keys and non-character keysyms have no Unicode
                    // scalar and therefore never enter the direct map.
                    continue;
                };
                if c.is_control() {
                    continue;
                }
                map.offer(c, code, mods);
            }
        }
    }

    map.insert_controls();
    map
}

fn modifier_mask(keymap: &xkb::Keymap, name: &str) -> Option<xkb::ModMask> {
    let index = keymap.mod_get_index(name);
    if index == xkb::MOD_INVALID {
        None
    } else {
        1_u32.checked_shl(index)
    }
}

/// Lazily compiled active keymap. The first character lookup compiles once;
/// `reload` detects the active layout again and replaces it immediately.
#[derive(Debug, Default)]
pub struct ActiveKeymap {
    map: OnceCell<CharMap>,
}

impl ActiveKeymap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn map(&mut self) -> &CharMap {
        self.map.get_or_init(|| {
            let spec = detect_layout();
            log::info!(
                "keymap: compiling rules={:?} model={:?} layout={:?} variant={:?} options={:?}",
                spec.rules,
                spec.model,
                spec.layout,
                spec.variant,
                spec.options
            );
            build_map_rmlvo(&spec)
        })
    }

    pub fn reload(&mut self) {
        let spec = detect_layout();
        log::info!(
            "keymap: reloading rules={:?} model={:?} layout={:?} variant={:?} options={:?}",
            spec.rules,
            spec.model,
            spec.layout,
            spec.variant,
            spec.options
        );
        self.map = OnceCell::from(build_map_rmlvo(&spec));
    }
}

/// Detect RMLVO in compositor → environment → localectl → US order.
pub fn detect_layout() -> LayoutSpec {
    if env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        if let Some(spec) = hyprland_layout() {
            return spec;
        }
    }

    if let Ok(layout) = env::var("XKB_DEFAULT_LAYOUT") {
        if !layout.is_empty() {
            return LayoutSpec {
                layout,
                variant: env::var("XKB_DEFAULT_VARIANT").unwrap_or_default(),
                options: env::var("XKB_DEFAULT_OPTIONS").unwrap_or_default(),
                ..LayoutSpec::default()
            };
        }
    }

    localectl_layout().unwrap_or_default()
}

fn hyprland_layout() -> Option<LayoutSpec> {
    let output = Command::new("hyprctl")
        .args(["-j", "devices"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_hyprland_devices(&output.stdout)
}

fn parse_hyprland_devices(json: &[u8]) -> Option<LayoutSpec> {
    let root: Value = serde_json::from_slice(json).ok()?;
    let keyboard = root
        .get("keyboards")?
        .as_array()?
        .iter()
        .find(|keyboard| keyboard.get("main").and_then(Value::as_bool) == Some(true))?;
    let layout = keyboard.get("layout")?.as_str()?;
    if layout.is_empty() {
        return None;
    }
    let index = keyboard
        .get("active_layout_index")
        .and_then(Value::as_u64)
        // Some Hyprland versions exposed the numeric group under this name;
        // current versions use active_layout_index and a descriptive string.
        .or_else(|| keyboard.get("active_keymap").and_then(Value::as_u64))
        .unwrap_or(0) as usize;
    let variant = keyboard
        .get("variant")
        .and_then(Value::as_str)
        .unwrap_or("");

    Some(LayoutSpec {
        rules: keyboard
            .get("rules")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        model: keyboard
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        layout: csv_entry(layout, index).unwrap_or(layout).to_owned(),
        variant: csv_entry(variant, index).unwrap_or("").to_owned(),
        options: keyboard
            .get("options")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
    })
}

fn csv_entry(value: &str, index: usize) -> Option<&str> {
    value.split(',').nth(index)
}

fn localectl_layout() -> Option<LayoutSpec> {
    let output = Command::new("localectl").arg("status").output().ok()?;
    if !output.status.success() {
        return None;
    }
    parse_localectl(&String::from_utf8_lossy(&output.stdout))
}

fn parse_localectl(status: &str) -> Option<LayoutSpec> {
    let mut spec = LayoutSpec {
        layout: String::new(),
        ..LayoutSpec::default()
    };
    for line in status.lines() {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match name.trim() {
            "X11 Layout" => spec.layout = value.to_owned(),
            "X11 Model" => spec.model = value.to_owned(),
            "X11 Variant" => spec.variant = value.to_owned(),
            "X11 Options" => spec.options = value.to_owned(),
            _ => {}
        }
    }
    if spec.layout.is_empty() {
        None
    } else {
        Some(spec)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(map: &CharMap, c: char) -> (KeyCode, Mods) {
        map.get(c).unwrap_or_else(|| panic!("missing {c:?}"))
    }

    #[test]
    fn us_layout_maps_ascii_without_dead_key_composition() {
        let map = build_map("us", "", "");
        assert!(map.len() >= 47);
        assert_eq!(entry(&map, ';'), (KeyCode::KEY_SEMICOLON, Mods::default()));
        assert_eq!(entry(&map, '/'), (KeyCode::KEY_SLASH, Mods::default()));
        assert_eq!(entry(&map, '\\'), (KeyCode::KEY_BACKSLASH, Mods::default()));
        assert_eq!(
            entry(&map, '|'),
            (
                KeyCode::KEY_BACKSLASH,
                Mods {
                    shift: true,
                    altgr: false
                }
            )
        );
        assert_eq!(entry(&map, '['), (KeyCode::KEY_LEFTBRACE, Mods::default()));
        assert_eq!(entry(&map, '`'), (KeyCode::KEY_GRAVE, Mods::default()));
        assert_eq!(
            entry(&map, '~'),
            (
                KeyCode::KEY_GRAVE,
                Mods {
                    shift: true,
                    altgr: false
                }
            )
        );
        assert_eq!(
            entry(&map, '\''),
            (KeyCode::KEY_APOSTROPHE, Mods::default())
        );
        assert_eq!(
            entry(&map, '"'),
            (
                KeyCode::KEY_APOSTROPHE,
                Mods {
                    shift: true,
                    altgr: false
                }
            )
        );
        assert_eq!(map.get('ç'), None);
        assert_eq!(map.get('ã'), None);
        assert_eq!(entry(&map, ' '), (KeyCode::KEY_SPACE, Mods::default()));
        assert_eq!(entry(&map, '\t'), (KeyCode::KEY_TAB, Mods::default()));
        assert_eq!(entry(&map, '\n'), (KeyCode::KEY_ENTER, Mods::default()));
    }

    #[test]
    fn br_abnt2_matches_xkbcli_direct_access_table() {
        let map = build_map("br", "", "compose:caps");
        let no = Mods::default();
        let shift = Mods {
            shift: true,
            altgr: false,
        };
        let altgr = Mods {
            shift: false,
            altgr: true,
        };
        let both = Mods {
            shift: true,
            altgr: true,
        };

        assert_eq!(entry(&map, ';'), (KeyCode::KEY_SLASH, no));
        assert_eq!(entry(&map, '/'), (KeyCode::KEY_RO, no));
        assert_eq!(entry(&map, '|'), (KeyCode::KEY_102ND, shift));
        assert_eq!(entry(&map, '\\'), (KeyCode::KEY_102ND, no));
        assert_eq!(entry(&map, '['), (KeyCode::KEY_RIGHTBRACE, no));
        assert_eq!(entry(&map, '`'), (KeyCode::KEY_LEFTBRACE, both));
        assert_eq!(entry(&map, '~'), (KeyCode::KEY_APOSTROPHE, altgr));
        assert_eq!(entry(&map, '\''), (KeyCode::KEY_GRAVE, no));
        assert_eq!(entry(&map, '"'), (KeyCode::KEY_GRAVE, shift));
        assert_eq!(entry(&map, 'ç'), (KeyCode::KEY_SEMICOLON, no));
        assert_eq!(entry(&map, '('), (KeyCode::KEY_9, shift));
        assert_eq!(entry(&map, ')'), (KeyCode::KEY_0, shift));
        assert_eq!(entry(&map, '*'), (KeyCode::KEY_8, shift));
        assert_eq!(entry(&map, '+'), (KeyCode::KEY_EQUAL, shift));
        assert_eq!(map.get('ã'), None, "ã requires dead_tilde then a");
    }

    #[test]
    fn hyprland_parser_selects_active_comma_separated_group() {
        let json = br#"{
            "keyboards": [{
                "main": true,
                "rules": "evdev",
                "model": "pc105",
                "layout": "us,br",
                "variant": ",abnt2",
                "options": "compose:caps",
                "active_layout_index": 1,
                "active_keymap": "Portuguese (Brazil)"
            }]
        }"#;
        let spec = parse_hyprland_devices(json).unwrap();
        assert_eq!(spec.rules, "evdev");
        assert_eq!(spec.model, "pc105");
        assert_eq!(spec.layout, "br");
        assert_eq!(spec.variant, "abnt2");
        assert_eq!(spec.options, "compose:caps");
    }

    #[test]
    fn localectl_parser_reads_x11_names() {
        let spec = parse_localectl(
            "System Locale: LANG=en_US.UTF-8\n    VC Keymap: br-abnt2\n   X11 Layout: br\n   X11 Model: abnt2\n   X11 Options: terminate:ctrl_alt_bksp\n",
        )
        .unwrap();
        assert_eq!(spec.layout, "br");
        assert_eq!(spec.model, "abnt2");
        assert_eq!(spec.options, "terminate:ctrl_alt_bksp");
    }

    #[test]
    fn print_host_rmlvo_and_br_ascii_punctuation() {
        let spec = detect_layout();
        println!(
            "HOST RMLVO: rules={:?} model={:?} layout={:?} variant={:?} options={:?}",
            spec.rules, spec.model, spec.layout, spec.variant, spec.options
        );
        let map = build_map("br", "", "compose:caps");
        println!("BR ASCII PUNCTUATION (evdev code; Shift/AltGr):");
        for c in (0x21_u8..=0x7e)
            .map(char::from)
            .filter(char::is_ascii_punctuation)
        {
            match map.get(c) {
                Some((code, mods)) => println!(
                    "{c:?} => {} (0x{:02x}) shift={} altgr={}",
                    code.0, code.0, mods.shift, mods.altgr
                ),
                None => println!("{c:?} => UNMAPPABLE"),
            }
        }
    }
}
