// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Local frecency (frequency + recency) store for RenkuSpotLight.
//!
//! Persists launch history to `/boot/home/config/settings/RenkuSpotLight/frecency.conf`
//! so frequently and recently used apps, files, and actions rise to the top of
//! search results and populate the empty-query Recent Launches section.

use crate::providers::{ResultAction, ResultCategory, SearchResult};
use crate::settings::{
    MAX_CONFIG_FILE_BYTES, SpotlightSettings, atomic_write_file, read_bounded_file,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_STORED_ENTRIES: usize = 64;
const MAX_STORED_QUERIES: usize = 6;
const MAX_FRECENCY_BONUS: u32 = 3_500;
const QUERY_AFFINITY_BONUS: u32 = 1_500;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrecencyEntry {
    pub key: String,
    pub title: String,
    pub subtitle: String,
    pub origin_kind: String,
    pub action_kind: String,
    pub action_value: String,
    pub count: u32,
    pub last_used_secs: u64,
    pub queries: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FrecencyStore {
    entries: HashMap<String, FrecencyEntry>,
}

impl FrecencyStore {
    pub fn default_path() -> PathBuf {
        renku_kit::user_home_dir("/boot/home").join("config/settings/RenkuSpotLight/frecency.conf")
    }

    pub fn load_default() -> Self {
        Self::load_from(&Self::default_path())
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(content) = read_bounded_file(path, MAX_CONFIG_FILE_BYTES) else {
            return Self::default();
        };
        let mut entries = HashMap::new();
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let parts: Vec<&str> = trimmed.split('\t').collect();
            if parts.len() < 9 {
                continue;
            }
            let Ok(count) = parts[5].parse::<u32>() else {
                continue;
            };
            let Ok(last_used_secs) = parts[6].parse::<u64>() else {
                continue;
            };
            let queries = parts[7]
                .split(',')
                .map(str::trim)
                .filter(|q| !q.is_empty())
                .map(String::from)
                .take(MAX_STORED_QUERIES)
                .collect();
            let entry = FrecencyEntry {
                key: parts[0].to_string(),
                title: unescape_field(parts[1]),
                subtitle: unescape_field(parts[2]),
                origin_kind: parts[3].to_string(),
                action_kind: parts[4].to_string(),
                action_value: unescape_field(parts[8]),
                count,
                last_used_secs,
                queries,
            };
            entries.insert(entry.key.clone(), entry);
        }
        Self { entries }
    }

    pub fn save_default(&self) -> std::io::Result<()> {
        self.save_to(&Self::default_path())
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        let mut items: Vec<&FrecencyEntry> = self.entries.values().collect();
        items.sort_by(|a, b| {
            b.last_used_secs
                .cmp(&a.last_used_secs)
                .then_with(|| b.count.cmp(&a.count))
        });
        items.truncate(MAX_STORED_ENTRIES);

        let mut out = String::from("# RenkuSpotLight frecency store v1\n");
        for e in items {
            let qlist = e.queries.join(",");
            out.push_str(&format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                escape_field(&e.key),
                escape_field(&e.title),
                escape_field(&e.subtitle),
                e.origin_kind,
                e.action_kind,
                e.count,
                e.last_used_secs,
                escape_field(&qlist),
                escape_field(&e.action_value),
            ));
        }
        atomic_write_file(path, &out)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn clear_file(path: &Path) -> std::io::Result<()> {
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        Ok(())
    }

    pub fn clear_default_file() -> std::io::Result<()> {
        Self::clear_file(&Self::default_path())
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Computes a canonical identity key for a `SearchResult` (returns `None`
    /// for ephemeral one-off results like calculator expressions or destructive commands).
    pub fn result_key(item: &SearchResult) -> Option<String> {
        match &item.action {
            ResultAction::OpenPath(p) => Some(format!("path:{}", p.to_string_lossy())),
            ResultAction::SystemCommand(cmd) => {
                if matches!(*cmd, "reboot" | "shutdown" | "empty-trash") {
                    None
                } else {
                    Some(format!("cmd:{cmd}"))
                }
            }
            _ => None,
        }
    }

    /// Records a launch of `item` for `query` at timestamp `now_secs`.
    pub fn record_launch(&mut self, item: &SearchResult, query: &str, now_secs: u64) {
        let Some(key) = Self::result_key(item) else {
            return;
        };
        let (action_kind, action_value) = match &item.action {
            ResultAction::OpenPath(p) => ("open_path", p.to_string_lossy().into_owned()),
            ResultAction::SystemCommand(cmd) => ("sys_cmd", (*cmd).to_string()),
            _ => return,
        };
        let origin_kind = match item.category {
            ResultCategory::Applications => "app",
            ResultCategory::Files => "file",
            ResultCategory::Metadata => "metadata",
            ResultCategory::Actions => "action",
            ResultCategory::Recent => {
                if item
                    .badges
                    .iter()
                    .any(|b| b == "Application" || b == "Settings")
                {
                    "app"
                } else if matches!(item.action, ResultAction::SystemCommand(_)) {
                    "action"
                } else {
                    "file"
                }
            }
            _ => "file",
        };
        let norm_q = query.trim().to_ascii_lowercase();
        let entry = self.entries.entry(key.clone()).or_insert_with(|| FrecencyEntry {
            key,
            title: item.title.clone(),
            subtitle: item.subtitle.clone(),
            origin_kind: origin_kind.to_string(),
            action_kind: action_kind.to_string(),
            action_value: action_value.clone(),
            count: 0,
            last_used_secs: now_secs,
            queries: Vec::new(),
        });
        entry.title = item.title.clone();
        entry.subtitle = item.subtitle.clone();
        entry.action_value = action_value;
        entry.count = entry.count.saturating_add(1);
        entry.last_used_secs = now_secs;
        if norm_q.len() >= 2 && !norm_q.contains('\t') && !norm_q.contains(',') {
            entry.queries.retain(|q| q != &norm_q);
            entry.queries.insert(0, norm_q);
            entry.queries.truncate(MAX_STORED_QUERIES);
        }
    }

    /// Computes a frecency score boost for `item` under `query` at `now_secs`.
    pub fn boost_for(&self, item: &SearchResult, query: &str, now_secs: u64) -> u32 {
        let Some(key) = Self::result_key(item) else {
            return 0;
        };
        let Some(entry) = self.entries.get(&key) else {
            return 0;
        };
        let age = now_secs.saturating_sub(entry.last_used_secs);
        let decay = recency_decay(age);
        let base = ((entry.count.min(100) as f32) * decay * 120.0).round() as u32;
        let norm_q = query.trim().to_ascii_lowercase();
        let affinity = if norm_q.len() >= 2
            && entry
                .queries
                .iter()
                .any(|q| q.starts_with(&norm_q) || norm_q.starts_with(q.as_str()))
        {
            QUERY_AFFINITY_BONUS
        } else {
            0
        };
        base.min(MAX_FRECENCY_BONUS).saturating_add(affinity)
    }

    /// Reconstructs recent launches for the empty-query starter view, skipping
    /// deleted paths and excluded directories.
    pub fn recent_results(
        &self,
        limit: usize,
        now_secs: u64,
        settings: &SpotlightSettings,
    ) -> Vec<SearchResult> {
        self.recent_results_with_running(limit, now_secs, settings, &HashSet::new())
    }

    /// Reconstructs recent launches while tagging currently running apps with
    /// the `"Running"` badge so they display `Switch` cleanly.
    pub fn recent_results_with_running(
        &self,
        limit: usize,
        now_secs: u64,
        settings: &SpotlightSettings,
        running_app_paths: &HashSet<PathBuf>,
    ) -> Vec<SearchResult> {
        if limit == 0 || self.entries.is_empty() {
            return Vec::new();
        }
        let mut ranked: Vec<(u64, &FrecencyEntry)> = self
            .entries
            .values()
            .map(|e| {
                let age = now_secs.saturating_sub(e.last_used_secs);
                let score = ((e.count.min(100) as f64) * (recency_decay(age) as f64) * 1000.0)
                    as u64
                    + (e.last_used_secs / 3600);
                (score, e)
            })
            .collect();
        ranked.sort_by(|a, b| {
            b.1.last_used_secs
                .cmp(&a.1.last_used_secs)
                .then_with(|| b.0.cmp(&a.0))
        });

        let mut out = Vec::new();
        for (_rank_score, e) in ranked {
            let Some(res) = reconstruct_recent_result(e, settings, running_app_paths) else {
                continue;
            };
            out.push(res);
            if out.len() >= limit {
                break;
            }
        }
        out
    }
}

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn recency_decay(age_secs: u64) -> f32 {
    if age_secs < 3_600 {
        4.0
    } else if age_secs < 86_400 {
        2.5
    } else if age_secs < 7 * 86_400 {
        1.5
    } else if age_secs < 30 * 86_400 {
        1.0
    } else {
        0.5
    }
}

fn reconstruct_recent_result(
    e: &FrecencyEntry,
    settings: &SpotlightSettings,
    running_app_paths: &HashSet<PathBuf>,
) -> Option<SearchResult> {
    match e.action_kind.as_str() {
        "open_path" => {
            let path = PathBuf::from(&e.action_value);
            if !path.is_absolute() || !path.exists() || settings.is_excluded(&path) {
                return None;
            }
            let is_app = matches!(e.origin_kind.as_str(), "app" | "apps")
                || e.action_value.starts_with("/boot/system/apps/")
                || e.action_value.starts_with("/boot/system/preferences/")
                || e.action_value.starts_with("/boot/home/config/apps/");
            if is_app && !settings.enable_applications {
                return None;
            }
            if !is_app && !settings.enable_files {
                return None;
            }
            let badge = if is_app {
                if e.action_value.contains("/preferences") {
                    "Settings"
                } else {
                    "Application"
                }
            } else {
                "Recent"
            };
            let mut badges = vec![badge.to_string()];
            if running_app_paths.contains(&path) {
                badges.push("Running".to_string());
            }
            Some(SearchResult {
                title: e.title.clone(),
                subtitle: e.subtitle.clone(),
                category: ResultCategory::Recent,
                score: 15_000 + e.count.min(1_000),
                path: Some(path.clone()),
                preview_swatch: None,
                detail_heading: e.title.clone(),
                detail_lines: Vec::new(),
                badges,
                action: ResultAction::OpenPath(path),
            })
        }
        "sys_cmd" | "system_command" => {
            if !settings.enable_actions {
                return None;
            }
            let cmd = static_system_command(&e.action_value)?;
            Some(SearchResult {
                title: e.title.clone(),
                subtitle: e.subtitle.clone(),
                category: ResultCategory::Recent,
                score: 14_000 + e.count.min(1_000),
                path: None,
                preview_swatch: None,
                detail_heading: e.title.clone(),
                detail_lines: vec![e.subtitle.clone()],
                badges: vec!["System".to_string()],
                action: ResultAction::SystemCommand(cmd),
            })
        }
        _ => None,
    }
}

fn static_system_command(cmd: &str) -> Option<&'static str> {
    const SAFE_COMMANDS: &[&str] = &[
        "screenshot",
        "screenshot-delay",
        "open-home",
        "open-desktop",
        "open-trash",
        "toggle-theme",
        "copy-ip",
        "pkgman-sync",
        "open-haikudepot",
        "open-activity-monitor",
        "open-terminal",
        "restart-tracker",
        "restart-deskbar",
        "screensaver",
        "spotlight-prefs",
        "open-settings",
        "prefs-network",
        "prefs-screen",
        "prefs-sounds",
        "prefs-bluetooth",
        "prefs-shortcuts",
    ];
    SAFE_COMMANDS.iter().copied().find(|&c| c == cmd)
}

fn escape_field(s: &str) -> String {
    s.replace(['\t', '\n', '\r'], " ")
}

fn unescape_field(s: &str) -> String {
    s.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_app(name: &str, path: &Path) -> SearchResult {
        SearchResult {
            title: name.to_string(),
            subtitle: path.display().to_string(),
            category: ResultCategory::Applications,
            score: 8_000,
            path: Some(path.to_path_buf()),
            preview_swatch: None,
            detail_heading: name.to_string(),
            detail_lines: Vec::new(),
            badges: vec!["Application".to_string()],
            action: ResultAction::OpenPath(path.to_path_buf()),
        }
    }

    #[test]
    fn records_persists_boosts_and_filters_recent_launches() {
        let base = std::env::temp_dir().join("renku_spotlight_frecency_test");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let fake_app = base.join("Terminal");
        std::fs::write(&fake_app, "bin").unwrap();
        let store_path = base.join("frecency.conf");

        let app = sample_app("Terminal", &fake_app);
        let mut store = FrecencyStore::default();
        let now = 1_766_700_000;
        store.record_launch(&app, "ter", now - 60);
        store.record_launch(&app, "term", now);

        // Destructive commands must never be persisted in frecency recents.
        let shutdown = SearchResult {
            title: "Shut Down RenkuOS".into(),
            subtitle: "Power".into(),
            category: ResultCategory::Actions,
            score: 8_000,
            path: None,
            preview_swatch: None,
            detail_heading: "Shut Down".into(),
            detail_lines: Vec::new(),
            badges: vec!["System".into()],
            action: ResultAction::SystemCommand("shutdown"),
        };
        store.record_launch(&shutdown, "shut", now);
        assert_eq!(store.len(), 1);

        let boost_matching = store.boost_for(&app, "te", now);
        let boost_other = store.boost_for(&app, "zz", now);
        assert!(boost_matching > boost_other);
        assert!(boost_other > 0);

        store.save_to(&store_path).expect("save frecency");
        let reloaded = FrecencyStore::load_from(&store_path);
        assert_eq!(reloaded, store);

        let settings = SpotlightSettings::default();
        let recents = reloaded.recent_results(5, now, &settings);
        assert_eq!(recents.len(), 1);
        assert_eq!(recents[0].category, ResultCategory::Recent);
        assert_eq!(recents[0].title, "Terminal");
        assert_eq!(recents[0].badges, vec!["Application".to_string()]);

        // Deleting the file removes it from reconstructed recents cleanly.
        let _ = std::fs::remove_file(&fake_app);
        assert!(reloaded.recent_results(5, now, &settings).is_empty());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn rejects_malformed_eight_column_lines_and_marks_running_recent_apps() {
        let base = std::env::temp_dir().join("renku_spotlight_frecency_strict_test");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let fake_app = base.join("Terminal");
        std::fs::write(&fake_app, "bin").unwrap();
        let store_path = base.join("frecency.conf");

        // Line 1 has only 8 tab-separated columns (missing action_value) -> MUST be rejected.
        // Line 2 has all 9 columns -> MUST be accepted.
        let content = format!(
            "# v1\npath:/bad\tBad\t/bad\tfile\topen_path\t2\t1766700000\tbad\npath:{0}\tTerminal\t{0}\tapp\topen_path\t5\t1766700000\tterm\t{0}\n",
            fake_app.display()
        );
        std::fs::write(&store_path, content).unwrap();

        let loaded = FrecencyStore::load_from(&store_path);
        assert_eq!(loaded.len(), 1, "8-column malformed row must be skipped");

        let mut running = std::collections::HashSet::new();
        running.insert(fake_app.clone());
        let recents = loaded.recent_results_with_running(
            5,
            1_766_700_000,
            &SpotlightSettings::default(),
            &running,
        );
        assert_eq!(recents.len(), 1);
        assert!(recents[0].badges.iter().any(|b| b == "Running"));
        assert!(recents[0].badges.iter().any(|b| b == "Application"));

        let _ = std::fs::remove_dir_all(&base);
    }
}
