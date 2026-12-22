//! Event-driven keyboard-layout notifications from Hyprland's socket2.
//!
//! Hyprland writes one `event>>data` line per compositor event to
//! `$XDG_RUNTIME_DIR/hypr/$HYPRLAND_INSTANCE_SIGNATURE/.socket2.sock`.
//! `activelayout>>KEYBOARD,LAYOUT` announces a keyboard's active xkb layout;
//! when it differs from the last one seen for that keyboard, the injector's
//! cached char→keycode map must be rebuilt. No timers, no polling: the
//! daemon awaits the socket in its `select!` and drops the arm on EOF.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::{
    io::{AsyncBufReadExt, BufReader, Lines},
    net::UnixStream,
};

/// Set while a rebuild is wanted; cleared by the rebuild that serves it.
static RELOAD_WANTED: AtomicBool = AtomicBool::new(false);
/// Set while a blocking rebuild task exists.
static RELOAD_RUNNING: AtomicBool = AtomicBool::new(false);

/// Request a keymap rebuild. A burst of layout events collapses: at most one
/// rebuild runs at a time, and any request that arrives during it causes
/// exactly one more pass afterwards (so the final layout always wins).
pub fn request_layout_reload() {
    RELOAD_WANTED.store(true, Ordering::Release);
    if RELOAD_RUNNING.swap(true, Ordering::AcqRel) {
        return; // the running task will see RELOAD_WANTED
    }
    tokio::task::spawn_blocking(|| {
        loop {
            while RELOAD_WANTED.swap(false, Ordering::AcqRel) {
                crate::mapper::reload_layout();
            }
            RELOAD_RUNNING.store(false, Ordering::Release);
            // A request may have landed between the last swap and the store
            // above; reclaim the runner role only if nobody else did.
            if !RELOAD_WANTED.load(Ordering::Acquire) || RELOAD_RUNNING.swap(true, Ordering::AcqRel)
            {
                break;
            }
        }
    });
}

/// Parse an `activelayout>>KEYBOARD,LAYOUT` line (with or without its line
/// ending) into `(keyboard, layout)`. A payload without a comma is treated
/// as a layout for the unnamed keyboard.
pub fn layout_event(line: &str) -> Option<(&str, &str)> {
    let payload = line
        .strip_suffix("\r\n")
        .or_else(|| line.strip_suffix('\n'))
        .unwrap_or(line)
        .strip_prefix("activelayout>>")?;
    Some(payload.split_once(',').unwrap_or(("", payload)))
}

/// Socket2 reader; `None` outside Hyprland or when the socket is missing.
pub struct LayoutEvents {
    /// `Lines::next_line` is cancellation-safe (a partial line stays
    /// buffered inside `Lines`), which a `select!` arm requires.
    lines: Lines<BufReader<UnixStream>>,
    /// Last layout announced per keyboard. Hyprland re-announces the same
    /// layout on focus and device changes; only a different one is a change.
    seen: HashMap<String, String>,
}

impl LayoutEvents {
    pub async fn connect() -> Option<Self> {
        let signature = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
        let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
        let path = std::path::Path::new(&runtime)
            .join("hypr")
            .join(signature)
            .join(".socket2.sock");
        match UnixStream::connect(&path).await {
            Ok(stream) => Some(Self::new(stream)),
            Err(e) => {
                log::warn!(
                    "Hyprland layout events unavailable ({}): {e}",
                    path.display()
                );
                None
            }
        }
    }

    fn new(stream: UnixStream) -> Self {
        Self {
            lines: BufReader::new(stream).lines(),
            seen: HashMap::new(),
        }
    }

    /// Resolve on the next layout change; `None` on EOF or error.
    pub async fn next_layout_change(&mut self) -> Option<()> {
        loop {
            match self.lines.next_line().await {
                Ok(Some(line)) => {
                    let Some((keyboard, layout)) = layout_event(&line) else {
                        continue;
                    };
                    if self.seen.get(keyboard).is_some_and(|last| last == layout) {
                        continue;
                    }
                    self.seen.insert(keyboard.to_owned(), layout.to_owned());
                    return Some(());
                }
                Ok(None) => {
                    log::info!("Hyprland layout event socket closed");
                    return None;
                }
                Err(e) => {
                    log::warn!("Hyprland layout events stopped: {e}");
                    return None;
                }
            }
        }
    }
}

/// `select!` arm helper: pending forever once the socket is gone.
pub async fn next_layout_change(events: &mut Option<LayoutEvents>) -> Option<()> {
    match events {
        Some(events) => events.next_layout_change().await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_only_complete_active_layout_events() {
        assert_eq!(layout_event("activelayout>>us\n"), Some(("", "us")));
        assert_eq!(
            layout_event("activelayout>>at-kbd,Portuguese (Brazil)\r\n"),
            Some(("at-kbd", "Portuguese (Brazil)"))
        );
        assert_eq!(layout_event("activelayout>us\n"), None);
        assert_eq!(layout_event("activewindow>>kitty\n"), None);
        assert_eq!(layout_event("workspace>>2\n"), None);
        assert_eq!(layout_event("prefix activelayout>>us\n"), None);
        assert_eq!(layout_event("activelayout"), None);
    }

    #[tokio::test]
    async fn split_lines_survive_and_only_layout_lines_fire() {
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        let mut events = LayoutEvents::new(ours);
        use tokio::io::AsyncWriteExt;
        theirs
            .write_all(b"activewindow>>kitty,x\nactivelay")
            .await
            .unwrap();
        // The partial line must not resolve, and must not be lost.
        let partial = tokio::time::timeout(
            std::time::Duration::from_millis(50),
            events.next_layout_change(),
        )
        .await;
        assert!(partial.is_err(), "partial line must not resolve");
        theirs.write_all(b"out>>kbd,br\n").await.unwrap();
        assert_eq!(events.next_layout_change().await, Some(()));
        // The same layout announced again is not a change; a new one is.
        theirs
            .write_all(b"activelayout>>kbd,br\nactivelayout>>kbd,us\n")
            .await
            .unwrap();
        assert_eq!(events.next_layout_change().await, Some(()));
        assert_eq!(events.seen.get("kbd").map(String::as_str), Some("us"));
        drop(theirs);
        assert_eq!(events.next_layout_change().await, None);
    }
}
