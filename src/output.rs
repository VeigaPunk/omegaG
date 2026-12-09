/// Output report builder: desired controller state → raw HID bytes.
///
/// Report formats:
///
/// DualSense USB: Report ID 0x02, 48 bytes
///   Byte 0:  report ID (0x02)
///   Byte 1:  valid flag 0 (0x01 = rumble, 0x02 = haptics, 0x04 = right trigger, 0x08 = left trigger)
///   Byte 2:  valid flag 1 (0x04 = lightbar, 0x10 = player LEDs)
///   Byte 3:  right rumble motor
///   Byte 4:  left rumble motor
///   Byte 44: player indicator LEDs bitmask
///   Byte 45: lightbar red
///   Byte 46: lightbar green
///   Byte 47: lightbar blue
///
/// DualSense BT: Report ID 0x31, 78 bytes
///   Byte 0:  report ID (0x31)
///   Byte 1:  seq_tag | 0x10  (sequence number in high nibble)
///   Byte 2:  tag (0x10 for audio haptics tag)
///   Then same layout as USB offset by +1
///   Last 4 bytes: CRC-32 (seed 0xA2)
///
/// DS4 USB: Report ID 0x05, 32 bytes
///   Byte 0:  report ID (0x05)
///   Byte 1:  flags (0x07 = rumble + lightbar)
///   Byte 2:  0x00
///   Byte 3:  0x00
///   Byte 4:  right rumble motor
///   Byte 5:  left rumble motor
///   Byte 6:  lightbar red
///   Byte 7:  lightbar green
///   Byte 8:  lightbar blue
///
/// DS4 BT: Report ID 0x11, 79 bytes
///   Byte 0:  report ID (0x11)
///   Byte 1:  0x80 (HID output flag)
///   Byte 2:  0x00
///   Byte 3:  0xF7 (enable rumble + lightbar + flash)
///   Byte 6:  right rumble motor
///   Byte 7:  left rumble motor
///   Byte 8:  lightbar red
///   Byte 9:  lightbar green
///   Byte 10: lightbar blue
///   Last 4 bytes: CRC-32 (seed 0xA2)
use crate::controller::{ConnectionType, ControllerType};
use crate::crc32;

/// Desired output state to send to the controller (Windows output loop).
#[cfg(windows)]
#[derive(Debug, Clone, Copy, Default)]
pub struct OutputState {
    pub lightbar_r: u8,
    pub lightbar_g: u8,
    pub lightbar_b: u8,
    pub rumble_left: u8,
    pub rumble_right: u8,
    /// Player indicator LED bitmask (DualSense only).
    /// Bits 0-4 = 5 dots left→right. Bit 5 = instant mode (no fade).
    /// e.g. 0x04 = center dot, 0x24 = center dot + instant.
    pub player_leds: u8,
    /// Mute button LED (DualSense only). 0x00=off, 0x01=on, 0x02=pulse.
    pub mute_led: u8,
}

/// Build an output report. Returns the report as a Vec<u8> ready to write via HID.
#[cfg(windows)]
pub fn build_report(
    ct: ControllerType,
    conn: ConnectionType,
    state: &OutputState,
    bt_seq: &mut u8,
) -> Vec<u8> {
    match (ct, conn) {
        (ControllerType::DualSense | ControllerType::DualSenseEdge, ConnectionType::Usb) => {
            build_dualsense_usb(state)
        }
        (ControllerType::DualSense | ControllerType::DualSenseEdge, ConnectionType::Bluetooth) => {
            build_dualsense_bt(state, bt_seq)
        }
        (ControllerType::Ds4V1 | ControllerType::Ds4V2, ConnectionType::Usb) => {
            build_ds4_usb(state)
        }
        (ControllerType::Ds4V1 | ControllerType::Ds4V2, ConnectionType::Bluetooth) => {
            build_ds4_bt(state)
        }
    }
}

/// DualSense USB output report — matches DS4Windows byte layout exactly.
/// Total: 48 bytes. Report ID 0x02.
#[cfg(windows)]
fn build_dualsense_usb(state: &OutputState) -> Vec<u8> {
    let mut buf = vec![0u8; 48];
    buf[0] = 0x02; // report ID
    buf[1] = 0x0F; // valid_flag0: rumble + triggers (bits 0-3)
    buf[2] = 0x15; // valid_flag1: mic LED (bit0) + lightbar (bit2) + player LEDs (bit4)
    buf[3] = state.rumble_right;
    buf[4] = state.rumble_left;
    buf[9] = state.mute_led; // mute button LED: 0x00=off, 0x01=on, 0x02=pulse
    buf[39] = 0x02; // valid_flag2: bit 1 = lightbar setup control enable
    buf[42] = 0x02; // lightbar_setup: fade out default blue LED
    buf[43] = 0x00; // led_brightness: 0x00=High
    buf[44] = state.player_leds;
    buf[45] = state.lightbar_r;
    buf[46] = state.lightbar_g;
    buf[47] = state.lightbar_b;
    buf
}

/// DualSense BT output report — matches DS4Windows byte layout exactly.
/// Total: 78 bytes. Report ID 0x31. DS4W uses [1]=0x02 fixed tag (no sequence).
#[cfg(windows)]
fn build_dualsense_bt(state: &OutputState, _seq: &mut u8) -> Vec<u8> {
    let mut buf = vec![0u8; 78];
    buf[0] = 0x31; // report ID
    buf[1] = 0x02; // DS4W: fixed data tag (no sequence numbering)
    buf[2] = 0x0F; // valid_flag0: rumble + triggers
    buf[3] = 0x15; // valid_flag1: mic LED (bit0) + lightbar (bit2) + player LEDs (bit4)
    buf[4] = state.rumble_right;
    buf[5] = state.rumble_left;
    buf[10] = state.mute_led; // mute button LED (BT offset +1 vs USB)
    buf[40] = 0x02; // valid_flag2: bit 1 = lightbar setup control enable
    buf[43] = 0x02; // lightbar_setup: fade out default blue LED
    buf[44] = 0x00; // led_brightness: 0x00=High
    buf[45] = state.player_leds;
    buf[46] = state.lightbar_r;
    buf[47] = state.lightbar_g;
    buf[48] = state.lightbar_b;

    // CRC-32 at last 4 bytes
    let crc_offset = buf.len() - 4;
    crc32::stamp(crc32::SEED_OUTPUT, &mut buf, crc_offset);
    buf
}

#[cfg(windows)]
fn build_ds4_usb(state: &OutputState) -> Vec<u8> {
    let mut buf = vec![0u8; 32];
    buf[0] = 0x05; // report ID
    buf[1] = 0x07; // flags: rumble + lightbar
    buf[4] = state.rumble_right;
    buf[5] = state.rumble_left;
    buf[6] = state.lightbar_r;
    buf[7] = state.lightbar_g;
    buf[8] = state.lightbar_b;
    buf
}

#[cfg(windows)]
fn build_ds4_bt(state: &OutputState) -> Vec<u8> {
    let mut buf = vec![0u8; 79];
    buf[0] = 0x11; // report ID
    buf[1] = 0x80; // HID output flag
    buf[3] = 0xF7; // enable rumble + lightbar + flash
    buf[6] = state.rumble_right;
    buf[7] = state.rumble_left;
    buf[8] = state.lightbar_r;
    buf[9] = state.lightbar_g;
    buf[10] = state.lightbar_b;

    // CRC-32 at last 4 bytes
    let crc_offset = buf.len() - 4;
    crc32::stamp(crc32::SEED_OUTPUT, &mut buf, crc_offset);
    buf
}

/// The only controller outputs the Linux daemon owns: the single RGB
/// lightbar zone and the five player-indicator dots (DP §4, CS §1).
///
/// Reports built from this set carry **only** the lightbar and player-LED
/// valid flags, so they never stop kernel `FF_RUMBLE`, reset adaptive
/// triggers another client configured, or fight the kernel's mute LED.
#[cfg(target_os = "linux")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnedOutput {
    pub lightbar: [u8; 3],
    /// Player-indicator bitmask, bits 0–4 (DualSense only; DS4 has none).
    pub player_leds: u8,
}

/// DualSense `valid_flag1` bits (kernel `hid-playstation.c`).
#[cfg(target_os = "linux")]
const DS_FLAG1_LIGHTBAR: u8 = 0x04;
#[cfg(target_os = "linux")]
const DS_FLAG1_PLAYER_LEDS: u8 = 0x10;
/// DS4 `valid_flag0` lightbar bit (kernel `DS4_OUTPUT_VALID_FLAG0_LED`).
#[cfg(target_os = "linux")]
const DS4_FLAG0_LED: u8 = 0x02;

/// Build an output report that sets only [`OwnedOutput`].
///
/// DualSense Bluetooth framing follows the existing DS4Windows builder
/// (`[1] = 0x02`, common block at `[2]`, no sequence number). The kernel
/// driver instead writes `[1] = seq << 4`, `[2] = 0x10`, common block at
/// `[3]` (DP §4 "BT output framing: conflicting evidence"); both are
/// reported to work and neither has been verified on BT hardware here.
#[cfg(target_os = "linux")]
pub fn build_owned_report(ct: ControllerType, conn: ConnectionType, out: &OwnedOutput) -> Vec<u8> {
    let [r, g, b] = out.lightbar;
    match (ct, conn) {
        (ControllerType::DualSense | ControllerType::DualSenseEdge, ConnectionType::Usb) => {
            let mut buf = vec![0u8; 48];
            buf[0] = 0x02;
            buf[2] = DS_FLAG1_LIGHTBAR | DS_FLAG1_PLAYER_LEDS;
            buf[44] = out.player_leds & 0x1F;
            buf[45] = r;
            buf[46] = g;
            buf[47] = b;
            buf
        }
        (ControllerType::DualSense | ControllerType::DualSenseEdge, ConnectionType::Bluetooth) => {
            let mut buf = vec![0u8; 78];
            buf[0] = 0x31;
            buf[1] = 0x02;
            buf[3] = DS_FLAG1_LIGHTBAR | DS_FLAG1_PLAYER_LEDS;
            buf[45] = out.player_leds & 0x1F;
            buf[46] = r;
            buf[47] = g;
            buf[48] = b;
            let crc_offset = buf.len() - 4;
            crc32::stamp(crc32::SEED_OUTPUT, &mut buf, crc_offset);
            buf
        }
        (ControllerType::Ds4V1 | ControllerType::Ds4V2, ConnectionType::Usb) => {
            let mut buf = vec![0u8; 32];
            buf[0] = 0x05;
            buf[1] = DS4_FLAG0_LED;
            buf[6] = r;
            buf[7] = g;
            buf[8] = b;
            buf
        }
        (ControllerType::Ds4V1 | ControllerType::Ds4V2, ConnectionType::Bluetooth) => {
            let mut buf = vec![0u8; 79];
            buf[0] = 0x11;
            buf[1] = 0x80;
            buf[3] = DS4_FLAG0_LED;
            buf[8] = r;
            buf[9] = g;
            buf[10] = b;
            let crc_offset = buf.len() - 4;
            crc32::stamp(crc32::SEED_OUTPUT, &mut buf, crc_offset);
            buf
        }
    }
}

/// Change-only output policy: remembers the last state the controller
/// accepted so identical states are never rewritten.
#[cfg(target_os = "linux")]
#[derive(Debug, Default)]
pub struct OutputTracker {
    last: Option<OwnedOutput>,
}

#[cfg(target_os = "linux")]
impl OutputTracker {
    /// True when `desired` differs from what was last written successfully.
    pub fn needs_write(&self, desired: &OwnedOutput) -> bool {
        self.last.as_ref() != Some(desired)
    }

    /// Record a successful write. Failed writes are not recorded, so the next
    /// change (or reconnect) retries.
    pub fn mark_written(&mut self, written: OwnedOutput) {
        self.last = Some(written);
    }
}

#[cfg(all(test, target_os = "linux"))]
mod owned_tests {
    use super::*;

    const OUT: OwnedOutput = OwnedOutput {
        lightbar: [10, 20, 30],
        player_leds: 0x15,
    };

    #[test]
    fn dualsense_usb_sets_only_lightbar_and_player_flags() {
        let r = build_owned_report(ControllerType::DualSense, ConnectionType::Usb, &OUT);
        assert_eq!(r.len(), 48);
        assert_eq!(r[0], 0x02);
        assert_eq!(r[1], 0x00, "valid_flag0: no rumble/haptics/trigger bits");
        assert_eq!(r[2], 0x14, "valid_flag1: lightbar | player LEDs only");
        assert_eq!(r[39], 0x00, "valid_flag2: no lightbar setup / vibration v2");
        assert_eq!((r[3], r[4]), (0, 0), "motors untouched");
        assert_eq!(r[9], 0, "mute LED untouched");
        assert_eq!(&r[44..48], &[0x15, 10, 20, 30]);
        let set: Vec<usize> = (0..r.len()).filter(|&i| r[i] != 0).collect();
        assert_eq!(set, vec![0, 2, 44, 45, 46, 47]);
    }

    #[test]
    fn dualsense_bt_sets_only_lightbar_and_player_flags_with_crc() {
        let r = build_owned_report(
            ControllerType::DualSenseEdge,
            ConnectionType::Bluetooth,
            &OUT,
        );
        assert_eq!(r.len(), 78);
        assert_eq!((r[0], r[1], r[2], r[3]), (0x31, 0x02, 0x00, 0x14));
        assert_eq!(r[40], 0x00);
        assert_eq!(&r[45..49], &[0x15, 10, 20, 30]);
        assert!(crc32::validate(crc32::SEED_OUTPUT, &r));
        let set: Vec<usize> = (0..74).filter(|&i| r[i] != 0).collect();
        assert_eq!(set, vec![0, 1, 3, 45, 46, 47, 48]);
    }

    #[test]
    fn player_mask_is_limited_to_five_dots() {
        let out = OwnedOutput {
            lightbar: [0; 3],
            player_leds: 0xFF,
        };
        let r = build_owned_report(ControllerType::DualSense, ConnectionType::Usb, &out);
        assert_eq!(r[44], 0x1F);
    }

    #[test]
    fn ds4_sets_only_led_flag() {
        let usb = build_owned_report(ControllerType::Ds4V2, ConnectionType::Usb, &OUT);
        assert_eq!((usb.len(), usb[0], usb[1]), (32, 0x05, 0x02));
        assert_eq!((usb[4], usb[5]), (0, 0));
        assert_eq!(&usb[6..9], &[10, 20, 30]);
        let bt = build_owned_report(ControllerType::Ds4V1, ConnectionType::Bluetooth, &OUT);
        assert_eq!((bt.len(), bt[0], bt[3]), (79, 0x11, 0x02));
        assert_eq!((bt[6], bt[7]), (0, 0));
        assert!(crc32::validate(crc32::SEED_OUTPUT, &bt));
    }

    #[test]
    fn tracker_writes_only_on_change_and_retries_failures() {
        let mut t = OutputTracker::default();
        assert!(t.needs_write(&OUT), "first state after connect is written");
        // Write failed: nothing recorded, so the same state is still due.
        assert!(t.needs_write(&OUT));
        t.mark_written(OUT);
        assert!(!t.needs_write(&OUT), "identical state is never rewritten");
        let next = OwnedOutput {
            player_leds: 0x0A,
            ..OUT
        };
        assert!(t.needs_write(&next));
        t.mark_written(next);
        assert!(t.needs_write(&OUT));
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn dualsense_usb_report_size() {
        let state = OutputState {
            lightbar_r: 255,
            lightbar_g: 128,
            lightbar_b: 0,
            rumble_left: 0,
            rumble_right: 0,
            player_leds: 0,
            mute_led: 0,
        };
        let mut seq = 0u8;
        let report = build_report(
            ControllerType::DualSense,
            ConnectionType::Usb,
            &state,
            &mut seq,
        );
        assert_eq!(report.len(), 48);
        assert_eq!(report[0], 0x02);
        assert_eq!(report[45], 255); // red
        assert_eq!(report[46], 128); // green
        assert_eq!(report[47], 0); // blue
    }

    #[test]
    fn dualsense_player_leds_byte_position() {
        // Center dot + instant mode (0x24) must land at buf[44] (USB) and buf[45] (BT).
        let state = OutputState {
            player_leds: 0x24,
            ..Default::default()
        };
        let mut seq = 0u8;
        let usb = build_report(
            ControllerType::DualSense,
            ConnectionType::Usb,
            &state,
            &mut seq,
        );
        assert_eq!(usb[44], 0x24);
        let bt = build_report(
            ControllerType::DualSense,
            ConnectionType::Bluetooth,
            &state,
            &mut seq,
        );
        assert_eq!(bt[45], 0x24);
    }

    #[test]
    fn dualsense_bt_report_size_and_crc() {
        let state = OutputState::default();
        let mut seq = 0u8;
        let report = build_report(
            ControllerType::DualSense,
            ConnectionType::Bluetooth,
            &state,
            &mut seq,
        );
        assert_eq!(report.len(), 78);
        assert_eq!(report[0], 0x31);
        // Verify CRC is valid
        assert!(crc32::validate(crc32::SEED_OUTPUT, &report));
    }

    #[test]
    fn ds4_usb_report_size() {
        let state = OutputState {
            lightbar_r: 0,
            lightbar_g: 255,
            lightbar_b: 0,
            rumble_left: 128,
            rumble_right: 64,
            player_leds: 0,
            mute_led: 0,
        };
        let mut seq = 0u8;
        let report = build_report(ControllerType::Ds4V2, ConnectionType::Usb, &state, &mut seq);
        assert_eq!(report.len(), 32);
        assert_eq!(report[0], 0x05);
        assert_eq!(report[5], 128); // left rumble
        assert_eq!(report[4], 64); // right rumble
        assert_eq!(report[7], 255); // green
    }

    #[test]
    fn ds4_bt_report_size_and_crc() {
        let state = OutputState::default();
        let mut seq = 0u8;
        let report = build_report(
            ControllerType::Ds4V2,
            ConnectionType::Bluetooth,
            &state,
            &mut seq,
        );
        assert_eq!(report.len(), 79);
        assert_eq!(report[0], 0x11);
        assert!(crc32::validate(crc32::SEED_OUTPUT, &report));
    }

    #[test]
    fn dualsense_bt_fixed_tag() {
        let state = OutputState::default();
        let mut seq = 0u8;
        let r1 = build_report(
            ControllerType::DualSense,
            ConnectionType::Bluetooth,
            &state,
            &mut seq,
        );
        let r2 = build_report(
            ControllerType::DualSense,
            ConnectionType::Bluetooth,
            &state,
            &mut seq,
        );
        // DS4W uses fixed tag 0x02 at byte 1 (no sequence)
        assert_eq!(r1[1], 0x02);
        assert_eq!(r2[1], 0x02);
    }
}
