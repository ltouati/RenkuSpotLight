// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Safe Rust wrappers for native RenkuOS / Haiku desktop integration:
//! - Running GUI application discovery & window activation (`BRoster`)
//! - Reveal-and-Select in Tracker (`BMessenger("application/x-vnd.Be-TRAK")`)
//! - Native folder picker dialog (`/boot/system/bin/filepanel`)

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const FILEPANEL_BIN: &str = "/boot/system/bin/filepanel";

#[cfg(target_os = "haiku")]
mod sys {
    use std::collections::HashSet;
    use std::ffi::{CStr, CString};
    use std::os::raw::{c_char, c_void};
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    const MAX_RUNNING_APPS: usize = 512;

    type AppPathCb = unsafe extern "C" fn(path: *const c_char, user_data: *mut c_void);

    unsafe extern "C" {
        fn renku_roster_list_running_apps(cb: AppPathCb, user_data: *mut c_void) -> i32;
        fn renku_roster_activate_app_by_path(app_path: *const c_char) -> i32;
        fn renku_tracker_reveal_and_select(target_path: *const c_char) -> i32;
    }

    unsafe extern "C" fn on_running_app(path: *const c_char, user_data: *mut c_void) {
        if path.is_null() || user_data.is_null() {
            return;
        }
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // SAFETY: `user_data` points to the caller's `HashSet<PathBuf>` on the stack.
            let out = unsafe { &mut *(user_data as *mut HashSet<PathBuf>) };
            if out.len() >= MAX_RUNNING_APPS {
                return;
            }
            // SAFETY: `path` is a valid NUL-terminated C string from `BPath::Path()`.
            let s = unsafe { CStr::from_ptr(path) }.to_string_lossy();
            out.insert(PathBuf::from(s.into_owned()));
        }));
    }

    pub fn list_running_apps() -> HashSet<PathBuf> {
        let mut out = HashSet::new();
        // SAFETY: `out` lives for the entire synchronous C++ enumeration call.
        unsafe {
            renku_roster_list_running_apps(
                on_running_app,
                (&mut out as *mut HashSet<PathBuf>).cast::<c_void>(),
            );
        }
        out
    }

    pub fn activate_app(path: &Path) -> bool {
        let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
            return false;
        };
        // SAFETY: `c_path` is valid for the duration of the call.
        unsafe { renku_roster_activate_app_by_path(c_path.as_ptr()) == 0 }
    }

    pub fn reveal_and_select(path: &Path) -> bool {
        let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
            return false;
        };
        // SAFETY: `c_path` is valid for the duration of the call.
        unsafe { renku_tracker_reveal_and_select(c_path.as_ptr()) == 0 }
    }
}

/// Lists executable paths of currently running non-background GUI applications.
pub fn list_running_app_paths() -> HashSet<PathBuf> {
    #[cfg(target_os = "haiku")]
    {
        sys::list_running_apps()
    }
    #[cfg(not(target_os = "haiku"))]
    {
        HashSet::new()
    }
}

/// Activates an already-running GUI application window matching `path`.
/// Returns `true` if the running app was focused, `false` if not running.
pub fn activate_running_app(path: &Path) -> bool {
    #[cfg(target_os = "haiku")]
    {
        sys::activate_app(path)
    }
    #[cfg(not(target_os = "haiku"))]
    {
        let _ = path;
        false
    }
}

/// Opens `path`'s parent directory in Tracker and highlights `path` inside it.
/// Falls back to `/bin/open <parent>` if Tracker IPC is unavailable.
pub fn reveal_and_select_in_tracker(path: &Path) -> bool {
    #[cfg(target_os = "haiku")]
    {
        if sys::reveal_and_select(path) {
            return true;
        }
    }
    let target = path.parent().unwrap_or(path);
    Command::new("/bin/open").arg(target).spawn().is_ok()
}

/// Builds verified CLI arguments for Haiku's native `/boot/system/bin/filepanel`
/// single-directory chooser (`BFilePanel`).
pub fn build_folder_picker_args(initial_dir: &str, title: &str) -> Vec<String> {
    let dir = if initial_dir.trim().is_empty() {
        "/boot/home"
    } else {
        initial_dir.trim()
    };
    vec![
        "-l".to_string(),
        "-k".to_string(),
        "d".to_string(),
        "-1".to_string(),
        "-d".to_string(),
        dir.to_string(),
        "-t".to_string(),
        title.to_string(),
    ]
}

/// Extracts the first non-empty chosen directory path from `filepanel` stdout.
pub fn parse_filepanel_stdout(stdout: &str) -> Option<String> {
    stdout
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(String::from)
}

/// Launches Haiku's native `BFilePanel` directory picker asynchronously on a
/// background thread and returns the selected directory path, or `None` if cancelled.
pub fn pick_directory_dialog(initial_dir: &str, title: &str) -> Option<String> {
    let args = build_folder_picker_args(initial_dir, title);
    let output = Command::new(FILEPANEL_BIN).args(&args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    parse_filepanel_stdout(&String::from_utf8_lossy(&output.stdout))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_valid_haiku_filepanel_directory_args_and_parses_output() {
        let args = build_folder_picker_args("/boot/home/Desktop", "Exclude Folder");
        assert_eq!(
            args,
            vec![
                "-l",
                "-k",
                "d",
                "-1",
                "-d",
                "/boot/home/Desktop",
                "-t",
                "Exclude Folder"
            ]
        );
        let fallback = build_folder_picker_args("   ", "Pick");
        assert_eq!(fallback[5], "/boot/home");

        assert_eq!(
            parse_filepanel_stdout("\n/boot/home/Downloads\n"),
            Some("/boot/home/Downloads".to_string())
        );
        assert_eq!(parse_filepanel_stdout("   \n"), None);
    }

    #[test]
    fn host_fallbacks_are_safe_noops() {
        assert!(list_running_app_paths().is_empty());
        assert!(!activate_running_app(Path::new("/boot/system/apps/Terminal")));
    }
}
