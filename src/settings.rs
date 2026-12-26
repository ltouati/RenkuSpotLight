// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Persistent Spotlight settings (excluded search directories with sensible RenkuOS defaults).

use std::path::{Path, PathBuf};

pub const DEFAULT_EXCLUDED_DIRS: &[&str] = &[
    "/boot/home/config/settings",
    "/boot/home/config/cache",
    "/boot/home/.cache",
    "/boot/home/Desktop/Trash",
    "/boot/system/cache",
    "/boot/system/develop",
    "/boot/system/lib",
    "/boot/system/packages/administrative",
    "/boot/system/var",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpotlightSettings {
    pub excluded_dirs: Vec<String>,
    pub dismiss_on_blur: bool,
    pub enable_applications: bool,
    pub enable_files: bool,
    pub enable_metadata: bool,
    pub enable_calculator: bool,
    pub enable_plugins: bool,
    pub enable_actions: bool,
}

impl Default for SpotlightSettings {
    fn default() -> Self {
        Self {
            excluded_dirs: DEFAULT_EXCLUDED_DIRS
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            dismiss_on_blur: true,
            enable_applications: true,
            enable_files: true,
            enable_metadata: true,
            enable_calculator: true,
            enable_plugins: true,
            enable_actions: true,
        }
    }
}

impl SpotlightSettings {
    pub fn default_config_path() -> PathBuf {
        PathBuf::from("/boot/home/config/settings/RenkuSpotLight/settings.conf")
    }

    pub fn load_default() -> Self {
        Self::load_from(&Self::default_config_path())
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(content) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        let mut excluded_dirs = Vec::new();
        let mut settings = Self {
            excluded_dirs: Vec::new(),
            ..Self::default()
        };
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if let Some(rest) = trimmed.strip_prefix("exclude=") {
                let norm = normalize_dir(rest);
                if !norm.is_empty() && !excluded_dirs.contains(&norm) {
                    excluded_dirs.push(norm);
                }
            } else if let Some((k, v)) = trimmed.split_once('=')
                && let Some(flag) = parse_bool(v)
            {
                match k.trim() {
                    "dismiss_on_blur" => settings.dismiss_on_blur = flag,
                    "enable_applications" => settings.enable_applications = flag,
                    "enable_files" => settings.enable_files = flag,
                    "enable_metadata" => settings.enable_metadata = flag,
                    "enable_calculator" => settings.enable_calculator = flag,
                    "enable_plugins" => settings.enable_plugins = flag,
                    "enable_actions" => settings.enable_actions = flag,
                    _ => {}
                }
            }
        }
        settings.excluded_dirs = excluded_dirs;
        settings
    }

    pub fn save_default(&self) -> std::io::Result<()> {
        self.save_to(&Self::default_config_path())
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut out = String::from("# RenkuSpotLight configuration\n");
        out.push_str(&format!("dismiss_on_blur={}\n", self.dismiss_on_blur));
        out.push_str(&format!(
            "enable_applications={}\n",
            self.enable_applications
        ));
        out.push_str(&format!("enable_files={}\n", self.enable_files));
        out.push_str(&format!("enable_metadata={}\n", self.enable_metadata));
        out.push_str(&format!("enable_calculator={}\n", self.enable_calculator));
        out.push_str(&format!("enable_plugins={}\n", self.enable_plugins));
        out.push_str(&format!("enable_actions={}\n", self.enable_actions));
        for dir in &self.excluded_dirs {
            out.push_str("exclude=");
            out.push_str(dir);
            out.push('\n');
        }
        std::fs::write(path, out)
    }

    pub fn is_excluded(&self, path: &Path) -> bool {
        let candidate = path.to_string_lossy();
        self.excluded_dirs.iter().any(|dir| {
            candidate.as_ref() == dir.as_str()
                || candidate
                    .strip_prefix(dir.as_str())
                    .is_some_and(|rest| rest.starts_with('/'))
        })
    }

    pub fn add_excluded_dir(&mut self, dir: &str) -> bool {
        let norm = normalize_dir(dir);
        if norm.is_empty() || self.excluded_dirs.contains(&norm) {
            return false;
        }
        self.excluded_dirs.push(norm);
        true
    }

    pub fn remove_excluded_dir(&mut self, idx: usize) {
        if idx < self.excluded_dirs.len() {
            self.excluded_dirs.remove(idx);
        }
    }

    pub fn reset_defaults(&mut self) {
        *self = Self::default();
    }
}

fn normalize_dir(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed == "/" {
        return "/".to_string();
    }
    trimmed.trim_end_matches('/').to_string()
}

fn parse_bool(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Some(true),
        "false" | "0" | "no" | "off" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_excludes_noisy_settings_and_cache_dirs() {
        let settings = SpotlightSettings::default();
        assert!(settings.is_excluded(Path::new("/boot/home/config/settings/Media/MediaPrefs")));
        assert!(settings.is_excluded(Path::new("/boot/home/config/cache/mesa")));
        assert!(settings.is_excluded(Path::new("/boot/system/develop/headers/os")));
        assert!(settings.is_excluded(Path::new("/boot/system/lib/perl5/Term.pm")));
        assert!(settings.is_excluded(Path::new("/boot/system/packages/administrative/state_1")));
        assert!(!settings.is_excluded(Path::new("/boot/home/Documents/notes.md")));
        assert!(!settings.is_excluded(Path::new("/boot/system/apps/MediaPlayer")));
    }

    #[test]
    fn persists_and_reloads_excluded_directories() {
        let dir = std::env::temp_dir().join("renku_spotlight_settings_test");
        let _ = std::fs::remove_dir_all(&dir);
        let cfg = dir.join("settings.conf");

        let mut s = SpotlightSettings::default();
        assert!(s.add_excluded_dir("/boot/home/Downloads/tmp/"));
        assert!(!s.add_excluded_dir("/boot/home/Downloads/tmp"));
        s.dismiss_on_blur = false;
        s.enable_plugins = false;
        s.enable_metadata = false;
        s.save_to(&cfg).expect("save settings");

        let loaded = SpotlightSettings::load_from(&cfg);
        assert_eq!(loaded, s);
        assert!(!loaded.dismiss_on_blur);
        assert!(!loaded.enable_plugins);
        assert!(!loaded.enable_metadata);
        assert!(loaded.enable_files);
        assert!(loaded.is_excluded(Path::new("/boot/home/Downloads/tmp/file.txt")));

        // Legacy config containing only `exclude=` lines preserves true defaults for toggles.
        std::fs::write(&cfg, "exclude=/boot/home/tmp\n").unwrap();
        let legacy = SpotlightSettings::load_from(&cfg);
        assert!(legacy.dismiss_on_blur);
        assert!(legacy.enable_applications);
        assert!(legacy.enable_metadata);
        assert_eq!(legacy.excluded_dirs, vec!["/boot/home/tmp".to_string()]);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
