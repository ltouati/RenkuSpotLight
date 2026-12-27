// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! One-click global Alt+Space shortcut installer for RenkuOS (`shortcuts_settings`).

use std::path::Path;

pub const DEFAULT_SHORTCUTS_PATH: &str = "/boot/home/config/settings/shortcuts_settings";
pub const HAIKU_KEY_SPACE: u32 = 94;
pub const HAIKU_MOD_COMMAND: u32 = 0x02;
#[cfg(target_os = "haiku")]
const HAIKU_MOD_FORBIDDEN: u32 = 0x01 | 0x04 | 0x40; // Shift | Control | Option

#[cfg(target_os = "haiku")]
unsafe extern "C" {
    fn renku_install_global_shortcut(
        settings_path: *const std::os::raw::c_char,
        command: *const std::os::raw::c_char,
        key_code: u32,
        required_mods: u32,
        forbidden_mods: u32,
    ) -> i32;
}

pub fn resolve_install_binary_path(exe_override: Option<&Path>) -> String {
    if let Some(p) = exe_override {
        return p.display().to_string();
    }
    let packaged = Path::new("/boot/system/apps/RenkuSpotLight");
    if packaged.exists() {
        return packaged.display().to_string();
    }
    std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "/boot/system/apps/RenkuSpotLight".to_string())
}

pub fn install_global_shortcut(binary_path: &str) -> Result<String, String> {
    let settings_path =
        renku_kit::user_home_dir("/boot/home").join("config/settings/shortcuts_settings");
    #[cfg(target_os = "haiku")]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let c_settings =
            CString::new(settings_path.as_os_str().as_bytes()).map_err(|_| "invalid settings path")?;
        let c_cmd = CString::new(binary_path).map_err(|_| "invalid binary path")?;
        // SAFETY: `c_settings` and `c_cmd` are valid NUL-terminated C strings
        // that remain alive for the entire synchronous C++ shim call.
        let rc = unsafe {
            renku_install_global_shortcut(
                c_settings.as_ptr(),
                c_cmd.as_ptr(),
                HAIKU_KEY_SPACE,
                HAIKU_MOD_COMMAND,
                HAIKU_MOD_FORBIDDEN,
            )
        };
        if rc == 0 {
            Ok(format!(
                "Installed Alt+Space -> {} in {}",
                binary_path,
                settings_path.display()
            ))
        } else {
            Err(format!(
                "Failed to write {} (code {})",
                settings_path.display(),
                rc
            ))
        }
    }
    #[cfg(not(target_os = "haiku"))]
    {
        Ok(format!(
            "Dry-run (non-RenkuOS host): would bind Alt+Space (key={}, mod={:#x}) -> {} in {}",
            HAIKU_KEY_SPACE,
            HAIKU_MOD_COMMAND,
            binary_path,
            settings_path.display()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_installed_hpkg_binary_path_or_current_exe() {
        let resolved =
            resolve_install_binary_path(Some(Path::new("/boot/system/apps/RenkuSpotLight")));
        assert_eq!(resolved, "/boot/system/apps/RenkuSpotLight");
    }
}
