// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Pluggable Spotlight SearchProvider trait and built-in providers:
//! ApplicationProvider, BfsQueryProvider, CalculatorProvider, ActionProvider.

use crate::bfs_query;
use crate::calc;
use crate::devtools::DevToolsProvider;
use crate::fuzzy::fuzzy_score;
use crate::plugins::PluginProvider;
use crate::preview::load_file_preview;
use crate::settings::SpotlightSettings;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ResultCategory {
    Calculator,
    Applications,
    Files,
    Plugins,
    Actions,
}

impl ResultCategory {
    pub fn catalog_key(self) -> &'static str {
        match self {
            ResultCategory::Calculator => "CALCULATOR",
            ResultCategory::Applications => "APPLICATIONS",
            ResultCategory::Files => "FILES",
            ResultCategory::Plugins => "PLUGINS",
            ResultCategory::Actions => "ACTIONS",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResultAction {
    OpenPath(PathBuf),
    CopyValue(String),
    SystemCommand(&'static str),
    PluginExecute { plugin: PathBuf, action_id: String },
    ShellCommand(String),
    OpenUrl(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchResult {
    pub title: String,
    pub subtitle: String,
    pub category: ResultCategory,
    pub score: u32,
    pub path: Option<PathBuf>,
    pub preview_swatch: Option<u32>,
    pub detail_heading: String,
    pub detail_lines: Vec<String>,
    pub badges: Vec<String>,
    pub action: ResultAction,
}

pub trait SearchProvider: Send + Sync {
    fn search(&self, query: &str, max_results: usize) -> Vec<SearchResult>;

    fn search_with_settings(
        &self,
        query: &str,
        max_results: usize,
        _settings: &SpotlightSettings,
    ) -> Vec<SearchResult> {
        self.search(query, max_results)
    }
}

pub struct ApplicationProvider {
    entries: Vec<(String, PathBuf)>,
}

impl ApplicationProvider {
    #[cfg(test)]
    pub fn from_entries(entries: Vec<(String, PathBuf)>) -> Self {
        Self { entries }
    }

    pub fn scan_system_dirs() -> Self {
        let dirs = [
            "/boot/system/apps",
            "/boot/system/preferences",
            "/boot/home/config/apps",
            "/boot/home/config/non-packaged/apps",
        ];
        let mut entries = Vec::new();
        for dir in &dirs {
            if let Ok(rd) = std::fs::read_dir(dir) {
                for entry in rd.flatten() {
                    let path = entry.path();
                    if let Some(name) = path.file_name().and_then(|n| n.to_str())
                        && !name.starts_with('.')
                    {
                        entries.push((name.to_string(), path));
                    }
                }
            }
        }
        entries.sort_by_key(|a| a.0.to_lowercase());
        entries.dedup_by(|a, b| a.0 == b.0);
        Self { entries }
    }
}

impl SearchProvider for ApplicationProvider {
    fn search(&self, query: &str, max_results: usize) -> Vec<SearchResult> {
        let mut scored: Vec<(u32, &(String, PathBuf))> = self
            .entries
            .iter()
            .filter_map(|e| fuzzy_score(query, &e.0).map(|s| (s, e)))
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1 .0.cmp(&b.1 .0)));

        scored
            .into_iter()
            .take(max_results)
            .map(|(score, (name, path))| {
                let path_str = path.display().to_string();
                let kind = if path_str.contains("/preferences") {
                    "Settings"
                } else {
                    "Application"
                };
                SearchResult {
                    title: name.clone(),
                    subtitle: path_str.clone(),
                    category: ResultCategory::Applications,
                    score,
                    path: Some(path.clone()),
                    preview_swatch: None,
                    detail_heading: name.clone(),
                    detail_lines: Vec::new(),
                    badges: vec![kind.to_string()],
                    action: ResultAction::OpenPath(path.clone()),
                }
            })
            .collect()
    }
}

pub struct CalculatorProvider;

impl SearchProvider for CalculatorProvider {
    fn search(&self, query: &str, max_results: usize) -> Vec<SearchResult> {
        if max_results == 0 {
            return Vec::new();
        }
        match calc::evaluate(query) {
            Some(res) => vec![SearchResult {
                title: res.formatted.clone(),
                subtitle: res.expression.clone(),
                category: ResultCategory::Calculator,
                score: 20_000,
                path: None,
                preview_swatch: None,
                detail_heading: res.formatted.clone(),
                detail_lines: vec![format!("= {}", res.expression)],
                badges: vec!["Calculator".to_string()],
                action: ResultAction::CopyValue(res.formatted),
            }],
            None => Vec::new(),
        }
    }
}

struct BuiltinAction {
    title: &'static str,
    subtitle: &'static str,
    keywords: &'static str,
    command: &'static str,
}

const BUILTIN_ACTIONS: &[BuiltinAction] = &[
    // Everyday Desktop & Capture
    BuiltinAction {
        title: "Take Screenshot",
        subtitle: "Capture · Open Screenshot utility",
        keywords: "screenshot capture snap screen image",
        command: "screenshot",
    },
    BuiltinAction {
        title: "Screenshot in 3s",
        subtitle: "Capture · Silent delayed screenshot (3 seconds)",
        keywords: "screenshot delay timer 3s capture",
        command: "screenshot-delay",
    },
    BuiltinAction {
        title: "Open Home Folder",
        subtitle: "Folder · Open /boot/home in Tracker",
        keywords: "home folder directory tracker files",
        command: "open-home",
    },
    BuiltinAction {
        title: "Open Desktop",
        subtitle: "Folder · Open /boot/home/Desktop in Tracker",
        keywords: "desktop folder directory tracker",
        command: "open-desktop",
    },
    BuiltinAction {
        title: "Open Trash",
        subtitle: "Folder · Open /boot/home/Desktop/Trash in Tracker",
        keywords: "trash bin folder deleted tracker",
        command: "open-trash",
    },
    BuiltinAction {
        title: "Empty Trash",
        subtitle: "Files · Permanently delete items in Trash",
        keywords: "empty trash delete clean bin",
        command: "empty-trash",
    },
    // System, Connectivity & Maintenance
    BuiltinAction {
        title: "Toggle Light / Dark Mode",
        subtitle: "Appearance · Switch semantic theme",
        keywords: "dark light theme appearance color",
        command: "toggle-theme",
    },
    BuiltinAction {
        title: "Copy Local IP Address",
        subtitle: "Network · Copy active IPv4 address to clipboard",
        keywords: "ip address ipv4 network wifi ethernet ifconfig copy",
        command: "copy-ip",
    },
    BuiltinAction {
        title: "Check System Updates",
        subtitle: "Packages · Run pkgman full-sync in Terminal",
        keywords: "update upgrade pkgman sync packages system",
        command: "pkgman-sync",
    },
    BuiltinAction {
        title: "Open HaikuDepot",
        subtitle: "Packages · Browse and install RenkuOS software",
        keywords: "haikudepot packages software store install",
        command: "open-haikudepot",
    },
    BuiltinAction {
        title: "Open Activity Monitor",
        subtitle: "System · Inspect CPU, memory, and disk usage",
        keywords: "activity monitor cpu memory ram performance stats",
        command: "open-activity-monitor",
    },
    BuiltinAction {
        title: "Open Terminal",
        subtitle: "System · Launch a new Terminal window",
        keywords: "terminal shell console bash cli",
        command: "open-terminal",
    },
    BuiltinAction {
        title: "Restart Tracker",
        subtitle: "Desktop · Quit and relaunch Tracker cleanly",
        keywords: "restart tracker desktop reload files",
        command: "restart-tracker",
    },
    BuiltinAction {
        title: "Restart Deskbar",
        subtitle: "Desktop · Quit and relaunch Deskbar cleanly",
        keywords: "restart deskbar taskbar panel reload",
        command: "restart-deskbar",
    },
    BuiltinAction {
        title: "Start Screen Saver",
        subtitle: "Session · Activate screen blanker / lock",
        keywords: "screensaver screen saver blanker lock",
        command: "screensaver",
    },
    // Direct Settings Shortcuts
    BuiltinAction {
        title: "Spotlight Preferences",
        subtitle: "Preferences · Excluded directories, plugins, shortcut",
        keywords: "spotlight preferences excluded plugins shortcut settings",
        command: "spotlight-prefs",
    },
    BuiltinAction {
        title: "Open System Settings",
        subtitle: "Preferences · Appearance, Colors, Fonts, Compositor",
        keywords: "settings preferences config system appearance",
        command: "open-settings",
    },
    BuiltinAction {
        title: "Network / Wi-Fi Settings",
        subtitle: "Preferences · Configure Wi-Fi, Ethernet, and DNS",
        keywords: "network wifi wireless ethernet dns settings preferences",
        command: "prefs-network",
    },
    BuiltinAction {
        title: "Display & Resolution Settings",
        subtitle: "Preferences · Monitor resolution and refresh rate",
        keywords: "display screen monitor resolution hidpi settings preferences",
        command: "prefs-screen",
    },
    BuiltinAction {
        title: "Sound Settings",
        subtitle: "Preferences · Audio output volume and alerts",
        keywords: "sound audio volume speaker mute settings preferences",
        command: "prefs-sounds",
    },
    BuiltinAction {
        title: "Bluetooth Settings",
        subtitle: "Preferences · Pair and manage Bluetooth devices",
        keywords: "bluetooth wireless audio devices settings preferences",
        command: "prefs-bluetooth",
    },
    BuiltinAction {
        title: "Keyboard Shortcuts",
        subtitle: "Preferences · Manage global hotkeys and bindings",
        keywords: "shortcuts keyboard hotkeys keybindings settings preferences",
        command: "prefs-shortcuts",
    },
    // Power
    BuiltinAction {
        title: "Restart RenkuOS",
        subtitle: "Power · Reboot system cleanly",
        keywords: "restart reboot power",
        command: "reboot",
    },
    BuiltinAction {
        title: "Shut Down RenkuOS",
        subtitle: "Power · Power off system cleanly",
        keywords: "shutdown shut down power off halt",
        command: "shutdown",
    },
];

/// Parses the first non-loopback IPv4 address from Haiku/RenkuOS `ifconfig` output.
pub fn parse_local_ipv4(ifconfig_output: &str) -> Option<String> {
    for line in ifconfig_output.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed
            .strip_prefix("inet addr:")
            .or_else(|| trimmed.strip_prefix("inet "))
        else {
            continue;
        };
        let Some(candidate) = rest
            .trim()
            .split(|c: char| c == ',' || c.is_whitespace() || c == '/')
            .next()
            .map(str::trim)
        else {
            continue;
        };
        if candidate.is_empty() || candidate.starts_with("127.") {
            continue;
        }
        let octets: Vec<&str> = candidate.split('.').collect();
        if octets.len() == 4 && octets.iter().all(|o| o.parse::<u8>().is_ok()) {
            return Some(candidate.to_string());
        }
    }
    None
}

/// Queries the active non-loopback IPv4 address via `/boot/system/bin/ifconfig`.
pub fn query_local_ipv4() -> Option<String> {
    let output = Command::new("/boot/system/bin/ifconfig").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_local_ipv4(&stdout)
}

/// Safely removes all direct entries inside `trash_dir` without following
/// symlinks outside Trash. Returns the count of removed top-level entries.
pub fn empty_trash_dir(trash_dir: &Path) -> Result<usize, String> {
    if !trash_dir.exists() {
        return Ok(0);
    }
    let rd = std::fs::read_dir(trash_dir)
        .map_err(|e| format!("failed to read Trash directory: {e}"))?;
    let mut removed = 0usize;
    for entry in rd {
        let entry = entry.map_err(|e| format!("failed to inspect Trash entry: {e}"))?;
        let path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|e| format!("failed to stat Trash entry: {e}"))?;
        if file_type.is_symlink() || !file_type.is_dir() {
            std::fs::remove_file(&path)
                .map_err(|e| format!("failed to remove {}: {e}", path.display()))?;
        } else {
            std::fs::remove_dir_all(&path)
                .map_err(|e| format!("failed to remove {}: {e}", path.display()))?;
        }
        removed += 1;
    }
    Ok(removed)
}

pub struct ActionProvider;

impl SearchProvider for ActionProvider {
    fn search(&self, query: &str, max_results: usize) -> Vec<SearchResult> {
        let mut scored: Vec<(u32, &BuiltinAction)> = BUILTIN_ACTIONS
            .iter()
            .filter_map(|a| {
                let s1 = fuzzy_score(query, a.title);
                let s2 = fuzzy_score(query, a.keywords).map(|s| s / 2);
                s1.max(s2).map(|score| (score, a))
            })
            .collect();
        scored.sort_by_key(|a| std::cmp::Reverse(a.0));

        scored
            .into_iter()
            .take(max_results)
            .map(|(score, a)| SearchResult {
                title: a.title.to_string(),
                subtitle: a.subtitle.to_string(),
                category: ResultCategory::Actions,
                score,
                path: None,
                preview_swatch: None,
                detail_heading: a.title.to_string(),
                detail_lines: vec![a.subtitle.to_string()],
                badges: vec!["System".to_string()],
                action: ResultAction::SystemCommand(a.command),
            })
            .collect()
    }
}

type BfsQueryBackend = dyn Fn(&str, usize, &AtomicBool) -> Vec<PathBuf> + Send + Sync;

pub struct BfsQueryProvider {
    pub max_query_hits: usize,
    backend: Box<BfsQueryBackend>,
}

impl BfsQueryProvider {
    pub fn new(max_query_hits: usize) -> Self {
        Self::with_backend(max_query_hits, bfs_query::query_bfs_paths)
    }

    pub fn with_backend<F>(max_query_hits: usize, backend: F) -> Self
    where
        F: Fn(&str, usize, &AtomicBool) -> Vec<PathBuf> + Send + Sync + 'static,
    {
        Self {
            max_query_hits,
            backend: Box::new(backend),
        }
    }

    pub fn search_cancellable(
        &self,
        query: &str,
        max_results: usize,
        settings: &SpotlightSettings,
        cancel: &AtomicBool,
    ) -> Vec<SearchResult> {
        if cancel.load(Ordering::Relaxed) || max_results == 0 || self.max_query_hits == 0 {
            return Vec::new();
        }
        let Some(predicate) = bfs_query::build_bfs_name_predicate(query) else {
            return Vec::new();
        };
        let limit = max_results.min(self.max_query_hits);
        // Oversample raw BFS hits (bounded) so excluded system paths do not starve user hits.
        let raw_cap = limit.saturating_mul(8).min(256);
        let paths = (self.backend)(&predicate, raw_cap, cancel);
        let mut results = Vec::with_capacity(limit);

        for path in paths {
            if cancel.load(Ordering::Relaxed) {
                return Vec::new();
            }
            if settings.is_excluded(&path) {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let score = fuzzy_score(query, name).unwrap_or(500);
            let (badges, detail_lines) = match load_file_preview(&path) {
                Some(prev) => (vec![prev.kind_label, prev.size_label], prev.lines),
                None => (vec!["File".to_string()], Vec::new()),
            };
            results.push(SearchResult {
                title: name.to_string(),
                subtitle: path.display().to_string(),
                category: ResultCategory::Files,
                score,
                path: Some(path.clone()),
                preview_swatch: None,
                detail_heading: name.to_string(),
                detail_lines,
                badges,
                action: ResultAction::OpenPath(path),
            });
            if results.len() >= limit {
                break;
            }
        }
        results.sort_by_key(|a| std::cmp::Reverse(a.score));
        results
    }
}

impl SearchProvider for BfsQueryProvider {
    fn search(&self, query: &str, max_results: usize) -> Vec<SearchResult> {
        let cancel = AtomicBool::new(false);
        let empty_settings = SpotlightSettings {
            excluded_dirs: Vec::new(),
        };
        self.search_cancellable(query, max_results, &empty_settings, &cancel)
    }

    fn search_with_settings(
        &self,
        query: &str,
        max_results: usize,
        settings: &SpotlightSettings,
    ) -> Vec<SearchResult> {
        let cancel = AtomicBool::new(false);
        self.search_cancellable(query, max_results, settings, &cancel)
    }
}

pub struct SearchEngine {
    providers: Vec<Box<dyn SearchProvider>>,
}

impl SearchEngine {
    pub fn new(providers: Vec<Box<dyn SearchProvider>>) -> Self {
        Self { providers }
    }

    pub fn default_renku() -> Self {
        Self::new(vec![
            Box::new(DevToolsProvider),
            Box::new(CalculatorProvider),
            Box::new(ApplicationProvider::scan_system_dirs()),
            Box::new(BfsQueryProvider::new(20)),
            Box::new(PluginProvider::default_renku()),
            Box::new(ActionProvider),
        ])
    }

    pub fn search_filtered(
        &self,
        query: &str,
        limit_per_provider: usize,
        settings: &SpotlightSettings,
    ) -> Vec<SearchResult> {
        let mut all = Vec::new();
        for p in &self.providers {
            for item in p.search_with_settings(query, limit_per_provider, settings) {
                if let Some(ref path) = item.path
                    && settings.is_excluded(path)
                {
                    continue;
                }
                all.push(item);
            }
        }
        all.sort_by(|a, b| {
            a.category
                .cmp(&b.category)
                .then_with(|| b.score.cmp(&a.score))
                .then_with(|| a.title.cmp(&b.title))
        });
        all
    }

    #[cfg(test)]
    pub fn search(&self, query: &str, limit_per_provider: usize) -> Vec<SearchResult> {
        self.search_filtered(query, limit_per_provider, &SpotlightSettings { excluded_dirs: Vec::new() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_aggregates_calculator_apps_and_actions_in_category_order() {
        let apps = ApplicationProvider::from_entries(vec![
            ("MediaPlayer".into(), PathBuf::from("/boot/system/apps/MediaPlayer")),
            ("Terminal".into(), PathBuf::from("/boot/system/apps/Terminal")),
            ("VenusVkBench".into(), PathBuf::from("/boot/home/bin/venus_vkbench")),
        ]);
        let engine = SearchEngine::new(vec![
            Box::new(CalculatorProvider),
            Box::new(apps),
            Box::new(ActionProvider),
        ]);

        let hits = engine.search("venus", 6);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "VenusVkBench");
        assert_eq!(hits[0].category, ResultCategory::Applications);

        let calc_hits = engine.search("128 MiB", 6);
        assert_eq!(calc_hits[0].category, ResultCategory::Calculator);
        assert!(calc_hits[0].title.contains("134,217,728"));

        let action_hits = engine.search("dark", 6);
        assert!(action_hits
            .iter()
            .any(|r| r.category == ResultCategory::Actions && r.title.contains("Dark Mode")));
    }

    #[test]
    fn empty_query_returns_default_quick_suggestions() {
        let apps = ApplicationProvider::from_entries(vec![
            ("Terminal".into(), PathBuf::from("/boot/system/apps/Terminal")),
            ("Tracker".into(), PathBuf::from("/boot/system/Tracker")),
        ]);
        let engine = SearchEngine::new(vec![Box::new(apps), Box::new(ActionProvider)]);
        let hits = engine.search("", 4);
        assert!(!hits.is_empty());
    }

    #[test]
    fn bfs_query_predicate_bounds_and_cancellation_work() {
        use std::sync::atomic::AtomicBool;
        assert_eq!(crate::bfs_query::build_bfs_name_predicate("a"), None);
        assert_eq!(
            crate::bfs_query::build_bfs_name_predicate("venus_test\"*"),
            Some("name == \"*venus_test*\"".to_string())
        );

        let fake_hits = [
            PathBuf::from("/boot/system/packages/administrative/venus_state"),
            PathBuf::from("/boot/system/lib/perl5/venus_internal.pm"),
            PathBuf::from("/boot/home/docs/venus_spec.md"),
            PathBuf::from("/boot/home/docs/venus_notes.txt"),
            PathBuf::from("/boot/home/docs/venus_extra.rs"),
        ];
        let cancel = AtomicBool::new(false);
        let settings = SpotlightSettings::default();
        let provider = BfsQueryProvider::with_backend(2, move |_pred, limit, _c| {
            fake_hits.iter().take(limit).cloned().collect()
        });
        let results = provider.search_cancellable("venus", 5, &settings, &cancel);
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].category, ResultCategory::Files);
        assert!(results.iter().all(|r| !r.subtitle.starts_with("/boot/system/lib")));
        assert!(
            results
                .iter()
                .all(|r| !r.subtitle.starts_with("/boot/system/packages/administrative"))
        );

        cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        let cancelled = provider.search_cancellable("venus", 5, &settings, &cancel);
        assert!(cancelled.is_empty());
    }

    #[test]
    fn actions_exclude_lock_and_sleep_and_include_working_system_actions() {
        let actions = ActionProvider;
        let all = actions.search("", 50);
        assert!(!all.iter().any(|r| matches!(r.action, ResultAction::SystemCommand("lock-screen" | "sleep"))));
        for cmd in [
            "screenshot",
            "screenshot-delay",
            "open-home",
            "open-desktop",
            "open-trash",
            "empty-trash",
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
            "reboot",
            "shutdown",
        ] {
            assert!(
                all.iter().any(|r| r.action == ResultAction::SystemCommand(cmd)),
                "missing expected system action `{cmd}`"
            );
        }

        let sample_ifconfig = "\
loop\tHardware type: Local Loopback
\tinet addr: 127.0.0.1, Mask: 255.0.0.0
/dev/net/b43ac/0
\tinet addr: 192.168.86.33, Bcast: 192.168.86.255, Mask: 255.255.255.0
";
        assert_eq!(parse_local_ipv4(sample_ifconfig).as_deref(), Some("192.168.86.33"));
        assert_eq!(parse_local_ipv4("inet addr: 127.0.0.1, Mask: 255.0.0.0\n"), None);
    }

    #[test]
    fn empty_trash_dir_removes_files_dirs_and_symlinks_without_following_targets() {
        let base = std::env::temp_dir().join("renku_spotlight_trash_test");
        let _ = std::fs::remove_dir_all(&base);
        let trash = base.join("Trash");
        let outside = base.join("keep_me.txt");
        std::fs::create_dir_all(trash.join("nested")).unwrap();
        std::fs::write(trash.join("a.txt"), "x").unwrap();
        std::fs::write(trash.join("nested/b.txt"), "y").unwrap();
        std::fs::write(&outside, "important").unwrap();
        std::os::unix::fs::symlink(&outside, trash.join("link_to_outside")).unwrap();

        let removed = empty_trash_dir(&trash).expect("empty trash");
        assert_eq!(removed, 3);
        assert!(trash.exists());
        assert_eq!(std::fs::read_dir(&trash).unwrap().count(), 0);
        // Symlink target outside Trash must remain intact!
        assert!(outside.exists());

        let removed_again = empty_trash_dir(&trash).expect("empty already-empty trash");
        assert_eq!(removed_again, 0);

        let _ = std::fs::remove_dir_all(&base);
    }
}
