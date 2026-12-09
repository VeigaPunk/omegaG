//! Event-driven keyboard-layout notifications from Hyprland's socket2.
//!
//! Hyprland writes one `event>>data` line per compositor event to
//! `$XDG_RUNTIME_DIR/hypr/$HYPRLAND_INSTANCE_SIGNATURE/.socket2.sock`.
//! `activelayout>>…` means the active xkb layout changed, so the injector's
//! cached char→keycode map must be rebuilt. No timers, no polling: the
//! daemon awaits the socket in its `select!` and drops the arm on EOF.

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
            if !RELOAD_WANTED.load(Ordering::Acquire)
                || RELOAD_RUNNING.swap(true, Ordering::AcqRel)
            {
                break;
            }
        }
    });
}

/// True for an `activelayout>>…` line (with or without its line ending).
pub fn is_layout_event(line: &str) -> bool {
    line.strip_suffix("\r\n")
        .or_else(|| line.strip_suffix('\n'))
        .unwrap_or(line)
        .starts_with("activelayout>>")
}

/// Socket2 reader; `None` outside Hyprland or when the socket is missing.
pub struct LayoutEvents {
    /// `Lines::next_line` is cancellation-safe (a partial line stays
    /// buffered inside `Lines`), which a `select!` arm requires.
    lines: Lines<BufReader<UnixStream>>,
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
        }
    }

    /// Resolve on the next layout change; `None` on EOF or error.
    pub async fn next_layout_change(&mut self) -> Option<()> {
        loop {
            match self.lines.next_line().await {
                Ok(Some(line)) if is_layout_event(&line) => return Some(()),
                Ok(Some(_)) => {}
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
        assert!(is_layout_event("activelayout>>us\n"));
        assert!(is_layout_event("activelayout>>br,abnt2\r\n"));
        assert!(!is_layout_event("activelayout>us\n"));
        assert!(!is_layout_event("activewindow>>kitty\n"));
        assert!(!is_layout_event("workspace>>2\n"));
        assert!(!is_layout_event("prefix activelayout>>us\n"));
        assert!(!is_layout_event("activelayout"));
    }

    #[tokio::test]
    async fn split_lines_survive_and_only_layout_lines_fire() {
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        let mut events = LayoutEvents::new(ours);
        use tokio::io::AsyncWriteExt;
        theirs.write_all(b"activewindow>>kitty,x\nactivelay").await.unwrap();
        // The partial line must not resolve, and must not be lost.
        let partial =
            tokio::time::timeout(std::time::Duration::from_millis(50), events.next_layout_change())
                .await;
        assert!(partial.is_err(), "partial line must not resolve");
        theirs.write_all(b"out>>br\n").await.unwrap();
        assert_eq!(events.next_layout_change().await, Some(()));
        drop(theirs);
        assert_eq!(events.next_layout_change().await, None);
    }
}
