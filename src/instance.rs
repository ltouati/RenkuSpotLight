// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Single-instance toggle guard for RenkuSpotLight (Alt+Space opens if closed, dismisses if open).
//!
//! Uses a long-lived exclusive kernel `flock` (`File::try_lock()`) on a sibling
//! `.lock` file so crashed/stale PID files NEVER trigger `SIGTERM` on an unrelated
//! process that reused the PID (`SL-H3`).

use crate::settings::atomic_write_file;
use renku_kit::{create_private_dir_all, read_bounded_file_nofollow};
use std::fs::{File, OpenOptions, TryLockError};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// User-private cache location for the single-instance toggle PID file.
pub const DEFAULT_PID_PATH: &str = "/boot/home/config/cache/RenkuSpotLight/spotlight.pid";
const MIN_SIGNALABLE_PID: u32 = 11;
const MAX_PID_FILE_BYTES: usize = 64;

#[cfg(all(target_os = "linux", any(target_arch = "aarch64", target_arch = "arm")))]
const O_NOFOLLOW_FLAG: i32 = 0o100_000;
#[cfg(all(
    target_os = "linux",
    not(any(target_arch = "aarch64", target_arch = "arm"))
))]
const O_NOFOLLOW_FLAG: i32 = 0o400_000;
#[cfg(target_os = "haiku")]
const O_NOFOLLOW_FLAG: i32 = 0x0000_0040;
#[cfg(not(any(target_os = "linux", target_os = "haiku")))]
const O_NOFOLLOW_FLAG: i32 = 0;

#[derive(Debug, PartialEq, Eq)]
pub enum ToggleOutcome {
    Started(InstanceGuard),
    DismissedExisting(u32),
}

#[derive(Debug)]
pub struct InstanceGuard {
    pid_path: PathBuf,
    pid: u32,
    // Held for the entire process lifetime so the kernel flock proves liveness
    // and auto-releases immediately on crash or exit.
    _lock_file: Option<File>,
}

impl PartialEq for InstanceGuard {
    fn eq(&self, other: &Self) -> bool {
        self.pid_path == other.pid_path && self.pid == other.pid
    }
}

impl Eq for InstanceGuard {}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        if let Ok(content) = read_bounded_file_nofollow(&self.pid_path, MAX_PID_FILE_BYTES)
            && content.trim().parse::<u32>().ok() == Some(self.pid)
        {
            let _ = std::fs::remove_file(&self.pid_path);
        }
        // Explicitly unlock the shared open file description before closing so
        // an in-flight fork()->execve() in another thread cannot hold the flock.
        if let Some(lock_file) = self._lock_file.take() {
            let _ = lock_file.unlock();
        }
    }
}

fn lock_path_for(pid_path: &Path) -> PathBuf {
    let mut s = pid_path.as_os_str().to_os_string();
    s.push(".lock");
    PathBuf::from(s)
}

fn open_lock_file(lock_path: &Path) -> std::io::Result<File> {
    if let Some(parent) = lock_path.parent() {
        create_private_dir_all(parent)?;
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .mode(0o600)
        .custom_flags(O_NOFOLLOW_FLAG)
        .open(lock_path)?;
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "lock path is not a regular file",
        ));
    }
    Ok(file)
}

/// Verifies on Linux that `pid` actually belongs to a Spotlight binary before
/// delivering `SIGTERM`. On Haiku, the live exclusive kernel `flock` on the
/// private `.lock` file already guarantees the PID holder is a live Spotlight.
fn verify_spotlight_identity(pid: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
        if let Ok(exe) = std::fs::read_link(format!("/proc/{pid}/exe"))
            && let Some(name) = exe.file_name().and_then(|n| n.to_str())
        {
            let low = name.to_ascii_lowercase();
            return low.contains("renku-spotlight") || low.contains("renkuspotlight");
        }
        false
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        true
    }
}

fn terminate_process(pid: u32) -> bool {
    if pid < MIN_SIGNALABLE_PID || pid > i32::MAX as u32 {
        return false;
    }
    if !verify_spotlight_identity(pid) {
        return false;
    }
    // SAFETY: `pid` is bounded to `[MIN_SIGNALABLE_PID, i32::MAX]`, an active
    // exclusive flock proved the live Spotlight holder, and process identity
    // was verified before sending `SIGTERM`.
    unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) == 0 }
}

pub fn toggle_or_acquire(pid_path: &Path, current_pid: u32) -> ToggleOutcome {
    let lock_path = lock_path_for(pid_path);
    match open_lock_file(&lock_path) {
        Ok(lock_file) => match lock_file.try_lock() {
            Ok(()) => {
                // Lock acquired: any previous PID in `pid_path` is strictly stale
                // and must NEVER be signaled.
                let _ = atomic_write_file(pid_path, &format!("{current_pid}\n"));
                ToggleOutcome::Started(InstanceGuard {
                    pid_path: pid_path.to_path_buf(),
                    pid: current_pid,
                    _lock_file: Some(lock_file),
                })
            }
            Err(TryLockError::WouldBlock) => {
                // Another Spotlight instance currently holds the kernel flock.
                if let Ok(content) = read_bounded_file_nofollow(pid_path, MAX_PID_FILE_BYTES)
                    && let Ok(existing_pid) = content.trim().parse::<u32>()
                    && existing_pid >= MIN_SIGNALABLE_PID
                    && existing_pid <= i32::MAX as u32
                    && existing_pid != current_pid
                    && terminate_process(existing_pid)
                {
                    return ToggleOutcome::DismissedExisting(existing_pid);
                }
                ToggleOutcome::DismissedExisting(0)
            }
            Err(err) => {
                eprintln!("[renku-spotlight] lock error on {}: {err}", lock_path.display());
                ToggleOutcome::DismissedExisting(0)
            }
        },
        Err(err) => {
            eprintln!(
                "[renku-spotlight] refusing insecure lock path {}: {err}",
                lock_path.display()
            );
            ToggleOutcome::DismissedExisting(0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acquires_lock_and_cleans_up_on_drop_and_handles_stale_pid() {
        let dir = std::env::temp_dir().join(format!(
            "renku_spotlight_toggle_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("spotlight.pid");

        // Stale PID (even a live unrelated PID when lock is NOT held!) must never be signaled.
        std::fs::write(&path, "99999999\n").expect("write stale pid");
        let outcome = toggle_or_acquire(&path, std::process::id());
        let guard = match outcome {
            ToggleOutcome::Started(g) => g,
            other => panic!("expected Started, got {:?}", other),
        };
        assert!(path.exists());

        // Second acquire while lock is held must detect WouldBlock and NOT start a duplicate.
        let second = toggle_or_acquire(&path, std::process::id().wrapping_add(1));
        assert!(matches!(second, ToggleOutcome::DismissedExisting(_)));

        drop(guard);
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_pid_zero_and_low_system_pids_without_signaling() {
        let dir = std::env::temp_dir().join(format!(
            "renku_spotlight_low_pid_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("spotlight.pid");

        for dangerous in ["0\n", "1\n", "10\n"] {
            std::fs::write(&path, dangerous).expect("write dangerous pid");
            let outcome = toggle_or_acquire(&path, std::process::id());
            let guard = match outcome {
                ToggleOutcome::Started(g) => g,
                other => panic!("must never signal PID {}: got {:?}", dangerous.trim(), other),
            };
            drop(guard);
        }
        assert!(
            DEFAULT_PID_PATH.contains("/config/cache/"),
            "DEFAULT_PID_PATH should live in user-private cache dir, got {DEFAULT_PID_PATH}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
