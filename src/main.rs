// The codex session-polling + status→LED layer is Windows-only (SPEC §1).
#[cfg(windows)]
mod codex_micro;
#[cfg(windows)]
mod codex_protocol;
#[cfg(windows)]
mod codex_runtime;
#[cfg(windows)]
mod codex_voice;
mod config;
mod controller;
mod crc32;
mod detect;
// hidapi discovery/IO is the Windows input path; Linux reads the kernel
// hid-playstation evdev nodes (`platform::linux::device`).
#[cfg(windows)]
mod hid;
mod input;
mod keys;
mod launcher;
mod mapper;
mod mic;
mod output;
mod platform;
#[cfg(windows)]
mod state;
#[cfg(target_os = "linux")]
mod status;
mod tmux_detect;
mod tray;
mod update;
// wsl.rs carries an inner #![cfg(windows)] — compiled out on Linux.
mod wsl;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::Notify;

/// FIFO of mapper actions executed one at a time on the blocking pool.
///
/// Nothing is ever dropped: a motion/scroll action arriving while the tail
/// is the same kind is merged into it (`Action::try_merge`), so a burst of
/// cursor frames collapses instead of crowding out presses and releases.
struct ActionQueue {
    pending: Mutex<VecDeque<mapper::Action>>,
    wake: Notify,
    closed: AtomicBool,
}

/// Append `action`, coalescing it into the queued tail when possible.
/// Only the not-yet-executing tail is touched, so order is preserved.
fn enqueue_coalescing(queue: &mut VecDeque<mapper::Action>, action: mapper::Action) {
    if let Some(tail) = queue.back_mut()
        && integration::try_merge(tail, &action)
    {
        return;
    }
    queue.push_back(action);
}

impl ActionQueue {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            pending: Mutex::new(VecDeque::new()),
            wake: Notify::new(),
            closed: AtomicBool::new(false),
        })
    }

    fn push(&self, action: mapper::Action) {
        enqueue_coalescing(
            &mut self.pending.lock().expect("action queue poisoned"),
            action,
        );
        self.wake.notify_one();
    }

    /// Stop accepting work; the worker exits after draining what is queued.
    fn close(&self) {
        self.closed.store(true, Ordering::Release);
        self.wake.notify_one();
    }

    /// Execute queued actions in order. `execute_action` blocks (SendInput /
    /// uinput emit / process spawn + the 16 ms Enter guard), so each runs on
    /// the blocking pool and is awaited before the next: exact FIFO order
    /// without starving the async runtime.
    async fn run_worker(self: Arc<Self>) {
        loop {
            let next = self
                .pending
                .lock()
                .expect("action queue poisoned")
                .pop_front();
            match next {
                Some(action) => {
                    if let Err(e) =
                        tokio::task::spawn_blocking(move || mapper::execute_action(&action)).await
                    {
                        log::warn!("action worker: execution task failed to join: {e}");
                    }
                }
                None if self.closed.load(Ordering::Acquire) => break,
                None => self.wake.notified().await,
            }
        }
    }
}

/// Integration scaffolding: the exact calls the daemon makes into slices
/// that land separately (mapper A2, instance/tray D). Every item here is
/// replaced by the real API at integration and this module is deleted.
mod integration {
    use crate::mapper::Action;

    /// `Action::try_merge(&mut self, &Action) -> bool` (A2).
    pub fn try_merge(tail: &mut Action, next: &Action) -> bool {
        match (tail, next) {
            (Action::MouseMove { dx, dy }, Action::MouseMove { dx: ndx, dy: ndy }) => {
                *dx = dx.saturating_add(*ndx);
                *dy = dy.saturating_add(*ndy);
                true
            }
            (
                Action::Scroll {
                    horizontal,
                    vertical,
                },
                Action::Scroll {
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

    #[cfg(target_os = "linux")]
    pub use linux::*;

    #[cfg(target_os = "linux")]
    mod linux {
        use crate::config::Config;
        use crate::detect::Detected;
        use crate::input::{DPad, UnifiedInput};
        use crate::mapper::{self, Action, MapperState};
        use crate::status::{ControlCmd, Status};
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        use tokio::sync::{mpsc, watch};

        /// `MapperState` with the A2 daemon API.
        pub struct Mapper {
            state: MapperState,
            lightbar: [u8; 3],
            mouse_stick_active: Arc<AtomicBool>,
            stick_enabled: bool,
            stick_dead_zone: i32,
            scroll_dead_zone: i32,
            scroll_horizontal: bool,
        }

        impl Mapper {
            /// `MapperState::new(&cfg, &detected, Arc<AtomicBool>)`.
            pub fn new(cfg: &Config, detected: &Detected, mouse_stick_active: Arc<AtomicBool>) -> Self {
                Self {
                    state: MapperState::new(cfg, detected, Arc::clone(&mouse_stick_active)),
                    lightbar: [cfg.lightbar.r, cfg.lightbar.g, cfg.lightbar.b],
                    mouse_stick_active,
                    stick_enabled: cfg.stick_mouse.enabled,
                    stick_dead_zone: cfg.stick_mouse.dead_zone as i32,
                    scroll_dead_zone: cfg.scroll.dead_zone as i32,
                    scroll_horizontal: cfg.scroll.horizontal,
                }
            }

            pub fn update(&mut self, input: &UnifiedInput) -> Vec<Action> {
                self.state.update(input)
            }

            /// `needs_tick(&UnifiedInput) -> bool`: true while a deflected
            /// stick, held D-pad (repeat) or scroll needs steady frames.
            pub fn needs_tick(&self, input: &UnifiedInput) -> bool {
                let off = |v: u8, dz: i32| (v as i32 - 128).abs() >= dz.max(1);
                let stick = self.stick_enabled
                    && self.mouse_stick_active.load(Ordering::Relaxed)
                    && (off(input.left_stick.0, self.stick_dead_zone)
                        || off(input.left_stick.1, self.stick_dead_zone));
                let scroll = off(input.right_stick.1, self.scroll_dead_zone)
                    || (self.scroll_horizontal && off(input.right_stick.0, self.scroll_dead_zone));
                stick || scroll || input.buttons.dpad != DPad::Neutral
            }

            /// `profile()` as a 0-based index.
            pub fn profile(&self) -> u8 {
                self.state.profile().0
            }

            /// `profile_count() -> u8`.
            pub fn profile_count(&self) -> u8 {
                mapper::PROFILE_COUNT as u8
            }

            /// `set_profile(u8)`: no setter before A2.
            pub fn set_profile(&mut self, profile: u8) {
                log::warn!("Selecting profile {} needs the A2 mapper API", profile + 1);
            }

            pub fn profile_led_mask(&self) -> u8 {
                self.state.profile_led_mask()
            }

            /// `lightbar() -> [u8; 3]` (per-profile in A2; `[lightbar]` today).
            pub fn lightbar(&self) -> [u8; 3] {
                self.lightbar
            }

            /// `set_touchpad_enabled(bool)`: no setter before A2.
            pub fn set_touchpad_enabled(&mut self, enabled: bool) {
                log::warn!("Touchpad mouse toggle ({enabled}) needs the A2 mapper API");
            }

            /// `set_gyro_enabled(bool)`: gyro is not configurable before A2.
            pub fn set_gyro_enabled(&mut self, _enabled: bool) {}

            /// `gyro_configured() -> bool`.
            pub fn gyro_configured(&self) -> bool {
                false
            }

            pub fn force_release_holds(&mut self) -> Vec<Action> {
                self.state.force_release_holds()
            }
        }

        /// A2: `!cfg.buttons.mute.is_empty()` or any profile maps `mute`.
        pub fn mute_mapped(_cfg: &Config) -> bool {
            false
        }

        /// A2: `Action::Rumble { left, right, ms }`.
        pub fn rumble_of(_action: &Action) -> Option<(u8, u8, u32)> {
            None
        }

        /// D: `platform::linux::instance::acquire() -> Result<InstanceLock, AlreadyRunning>`.
        pub fn acquire_instance() -> Result<(), String> {
            Ok(())
        }

        /// Whether the virtual input device exists (C/A2 surface it).
        pub fn injector_ok() -> bool {
            true
        }

        /// D: `tray::spawn_linux(status_rx, control_tx, rt)`. Today the
        /// legacy tray drives the stick toggle through the shared flag; the
        /// returned sender keeps it alive for the process lifetime.
        pub fn spawn_tray(
            _status_rx: watch::Receiver<Status>,
            _control_tx: mpsc::UnboundedSender<ControlCmd>,
            _rt: tokio::runtime::Handle,
            mouse_stick_active: Arc<AtomicBool>,
        ) -> std::sync::mpsc::Sender<crate::tray::TrayCmd> {
            crate::tray::spawn(mouse_stick_active)
        }
    }
}

/// Codex semantic input consumes controller buttons/sticks/touch (Windows-only).
#[cfg(windows)]
fn suppress_semantic_input(input: &mut input::UnifiedInput) {
    input.buttons = input::ButtonState::default();
    input.left_stick = (128, 128);
    input.right_stick = (128, 128);
    input.touchpad = [input::TouchPoint::default(); 2];
}

/// Parsed command-line flags (SPEC §9 — minimal, hand-rolled, no clap).
struct CliFlags {
    verbose: bool,
    no_tray: bool,
    /// Log decoded input and resolved actions; never inject, grab or write.
    #[cfg(target_os = "linux")]
    dry_run: bool,
    /// Drive only this controller (HID parent sysname, `0003:054C:0CE6.000D`).
    #[cfg(target_os = "linux")]
    device: Option<String>,
}

fn print_usage() {
    #[cfg(target_os = "linux")]
    let linux_options = "\n\
         \x20       --dry-run        Log decoded input and resolved actions; never inject,\n\
         \x20                        grab the touchpad or write to the controller\n\
         \x20       --device <ID>    Use only the controller with this HID id\n\
         \x20                        (e.g. 0003:054C:0CE6.000D; default: USB first)";
    #[cfg(not(target_os = "linux"))]
    let linux_options = "";
    println!(
        "ds4cc {version} — DualSense/DS4 shortcut-mapper daemon\n\
         \n\
         USAGE:\n\
         \x20   ds4cc [OPTIONS]\n\
         \n\
         OPTIONS:\n\
         \x20   -h, --help       Print this help and exit\n\
         \x20   -V, --version    Print version and exit\n\
         \x20   -v, --verbose    Debug-level logging\n\
         \x20       --no-tray    Run without the system tray icon{linux_options}",
        version = env!("CARGO_PKG_VERSION")
    );
}

fn usage_error(message: &str) -> ! {
    eprintln!("ds4cc: {message}\n");
    print_usage();
    std::process::exit(2);
}

fn parse_cli() -> CliFlags {
    let mut flags = CliFlags {
        verbose: false,
        no_tray: false,
        #[cfg(target_os = "linux")]
        dry_run: false,
        #[cfg(target_os = "linux")]
        device: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print_usage();
                std::process::exit(0);
            }
            "-V" | "--version" => {
                println!("ds4cc {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "-v" | "--verbose" => flags.verbose = true,
            "--no-tray" => flags.no_tray = true,
            #[cfg(target_os = "linux")]
            "--dry-run" => flags.dry_run = true,
            #[cfg(target_os = "linux")]
            "--device" => match args.next() {
                Some(id) => flags.device = Some(id),
                None => usage_error("--device needs a HID id"),
            },
            #[cfg(target_os = "linux")]
            other if other.starts_with("--device=") => {
                flags.device = Some(other["--device=".len()..].to_owned());
            }
            other => usage_error(&format!("unknown argument '{other}'")),
        }
    }
    flags
}

fn init_logger(verbose: bool) {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or(if verbose { "debug" } else { "info" }),
    )
    .format(|buf, record| {
        use std::io::Write;
        let ts = buf.timestamp_millis();
        // Compact: "10:30:45.123 INFO  message"
        // Strip date prefix — only keep HH:MM:SS.mmm
        let ts_str = ts.to_string();
        let time_part = ts_str.split('T').nth(1).unwrap_or(&ts_str);
        let time_part = time_part.trim_end_matches('Z');
        write!(
            buf,
            "{time_part} {:<5} {}\r\n",
            record.level(),
            record.args()
        )
    })
    .init();
}

fn main() {
    let cli = parse_cli();
    // Before any thread exists, so every thread inherits the blocked mask
    // and SIGTERM/SIGINT arrive only through the signalfd.
    #[cfg(target_os = "linux")]
    let signals = linux_daemon::block_termination_signals();
    init_logger(cli.verbose);
    #[cfg(target_os = "linux")]
    linux_daemon::run(cli, signals);
    #[cfg(windows)]
    windows_main(cli);
}

#[cfg(windows)]
#[tokio::main]
async fn windows_main(cli: CliFlags) {
    use crate::controller::ConnectionType;
    use std::sync::atomic::AtomicU8;
    use tokio::time::{Duration, sleep};

    // Hide console window immediately — app runs as a tray icon.
    // Logs still accumulate; user can show the console via tray menu.
    unsafe {
        use windows_sys::Win32::System::Console::GetConsoleWindow;
        use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};
        let hwnd = GetConsoleWindow();
        if !hwnd.is_null() {
            ShowWindow(hwnd, SW_HIDE);
        }
    }

    log::info!("DS4CC v3 starting...");

    let mut cfg = config::Config::load();
    cfg.codex_micro.normalize();

    // ── Codex runtime (Windows-only; SPEC §1) ─────────────────────────────
    let codex_state = {
        let mut initial_codex_state = codex_micro::CodexMicro::default();
        initial_codex_state.configure_sources(
            codex_micro::SourcePolicy::parse(&cfg.codex_micro.source_policy),
            cfg.codex_micro.custom_order.clone(),
        );
        Arc::new(Mutex::new(initial_codex_state))
    };
    let (codex_runtime, codex_events) = if cfg.codex_micro.enabled {
        let (event_tx, event_rx) = std::sync::mpsc::sync_channel(128);
        (
            Some(codex_runtime::RuntimeHandle::spawn(
                cfg.codex_micro.clone(),
                event_tx,
            )),
            Some(event_rx),
        )
    } else {
        (None, None)
    };
    if let Some(events) = codex_events {
        let state = Arc::clone(&codex_state);
        let _ = std::thread::Builder::new()
            .name("codex-events".into())
            .spawn(move || {
                let mut epoch = 0;
                while let Ok(event) = events.recv() {
                    let mut state = state.lock().expect("codex state poisoned");
                    if event.connection_generation != epoch {
                        if state.begin_generation(event.connection_generation).is_err() {
                            continue;
                        }
                        epoch = event.connection_generation;
                    }
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis() as u64;
                    let _ = state.reduce(event, now);
                }
            });
    }

    let started = std::time::Instant::now();

    // Detect keybinds (tmux prefix + bindings, Claude Code keybindings.json)
    // in a single WSL round-trip. Best-effort — defaults cover any gap.
    let detected = detect::detect();

    // Shared mouse mode toggle: false = touchpad, true = left stick.
    // Owned here; cloned into tray thread and each input loop iteration.
    let mouse_stick_active = Arc::new(AtomicBool::new(false));

    // Create the input injector up front so failures surface immediately.
    mapper::init_injector();

    // Tray icon — skipped with --no-tray.
    let tray_tx = if cli.no_tray {
        None
    } else {
        Some(tray::spawn(Arc::clone(&mouse_stick_active)))
    };

    // Initialize HID
    let mut api = match hidapi::HidApi::new() {
        Ok(api) => api,
        Err(e) => {
            log::error!("Failed to initialize HID API: {e}");
            std::process::exit(1);
        }
    };

    // Main connection loop — reconnects on disconnect
    loop {
        // Find controller (USB priority: find_all_controllers returns USB first)
        let (info, device, bt_paired) = loop {
            if let Err(e) = api.refresh_devices() {
                log::debug!("HID refresh failed: {e}");
            }
            let all = hid::find_all_controllers(&api);
            let has_bt = all
                .iter()
                .any(|c| c.connection_type == ConnectionType::Bluetooth);
            match all.into_iter().next() {
                Some(info) => match hid::open_device(&api, &info) {
                    Ok(dev) => break (info, dev, has_bt),
                    Err(e) => {
                        log::warn!("Found controller but failed to open: {e}");
                    }
                },
                None => {
                    log::info!("No controller found. Retrying in 2s...");
                }
            }
            sleep(Duration::from_secs(2)).await;
        };

        log::info!(
            "Connected: {} ({})",
            info.controller_type,
            info.connection_type
        );
        if bt_paired && info.connection_type == ConnectionType::Usb {
            log::info!("Bluetooth also paired — will serve as fallback if USB is disconnected");
        }

        // Activate BT extended mode if needed
        if info.connection_type == ConnectionType::Bluetooth
            && let Err(e) = hid::activate_bt_extended_mode(&device, info.controller_type)
        {
            log::error!("Failed to activate BT extended mode: {e}");
            log::error!("Controller may not work correctly over Bluetooth.");
        }

        // Stick mouse on for both DualSense and DS4 (precise cursor). Touchpad
        // swipe is independent (fast cursor) when the pad reports contacts.
        // Tray can still mute the stick via SetStickMode(false).
        if let Some(tx) = &tray_tx {
            let _ = tx.send(tray::TrayCmd::SetStickMode(true));
        }

        let handle = hid::HidHandle::new(device);
        let ct = info.controller_type;
        let conn = info.connection_type;

        // If connected over Bluetooth, spawn a background USB scanner thread.
        // It sets `usb_available` when a USB controller appears so the input loop
        // can exit and the main loop re-scans (picking USB with higher priority).
        let (usb_available, scanner_stop): (Option<Arc<AtomicBool>>, Option<Arc<AtomicBool>>) =
            if conn == ConnectionType::Bluetooth {
                let flag = Arc::new(AtomicBool::new(false));
                let stop = Arc::new(AtomicBool::new(false));
                let flag_clone = Arc::clone(&flag);
                let stop_clone = Arc::clone(&stop);
                let spawn_result = std::thread::Builder::new()
                    .name("usb-scanner".into())
                    .spawn(move || {
                        let Ok(mut scanner_api) = hidapi::HidApi::new() else {
                            log::warn!("USB scanner: failed to create HidApi instance");
                            return;
                        };
                        loop {
                            std::thread::sleep(std::time::Duration::from_secs(5));
                            if stop_clone.load(Ordering::Relaxed) {
                                log::debug!("USB scanner: stop signal received");
                                return;
                            }
                            if let Err(e) = scanner_api.refresh_devices() {
                                log::debug!("USB scanner refresh failed: {e}");
                                continue;
                            }
                            if hid::has_usb_controller(&scanner_api) {
                                log::info!(
                                    "USB scanner: USB controller detected, signaling switch"
                                );
                                flag_clone.store(true, Ordering::Relaxed);
                                return;
                            }
                        }
                    });
                if let Err(e) = spawn_result {
                    // Scanner failed to start: the flag simply never fires, so the
                    // app stays on Bluetooth. Surface it rather than dropping silently.
                    log::warn!("USB scanner: failed to spawn scanner thread: {e}");
                }
                (Some(flag), Some(stop))
            } else {
                (None, None)
            };

        // Shared DualSense player-indicator LEDs (profile P1–P4). Input loop
        // writes on PS cycle; output loop reads every refresh — original design.
        let player_leds = Arc::new(AtomicU8::new(mapper::PROFILE_PLAYER_LEDS[0]));

        // Spawn output loop for this connection
        let output_handle = handle.clone_handle();
        let lightbar_color = cfg.lightbar.clone();
        let player_leds_out = Arc::clone(&player_leds);
        let output_task = {
            let codex_output = Arc::clone(&codex_state);
            let codex_cfg = cfg.codex_micro.clone();
            let runtime_view = codex_runtime
                .as_ref()
                .map(|runtime| Arc::clone(&runtime.view));
            tokio::spawn(async move {
                run_output_loop(
                    output_handle,
                    ct,
                    conn,
                    lightbar_color,
                    codex_output,
                    codex_cfg,
                    runtime_view,
                    started,
                    player_leds_out,
                )
                .await;
            })
        };

        // Run input loop — returns when device disconnects or USB scanner signals
        run_input_loop(
            handle,
            ct,
            conn,
            &cfg,
            &detected,
            Arc::clone(&mouse_stick_active),
            usb_available.clone(),
            Arc::clone(&codex_state),
            started,
            codex_runtime
                .as_ref()
                .map(codex_runtime::RuntimeHandle::transport),
            codex_runtime
                .as_ref()
                .map_or(0, |runtime| runtime.epoch.load(Ordering::Acquire)),
            Arc::clone(&player_leds),
        )
        .await;

        // Input loop exited — cancel output task and stop USB scanner
        output_task.abort();
        if let Some(stop) = &scanner_stop {
            stop.store(true, Ordering::Relaxed);
        }

        // Determine why the input loop exited and reconnect accordingly
        let switching_to_usb = usb_available
            .as_ref()
            .is_some_and(|f| f.load(Ordering::Relaxed));

        if switching_to_usb {
            log::info!("Switching to USB controller...");
            // No sleep — USB is already present, re-scan will find it immediately
        } else if conn == ConnectionType::Usb {
            log::info!("USB disconnected. Scanning for Bluetooth fallback...");
            sleep(Duration::from_millis(200)).await;
        } else {
            log::info!("Controller disconnected. Scanning for new connection...");
            sleep(Duration::from_secs(1)).await;
        }
    }
}

/// Input loop: read HID reports, parse, map to keystrokes.
/// Returns when the device disconnects or `usb_switch_flag` is set (BT→USB switch).
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
async fn run_input_loop(
    handle: hid::HidHandle,
    ct: controller::ControllerType,
    conn: controller::ConnectionType,
    cfg: &config::Config,
    detected: &detect::Detected,
    mouse_stick_active: Arc<AtomicBool>,
    usb_switch_flag: Option<Arc<AtomicBool>>,
    codex_state: Arc<Mutex<codex_micro::CodexMicro>>,
    started: std::time::Instant,
    codex_transport: Option<codex_runtime::RuntimeTransport>,
    codex_generation: u64,
    player_leds: Arc<std::sync::atomic::AtomicU8>,
) {
    use tokio::time::{Duration, sleep};

    let mut mapper_state = mapper::MapperState::new(cfg, detected, mouse_stick_active);
    player_leds.store(mapper_state.profile_led_mask(), Ordering::Relaxed);
    let mut last_profile = mapper_state.profile();
    let transport: Box<dyn codex_micro::CodexTransport> = match codex_transport {
        Some(transport) => Box::new(transport),
        None => Box::new(codex_micro::UnavailableTransport),
    };
    let mut codex_dispatcher = codex_micro::Dispatcher::new(transport, codex_generation);
    // Semantic releases never enter the generic action queue. Dispatch them
    // synchronously at the transport boundary before reading input.
    let reconnect_actions = codex_state
        .lock()
        .expect("codex state poisoned")
        .reconnect();
    for action in reconnect_actions {
        let result = codex_dispatcher.dispatch(action);
        log::warn!("Codex Micro reconnect release: {result:?}");
    }
    let mut consecutive_errors = 0u32;
    let mut first_report = true;
    let mut last_mute = false;
    // FIFO queue without drops: motion coalesces, presses/releases never wait
    // behind a backlog of cursor frames and are never discarded.
    let queue = ActionQueue::new();
    let action_worker = tokio::spawn(Arc::clone(&queue).run_worker());

    loop {
        let read_result = handle.read().await;
        match read_result {
            Err(()) => {
                // Device disconnected
                break;
            }
            Ok(data) if data.is_empty() => {
                // No data available — yield and retry
                sleep(Duration::from_millis(4)).await;
                consecutive_errors = 0;

                // Check if USB scanner detected a USB controller (BT→USB switch)
                if let Some(flag) = &usb_switch_flag
                    && flag.load(Ordering::Relaxed)
                {
                    log::info!("USB controller available — switching from Bluetooth");
                    break;
                }

                continue;
            }
            Ok(data) => {
                let n = data.len();

                if first_report {
                    let hex: Vec<String> =
                        data.iter().take(16).map(|b| format!("{b:02X}")).collect();
                    log::info!("First report ({n} bytes): {}", hex.join(" "));
                    first_report = false;
                }

                // State reading only: BT CRC + report parse → UnifiedInput.
                // Mapper never sees raw HID / connection type.
                let link = state::ControllerLink::new(ct, conn);
                match state::decode_report(link, &data) {
                    Ok(mut unified) => {
                        consecutive_errors = 0;
                        let now_ms = started.elapsed().as_millis() as u64;
                        let (semantic_actions, consumed) = {
                            let mut state = codex_state.lock().expect("codex state poisoned");
                            let (actions, consumed) =
                                state.update_input(&unified, now_ms, &cfg.codex_micro);
                            (actions, consumed)
                        };
                        for action in semantic_actions {
                            let result = codex_dispatcher.dispatch(action);
                            match &result {
                                codex_micro::DispatchResult::Applied(id) => {
                                    log::info!("Codex Micro applied request {}", id.request_id)
                                }
                                codex_micro::DispatchResult::Rejected { error, .. } => {
                                    log::warn!(
                                        "Codex runtime rejected a controller request: {error:?}"
                                    )
                                }
                            }
                            codex_state
                                .lock()
                                .expect("codex state poisoned")
                                .mark_dispatch(&result, now_ms);
                        }
                        if consumed {
                            suppress_semantic_input(&mut unified);
                        }
                        let actions = mapper_state.update(&unified);
                        let current_profile = mapper_state.profile();
                        if current_profile != last_profile {
                            player_leds.store(mapper_state.profile_led_mask(), Ordering::Relaxed);
                            last_profile = current_profile;
                        }
                        for action in actions {
                            log::debug!("Action: {action:?}");
                            queue.push(action);
                        }

                        // Mute is a state side-effect, not a shortcut map.
                        let mute_now = unified.buttons.mute;
                        if ct.is_dualsense() && mute_now && !last_mute {
                            tokio::task::spawn_blocking(mic::toggle_mute);
                        }
                        last_mute = mute_now;
                    }
                    Err(state::DecodeError::BtCrcInvalid) => {
                        consecutive_errors += 1;
                        if consecutive_errors % 100 == 1 {
                            log::warn!("BT CRC validation failed ({consecutive_errors} times)");
                        }
                    }
                    Err(e) => {
                        consecutive_errors += 1;
                        if consecutive_errors % 100 == 1 {
                            log::warn!("Input decode error ({consecutive_errors}): {e}");
                        }
                    }
                }
            }
        }
    }
    // A PTT stop is safety-critical and bypasses the generic action queue.
    let stop_actions = codex_state
        .lock()
        .expect("codex state poisoned")
        .reconnect();
    for action in stop_actions {
        let result = codex_dispatcher.dispatch(action);
        log::warn!("Codex Micro disconnect release: {result:?}");
    }
    // Safety: release L2-held modifiers if the link drops mid-hold.
    for action in mapper_state.force_release_holds() {
        queue.push(action);
    }
    queue.close();
    action_worker.await.ok();
}

/// Output loop: keep the static lightbar color, player LED, and mic-mute LED updated.
/// Windows: overlays codex runtime/session status onto lightbar + rumble.
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
async fn run_output_loop(
    handle: hid::HidHandle,
    ct: controller::ControllerType,
    conn: controller::ConnectionType,
    lightbar_color: config::ColorConfig,
    codex_state: Arc<Mutex<codex_micro::CodexMicro>>,
    codex_cfg: config::CodexMicroConfig,
    runtime_view: Option<Arc<Mutex<codex_runtime::RuntimeView>>>,
    started: std::time::Instant,
    player_leds: Arc<std::sync::atomic::AtomicU8>,
) {
    use crate::output::OutputState;
    use tokio::time::Duration;

    let mut bt_seq = 0u8;

    // Prime mic mute state from system before first frame
    tokio::task::spawn_blocking(mic::init).await.ok();

    // The output report is static except for the mute LED, but resending
    // periodically keeps the controller state correct after wake/reconnect blips.
    let mut ticker = tokio::time::interval(Duration::from_millis(100));

    loop {
        ticker.tick().await;
        let now_ms = started.elapsed().as_millis() as u64;
        let (mut rgb, pending) = {
            let state = codex_state.lock().expect("codex state poisoned");
            (
                codex_micro::compose_rgb(
                    &state,
                    &codex_cfg,
                    [lightbar_color.r, lightbar_color.g, lightbar_color.b],
                    now_ms,
                ),
                state.slots[state.selected]
                    .thread
                    .as_ref()
                    .is_some_and(|t| t.status == codex_micro::ChatStatus::RequiresInput),
            )
        };
        let (connected, voice, fast) = runtime_view
            .as_ref()
            .map(|view| {
                let view = view.lock().expect("runtime view poisoned");
                (view.connected, view.voice, view.fast)
            })
            .unwrap_or((true, codex_runtime::VoiceState::Idle, false));
        if codex_cfg.enabled && !connected {
            rgb = codex_micro::ChatStatus::Error.color();
        }
        if voice == codex_runtime::VoiceState::Capturing {
            rgb = [180, 0, 255];
        }
        if voice == codex_runtime::VoiceState::Finalizing {
            rgb = [0, 220, 220];
        }
        let pulse = (now_ms / 250).is_multiple_of(2);
        let out = OutputState {
            lightbar_r: rgb[0],
            lightbar_g: rgb[1],
            lightbar_b: rgb[2],
            rumble_left: if pending && pulse { 42 } else { 0 },
            rumble_right: if voice == codex_runtime::VoiceState::Finalizing && pulse {
                28
            } else {
                0
            },
            // Profile LEDs win over "fast" all-on unless we want all five as P4.
            player_leds: player_leds.load(Ordering::Relaxed),
            mute_led: mic::MIC_MUTED.load(Ordering::Relaxed) as u8,
        };
        let _ = fast; // codex fast path no longer overrides profile LEDs
        let report = output::build_report(ct, conn, &out, &mut bt_seq);
        handle.write(report).await;
    }
}

/// Linux daemon: one tokio runtime, readiness-driven end to end.
///
/// Wakeup sources while the controller is connected and untouched: the udev
/// monitor fd only (evdev nodes are silent when nothing changes, the motion
/// node is closed unless gyro is enabled, the hidraw mute reader exists only
/// when mute is mapped, the 4 ms tick exists only while `needs_tick`).
#[cfg(target_os = "linux")]
mod linux_daemon {
    use super::{ActionQueue, CliFlags, config, detect, integration, mapper};
    use crate::controller::ConnectionType;
    use crate::input::UnifiedInput;
    use crate::output::OwnedOutput;
    use crate::platform::linux::device::{self, Controller, Hotplug, HotplugMonitor, Session, SessionOptions};
    use crate::status::{ControlCmd, ControllerStatus, Status, Transport};
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use tokio::io::unix::AsyncFd;
    use tokio::sync::{mpsc, watch};
    use tokio::time::{Duration, Instant, Interval, MissedTickBehavior};

    /// Analog cadence while the mapper needs steady frames (hidraw rate).
    const TICK: Duration = Duration::from_millis(4);

    /// Block SIGTERM/SIGINT on the calling thread (inherited by every thread
    /// spawned afterwards) and return a signalfd that receives them. Child
    /// processes get a clean mask: Rust's `Command` resets it before exec.
    pub fn block_termination_signals() -> io::Result<OwnedFd> {
        // SAFETY: plain libc calls on a locally owned, zero-initialised
        // sigset; the returned fd is checked before being wrapped.
        unsafe {
            let mut set: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut set);
            libc::sigaddset(&mut set, libc::SIGTERM);
            libc::sigaddset(&mut set, libc::SIGINT);
            let rc = libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
            if rc != 0 {
                return Err(io::Error::from_raw_os_error(rc));
            }
            let fd = libc::signalfd(-1, &set, libc::SFD_NONBLOCK | libc::SFD_CLOEXEC);
            if fd < 0 {
                let err = io::Error::last_os_error();
                libc::pthread_sigmask(libc::SIG_UNBLOCK, &set, std::ptr::null_mut());
                return Err(err);
            }
            Ok(OwnedFd::from_raw_fd(fd))
        }
    }

    struct Signals(AsyncFd<OwnedFd>);

    impl Signals {
        async fn recv(&self) -> io::Result<u32> {
            loop {
                let mut guard = self.0.readable().await?;
                let read = guard.try_io(|fd| {
                    // SAFETY: reads exactly one signalfd_siginfo into a
                    // zeroed local of that type.
                    unsafe {
                        let mut info: libc::signalfd_siginfo = std::mem::zeroed();
                        let n = libc::read(
                            fd.as_raw_fd(),
                            (&mut info as *mut libc::signalfd_siginfo).cast(),
                            std::mem::size_of::<libc::signalfd_siginfo>(),
                        );
                        if n < 0 {
                            Err(io::Error::last_os_error())
                        } else {
                            Ok(info.ssi_signo)
                        }
                    }
                });
                if let Ok(result) = read {
                    return result;
                }
            }
        }
    }

    async fn recv_signal(signals: &Option<Signals>) -> io::Result<u32> {
        match signals {
            Some(s) => s.recv().await,
            None => std::future::pending().await,
        }
    }

    async fn next_input(session: &mut Option<Session>) -> io::Result<UnifiedInput> {
        match session {
            Some(s) => s.next().await,
            None => std::future::pending().await,
        }
    }

    async fn next_hotplug(monitor: &mut Option<HotplugMonitor>) -> io::Result<Hotplug> {
        match monitor {
            Some(m) => m.next().await,
            None => std::future::pending().await,
        }
    }

    async fn next_tick(tick: &mut Option<Interval>) {
        match tick {
            Some(t) => {
                t.tick().await;
            }
            None => std::future::pending().await,
        }
    }

    fn transport(conn: ConnectionType) -> Transport {
        match conn {
            ConnectionType::Usb => Transport::Usb,
            ConnectionType::Bluetooth => Transport::Bluetooth,
        }
    }

    pub fn run(cli: CliFlags, signals: io::Result<OwnedFd>) {
        log::info!("DS4CC v3 starting...");
        let _instance = match integration::acquire_instance() {
            Ok(lock) => lock,
            Err(already) => {
                log::info!("{already}");
                return;
            }
        };

        let mut cfg = config::Config::load();
        cfg.codex_micro.normalize();
        if cfg.codex_micro.enabled {
            log::warn!("codex runtime is Windows-only; ignored");
        }
        let detected = detect::detect();

        let injector_ok = if cli.dry_run {
            log::info!("--dry-run: input is decoded and logged; nothing is injected or grabbed");
            false
        } else {
            mapper::init_injector();
            integration::injector_ok()
        };

        let rt = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
            Ok(rt) => rt,
            Err(e) => {
                log::error!("Cannot start the async runtime: {e}");
                std::process::exit(1);
            }
        };

        // Fixes WM finding 4: the stick works without a tray toggle.
        let mouse_stick_active = Arc::new(AtomicBool::new(cfg.stick_mouse.enabled));
        let mapper = integration::Mapper::new(&cfg, &detected, Arc::clone(&mouse_stick_active));
        let (status_tx, status_rx) = watch::channel(Status {
            controller: None,
            profile: mapper.profile(),
            profile_count: mapper.profile_count(),
            stick_mouse: cfg.stick_mouse.enabled,
            touchpad_mouse: cfg.touchpad.enabled,
            gyro_mouse: mapper.gyro_configured().then_some(true),
            injector_ok,
        });
        let (control_tx, control_rx) = mpsc::unbounded_channel();

        let _tray = if cli.no_tray {
            None
        } else if !crate::tray::session_bus_available() {
            log::info!("No D-Bus session bus reachable — running without tray icon");
            None
        } else {
            Some(integration::spawn_tray(
                status_rx,
                control_tx.clone(),
                rt.handle().clone(),
                Arc::clone(&mouse_stick_active),
            ))
        };

        rt.block_on(async move {
            let signals = match signals.and_then(AsyncFd::new) {
                Ok(fd) => Some(Signals(fd)),
                Err(e) => {
                    log::warn!("SIGTERM/SIGINT handling unavailable ({e}); holds may stick on kill");
                    None
                }
            };
            let hotplug = match HotplugMonitor::new() {
                Ok(m) => Some(m),
                Err(e) => {
                    log::error!("udev monitor unavailable ({e}); controller hotplug disabled");
                    None
                }
            };
            let queue = ActionQueue::new();
            let worker = tokio::spawn(Arc::clone(&queue).run_worker());
            let daemon = Daemon {
                touchpad_mouse: cfg.touchpad.enabled,
                gyro_enabled: true,
                last_profile: mapper.profile(),
                cfg,
                mapper,
                mouse_stick_active,
                dry_run: cli.dry_run,
                device_filter: cli.device,
                queue: Arc::clone(&queue),
                status_tx,
                injector_ok,
                session: None,
                input: UnifiedInput::default(),
                tick: None,
            };
            // `control_tx` stays alive here so `recv` never reports closed.
            daemon.run(control_rx, signals, hotplug).await;
            drop(control_tx);
            queue.close();
            worker.await.ok();
        });
        log::info!("DS4CC stopped");
    }

    struct Daemon {
        cfg: config::Config,
        mapper: integration::Mapper,
        mouse_stick_active: Arc<AtomicBool>,
        touchpad_mouse: bool,
        gyro_enabled: bool,
        last_profile: u8,
        dry_run: bool,
        device_filter: Option<String>,
        queue: Arc<ActionQueue>,
        status_tx: watch::Sender<Status>,
        injector_ok: bool,
        session: Option<Session>,
        input: UnifiedInput,
        tick: Option<Interval>,
    }

    enum Wake {
        Input(io::Result<UnifiedInput>),
        Hotplug(io::Result<Hotplug>),
        Control(Option<ControlCmd>),
        Tick,
        Signal(io::Result<u32>),
    }

    impl Daemon {
        async fn run(
            mut self,
            mut control_rx: mpsc::UnboundedReceiver<ControlCmd>,
            signals: Option<Signals>,
            mut hotplug: Option<HotplugMonitor>,
        ) {
            self.reconcile().await;
            if self.session.is_none() {
                log::info!("Waiting for a controller (udev hotplug)");
            }
            loop {
                let wake = tokio::select! {
                    r = next_input(&mut self.session) => Wake::Input(r),
                    r = next_hotplug(&mut hotplug) => Wake::Hotplug(r),
                    c = control_rx.recv() => Wake::Control(c),
                    _ = next_tick(&mut self.tick) => Wake::Tick,
                    s = recv_signal(&signals) => Wake::Signal(s),
                };
                match wake {
                    Wake::Input(Ok(input)) => self.on_input(input).await,
                    Wake::Input(Err(e)) => {
                        log::info!("Controller disconnected ({e})");
                        self.end_session();
                        self.reconcile().await;
                    }
                    Wake::Hotplug(Ok(Hotplug::Devices)) => self.reconcile().await,
                    Wake::Hotplug(Ok(Hotplug::Battery)) => self.publish(),
                    Wake::Hotplug(Err(e)) => {
                        log::error!("udev monitor failed ({e}); controller hotplug disabled");
                        hotplug = None;
                    }
                    Wake::Control(Some(cmd)) => {
                        if !self.on_control(cmd).await {
                            break;
                        }
                    }
                    Wake::Control(None) => break,
                    Wake::Tick => self.run_mapper().await,
                    Wake::Signal(Ok(signo)) => {
                        log::info!("Signal {signo} received, shutting down");
                        break;
                    }
                    Wake::Signal(Err(e)) => {
                        log::warn!("signalfd read failed: {e}");
                        break;
                    }
                }
            }
            self.end_session();
        }

        async fn on_input(&mut self, input: UnifiedInput) {
            self.input = input;
            if self.dry_run {
                log::info!("Input {input:?}");
            }
            // While ticking, frames only update state; the tick runs the
            // mapper. Once everything is neutral, run it now and stop ticking.
            if self.tick.is_none() || !self.mapper.needs_tick(&self.input) {
                self.run_mapper().await;
            }
        }

        async fn run_mapper(&mut self) {
            let actions = self.mapper.update(&self.input);
            self.dispatch(actions);
            if self.mapper.needs_tick(&self.input) {
                if self.tick.is_none() {
                    let mut tick = tokio::time::interval_at(Instant::now() + TICK, TICK);
                    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
                    self.tick = Some(tick);
                }
            } else {
                self.tick = None;
            }
            let profile = self.mapper.profile();
            if profile != self.last_profile {
                self.last_profile = profile;
                self.sync_output().await;
                self.publish();
            }
        }

        fn dispatch(&mut self, actions: Vec<mapper::Action>) {
            for action in actions {
                if self.dry_run {
                    log::info!("Action (dry-run, not executed): {action:?}");
                    continue;
                }
                if let Some((left, right, ms)) = integration::rumble_of(&action) {
                    if let Some(session) = &mut self.session
                        && let Err(e) = session.rumble(left, right, ms)
                    {
                        log::warn!("Rumble failed: {e}");
                    }
                    continue;
                }
                log::debug!("Action: {action:?}");
                self.queue.push(action);
            }
        }

        async fn sync_output(&mut self) {
            if self.dry_run {
                return;
            }
            let desired = OwnedOutput {
                lightbar: self.mapper.lightbar(),
                player_leds: self.mapper.profile_led_mask(),
            };
            if let Some(session) = &mut self.session {
                session.sync_output(desired).await;
            }
        }

        fn gyro_active(&self) -> bool {
            self.gyro_enabled && self.mapper.gyro_configured()
        }

        /// Rescan udev and make the session match the preferred controller.
        async fn reconcile(&mut self) {
            let found = device::scan();
            let best = device::select(&found, self.device_filter.as_deref()).cloned();
            if let (Some(session), Some(best)) = (&mut self.session, &best)
                && session.controller().same_nodes(best)
            {
                session.update_controller(best.clone());
                self.publish();
                return;
            }
            if best.is_none()
                && let Some(id) = &self.device_filter
                && !found.is_empty()
            {
                log::info!("--device {id}: not among the connected controllers");
            }
            if self.session.is_some() {
                log::info!("Controller set changed; switching");
                self.end_session();
            }
            if let Some(best) = best {
                self.start_session(best).await;
            }
            self.publish();
        }

        async fn start_session(&mut self, controller: Controller) {
            let opts = SessionOptions {
                grab_touchpad: !self.dry_run,
                motion: self.gyro_active(),
                mute: integration::mute_mapped(&self.cfg),
                output: !self.dry_run,
            };
            let label = format!(
                "{} ({}, {})",
                controller.kind, controller.conn, controller.hid_id
            );
            match Session::open(controller, opts) {
                Ok(session) => {
                    log::info!("Connected: {label}");
                    self.input = session.input();
                    self.session = Some(session);
                    self.sync_output().await;
                    self.run_mapper().await;
                }
                Err(e) => log::warn!("Cannot open {label}: {e}"),
            }
        }

        /// Close the session; every hold is released (queued ahead of any
        /// later action) before anything else can run.
        fn end_session(&mut self) {
            self.session = None;
            self.tick = None;
            self.release_holds();
            self.input = UnifiedInput::default();
        }

        fn release_holds(&mut self) {
            let releases = self.mapper.force_release_holds();
            self.dispatch(releases);
        }

        async fn on_control(&mut self, cmd: ControlCmd) -> bool {
            match cmd {
                ControlCmd::SelectProfile(profile) => {
                    if profile < self.mapper.profile_count() {
                        self.mapper.set_profile(profile);
                        self.run_mapper().await;
                    }
                }
                ControlCmd::SetStickMouse(on) => {
                    self.mouse_stick_active.store(on, Ordering::Relaxed);
                    self.run_mapper().await;
                }
                ControlCmd::SetTouchpadMouse(on) => {
                    self.touchpad_mouse = on;
                    self.mapper.set_touchpad_enabled(on);
                }
                ControlCmd::SetGyroMouse(on) => {
                    self.gyro_enabled = on;
                    self.mapper.set_gyro_enabled(on);
                    let active = self.gyro_active();
                    if let Some(frame) = self.session.as_mut().and_then(|s| s.set_motion(active)) {
                        self.on_input(frame).await;
                    }
                }
                ControlCmd::ReloadConfig => self.reload().await,
                ControlCmd::Quit => {
                    log::info!("Quit requested");
                    return false;
                }
            }
            self.publish();
            true
        }

        async fn reload(&mut self) {
            self.release_holds();
            let loaded = tokio::task::spawn_blocking(|| {
                let mut cfg = config::Config::load();
                cfg.codex_micro.normalize();
                (cfg, detect::detect())
            })
            .await;
            let (cfg, detected) = match loaded {
                Ok(loaded) => loaded,
                Err(e) => {
                    log::warn!("Config reload failed: {e}");
                    return;
                }
            };
            let profile = self.mapper.profile();
            self.mapper = integration::Mapper::new(&cfg, &detected, Arc::clone(&self.mouse_stick_active));
            if profile != 0 && profile < self.mapper.profile_count() {
                self.mapper.set_profile(profile);
            }
            if !self.touchpad_mouse {
                self.mapper.set_touchpad_enabled(false);
            }
            self.mapper.set_gyro_enabled(self.gyro_enabled);
            self.last_profile = self.mapper.profile();
            self.cfg = cfg;
            log::info!("Configuration reloaded");
            // Mute reader / motion stream / LEDs may differ: reopen.
            if let Some(session) = self.session.take() {
                let controller = session.controller().clone();
                drop(session);
                self.tick = None;
                self.start_session(controller).await;
            }
        }

        fn publish(&self) {
            let status = Status {
                controller: self.session.as_ref().map(|s| {
                    let c = s.controller();
                    ControllerStatus {
                        name: c.kind.name().to_owned(),
                        transport: transport(c.conn),
                        battery: device::battery_percent(c),
                    }
                }),
                profile: self.mapper.profile(),
                profile_count: self.mapper.profile_count(),
                stick_mouse: self.mouse_stick_active.load(Ordering::Relaxed),
                touchpad_mouse: self.touchpad_mouse,
                gyro_mouse: self.mapper.gyro_configured().then_some(self.gyro_enabled),
                injector_ok: self.injector_ok,
            };
            self.status_tx.send_if_modified(|current| {
                if *current == status {
                    false
                } else {
                    *current = status;
                    true
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    use super::suppress_semantic_input;
    use super::{ActionQueue, enqueue_coalescing};
    use crate::mapper::{Action, VKey};
    use std::collections::VecDeque;
    use std::sync::Arc;

    #[test]
    fn motion_coalesces_into_tail_and_never_crosses_presses() {
        let mut q = VecDeque::new();
        for _ in 0..1000 {
            enqueue_coalescing(&mut q, Action::MouseMove { dx: 1, dy: -2 });
        }
        enqueue_coalescing(&mut q, Action::KeyDown(vec![VKey::Control]));
        enqueue_coalescing(&mut q, Action::MouseMove { dx: 3, dy: 0 });
        enqueue_coalescing(&mut q, Action::Scroll { horizontal: 0, vertical: 120 });
        enqueue_coalescing(&mut q, Action::Scroll { horizontal: 5, vertical: 120 });
        enqueue_coalescing(&mut q, Action::KeyUp(vec![VKey::Control]));
        let got: Vec<String> = q.iter().map(|a| format!("{a:?}")).collect();
        assert_eq!(
            got,
            [
                "MouseMove { dx: 1000, dy: -2000 }",
                "KeyDown([Control])",
                "MouseMove { dx: 3, dy: 0 }",
                "Scroll { horizontal: 5, vertical: 240 }",
                "KeyUp([Control])",
            ]
        );
    }

    #[test]
    fn presses_are_never_merged_or_dropped() {
        let mut q = VecDeque::new();
        for _ in 0..100 {
            enqueue_coalescing(&mut q, Action::KeyCombo(vec![VKey::Up]));
        }
        assert_eq!(q.len(), 100);
    }

    /// The worker drains everything queued before `close`, in order, and
    /// then exits (shutdown releases are never lost).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn worker_drains_queue_before_exit() {
        let queue = ActionQueue::new();
        queue.push(Action::KeyUp(vec![]));
        queue.push(Action::KeyUp(vec![]));
        queue.close();
        let worker = tokio::spawn(Arc::clone(&queue).run_worker());
        tokio::time::timeout(std::time::Duration::from_secs(5), worker)
            .await
            .expect("worker exits after close")
            .unwrap();
        assert!(queue.pending.lock().unwrap().is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn exclusive_semantic_input_suppresses_buttons_sticks_and_touch() {
        let mut input = crate::input::UnifiedInput::default();
        input.buttons.cross = true;
        input.buttons.mute = true;
        input.left_stick = (0, 255);
        input.right_stick = (255, 0);
        input.touchpad[0] = crate::input::TouchPoint {
            active: true,
            x: 900,
            y: 500,
        };
        suppress_semantic_input(&mut input);
        assert_eq!(input.buttons, crate::input::ButtonState::default());
        assert_eq!(input.left_stick, (128, 128));
        assert_eq!(input.right_stick, (128, 128));
        assert_eq!(input.touchpad, [crate::input::TouchPoint::default(); 2]);
    }
}
