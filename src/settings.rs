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
}

impl Default for SpotlightSettings {
    fn default() -> Self {
        Self {
            excluded_dirs: DEFAULT_EXCLUDED_DIRS
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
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
            }
        }
        Self { excluded_dirs }
    }

    pub fn save_default(&self) -> std::io::Result<()> {
        self.save_to(&Self::default_config_path())
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut out = String::from("# RenkuSpotLight configuration\n");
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
        s.save_to(&cfg).expect("save settings");

        let loaded = SpotlightSettings::load_from(&cfg);
        assert_eq!(loaded, s);
        assert!(loaded.is_excluded(Path::new("/boot/home/Downloads/tmp/file.txt")));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
