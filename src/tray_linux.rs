//! Linux system tray via `ksni` (StatusNotifierItem), blocking API.
//!
//! Included from `tray.rs` as `#[path = "tray_linux.rs"] mod linux;` so
//! `tray.rs` stays the single platform-dispatch point.
//!
//! The tray is a pure view of the daemon's [`Status`] plus a remote control
//! sending [`ControlCmd`]: it holds no mapper state of its own. Nothing polls:
//! the tray thread sleeps in `status.changed()` and pushes each new status
//! into the ksni service, which emits the D-Bus property/menu signals.
//!
//! Registration uses `assume_sni_available(true)`: on Omarchy the only
//! StatusNotifierWatcher is waybar itself, which may start after us or
//! restart at any time. ksni then keeps the service alive and re-registers
//! whenever a watcher (re)appears (LI §1).

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::LazyLock;

use ksni::blocking::TrayMethods;
use ksni::menu::{CheckmarkItem, MenuItem, RadioGroup, RadioItem, StandardItem};
use tokio::sync::{mpsc::UnboundedSender, watch};

use crate::status::{ControlCmd, Status};

/// Tray thread body (called from `tray::spawn_linux`).
///
/// Returns when the daemon drops its `watch::Sender` (shutdown) or when the
/// D-Bus session itself is unusable (logged; the daemon keeps running).
pub(super) fn run(
    mut status: watch::Receiver<Status>,
    control: UnboundedSender<ControlCmd>,
    rt: tokio::runtime::Handle,
) {
    let tray = Ds4ccTray {
        status: status.borrow_and_update().clone(),
        control,
        autostart_enabled: crate::platform::autostart_is_enabled(),
        voice_app_command: voice_app_command(),
    };
    let handle = match tray.assume_sni_available(true).spawn() {
        Ok(handle) => handle,
        Err(e) => {
            log::error!("Tray unavailable ({e}); running without a tray icon");
            return;
        }
    };
    log::info!("Tray service started");

    while rt.block_on(status.changed()).is_ok() {
        let next = status.borrow_and_update().clone();
        if handle
            .update(move |t: &mut Ds4ccTray| t.status = next)
            .is_none()
        {
            log::warn!("Tray service stopped; status updates disabled");
            return;
        }
    }
    handle.shutdown().wait();
}

/// Returns true when a D-Bus session bus looks reachable.
///
/// Cheap pre-flight so `main` can skip the tray on headless sessions.
pub(super) fn dbus_session_available() -> bool {
    if let Ok(bus) = std::env::var("DBUS_SESSION_BUS_ADDRESS") {
        if let Some(path) = bus.strip_prefix("unix:path=") {
            return Path::new(path).exists();
        }
        // abstract socket or other transport — assume reachable
        return true;
    }
    // Fall back to the default per-user socket location.
    std::env::var("XDG_RUNTIME_DIR")
        .map(|dir| Path::new(&dir).join("bus").exists())
        .unwrap_or(false)
}

/// Show a desktop notification.
///
/// Uses `notify-send` when available (the child is reaped); always logs so
/// the message is never lost on minimal/headless systems.
pub(crate) fn notify(summary: &str, body: &str) {
    log::info!("[{summary}] {body}");
    match Command::new("notify-send")
        .arg(summary)
        .arg(body)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => reap(child),
        Err(e) => log::debug!("notify-send unavailable ({e}); notification logged only"),
    }
}

/// Wait for `child` on a detached thread so it never lingers as a zombie.
fn reap(mut child: Child) {
    std::thread::Builder::new()
        .name("tray-reaper".into())
        .spawn(move || {
            let _ = child.wait();
        })
        .expect("spawn reaper thread");
}

struct Ds4ccTray {
    /// Last status published by the daemon.
    status: Status,
    control: UnboundedSender<ControlCmd>,
    /// Mirrored autostart state for the menu checkmark.
    autostart_enabled: bool,
    /// `[voice] app_command` from config; `None` hides "Open voice app".
    voice_app_command: Option<String>,
}

impl Ds4ccTray {
    fn send(&self, cmd: ControlCmd) {
        if self.control.send(cmd).is_err() {
            log::warn!("Daemon control channel closed; dropped {cmd:?}");
        }
    }

    fn toggle_autostart(&mut self) {
        let new = !self.autostart_enabled;
        match crate::platform::autostart_set(new) {
            Ok(()) => self.autostart_enabled = new,
            Err(e) => {
                log::error!("Failed to set start on login: {e}");
                // Re-read actual state so the checkmark stays truthful.
                self.autostart_enabled = crate::platform::autostart_is_enabled();
            }
        }
    }

    fn act(&mut self, act: Act) {
        match act {
            Act::OpenVoiceApp => {
                if let Some(cmd) = &self.voice_app_command
                    && !crate::launcher::launch_voice_app(cmd)
                {
                    notify("omegaG", "Could not launch the configured voice app.");
                }
            }
            Act::StickCursor => self.send(ControlCmd::SetStickMouse(!self.status.stick_mouse)),
            Act::TouchpadCursor => {
                self.send(ControlCmd::SetTouchpadMouse(!self.status.touchpad_mouse))
            }
            Act::GyroCursor => {
                if let Some(on) = self.status.gyro_mouse {
                    self.send(ControlCmd::SetGyroMouse(!on));
                }
            }
            Act::StartOnLogin => self.toggle_autostart(),
            Act::OpenConfig => open_config(),
            Act::ReloadConfig => {
                // The voice item depends on config too.
                self.voice_app_command = voice_app_command();
                self.send(ControlCmd::ReloadConfig);
            }
            // The daemon releases held keys, then exits; the tray never
            // exits the process itself.
            Act::Quit => self.send(ControlCmd::Quit),
        }
    }
}

/// Read `[voice] app_command` from the config; empty/missing → `None`.
fn voice_app_command() -> Option<String> {
    let cfg = crate::config::Config::load();
    let cmd = cfg.voice.app_command.trim();
    (!cmd.is_empty()).then(|| cmd.to_string())
}

/// Commented starter config: every button key plus the mapping grammar.
const CONFIG_TEMPLATE: &str = include_str!("../packaging/linux/config.toml");

/// Create `config.toml` from the template if missing, then open it.
fn open_config() {
    let dir = crate::platform::config_dir();
    let path = dir.join("config.toml");
    if let Err(e) = write_template_if_missing(&path) {
        log::error!("Cannot create {}: {e}", path.display());
        notify("omegaG", &format!("Cannot create {}: {e}", path.display()));
        return;
    }
    match Command::new("xdg-open")
        .arg(&path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => {
            log::info!("Opened config: {}", path.display());
            reap(child);
        }
        Err(e) => {
            log::error!("Failed to xdg-open {}: {e}", path.display());
            notify("omegaG", &format!("Edit your config at {}", path.display()));
        }
    }
}

/// Write [`CONFIG_TEMPLATE`] to `path` unless a file already exists there.
fn write_template_if_missing(path: &Path) -> std::io::Result<()> {
    use std::io::Write;

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut file) => file.write_all(CONFIG_TEMPLATE.as_bytes()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
    }
}

// ── Menu model (pure, unit-tested) ──────────────────────────────────────

/// Menu actions other than the profile radio group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    OpenVoiceApp,
    StickCursor,
    TouchpadCursor,
    GyroCursor,
    StartOnLogin,
    OpenConfig,
    ReloadConfig,
    Quit,
}

/// One menu row, independent of ksni so it can be tested without D-Bus.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Entry {
    /// Disabled informational line.
    Info(String),
    /// `Profile` radio group: labels `P1..Pn`, `selected` is 0-based.
    Profiles {
        count: u8,
        selected: u8,
    },
    Check {
        act: Act,
        label: &'static str,
        checked: bool,
    },
    Action {
        act: Act,
        label: &'static str,
    },
    Separator,
}

/// `DualSense · USB · P2` (+ battery), or the waiting line.
fn status_line(status: &Status) -> String {
    match &status.controller {
        Some(c) => {
            let mut line = format!("{} · {} · P{}", c.name, c.transport, status.profile + 1);
            if let Some(pct) = c.battery {
                line.push_str(&format!(" · {pct}%"));
            }
            line
        }
        None => "Waiting for controller".into(),
    }
}

fn tooltip_title(status: &Status) -> String {
    match &status.controller {
        Some(c) => format!(
            "omegaG — {} · {} · P{}",
            c.name,
            c.transport,
            status.profile + 1
        ),
        None => "omegaG — waiting for controller".into(),
    }
}

const INJECTOR_DOWN: &str = "Input injection unavailable (/dev/uinput)";

fn menu_model(status: &Status, autostart: bool, voice_app: bool) -> Vec<Entry> {
    let mut items = vec![Entry::Info(status_line(status))];
    if !status.injector_ok {
        items.push(Entry::Info(INJECTOR_DOWN.into()));
    }
    items.push(Entry::Separator);
    items.push(Entry::Profiles {
        count: status.profile_count,
        selected: status.profile,
    });
    items.push(Entry::Separator);
    items.push(Entry::Check {
        act: Act::StickCursor,
        label: "Stick cursor",
        checked: status.stick_mouse,
    });
    items.push(Entry::Check {
        act: Act::TouchpadCursor,
        label: "Touchpad cursor",
        checked: status.touchpad_mouse,
    });
    if let Some(gyro) = status.gyro_mouse {
        items.push(Entry::Check {
            act: Act::GyroCursor,
            label: "Gyro cursor",
            checked: gyro,
        });
    }
    items.push(Entry::Separator);
    if voice_app {
        items.push(Entry::Action {
            act: Act::OpenVoiceApp,
            label: "Open voice app",
        });
    }
    items.push(Entry::Check {
        act: Act::StartOnLogin,
        label: "Start on login",
        checked: autostart,
    });
    items.push(Entry::Action {
        act: Act::OpenConfig,
        label: "Open config",
    });
    items.push(Entry::Action {
        act: Act::ReloadConfig,
        label: "Reload config",
    });
    items.push(Entry::Separator);
    items.push(Entry::Action {
        act: Act::Quit,
        label: "Quit",
    });
    items
}

impl ksni::Tray for Ds4ccTray {
    // Left click opens the menu (no window to raise).
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        "ds4cc".into()
    }

    fn title(&self) -> String {
        "omegaG".into()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: tooltip_title(&self.status),
            description: if self.status.injector_ok {
                String::new()
            } else {
                INJECTOR_DOWN.into()
            },
            ..Default::default()
        }
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let icons = &*ICONS;
        if self.status.controller.is_some() {
            icons.connected.clone()
        } else {
            icons.idle.clone()
        }
    }

    fn watcher_online(&self) {
        log::info!("StatusNotifierWatcher online; tray icon registered");
    }

    fn watcher_offline(&self, reason: ksni::OfflineReason) -> bool {
        log::warn!("StatusNotifierWatcher offline ({reason:?}); waiting for it to return");
        true
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        menu_model(
            &self.status,
            self.autostart_enabled,
            self.voice_app_command.is_some(),
        )
        .into_iter()
        .map(|entry| match entry {
            Entry::Info(label) => StandardItem {
                label,
                enabled: false,
                ..Default::default()
            }
            .into(),
            Entry::Profiles { count, selected } => RadioGroup {
                selected: selected.into(),
                select: Box::new(|this: &mut Self, idx| {
                    if let Ok(idx) = u8::try_from(idx) {
                        this.send(ControlCmd::SelectProfile(idx));
                    }
                }),
                options: (1..=count)
                    .map(|n| RadioItem {
                        label: format!("P{n}"),
                        ..Default::default()
                    })
                    .collect(),
            }
            .into(),
            Entry::Check {
                act,
                label,
                checked,
            } => CheckmarkItem {
                label: label.into(),
                checked,
                activate: Box::new(move |this: &mut Self| this.act(act)),
                ..Default::default()
            }
            .into(),
            Entry::Action { act, label } => StandardItem {
                label: label.into(),
                activate: Box::new(move |this: &mut Self| this.act(act)),
                ..Default::default()
            }
            .into(),
            Entry::Separator => MenuItem::Separator,
        })
        .collect()
    }
}

// ── Icon ────────────────────────────────────────────────────────────────

/// Source icon shipped in the repo (`assets/icon.ico`, 256×256 RGBA).
const ICON_ICO: &[u8] = include_bytes!("../assets/icon.ico");

/// Pixmap sizes offered to the host; it picks the closest to its bar height.
const ICON_SIZES: [u32; 4] = [22, 32, 48, 64];

/// Brightness of the "no controller" variant relative to the source.
const IDLE_BRIGHTNESS: u32 = 45;

struct IconSet {
    connected: Vec<ksni::Icon>,
    /// Dim grey variant: the daemon runs but no controller is connected.
    idle: Vec<ksni::Icon>,
}

static ICONS: LazyLock<IconSet> = LazyLock::new(|| {
    let source = image::load_from_memory_with_format(ICON_ICO, image::ImageFormat::Ico)
        .expect("embedded assets/icon.ico is valid")
        .to_rgba8();
    let scaled: Vec<image::RgbaImage> = ICON_SIZES
        .iter()
        .map(|&size| resize_straight(&source, size))
        .collect();
    IconSet {
        connected: scaled.iter().map(|img| to_sni_icon(img, false)).collect(),
        idle: scaled.iter().map(|img| to_sni_icon(img, true)).collect(),
    }
});

/// Resize straight-alpha RGBA without dark fringes: premultiply, filter,
/// then un-premultiply.
fn resize_straight(src: &image::RgbaImage, size: u32) -> image::RgbaImage {
    let mut pre = src.clone();
    for px in pre.pixels_mut() {
        let a = u32::from(px[3]);
        for c in &mut px.0[..3] {
            *c = ((u32::from(*c) * a + 127) / 255) as u8;
        }
    }
    let mut out = image::imageops::resize(&pre, size, size, image::imageops::FilterType::Lanczos3);
    for px in out.pixels_mut() {
        let a = u32::from(px[3]);
        for c in &mut px.0[..3] {
            *c = (u32::from(*c) * 255 + a / 2)
                .checked_div(a)
                .map_or(0, |v| v.min(255) as u8);
        }
    }
    out
}

/// RGBA → SNI pixmap: straight (non-premultiplied) ARGB32 in network byte
/// order (A, R, G, B per pixel). Waybar copies these bytes into a
/// non-premultiplied `Gdk::Pixbuf` (LI §1.2), so no premultiplication.
fn to_sni_icon(img: &image::RgbaImage, idle: bool) -> ksni::Icon {
    let (width, height) = img.dimensions();
    let mut data = Vec::with_capacity((width * height * 4) as usize);
    for &image::Rgba([r, g, b, a]) in img.pixels() {
        if idle {
            // Rec. 601 luminance, dimmed: a grey silhouette.
            let lum = (u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114) / 1000;
            let grey = (lum * IDLE_BRIGHTNESS / 100) as u8;
            data.extend_from_slice(&[a, grey, grey, grey]);
        } else {
            data.extend_from_slice(&[a, r, g, b]);
        }
    }
    ksni::Icon {
        width: width as i32,
        height: height as i32,
        data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::{ControllerStatus, Transport};

    fn connected(profile: u8) -> Status {
        Status {
            controller: Some(ControllerStatus {
                name: "DualSense".into(),
                transport: Transport::Usb,
                battery: None,
            }),
            profile,
            ..Status::default()
        }
    }

    fn labels(model: &[Entry]) -> Vec<String> {
        model
            .iter()
            .map(|e| match e {
                Entry::Info(l) => format!("({l})"),
                Entry::Profiles { count, selected } => format!("P*{count}@{selected}"),
                Entry::Check { label, checked, .. } => {
                    format!("[{}] {label}", if *checked { 'x' } else { ' ' })
                }
                Entry::Action { label, .. } => (*label).to_string(),
                Entry::Separator => "--".into(),
            })
            .collect()
    }

    #[test]
    fn menu_connected_default() {
        let model = menu_model(&connected(1), true, false);
        assert_eq!(
            labels(&model),
            [
                "(DualSense · USB · P2)",
                "--",
                "P*4@1",
                "--",
                "[x] Stick cursor",
                "[x] Touchpad cursor",
                "--",
                "[x] Start on login",
                "Open config",
                "Reload config",
                "--",
                "Quit",
            ]
        );
    }

    #[test]
    fn menu_gyro_voice_and_injector_warning() {
        let status = Status {
            gyro_mouse: Some(false),
            stick_mouse: false,
            injector_ok: false,
            profile_count: 5,
            ..Status::default()
        };
        let model = menu_model(&status, false, true);
        assert_eq!(
            labels(&model),
            [
                "(Waiting for controller)",
                &format!("({INJECTOR_DOWN})"),
                "--",
                "P*5@0",
                "--",
                "[ ] Stick cursor",
                "[x] Touchpad cursor",
                "[ ] Gyro cursor",
                "--",
                "Open voice app",
                "[ ] Start on login",
                "Open config",
                "Reload config",
                "--",
                "Quit",
            ]
        );
        // Every actionable row maps to a distinct action.
        let acts: Vec<Act> = model
            .iter()
            .filter_map(|e| match e {
                Entry::Check { act, .. } | Entry::Action { act, .. } => Some(*act),
                _ => None,
            })
            .collect();
        assert_eq!(
            acts,
            [
                Act::StickCursor,
                Act::TouchpadCursor,
                Act::GyroCursor,
                Act::OpenVoiceApp,
                Act::StartOnLogin,
                Act::OpenConfig,
                Act::ReloadConfig,
                Act::Quit,
            ]
        );
    }

    #[test]
    fn status_and_tooltip_text() {
        let mut status = connected(0);
        assert_eq!(tooltip_title(&status), "omegaG — DualSense · USB · P1");
        if let Some(c) = &mut status.controller {
            c.transport = Transport::Bluetooth;
            c.battery = Some(80);
        }
        assert_eq!(status_line(&status), "DualSense · Bluetooth · P1 · 80%");
        assert_eq!(
            tooltip_title(&Status::default()),
            "omegaG — waiting for controller"
        );
    }

    #[test]
    fn icons_cover_all_sizes() {
        for set in [&ICONS.connected, &ICONS.idle] {
            let sizes: Vec<(i32, i32)> = set.iter().map(|i| (i.width, i.height)).collect();
            assert_eq!(sizes, [(22, 22), (32, 32), (48, 48), (64, 64)]);
            for icon in set {
                assert_eq!(icon.data.len(), (icon.width * icon.height * 4) as usize);
            }
        }
    }

    #[test]
    fn sni_pixels_are_straight_argb() {
        // One translucent red pixel: straight alpha keeps R at full value
        // (premultiplied would give 128), bytes ordered A, R, G, B.
        let img = image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 10, 20, 128]));
        assert_eq!(to_sni_icon(&img, false).data, [128, 255, 10, 20]);
        // Idle variant: same alpha, dimmed grey.
        let white = image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 255, 255, 200]));
        let grey = (255 * IDLE_BRIGHTNESS / 100) as u8;
        assert_eq!(to_sni_icon(&white, true).data, [200, grey, grey, grey]);
    }

    #[test]
    fn resize_keeps_translucent_colour() {
        // A uniform translucent colour must survive resizing unchanged
        // (no darkening of straight-alpha channels).
        let src = image::RgbaImage::from_pixel(64, 64, image::Rgba([200, 100, 50, 77]));
        let out = resize_straight(&src, 22);
        for px in out.pixels() {
            let [r, g, b, a] = px.0;
            assert_eq!(a, 77);
            assert!(r.abs_diff(200) <= 2 && g.abs_diff(100) <= 2 && b.abs_diff(50) <= 2);
        }
    }

    #[test]
    fn config_template_is_created_once() {
        let dir = std::env::temp_dir().join(format!("ds4cc-tray-cfg-{}", std::process::id()));
        let path = dir.join("ds4cc").join("config.toml");
        let _ = std::fs::remove_dir_all(&dir);
        write_template_if_missing(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), CONFIG_TEMPLATE);
        std::fs::write(&path, "user = 1\n").unwrap();
        write_template_if_missing(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "user = 1\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn config_template_parses_to_defaults_and_names_every_button() {
        assert!(CONFIG_TEMPLATE.parse::<toml::Table>().unwrap().is_empty());
        for key in [
            "cross",
            "circle",
            "square",
            "triangle",
            "l1",
            "r1",
            "l2",
            "r2",
            "l2_full",
            "r2_full",
            "l3",
            "r3",
            "share",
            "options",
            "ps",
            "touchpad",
            "mute",
            "dpad_up",
            "dpad_down",
            "dpad_left",
            "dpad_right",
        ] {
            assert!(
                CONFIG_TEMPLATE
                    .lines()
                    .any(|l| l.trim_start_matches("# ").starts_with(&format!("{key} "))),
                "template lacks button key {key}"
            );
        }
    }
}
