// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Built-in RenkuOS system command launcher extracted from `SpotlightView`
//! to keep UI rendering decoupled from OS process execution.

use renku_kit::user_home_dir;
use renku_spotlight::i18n::Catalog;
use renku_spotlight::providers::{empty_trash_dir, query_local_ipv4};
use std::path::Path;
use std::process::Command;

/// Outcome of executing a built-in Spotlight system command.
#[derive(Debug, PartialEq, Eq)]
pub enum CommandOutcome {
    /// Command launched an external application/action; Spotlight should close.
    Quit,
    /// Toggle the live RenkuOS Light/Dark theme inside Spotlight.
    ToggleTheme,
    /// Copy a value to clipboard and display status feedback.
    CopyAndNotify { value: String, feedback: String },
    /// Keep Spotlight open and display a localized status banner.
    Feedback(String),
}

pub fn launch_shell_command(cmd: &str) {
    let _ = Command::new("/boot/system/apps/Terminal")
        .args([
            "/bin/sh",
            "-c",
            "sh -c \"$1\"; printf '\\n[Press Enter to close]'; read _",
            "_",
            cmd,
        ])
        .spawn();
}

pub fn is_safe_web_url(url: &str) -> bool {
    let trimmed = url.trim();
    (trimmed.starts_with("https://") || trimmed.starts_with("http://"))
        && !trimmed.contains('\0')
        && !trimmed.bytes().any(|b| b < 0x20 || b == 0x7f)
}

pub fn launch_url(url: &str) {
    if !is_safe_web_url(url) {
        return;
    }
    let _ = Command::new("/boot/system/apps/WebPositive")
        .arg(url.trim())
        .spawn();
}

pub fn execute_system_command(cmd: &str, item_title: &str, catalog: &Catalog) -> CommandOutcome {
    let trash = user_home_dir("/boot/home").join("Desktop/Trash");
    execute_system_command_with_trash_dir(cmd, item_title, catalog, &trash)
}

pub fn execute_system_command_with_trash_dir(
    cmd: &str,
    item_title: &str,
    catalog: &Catalog,
    trash_dir: &Path,
) -> CommandOutcome {
    match cmd {
        "toggle-theme" => CommandOutcome::ToggleTheme,
        "screenshot" => {
            let _ = Command::new("/bin/open")
                .arg("/boot/system/apps/Screenshot")
                .spawn();
            CommandOutcome::Quit
        }
        "screenshot-delay" => {
            let _ = Command::new("/boot/system/bin/screenshot")
                .args(["-d", "3", "-s"])
                .spawn();
            CommandOutcome::Quit
        }
        "open-home" => {
            let _ = Command::new("/bin/open")
                .arg(user_home_dir("/boot/home"))
                .spawn();
            CommandOutcome::Quit
        }
        "open-desktop" => {
            let _ = Command::new("/bin/open")
                .arg(user_home_dir("/boot/home").join("Desktop"))
                .spawn();
            CommandOutcome::Quit
        }
        "open-trash" => {
            let _ = Command::new("/bin/open")
                .arg(user_home_dir("/boot/home").join("Desktop/Trash"))
                .spawn();
            CommandOutcome::Quit
        }
        "copy-ip" => match query_local_ipv4() {
            Some(ip) => CommandOutcome::CopyAndNotify {
                feedback: format!("{}: {ip}", catalog.tr("Copied")),
                value: ip,
            },
            None => CommandOutcome::Feedback(catalog.tr("No active IPv4 address found").to_string()),
        },
        "pkgman-sync" => {
            let _ = Command::new("/boot/system/apps/Terminal")
                .args([
                    "/bin/sh",
                    "-c",
                    "pkgman full-sync; printf '\\n[Press Enter to close]'; read _",
                ])
                .spawn();
            CommandOutcome::Quit
        }
        "open-haikudepot" => {
            let _ = Command::new("/bin/open")
                .arg("/boot/system/apps/HaikuDepot")
                .spawn();
            CommandOutcome::Quit
        }
        "open-activity-monitor" => {
            let _ = Command::new("/bin/open")
                .arg("/boot/system/apps/ActivityMonitor")
                .spawn();
            CommandOutcome::Quit
        }
        "open-terminal" => {
            let _ = Command::new("/bin/open")
                .arg("/boot/system/apps/Terminal")
                .spawn();
            CommandOutcome::Quit
        }
        "restart-tracker" => {
            let _ = Command::new("/bin/sh")
                .args([
                    "-c",
                    "/boot/system/bin/hey Tracker quit >/dev/null 2>&1; sleep 1; /boot/system/Tracker &",
                ])
                .spawn();
            CommandOutcome::Quit
        }
        "restart-deskbar" => {
            let _ = Command::new("/bin/sh")
                .args([
                    "-c",
                    "/boot/system/bin/hey Deskbar quit >/dev/null 2>&1; sleep 1; /boot/system/Deskbar &",
                ])
                .spawn();
            CommandOutcome::Quit
        }
        "spotlight-prefs" => {
            let _ = Command::new("/bin/open")
                .arg("/boot/system/preferences/Spotlight")
                .spawn();
            CommandOutcome::Quit
        }
        "open-settings" => {
            let _ = Command::new("/bin/open")
                .arg("/boot/system/preferences/Appearance")
                .spawn();
            CommandOutcome::Quit
        }
        "prefs-network" => {
            let _ = Command::new("/bin/open")
                .arg("/boot/system/preferences/Network")
                .spawn();
            CommandOutcome::Quit
        }
        "prefs-screen" => {
            let _ = Command::new("/bin/open")
                .arg("/boot/system/preferences/Screen")
                .spawn();
            CommandOutcome::Quit
        }
        "prefs-sounds" => {
            let _ = Command::new("/bin/open")
                .arg("/boot/system/preferences/Sounds")
                .spawn();
            CommandOutcome::Quit
        }
        "prefs-bluetooth" => {
            let _ = Command::new("/bin/open")
                .arg("/boot/system/preferences/Bluetooth")
                .spawn();
            CommandOutcome::Quit
        }
        "prefs-shortcuts" => {
            let _ = Command::new("/bin/open")
                .arg("/boot/system/preferences/Shortcuts")
                .spawn();
            CommandOutcome::Quit
        }
        "screensaver" => {
            let _ = Command::new("/boot/system/bin/screen_blanker").spawn();
            CommandOutcome::Quit
        }
        "empty-trash" => match empty_trash_dir(trash_dir) {
            Ok(0) => CommandOutcome::Feedback(catalog.tr("Trash is already empty").to_string()),
            Ok(n) => CommandOutcome::Feedback(format!("{} ({n})", catalog.tr("Trash emptied"))),
            Err(err) => CommandOutcome::Feedback(err),
        },
        "reboot" => {
            let _ = Command::new("/bin/shutdown").arg("-r").spawn();
            CommandOutcome::Quit
        }
        "shutdown" => {
            let _ = Command::new("/bin/shutdown").spawn();
            CommandOutcome::Quit
        }
        _ => CommandOutcome::Feedback(catalog.tr(item_title).to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_url_scheme_validator_allows_only_http_and_https() {
        assert!(is_safe_web_url("https://www.haiku-os.org/"));
        assert!(is_safe_web_url("http://example.org/path?q=1"));
        assert!(!is_safe_web_url("file:///etc/passwd"));
        assert!(!is_safe_web_url("javascript:alert(1)"));
        assert!(!is_safe_web_url("--profile=/tmp/evil"));
        assert!(!is_safe_web_url("https://example.org/\0evil"));
        assert!(!is_safe_web_url("https://example.org/\nHeader: x"));
    }
}
