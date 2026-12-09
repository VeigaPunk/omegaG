//! Single-instance lock for the Linux daemon.
//!
//! `flock(LOCK_EX | LOCK_NB)` on `$XDG_RUNTIME_DIR/ds4cc.lock` (fallback:
//! `config_dir()/ds4cc.lock`). The kernel drops the lock when the process
//! exits or crashes, so a stale file never blocks a restart. The descriptor
//! is close-on-exec, so an in-place `exec` restart re-acquires cleanly. The
//! holder's PID is written into the file for the "already running" message.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

use crate::platform::linux::paths::config_dir;

const LOCK_NAME: &str = "ds4cc.lock";

/// Held for the process lifetime; dropping it releases the lock.
#[derive(Debug)]
pub struct InstanceLock {
    /// `None` only when no lock file could be created at all (logged).
    _file: Option<File>,
}

/// Another ds4cc process holds the lock.
#[derive(Debug)]
pub struct AlreadyRunning {
    pub lock_path: PathBuf,
    /// PID recorded by the holder, when readable.
    pub pid: Option<u32>,
}

impl std::fmt::Display for AlreadyRunning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.pid {
            Some(pid) => write!(f, "ds4cc is already running (pid {pid})"),
            None => write!(f, "ds4cc is already running"),
        }?;
        write!(f, "; lock {}", self.lock_path.display())
    }
}

impl std::error::Error for AlreadyRunning {}

/// Take the per-user single-instance lock.
///
/// If neither lock location is writable the daemon still runs, unguarded,
/// after logging an error: refusing to start would be worse than the rare
/// double instance.
pub fn acquire() -> Result<InstanceLock, AlreadyRunning> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let mut last_err = None;
    for dir in runtime.into_iter().chain([config_dir()]) {
        match acquire_in(&dir) {
            Ok(lock) => return Ok(lock),
            Err(LockError::Held(running)) => return Err(running),
            Err(LockError::Io(path, e)) => {
                log::warn!("Cannot use lock file {}: {e}", path.display());
                last_err = Some(e);
            }
        }
    }
    log::error!(
        "No usable single-instance lock ({}); running unguarded",
        last_err.map_or_else(|| "no candidate dir".into(), |e| e.to_string())
    );
    Ok(InstanceLock { _file: None })
}

#[derive(Debug)]
enum LockError {
    Held(AlreadyRunning),
    Io(PathBuf, std::io::Error),
}

fn acquire_in(dir: &Path) -> Result<InstanceLock, LockError> {
    let path = dir.join(LOCK_NAME);
    let io = |e| LockError::Io(path.clone(), e);
    std::fs::create_dir_all(dir).map_err(io)?;
    // No O_TRUNC: the PID of a running holder must survive our open.
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(io)?;
    // SAFETY: valid open descriptor owned by `file` for the whole call.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(libc::EWOULDBLOCK) {
            let mut pid = String::new();
            let pid = file
                .read_to_string(&mut pid)
                .ok()
                .and_then(|_| pid.trim().parse().ok());
            return Err(LockError::Held(AlreadyRunning {
                lock_path: path,
                pid,
            }));
        }
        return Err(io(err));
    }
    // Diagnostics only; the lock itself is what guards.
    let record = file
        .set_len(0)
        .and_then(|()| file.rewind())
        .and_then(|()| writeln!(file, "{}", std::process::id()));
    if let Err(e) = record {
        log::debug!("Cannot record pid in {}: {e}", path.display());
    }
    Ok(InstanceLock { _file: Some(file) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ds4cc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn second_lock_is_refused_until_first_drops() {
        let dir = test_dir("instance");
        let first = acquire_in(&dir).expect("first lock");
        match acquire_in(&dir) {
            Err(LockError::Held(running)) => {
                assert_eq!(running.pid, Some(std::process::id()));
                assert_eq!(running.lock_path, dir.join(LOCK_NAME));
            }
            other => panic!("expected Held, got {other:?}"),
        }
        drop(first);
        // Other tests in this binary spawn processes concurrently; a child
        // forked before `drop` briefly shares the lock's open file
        // description until it execs (O_CLOEXEC), keeping the flock held for
        // that instant. Retry within a bounded window instead of racing it.
        let again = (0..50)
            .find_map(|_| {
                acquire_in(&dir).ok().or_else(|| {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                    None
                })
            })
            .expect("lock free after drop");
        drop(again);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unwritable_dir_is_io_error_not_held() {
        let dir = test_dir("instance-ro");
        std::fs::write(&dir, b"not a directory").unwrap();
        assert!(matches!(acquire_in(&dir), Err(LockError::Io(..))));
        std::fs::remove_file(&dir).unwrap();
    }
}
