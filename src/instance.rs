// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Single-instance toggle guard for RenkuSpotLight (Alt+Space opens if closed, dismisses if open).

use std::path::{Path, PathBuf};

pub const DEFAULT_PID_PATH: &str = "/tmp/renku-spotlight.pid";

#[derive(Debug, PartialEq, Eq)]
pub enum ToggleOutcome {
    Started(InstanceGuard),
    DismissedExisting(u32),
}

#[derive(Debug, PartialEq, Eq)]
pub struct InstanceGuard {
    pid_path: PathBuf,
    pid: u32,
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        if let Ok(content) = std::fs::read_to_string(&self.pid_path) {
            if content.trim().parse::<u32>().ok() == Some(self.pid) {
                let _ = std::fs::remove_file(&self.pid_path);
            }
        }
    }
}

fn process_alive(pid: u32) -> bool {
    // SAFETY: kill(pid, 0) checks process existence without delivering a signal.
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

fn terminate_process(pid: u32) -> bool {
    // SAFETY: sends SIGTERM to an existing RenkuSpotLight instance to toggle it closed.
    unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) == 0 }
}

pub fn toggle_or_acquire(pid_path: &Path, current_pid: u32) -> ToggleOutcome {
    if let Ok(content) = std::fs::read_to_string(pid_path) {
        if let Ok(existing_pid) = content.trim().parse::<u32>() {
            if existing_pid != current_pid && process_alive(existing_pid) {
                if terminate_process(existing_pid) {
                    let _ = std::fs::remove_file(pid_path);
                    return ToggleOutcome::DismissedExisting(existing_pid);
                }
            }
        }
    }

    let _ = std::fs::write(pid_path, format!("{}\n", current_pid));
    ToggleOutcome::Started(InstanceGuard {
        pid_path: pid_path.to_path_buf(),
        pid: current_pid,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acquires_lock_and_cleans_up_on_drop_and_handles_stale_pid() {
        let path = std::env::temp_dir().join("renku_spotlight_test_toggle.pid");
        let _ = std::fs::remove_file(&path);

        // Stale PID (99999999 does not exist) should be replaced cleanly
        std::fs::write(&path, "99999999\n").expect("write stale pid");
        let outcome = toggle_or_acquire(&path, std::process::id());
        let guard = match outcome {
            ToggleOutcome::Started(g) => g,
            other => panic!("expected Started, got {:?}", other),
        };
        assert!(path.exists());
        drop(guard);
        assert!(!path.exists());
    }
}
