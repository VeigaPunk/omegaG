//! Linux controller session over the kernel `hid-playstation` driver.
//!
//! - **Discovery:** a controller is a HID device whose sysname is
//!   `BBBB:054C:PPPP.NNNN` (bus `0003` USB, `0005` Bluetooth). Its evdev,
//!   hidraw and power-supply nodes are found as udev descendants of that HID
//!   parent, so a uhid-created DualSense bound by the real driver is found
//!   exactly like a USB one (no USB sysfs attributes are read).
//! - **Hotplug:** a udev netlink monitor wrapped in tokio `AsyncFd`; it wakes
//!   only when the kernel announces a device change.
//! - **Input:** evdev `EventStream`s (readiness-driven) for the gamepad and
//!   touchpad nodes, the motion node only while gyro is enabled. The kernel
//!   drops unchanged values, so an untouched controller produces no wakeups.
//!   Events are staged per node and committed on that node's `SYN_REPORT`.
//! - **Mute:** the kernel consumes the mute button. When it is mapped, a
//!   dedicated thread does blocking hidraw reads and forwards mute edges.
//! - **Output:** change-only lightbar/player-LED reports on hidraw, and
//!   `FF_RUMBLE` on the gamepad node.
//!
//! See `docs/recon/IMPLEMENTATION-PLAN.md` ("Linux stack decision", slice B).

use crate::controller::{self, ConnectionType, ControllerType};
use crate::input::{ButtonState, DPad, TouchPoint, UnifiedInput};
use crate::output::{self, OutputTracker, OwnedOutput};
use evdev::{
    AbsoluteAxisCode, EventStream, EventType, FFEffect, FFEffectCode, FFEffectData, FFEffectKind,
    FFReplay, FFTrigger, InputEvent, KeyCode, PropType, SynchronizationCode,
};
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::io::unix::AsyncFd;
use tokio::sync::mpsc;

// ── Controller identity ─────────────────────────────────────────────────

/// Parse a HID device sysname (`0003:054C:0CE6.000D`) into its transport and
/// controller type. `None` for anything that is not a supported Sony pad on
/// USB or Bluetooth.
pub fn parse_hid_id(sysname: &str) -> Option<(ConnectionType, ControllerType)> {
    let mut parts = sysname.split(':');
    let bus = parts.next()?;
    let vid = parts.next()?;
    let pid = parts.next()?.split('.').next()?;
    if parts.next().is_some() {
        return None;
    }
    let conn = match u16::from_str_radix(bus, 16).ok()? {
        0x03 => ConnectionType::Usb,
        0x05 => ConnectionType::Bluetooth,
        _ => return None,
    };
    let ct = controller::identify(
        u16::from_str_radix(vid, 16).ok()?,
        u16::from_str_radix(pid, 16).ok()?,
    )?;
    Some((conn, ct))
}

/// One controller and the device nodes the kernel created for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Controller {
    /// HID parent sysname, e.g. `0003:054C:0CE6.000D` (the `--device` value).
    pub hid_id: String,
    pub kind: ControllerType,
    pub conn: ConnectionType,
    /// `/dev/input/eventN` nodes under the HID parent, sorted.
    pub event_nodes: Vec<PathBuf>,
    pub hidraw: Option<PathBuf>,
    /// Sysfs path of the `power_supply` child, when the driver exposes one.
    pub battery: Option<PathBuf>,
}

impl Controller {
    /// Same physical link with the same set of openable nodes.
    pub fn same_nodes(&self, other: &Controller) -> bool {
        self.hid_id == other.hid_id
            && self.event_nodes == other.event_nodes
            && self.hidraw == other.hidraw
    }
}

/// Pick the controller to drive: restricted to `only` when given, otherwise
/// USB before Bluetooth, then lowest HID id for a stable choice. Controllers
/// whose evdev nodes have not appeared yet are skipped.
pub fn select<'a>(candidates: &'a [Controller], only: Option<&str>) -> Option<&'a Controller> {
    candidates
        .iter()
        .filter(|c| !c.event_nodes.is_empty())
        .filter(|c| only.is_none_or(|id| c.hid_id == id))
        .min_by(|a, b| {
            (a.conn != ConnectionType::Usb)
                .cmp(&(b.conn != ConnectionType::Usb))
                .then_with(|| a.hid_id.cmp(&b.hid_id))
        })
}

/// Enumerate every supported controller currently known to udev.
pub fn scan() -> Vec<Controller> {
    match try_scan() {
        Ok(found) => found,
        Err(e) => {
            log::warn!("udev enumeration failed: {e}");
            Vec::new()
        }
    }
}

fn try_scan() -> io::Result<Vec<Controller>> {
    let mut hid = udev::Enumerator::new()?;
    hid.match_subsystem("hid")?;
    let mut found = Vec::new();
    for dev in hid.scan_devices()? {
        let Some(hid_id) = dev.sysname().to_str() else {
            continue;
        };
        let Some((conn, kind)) = parse_hid_id(hid_id) else {
            continue;
        };
        let mut controller = Controller {
            hid_id: hid_id.to_owned(),
            kind,
            conn,
            event_nodes: Vec::new(),
            hidraw: None,
            battery: None,
        };
        let mut children = udev::Enumerator::new()?;
        children.match_parent(&dev)?;
        children.match_is_initialized()?;
        for child in children.scan_devices()? {
            let subsystem = child.subsystem().and_then(|s| s.to_str());
            let sysname = child.sysname().to_str().unwrap_or_default();
            match subsystem {
                Some("input") if sysname.starts_with("event") => {
                    if let Some(node) = child.devnode() {
                        controller.event_nodes.push(node.to_owned());
                    }
                }
                Some("hidraw") => controller.hidraw = child.devnode().map(Path::to_owned),
                Some("power_supply") => controller.battery = Some(child.syspath().to_owned()),
                _ => {}
            }
        }
        controller.event_nodes.sort();
        found.push(controller);
    }
    Ok(found)
}

/// Battery percentage from the controller's `power_supply` node.
pub fn battery_percent(controller: &Controller) -> Option<u8> {
    let path = controller.battery.as_ref()?.join("capacity");
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

// ── Hotplug ─────────────────────────────────────────────────────────────

/// What a burst of udev events means for the daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hotplug {
    /// A HID/input/hidraw/power-supply device appeared, vanished or was
    /// (un)bound: rescan and reconcile.
    Devices,
    /// Only battery state changed.
    Battery,
}

/// udev netlink monitor for controller add/remove, readiness-driven.
pub struct HotplugMonitor {
    socket: AsyncFd<udev::MonitorSocket>,
}

impl HotplugMonitor {
    /// Must be called inside the tokio runtime.
    pub fn new() -> io::Result<Self> {
        let socket = udev::MonitorBuilder::new()?
            .match_subsystem("hid")?
            .match_subsystem("input")?
            .match_subsystem("hidraw")?
            .match_subsystem("power_supply")?
            .listen()?;
        Ok(Self {
            socket: AsyncFd::new(socket)?,
        })
    }

    /// Wait for the next relevant burst of udev events.
    pub async fn next(&mut self) -> io::Result<Hotplug> {
        loop {
            let mut guard = self.socket.readable().await?;
            let mut seen = None;
            for event in guard.get_inner().iter() {
                let kind = match event.event_type() {
                    udev::EventType::Change => {
                        if event.subsystem().and_then(|s| s.to_str()) == Some("power_supply") {
                            Hotplug::Battery
                        } else {
                            continue;
                        }
                    }
                    udev::EventType::Unknown => continue,
                    _ => Hotplug::Devices,
                };
                if seen != Some(Hotplug::Devices) {
                    seen = Some(kind);
                }
            }
            // The socket is drained (receive returned EAGAIN); tokio only
            // clears readiness if no new edge arrived meanwhile.
            guard.clear_ready();
            if let Some(kind) = seen {
                return Ok(kind);
            }
        }
    }
}

// ── evdev node classification ───────────────────────────────────────────

/// Role of one of the controller's evdev nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    Gamepad,
    Touchpad,
    Motion,
}

/// The capability bits that tell the driver's nodes apart.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NodeCaps {
    pub btn_south: bool,
    pub abs_x: bool,
    pub abs_mt_position_x: bool,
    pub prop_buttonpad: bool,
    pub prop_accelerometer: bool,
}

/// Classify a node. The touchpad also reports pointer-emulation ABS_X and the
/// motion node ABS_X accel, so the property bits are checked first. The
/// headset-jack node (switches only) is `None`.
pub fn classify(caps: &NodeCaps) -> Option<NodeKind> {
    if caps.prop_accelerometer {
        Some(NodeKind::Motion)
    } else if caps.prop_buttonpad || caps.abs_mt_position_x {
        Some(NodeKind::Touchpad)
    } else if caps.btn_south && caps.abs_x {
        Some(NodeKind::Gamepad)
    } else {
        None
    }
}

fn caps_of(dev: &evdev::Device) -> NodeCaps {
    let abs = dev.supported_absolute_axes();
    let has_abs = |code| abs.is_some_and(|a| a.contains(code));
    NodeCaps {
        btn_south: dev
            .supported_keys()
            .is_some_and(|k| k.contains(KeyCode::BTN_SOUTH)),
        abs_x: has_abs(AbsoluteAxisCode::ABS_X),
        abs_mt_position_x: has_abs(AbsoluteAxisCode::ABS_MT_POSITION_X),
        prop_buttonpad: dev.properties().contains(PropType::BUTTONPAD),
        prop_accelerometer: dev.properties().contains(PropType::ACCELEROMETER),
    }
}

// ── Event applier (pure) ────────────────────────────────────────────────

const EV_SYN: u16 = EventType::SYNCHRONIZATION.0;
const EV_KEY: u16 = EventType::KEY.0;
const EV_ABS: u16 = EventType::ABSOLUTE.0;
const SYN_REPORT: u16 = SynchronizationCode::SYN_REPORT.0;

const BTN_SOUTH: u16 = KeyCode::BTN_SOUTH.0;
const BTN_EAST: u16 = KeyCode::BTN_EAST.0;
const BTN_NORTH: u16 = KeyCode::BTN_NORTH.0;
const BTN_WEST: u16 = KeyCode::BTN_WEST.0;
const BTN_TL: u16 = KeyCode::BTN_TL.0;
const BTN_TR: u16 = KeyCode::BTN_TR.0;
const BTN_TL2: u16 = KeyCode::BTN_TL2.0;
const BTN_TR2: u16 = KeyCode::BTN_TR2.0;
const BTN_SELECT: u16 = KeyCode::BTN_SELECT.0;
const BTN_START: u16 = KeyCode::BTN_START.0;
const BTN_MODE: u16 = KeyCode::BTN_MODE.0;
const BTN_THUMBL: u16 = KeyCode::BTN_THUMBL.0;
const BTN_THUMBR: u16 = KeyCode::BTN_THUMBR.0;
const BTN_LEFT: u16 = KeyCode::BTN_LEFT.0;

const ABS_X: u16 = AbsoluteAxisCode::ABS_X.0;
const ABS_Y: u16 = AbsoluteAxisCode::ABS_Y.0;
const ABS_Z: u16 = AbsoluteAxisCode::ABS_Z.0;
const ABS_RX: u16 = AbsoluteAxisCode::ABS_RX.0;
const ABS_RY: u16 = AbsoluteAxisCode::ABS_RY.0;
const ABS_RZ: u16 = AbsoluteAxisCode::ABS_RZ.0;
const ABS_HAT0X: u16 = AbsoluteAxisCode::ABS_HAT0X.0;
const ABS_HAT0Y: u16 = AbsoluteAxisCode::ABS_HAT0Y.0;
const ABS_MT_SLOT: u16 = AbsoluteAxisCode::ABS_MT_SLOT.0;
const ABS_MT_TRACKING_ID: u16 = AbsoluteAxisCode::ABS_MT_TRACKING_ID.0;
const ABS_MT_POSITION_X: u16 = AbsoluteAxisCode::ABS_MT_POSITION_X.0;
const ABS_MT_POSITION_Y: u16 = AbsoluteAxisCode::ABS_MT_POSITION_Y.0;

/// Kernel gyro resolution (`DS_GYRO_RES_PER_DEG_S`), used until the motion
/// node's own absinfo is read.
const DEFAULT_GYRO_RES: i32 = 1024;

#[derive(Debug, Clone, Copy)]
struct PadStage {
    left_stick: (u8, u8),
    right_stick: (u8, u8),
    l2_analog: u8,
    r2_analog: u8,
    buttons: ButtonState,
    hat: (i32, i32),
}

#[derive(Debug, Clone, Copy, Default)]
struct TouchStage {
    points: [TouchPoint; 2],
    click: bool,
    slot: usize,
}

/// Builds [`UnifiedInput`] frames from the driver's evdev events.
///
/// Each node's events are staged separately and committed only on that
/// node's `SYN_REPORT`, so a frame is never half-applied even when the
/// gamepad and touchpad streams interleave.
#[derive(Debug, Clone)]
pub struct FrameAssembler {
    committed: UnifiedInput,
    pad: PadStage,
    touch: TouchStage,
    gyro: [f32; 3],
    gyro_res: [f32; 3],
}

impl Default for FrameAssembler {
    fn default() -> Self {
        let neutral = UnifiedInput::default();
        Self {
            committed: neutral,
            pad: PadStage {
                left_stick: neutral.left_stick,
                right_stick: neutral.right_stick,
                l2_analog: 0,
                r2_analog: 0,
                buttons: ButtonState::default(),
                hat: (0, 0),
            },
            touch: TouchStage::default(),
            gyro: [0.0; 3],
            gyro_res: [DEFAULT_GYRO_RES as f32; 3],
        }
    }
}

fn axis_u8(value: i32) -> u8 {
    value.clamp(0, u8::MAX as i32) as u8
}

fn axis_u16(value: i32) -> u16 {
    value.clamp(0, u16::MAX as i32) as u16
}

/// D-pad from `ABS_HAT0X`/`ABS_HAT0Y` (-1 = left/up, 1 = right/down).
fn hat_to_dpad(x: i32, y: i32) -> DPad {
    match (x.signum(), y.signum()) {
        (0, -1) => DPad::Up,
        (1, -1) => DPad::UpRight,
        (1, 0) => DPad::Right,
        (1, 1) => DPad::DownRight,
        (0, 1) => DPad::Down,
        (-1, 1) => DPad::DownLeft,
        (-1, 0) => DPad::Left,
        (-1, -1) => DPad::UpLeft,
        _ => DPad::Neutral,
    }
}

impl FrameAssembler {
    /// The last committed frame.
    pub fn current(&self) -> UnifiedInput {
        self.committed
    }

    /// Gyro resolution (units per deg/s) for `[ABS_RX, ABS_RY, ABS_RZ]`
    /// from the motion node's absinfo; non-positive values are ignored.
    pub fn set_gyro_resolution(&mut self, res: [i32; 3]) {
        for (scale, r) in self.gyro_res.iter_mut().zip(res) {
            if r > 0 {
                *scale = r as f32;
            }
        }
    }

    /// Apply one event from `node`. Returns the new frame when a
    /// `SYN_REPORT` changed the committed state.
    pub fn apply(
        &mut self,
        node: NodeKind,
        ty: u16,
        code: u16,
        value: i32,
    ) -> Option<UnifiedInput> {
        if ty == EV_SYN {
            return if code == SYN_REPORT {
                self.commit(node)
            } else {
                None
            };
        }
        match node {
            NodeKind::Gamepad => self.stage_gamepad(ty, code, value),
            NodeKind::Touchpad => self.stage_touchpad(ty, code, value),
            NodeKind::Motion => self.stage_motion(ty, code, value),
        }
        None
    }

    /// Mute button state from hidraw (the kernel emits no evdev event).
    pub fn set_mute(&mut self, pressed: bool) -> Option<UnifiedInput> {
        self.replace(|input| input.buttons.mute = pressed)
    }

    /// Motion sensors closed: report "not reading" instead of a stale rate.
    pub fn clear_gyro(&mut self) -> Option<UnifiedInput> {
        self.replace(|input| input.gyro = None)
    }

    fn stage_gamepad(&mut self, ty: u16, code: u16, value: i32) {
        let pad = &mut self.pad;
        if ty == EV_KEY {
            let pressed = value != 0;
            let b = &mut pad.buttons;
            match code {
                BTN_SOUTH => b.cross = pressed,
                BTN_EAST => b.circle = pressed,
                BTN_NORTH => b.triangle = pressed,
                BTN_WEST => b.square = pressed,
                BTN_TL => b.l1 = pressed,
                BTN_TR => b.r1 = pressed,
                BTN_TL2 => b.l2 = pressed,
                BTN_TR2 => b.r2 = pressed,
                BTN_SELECT => b.share = pressed,
                BTN_START => b.options = pressed,
                BTN_THUMBL => b.l3 = pressed,
                BTN_THUMBR => b.r3 = pressed,
                BTN_MODE => b.ps = pressed,
                _ => {}
            }
        } else if ty == EV_ABS {
            match code {
                ABS_X => pad.left_stick.0 = axis_u8(value),
                ABS_Y => pad.left_stick.1 = axis_u8(value),
                ABS_RX => pad.right_stick.0 = axis_u8(value),
                ABS_RY => pad.right_stick.1 = axis_u8(value),
                ABS_Z => pad.l2_analog = axis_u8(value),
                ABS_RZ => pad.r2_analog = axis_u8(value),
                ABS_HAT0X => pad.hat.0 = value,
                ABS_HAT0Y => pad.hat.1 = value,
                _ => {}
            }
        }
    }

    fn stage_touchpad(&mut self, ty: u16, code: u16, value: i32) {
        let touch = &mut self.touch;
        if ty == EV_KEY {
            if code == BTN_LEFT {
                touch.click = value != 0;
            }
            return;
        }
        if ty != EV_ABS {
            return;
        }
        if code == ABS_MT_SLOT {
            // Out-of-range slots park writes past the two tracked contacts.
            touch.slot = usize::try_from(value).unwrap_or(usize::MAX);
            return;
        }
        let Some(point) = touch.points.get_mut(touch.slot) else {
            return;
        };
        match code {
            ABS_MT_TRACKING_ID => point.active = value >= 0,
            ABS_MT_POSITION_X => point.x = axis_u16(value),
            ABS_MT_POSITION_Y => point.y = axis_u16(value),
            _ => {}
        }
    }

    fn stage_motion(&mut self, ty: u16, code: u16, value: i32) {
        if ty != EV_ABS {
            return;
        }
        let axis = match code {
            ABS_RX => 0,
            ABS_RY => 1,
            ABS_RZ => 2,
            _ => return,
        };
        self.gyro[axis] = value as f32 / self.gyro_res[axis];
    }

    fn commit(&mut self, node: NodeKind) -> Option<UnifiedInput> {
        let pad = self.pad;
        let touch = self.touch;
        let gyro = self.gyro;
        self.replace(|input| match node {
            NodeKind::Gamepad => {
                input.left_stick = pad.left_stick;
                input.right_stick = pad.right_stick;
                input.l2_analog = pad.l2_analog;
                input.r2_analog = pad.r2_analog;
                let (touchpad, mute) = (input.buttons.touchpad, input.buttons.mute);
                input.buttons = ButtonState {
                    dpad: hat_to_dpad(pad.hat.0, pad.hat.1),
                    touchpad,
                    mute,
                    ..pad.buttons
                };
            }
            NodeKind::Touchpad => {
                input.touchpad = touch.points;
                input.buttons.touchpad = touch.click;
            }
            NodeKind::Motion => input.gyro = Some(gyro),
        })
    }

    fn replace(&mut self, change: impl FnOnce(&mut UnifiedInput)) -> Option<UnifiedInput> {
        let mut next = self.committed;
        change(&mut next);
        if same_input(&next, &self.committed) {
            return None;
        }
        self.committed = next;
        Some(next)
    }
}

/// `UnifiedInput` has no `PartialEq` (it carries floats); compare fieldwise.
fn same_input(a: &UnifiedInput, b: &UnifiedInput) -> bool {
    a.left_stick == b.left_stick
        && a.right_stick == b.right_stick
        && a.l2_analog == b.l2_analog
        && a.r2_analog == b.r2_analog
        && a.buttons == b.buttons
        && a.touchpad == b.touchpad
        && a.gyro == b.gyro
}

// ── Mute (hidraw) ───────────────────────────────────────────────────────

/// Mute-button bit of a DualSense hidraw input report: USB report `0x01`
/// (64 B) byte 10 bit 2, Bluetooth report `0x31` (78 B) byte 11 bit 2
/// (DP §2/§3). `None` for other reports and for DS4 (no mute button).
pub fn mute_bit(kind: ControllerType, report: &[u8]) -> Option<bool> {
    if !kind.is_dualsense() {
        return None;
    }
    let byte = match (report.len(), report.first()) {
        (64, Some(0x01)) => report[10],
        (78, Some(0x31)) => report[11],
        _ => return None,
    };
    Some(byte & 0x04 != 0)
}

/// Blocking reader thread: forwards mute-bit edges until the device goes away
/// or the session drops the receiver.
fn spawn_mute_reader(
    hidraw: Arc<File>,
    kind: ControllerType,
) -> io::Result<mpsc::UnboundedReceiver<bool>> {
    let (tx, rx) = mpsc::unbounded_channel();
    std::thread::Builder::new()
        .name("hidraw-mute".into())
        .spawn(move || {
            let mut buf = [0u8; 128];
            let mut last = false;
            loop {
                let n = match (&*hidraw).read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                };
                if tx.is_closed() {
                    break;
                }
                if let Some(pressed) = mute_bit(kind, &buf[..n])
                    && pressed != last
                {
                    last = pressed;
                    if tx.send(pressed).is_err() {
                        break;
                    }
                }
            }
        })?;
    Ok(rx)
}

// ── Session ─────────────────────────────────────────────────────────────

/// What to open for a session.
#[derive(Debug, Clone, Copy)]
pub struct SessionOptions {
    /// Take the touchpad exclusively so libinput stops moving the pointer.
    pub grab_touchpad: bool,
    /// Read the motion-sensor node (gyro configured and enabled).
    pub motion: bool,
    /// Run the hidraw mute reader (mute is mapped).
    pub mute: bool,
    /// Open hidraw for lightbar/player-LED output.
    pub output: bool,
}

/// An open controller: event streams, hidraw, rumble effect.
pub struct Session {
    controller: Controller,
    gamepad: EventStream,
    touchpad: Option<EventStream>,
    motion: Option<EventStream>,
    motion_path: Option<PathBuf>,
    hidraw: Option<Arc<File>>,
    mute_rx: Option<mpsc::UnboundedReceiver<bool>>,
    rumble: Option<FFEffect>,
    frame: FrameAssembler,
    output: OutputTracker,
}

enum Wake {
    Event(NodeKind, io::Result<InputEvent>),
    Mute(Option<bool>),
}

async fn next_opt(stream: &mut Option<EventStream>) -> io::Result<InputEvent> {
    match stream {
        Some(s) => s.next_event().await,
        None => std::future::pending().await,
    }
}

async fn recv_opt(rx: &mut Option<mpsc::UnboundedReceiver<bool>>) -> Option<bool> {
    match rx {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

fn gyro_resolution(dev: &evdev::Device) -> io::Result<[i32; 3]> {
    let mut res = [DEFAULT_GYRO_RES; 3];
    for (code, info) in dev.get_absinfo()? {
        match code {
            AbsoluteAxisCode::ABS_RX => res[0] = info.resolution(),
            AbsoluteAxisCode::ABS_RY => res[1] = info.resolution(),
            AbsoluteAxisCode::ABS_RZ => res[2] = info.resolution(),
            _ => {}
        }
    }
    Ok(res)
}

impl Session {
    /// Open the controller's nodes. Fails when no gamepad node can be opened.
    /// Must be called inside the tokio runtime.
    pub fn open(controller: Controller, opts: SessionOptions) -> io::Result<Self> {
        let mut gamepad = None;
        let mut touchpad = None;
        let mut motion = None;
        let mut motion_path = None;
        for path in &controller.event_nodes {
            let dev = match evdev::Device::open(path) {
                Ok(dev) => dev,
                Err(e) => {
                    log::warn!("Cannot open {}: {e}", path.display());
                    continue;
                }
            };
            match classify(&caps_of(&dev)) {
                Some(NodeKind::Gamepad) => gamepad = Some(dev),
                Some(NodeKind::Touchpad) => touchpad = Some(dev),
                Some(NodeKind::Motion) => {
                    motion_path = Some(path.clone());
                    if opts.motion {
                        motion = Some(dev);
                    }
                }
                None => {}
            }
        }
        let gamepad = gamepad.ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "no readable gamepad evdev node")
        })?;

        let mut frame = FrameAssembler::default();
        // Seed sticks/triggers/hat from the kernel's current values so an
        // off-centre stick at connect is not mistaken for centre.
        for (code, info) in gamepad.get_absinfo()? {
            frame.apply(NodeKind::Gamepad, EV_ABS, code.0, info.value());
        }
        frame.apply(NodeKind::Gamepad, EV_SYN, SYN_REPORT, 0);
        if let Some(dev) = &motion {
            frame.set_gyro_resolution(gyro_resolution(dev)?);
        }

        let touchpad = match touchpad {
            Some(mut dev) => {
                if opts.grab_touchpad
                    && let Err(e) = dev.grab()
                {
                    log::warn!("Touchpad grab failed (pointer may move twice): {e}");
                }
                Some(dev.into_event_stream()?)
            }
            None => {
                log::warn!("{}: no touchpad node", controller.hid_id);
                None
            }
        };

        let hidraw = match (&controller.hidraw, opts.output || opts.mute) {
            (Some(path), true) => match std::fs::OpenOptions::new()
                .read(opts.mute)
                .write(true)
                .open(path)
            {
                Ok(file) => Some(Arc::new(file)),
                Err(e) => {
                    log::warn!(
                        "Cannot open {} ({e}): lightbar, player LEDs and mute are unavailable. \
                         Install the ds4cc udev rule (uaccess on hidraw).",
                        path.display()
                    );
                    None
                }
            },
            _ => None,
        };
        let mute_rx = match (&hidraw, opts.mute && controller.kind.is_dualsense()) {
            (Some(file), true) => Some(spawn_mute_reader(Arc::clone(file), controller.kind)?),
            _ => None,
        };

        Ok(Self {
            gamepad: gamepad.into_event_stream()?,
            touchpad,
            motion: motion.map(evdev::Device::into_event_stream).transpose()?,
            motion_path,
            hidraw: if opts.output { hidraw } else { None },
            mute_rx,
            rumble: None,
            frame,
            output: OutputTracker::default(),
            controller,
        })
    }

    pub fn controller(&self) -> &Controller {
        &self.controller
    }

    /// Replace the battery path after a rescan without reopening anything.
    pub fn update_controller(&mut self, controller: Controller) {
        self.controller = controller;
    }

    /// The last committed input frame.
    pub fn input(&self) -> UnifiedInput {
        self.frame.current()
    }

    /// Next changed input frame. An error means the controller is gone.
    pub async fn next(&mut self) -> io::Result<UnifiedInput> {
        loop {
            let wake = tokio::select! {
                r = self.gamepad.next_event() => Wake::Event(NodeKind::Gamepad, r),
                r = next_opt(&mut self.touchpad) => Wake::Event(NodeKind::Touchpad, r),
                r = next_opt(&mut self.motion) => Wake::Event(NodeKind::Motion, r),
                m = recv_opt(&mut self.mute_rx) => Wake::Mute(m),
            };
            let frame = match wake {
                Wake::Event(node, ev) => {
                    let ev = ev?;
                    self.frame
                        .apply(node, ev.event_type().0, ev.code(), ev.value())
                }
                Wake::Mute(Some(pressed)) => self.frame.set_mute(pressed),
                Wake::Mute(None) => {
                    self.mute_rx = None;
                    None
                }
            };
            if let Some(frame) = frame {
                return Ok(frame);
            }
        }
    }

    /// Open or close the motion-sensor stream. Returns the changed frame
    /// when closing cleared the gyro reading.
    pub fn set_motion(&mut self, enabled: bool) -> Option<UnifiedInput> {
        if !enabled {
            self.motion = None;
            return self.frame.clear_gyro();
        }
        if self.motion.is_some() {
            return None;
        }
        let Some(path) = &self.motion_path else {
            log::warn!(
                "{}: no motion-sensor node; gyro unavailable",
                self.controller.hid_id
            );
            return None;
        };
        let opened = evdev::Device::open(path).and_then(|dev| {
            let res = gyro_resolution(&dev)?;
            Ok((res, dev.into_event_stream()?))
        });
        match opened {
            Ok((res, stream)) => {
                self.frame.set_gyro_resolution(res);
                self.motion = Some(stream);
            }
            Err(e) => log::warn!("Cannot open motion sensors {}: {e}", path.display()),
        }
        None
    }

    /// Write lightbar + player LEDs when they differ from the last successful
    /// write. One retry on error.
    pub async fn sync_output(&mut self, desired: OwnedOutput) {
        let Some(file) = &self.hidraw else {
            return;
        };
        if !self.output.needs_write(&desired) {
            return;
        }
        let report =
            output::build_owned_report(self.controller.kind, self.controller.conn, &desired);
        let file = Arc::clone(file);
        let written = tokio::task::spawn_blocking(move || {
            let mut last_err = None;
            for _ in 0..2 {
                match (&*file).write(&report) {
                    // One write is one HID report: a remainder cannot be
                    // sent on its own, so a short count is only reported.
                    Ok(n) => {
                        if n < report.len() {
                            log::warn!("Controller LED write was short: {n}/{}", report.len());
                        }
                        return Ok(());
                    }
                    Err(e) => last_err = Some(e),
                }
            }
            Err(last_err.expect("two attempts"))
        })
        .await;
        match written {
            Ok(Ok(())) => self.output.mark_written(desired),
            Ok(Err(e)) => log::warn!("Controller LED write failed: {e}"),
            Err(e) => log::warn!("Controller LED write task failed: {e}"),
        }
    }

    /// Play a rumble pulse: `left` drives the strong motor, `right` the weak
    /// one. The single effect slot is updated in place, never leaked; the
    /// kernel's memless FF layer stops it after `ms` (clamped to 65535).
    pub fn rumble(&mut self, left: u8, right: u8, ms: u32) -> io::Result<()> {
        let data = rumble_effect(left, right, ms);
        let effect = match &mut self.rumble {
            Some(effect) => {
                effect.update(data)?;
                effect
            }
            None => {
                let dev = self.gamepad.device_mut();
                if !dev
                    .supported_ff()
                    .is_some_and(|ff| ff.contains(FFEffectCode::FF_RUMBLE))
                {
                    return Err(io::Error::new(
                        io::ErrorKind::Unsupported,
                        "gamepad has no FF_RUMBLE",
                    ));
                }
                self.rumble.insert(dev.upload_ff_effect(data)?)
            }
        };
        effect.play(1)
    }
}

/// FF_RUMBLE effect data: u8 motor levels scaled to the full u16 range.
pub fn rumble_effect(left: u8, right: u8, ms: u32) -> FFEffectData {
    FFEffectData {
        direction: 0,
        trigger: FFTrigger::default(),
        replay: FFReplay {
            length: ms.min(u16::MAX as u32) as u16,
            delay: 0,
        },
        kind: FFEffectKind::Rumble {
            strong_magnitude: u16::from(left) * 257,
            weak_magnitude: u16::from(right) * 257,
        },
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // The kernel also releases the grab when the fd closes.
        if let Some(tp) = &mut self.touchpad {
            let _ = tp.device_mut().ungrab();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode, value: i32) -> (u16, u16, i32) {
        (EV_KEY, code.0, value)
    }
    fn abs(code: AbsoluteAxisCode, value: i32) -> (u16, u16, i32) {
        (EV_ABS, code.0, value)
    }
    const SYN: (u16, u16, i32) = (EV_SYN, SYN_REPORT, 0);

    fn feed(
        fa: &mut FrameAssembler,
        node: NodeKind,
        events: &[(u16, u16, i32)],
    ) -> Option<UnifiedInput> {
        let mut last = None;
        for &(ty, code, value) in events {
            if let Some(frame) = fa.apply(node, ty, code, value) {
                last = Some(frame);
            }
        }
        last
    }

    #[test]
    fn buttons_map_to_kernel_codes_and_apply_only_on_syn() {
        let mut fa = FrameAssembler::default();
        type Getter = fn(&ButtonState) -> bool;
        let pairs: [(KeyCode, Getter); 13] = [
            (KeyCode::BTN_SOUTH, |b| b.cross),
            (KeyCode::BTN_EAST, |b| b.circle),
            (KeyCode::BTN_NORTH, |b| b.triangle),
            (KeyCode::BTN_WEST, |b| b.square),
            (KeyCode::BTN_TL, |b| b.l1),
            (KeyCode::BTN_TR, |b| b.r1),
            (KeyCode::BTN_TL2, |b| b.l2),
            (KeyCode::BTN_TR2, |b| b.r2),
            (KeyCode::BTN_SELECT, |b| b.share),
            (KeyCode::BTN_START, |b| b.options),
            (KeyCode::BTN_THUMBL, |b| b.l3),
            (KeyCode::BTN_THUMBR, |b| b.r3),
            (KeyCode::BTN_MODE, |b| b.ps),
        ];
        for (code, get) in pairs {
            let (ty, c, v) = key(code, 1);
            assert!(
                fa.apply(NodeKind::Gamepad, ty, c, v).is_none(),
                "{code:?} before SYN"
            );
            assert!(!get(&fa.current().buttons));
            let frame = fa.apply(NodeKind::Gamepad, EV_SYN, SYN_REPORT, 0).unwrap();
            assert!(get(&frame.buttons), "{code:?}");
            let released = feed(&mut fa, NodeKind::Gamepad, &[key(code, 0), SYN]).unwrap();
            assert_eq!(released.buttons, ButtonState::default());
        }
    }

    #[test]
    fn hat_axes_decode_all_eight_directions() {
        let mut fa = FrameAssembler::default();
        let cases = [
            ((0, -1), DPad::Up),
            ((1, -1), DPad::UpRight),
            ((1, 0), DPad::Right),
            ((1, 1), DPad::DownRight),
            ((0, 1), DPad::Down),
            ((-1, 1), DPad::DownLeft),
            ((-1, 0), DPad::Left),
            ((-1, -1), DPad::UpLeft),
            ((0, 0), DPad::Neutral),
        ];
        for ((x, y), dpad) in cases {
            feed(
                &mut fa,
                NodeKind::Gamepad,
                &[
                    abs(AbsoluteAxisCode::ABS_HAT0X, x),
                    abs(AbsoluteAxisCode::ABS_HAT0Y, y),
                    SYN,
                ],
            );
            assert_eq!(fa.current().buttons.dpad, dpad, "hat ({x},{y})");
        }
    }

    #[test]
    fn sticks_and_triggers() {
        let mut fa = FrameAssembler::default();
        let f = feed(
            &mut fa,
            NodeKind::Gamepad,
            &[
                abs(AbsoluteAxisCode::ABS_X, 0),
                abs(AbsoluteAxisCode::ABS_Y, 255),
                abs(AbsoluteAxisCode::ABS_RX, 200),
                abs(AbsoluteAxisCode::ABS_RY, 30),
                abs(AbsoluteAxisCode::ABS_Z, 128),
                abs(AbsoluteAxisCode::ABS_RZ, 300),
                SYN,
            ],
        )
        .unwrap();
        assert_eq!(f.left_stick, (0, 255));
        assert_eq!(f.right_stick, (200, 30));
        assert_eq!((f.l2_analog, f.r2_analog), (128, 255));
    }

    #[test]
    fn touchpad_slots_tracking_and_click() {
        let mut fa = FrameAssembler::default();
        let f = feed(
            &mut fa,
            NodeKind::Touchpad,
            &[
                abs(AbsoluteAxisCode::ABS_MT_SLOT, 0),
                abs(AbsoluteAxisCode::ABS_MT_TRACKING_ID, 7),
                abs(AbsoluteAxisCode::ABS_MT_POSITION_X, 100),
                abs(AbsoluteAxisCode::ABS_MT_POSITION_Y, 50),
                abs(AbsoluteAxisCode::ABS_MT_SLOT, 1),
                abs(AbsoluteAxisCode::ABS_MT_TRACKING_ID, 8),
                abs(AbsoluteAxisCode::ABS_MT_POSITION_X, 1900),
                abs(AbsoluteAxisCode::ABS_MT_POSITION_Y, 1000),
                // Pointer emulation on the touchpad node must not move sticks.
                abs(AbsoluteAxisCode::ABS_X, 5),
                key(KeyCode::BTN_LEFT, 1),
                SYN,
            ],
        )
        .unwrap();
        assert_eq!(
            f.touchpad[0],
            TouchPoint {
                active: true,
                x: 100,
                y: 50
            }
        );
        assert_eq!(
            f.touchpad[1],
            TouchPoint {
                active: true,
                x: 1900,
                y: 1000
            }
        );
        assert!(f.buttons.touchpad);
        assert_eq!(f.left_stick, (128, 128));
        // Slot 1 lifts; current slot is still 1 (MT protocol B).
        let f = feed(
            &mut fa,
            NodeKind::Touchpad,
            &[
                abs(AbsoluteAxisCode::ABS_MT_TRACKING_ID, -1),
                key(KeyCode::BTN_LEFT, 0),
                SYN,
            ],
        )
        .unwrap();
        assert!(f.touchpad[0].active);
        assert!(!f.touchpad[1].active);
        assert!(!f.buttons.touchpad);
        // Slot index beyond the two tracked contacts is ignored.
        assert!(
            feed(
                &mut fa,
                NodeKind::Touchpad,
                &[
                    abs(AbsoluteAxisCode::ABS_MT_SLOT, 5),
                    abs(AbsoluteAxisCode::ABS_MT_POSITION_X, 1),
                    SYN
                ],
            )
            .is_none()
        );
    }

    #[test]
    fn interleaved_nodes_commit_independently() {
        let mut fa = FrameAssembler::default();
        fa.apply(NodeKind::Touchpad, EV_KEY, BTN_LEFT, 1);
        // A gamepad SYN must not publish the touchpad's unfinished frame.
        let f = feed(
            &mut fa,
            NodeKind::Gamepad,
            &[key(KeyCode::BTN_SOUTH, 1), SYN],
        )
        .unwrap();
        assert!(f.buttons.cross);
        assert!(!f.buttons.touchpad);
        let f = fa.apply(NodeKind::Touchpad, EV_SYN, SYN_REPORT, 0).unwrap();
        assert!(f.buttons.cross && f.buttons.touchpad);
        // Gamepad commit keeps touchpad click and mute owned by other sources.
        fa.set_mute(true);
        let f = feed(
            &mut fa,
            NodeKind::Gamepad,
            &[key(KeyCode::BTN_SOUTH, 0), SYN],
        )
        .unwrap();
        assert!(f.buttons.touchpad && f.buttons.mute && !f.buttons.cross);
    }

    #[test]
    fn unchanged_syn_yields_no_frame() {
        let mut fa = FrameAssembler::default();
        assert!(
            feed(
                &mut fa,
                NodeKind::Gamepad,
                &[abs(AbsoluteAxisCode::ABS_X, 128), SYN]
            )
            .is_none()
        );
        assert!(
            fa.apply(
                NodeKind::Gamepad,
                EV_SYN,
                SynchronizationCode::SYN_DROPPED.0,
                0
            )
            .is_none()
        );
    }

    #[test]
    fn motion_gyro_scaled_by_resolution() {
        let mut fa = FrameAssembler::default();
        fa.set_gyro_resolution([1024, 512, 0]);
        let f = feed(
            &mut fa,
            NodeKind::Motion,
            &[
                abs(AbsoluteAxisCode::ABS_X, 8192), // accel: ignored
                abs(AbsoluteAxisCode::ABS_RX, 2048),
                abs(AbsoluteAxisCode::ABS_RY, -512),
                abs(AbsoluteAxisCode::ABS_RZ, 1024),
                SYN,
            ],
        )
        .unwrap();
        // Zero resolution keeps the kernel default (1024 units per deg/s).
        assert_eq!(f.gyro, Some([2.0, -1.0, 1.0]));
        assert_eq!(f.left_stick, (128, 128));
        assert_eq!(fa.clear_gyro().unwrap().gyro, None);
    }

    #[test]
    fn classify_driver_nodes() {
        let gamepad = NodeCaps {
            btn_south: true,
            abs_x: true,
            ..Default::default()
        };
        let touchpad = NodeCaps {
            abs_x: true,
            abs_mt_position_x: true,
            prop_buttonpad: true,
            ..Default::default()
        };
        let motion = NodeCaps {
            abs_x: true,
            prop_accelerometer: true,
            ..Default::default()
        };
        assert_eq!(classify(&gamepad), Some(NodeKind::Gamepad));
        assert_eq!(classify(&touchpad), Some(NodeKind::Touchpad));
        assert_eq!(
            classify(&NodeCaps {
                abs_mt_position_x: true,
                ..Default::default()
            }),
            Some(NodeKind::Touchpad)
        );
        assert_eq!(classify(&motion), Some(NodeKind::Motion));
        assert_eq!(classify(&NodeCaps::default()), None, "headset jack");
        assert_eq!(
            classify(&NodeCaps {
                btn_south: true,
                ..Default::default()
            }),
            None
        );
    }

    #[test]
    fn hid_id_gives_transport_and_type() {
        use ConnectionType::*;
        use ControllerType::*;
        assert_eq!(parse_hid_id("0003:054C:0CE6.000D"), Some((Usb, DualSense)));
        assert_eq!(
            parse_hid_id("0005:054C:0CE6.0010"),
            Some((Bluetooth, DualSense))
        );
        assert_eq!(
            parse_hid_id("0003:054C:0DF2.0001"),
            Some((Usb, DualSenseEdge))
        );
        assert_eq!(
            parse_hid_id("0005:054C:05C4.0002"),
            Some((Bluetooth, Ds4V1))
        );
        assert_eq!(parse_hid_id("0003:054c:09cc.0003"), Some((Usb, Ds4V2)));
        assert_eq!(parse_hid_id("0018:054C:0CE6.0001"), None, "I2C bus");
        assert_eq!(parse_hid_id("0003:046D:C52B.0004"), None, "not Sony");
        assert_eq!(parse_hid_id("0003:054C:1234.0004"), None, "unknown pid");
        assert_eq!(parse_hid_id("input5"), None);
    }

    fn ctl(hid_id: &str, nodes: usize) -> Controller {
        let (conn, kind) = parse_hid_id(hid_id).unwrap();
        Controller {
            hid_id: hid_id.into(),
            kind,
            conn,
            event_nodes: (0..nodes)
                .map(|i| PathBuf::from(format!("/dev/input/event{i}")))
                .collect(),
            hidraw: None,
            battery: None,
        }
    }

    #[test]
    fn selection_prefers_usb_and_honours_device_filter() {
        let bt = ctl("0005:054C:0CE6.0010", 3);
        let usb = ctl("0003:054C:0CE6.000D", 3);
        let usb_partial = ctl("0003:054C:0CE6.0001", 0);
        let all = [bt.clone(), usb_partial.clone(), usb.clone()];
        assert_eq!(select(&all, None), Some(&usb));
        assert_eq!(
            select(&[bt.clone(), usb_partial], None),
            Some(&bt),
            "nodes not ready yet"
        );
        assert_eq!(select(&all, Some("0005:054C:0CE6.0010")), Some(&bt));
        assert_eq!(select(&all, Some("0003:054C:0CE6.FFFF")), None);
        assert_eq!(select(&[], None), None);
    }

    #[test]
    fn mute_bit_from_hidraw_reports() {
        let mut usb = [0u8; 64];
        usb[0] = 0x01;
        assert_eq!(mute_bit(ControllerType::DualSense, &usb), Some(false));
        usb[10] = 0x04;
        assert_eq!(mute_bit(ControllerType::DualSense, &usb), Some(true));
        usb[10] = 0x03; // PS + touchpad, not mute
        assert_eq!(mute_bit(ControllerType::DualSense, &usb), Some(false));
        let mut bt = [0u8; 78];
        bt[0] = 0x31;
        bt[11] = 0x04;
        assert_eq!(mute_bit(ControllerType::DualSenseEdge, &bt), Some(true));
        assert_eq!(
            mute_bit(ControllerType::Ds4V2, &usb),
            None,
            "DS4 has no mute"
        );
        assert_eq!(mute_bit(ControllerType::DualSense, &usb[..10]), None);
    }

    #[test]
    fn rumble_scales_motors_and_clamps_length() {
        let e = rumble_effect(255, 1, 100_000);
        assert_eq!(e.replay.length, u16::MAX);
        match e.kind {
            FFEffectKind::Rumble {
                strong_magnitude,
                weak_magnitude,
            } => {
                assert_eq!((strong_magnitude, weak_magnitude), (u16::MAX, 257));
            }
            other => panic!("unexpected {other:?}"),
        }
    }
}
