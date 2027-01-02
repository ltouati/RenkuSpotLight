// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Pluggable Spotlight SearchProvider trait, two-phase instant + async search
//! engine, and built-in providers: ApplicationProvider, BfsQueryProvider,
//! BfsMetadataProvider, CalculatorProvider, DevToolsProvider, PluginProvider,
//! and ActionProvider.

use crate::bfs_query;
use crate::calc;
use crate::devtools::DevToolsProvider;
use crate::frecency::{FrecencyStore, now_unix_secs};
use crate::fuzzy::fuzzy_score;
use crate::plugins::PluginProvider;
use crate::query_filter::{FileKindFilter, MetadataKind, ParsedQuery};
use crate::settings::SpotlightSettings;
use std::collections::HashSet;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ResultCategory {
    Recent,
    Calculator,
    Applications,
    Files,
    Metadata,
    Plugins,
    Actions,
}

impl ResultCategory {
    pub fn catalog_key(self) -> &'static str {
        match self {
            ResultCategory::Recent => "RECENT",
            ResultCategory::Calculator => "CALCULATOR",
            ResultCategory::Applications => "APPLICATIONS",
            ResultCategory::Files => "FILES",
            ResultCategory::Metadata => "METADATA",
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

/// Returns `true` for destructive actions that must require inline two-step
/// confirmation before executing.
pub fn requires_confirmation(item: &SearchResult) -> bool {
    match &item.action {
        ResultAction::SystemCommand(cmd) => {
            matches!(*cmd, "empty-trash" | "reboot" | "shutdown")
        }
        ResultAction::PluginExecute { plugin, action_id } => {
            action_id.starts_with("kill:")
                || plugin
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.contains("kill_process"))
        }
        _ => false,
    }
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

/// Resolves an entry inside `/boot/system/apps` (or preferences dirs) to a
/// launchable executable binary. Handles folder-packaged Haiku apps such as
/// `/boot/system/apps/Pe/Pe`, `/boot/system/apps/Vision/Vision`, and
/// `/boot/system/apps/HaikuRemoteDesktop/HaikuRemoteDesktop`.
pub fn resolve_app_entry_path(entry_path: &Path) -> Option<PathBuf> {
    let meta = std::fs::metadata(entry_path).ok()?;
    if meta.is_file() {
        return ((meta.permissions().mode() & 0o111) != 0).then(|| entry_path.to_path_buf());
    }
    if !meta.is_dir() {
        return None;
    }

    let dir_name = entry_path.file_name()?.to_str()?;
    let same_name = entry_path.join(dir_name);
    if is_executable_file(&same_name) {
        return Some(same_name);
    }

    // Fallback: pick a direct executable child (preferring case-insensitive match
    // against directory name, skipping shell scripts when a binary exists).
    let mut fallback_exec: Option<PathBuf> = None;
    let rd = std::fs::read_dir(entry_path).ok()?;
    for child in rd.flatten() {
        let p = child.path();
        if !is_executable_file(&p) {
            continue;
        }
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        if name.eq_ignore_ascii_case(dir_name) {
            return Some(p);
        }
        let is_script = name.ends_with(".sh");
        if fallback_exec.is_none() && !is_script {
            fallback_exec = Some(p);
        }
    }
    fallback_exec
}

fn is_executable_file(path: &Path) -> bool {
    std::fs::metadata(path)
        .ok()
        .is_some_and(|m| m.is_file() && (m.permissions().mode() & 0o111) != 0)
}

pub struct ApplicationProvider {
    entries: Vec<(String, PathBuf)>,
}

impl ApplicationProvider {
    pub fn from_entries(entries: Vec<(String, PathBuf)>) -> Self {
        Self { entries }
    }

    pub fn scan_system_dirs() -> Self {
        let dirs = [
            "/boot/system/apps",
            "/boot/system/preferences",
            "/boot/home/config/apps",
            "/boot/home/config/preferences",
            "/boot/home/config/non-packaged/apps",
            "/boot/home/config/non-packaged/preferences",
        ];
        Self::scan_dirs(&dirs)
    }

    pub fn scan_dirs(dirs: &[&str]) -> Self {
        let mut entries = Vec::new();
        for dir in dirs {
            if let Ok(rd) = std::fs::read_dir(dir) {
                for entry in rd.flatten() {
                    let raw_path = entry.path();
                    let Some(name) = raw_path.file_name().and_then(|n| n.to_str()) else {
                        continue;
                    };
                    if name.starts_with('.') {
                        continue;
                    }
                    let Some(launch_path) = resolve_app_entry_path(&raw_path) else {
                        continue;
                    };
                    entries.push((name.to_string(), launch_path));
                }
            }
        }
        entries.sort_by_key(|a| a.0.to_lowercase());
        entries.dedup_by(|a, b| a.0.eq_ignore_ascii_case(&b.0));
        Self { entries }
    }

    pub fn search_with_running(
        &self,
        query: &str,
        max_results: usize,
        running_app_paths: &HashSet<PathBuf>,
    ) -> Vec<SearchResult> {
        let mut scored: Vec<(u32, bool, &(String, PathBuf))> = self
            .entries
            .iter()
            .filter_map(|e| {
                let base = fuzzy_score(query, &e.0)?;
                let is_running = running_app_paths.contains(&e.1);
                let boosted = if is_running {
                    base.saturating_add(350)
                } else {
                    base
                };
                Some((boosted, is_running, e))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.2.0.cmp(&b.2.0)));

        scored
            .into_iter()
            .take(max_results)
            .map(|(score, is_running, (name, path))| {
                let path_str = path.display().to_string();
                let kind = if path_str.contains("/preferences") {
                    "Settings"
                } else {
                    "Application"
                };
                let mut badges = vec![kind.to_string()];
                if is_running {
                    badges.push("Running".to_string());
                }
                SearchResult {
                    title: name.clone(),
                    subtitle: path_str,
                    category: ResultCategory::Applications,
                    score,
                    path: Some(path.clone()),
                    preview_swatch: None,
                    detail_heading: name.clone(),
                    detail_lines: Vec::new(),
                    badges,
                    action: ResultAction::OpenPath(path.clone()),
                }
            })
            .collect()
    }
}

impl SearchProvider for ApplicationProvider {
    fn search(&self, query: &str, max_results: usize) -> Vec<SearchResult> {
        self.search_with_running(query, max_results, &HashSet::new())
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
        subtitle: "Appearance · Switch between Light and Dark Mode",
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
        subtitle: "Packages · Check for and install system updates",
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
/// symlinks at `trash_dir` itself or inside Trash. Returns the count of removed
/// top-level entries.
pub fn empty_trash_dir(trash_dir: &Path) -> Result<usize, String> {
    let meta = match std::fs::symlink_metadata(trash_dir) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(format!("failed to inspect Trash directory: {e}")),
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err("refusing to empty Trash: path is not a regular directory".to_string());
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
type BfsAttrBackend = dyn Fn(&Path, &str) -> Option<String> + Send + Sync;

fn lightweight_file_badge(path: &Path, is_dir: bool) -> String {
    if is_dir {
        return "Folder".to_string();
    }
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_uppercase())
    {
        Some(ext) if !ext.is_empty() && ext.len() <= 6 => ext,
        _ => "File".to_string(),
    }
}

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

    pub fn search_parsed(
        &self,
        parsed: &ParsedQuery,
        max_results: usize,
        settings: &SpotlightSettings,
        cancel: &AtomicBool,
    ) -> Vec<SearchResult> {
        if cancel.load(Ordering::Acquire) || max_results == 0 || self.max_query_hits == 0 {
            return Vec::new();
        }
        if matches!(
            parsed.kind,
            Some(FileKindFilter::Contact | FileKindFilter::Mail)
        ) {
            return Vec::new();
        }

        let limit = max_results.min(self.max_query_hits);
        let raw_cap = limit.saturating_mul(8).min(256);

        let predicates: Vec<String> = if let Some(pred) = bfs_query::build_bfs_name_predicate(&parsed.text)
        {
            vec![pred]
        } else if parsed.has_filters() {
            let exts = parsed.seed_extensions();
            if !exts.is_empty() {
                exts.into_iter()
                    .filter_map(bfs_query::build_bfs_ext_predicate)
                    .collect()
            } else if parsed.kind == Some(FileKindFilter::Folder)
                && let Some(ref in_frag) = parsed.in_path
                && let Some(pred) = bfs_query::build_bfs_name_predicate(in_frag)
            {
                vec![pred]
            } else {
                return Vec::new();
            }
        } else {
            return Vec::new();
        };

        let mut seen = HashSet::new();
        let mut results = Vec::with_capacity(limit);
        let per_pred_cap = (raw_cap / predicates.len().max(1)).max(16);

        for predicate in predicates {
            if cancel.load(Ordering::Acquire) || results.len() >= limit {
                break;
            }
            let paths = (self.backend)(&predicate, per_pred_cap, cancel);
            for path in paths {
                if cancel.load(Ordering::Acquire) {
                    return Vec::new();
                }
                if settings.is_excluded(&path) || !seen.insert(path.clone()) {
                    continue;
                }
                let is_dir = path.is_dir();
                if parsed.has_filters() && !parsed.matches_path(&path, is_dir) {
                    continue;
                }
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                let score = if parsed.text.is_empty() {
                    6_000
                } else {
                    fuzzy_score(&parsed.text, name).unwrap_or(500)
                };
                let badge = lightweight_file_badge(&path, is_dir);
                results.push(SearchResult {
                    title: name.to_string(),
                    subtitle: path.display().to_string(),
                    category: ResultCategory::Files,
                    score,
                    path: Some(path.clone()),
                    preview_swatch: None,
                    detail_heading: name.to_string(),
                    detail_lines: Vec::new(),
                    badges: vec![badge],
                    action: ResultAction::OpenPath(path),
                });
                if results.len() >= limit {
                    break;
                }
            }
        }
        results.sort_by_key(|a| std::cmp::Reverse(a.score));
        results
    }

    pub fn search_cancellable(
        &self,
        query: &str,
        max_results: usize,
        settings: &SpotlightSettings,
        cancel: &AtomicBool,
    ) -> Vec<SearchResult> {
        let parsed = ParsedQuery::parse(query);
        self.search_parsed(&parsed, max_results, settings, cancel)
    }
}

impl SearchProvider for BfsQueryProvider {
    fn search(&self, query: &str, max_results: usize) -> Vec<SearchResult> {
        let cancel = AtomicBool::new(false);
        let empty_settings = SpotlightSettings {
            excluded_dirs: Vec::new(),
            ..SpotlightSettings::default()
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

/// Queries native Haiku indexed BFS metadata attributes for People contacts
/// (`META:*`), Mail (`MAIL:*`), and Media (`Audio:*`, `Media:*`).
pub struct BfsMetadataProvider {
    pub max_hits: usize,
    query_backend: Box<BfsQueryBackend>,
    attr_backend: Box<BfsAttrBackend>,
}

impl BfsMetadataProvider {
    pub fn new(max_hits: usize) -> Self {
        Self::with_backends(
            max_hits,
            bfs_query::query_bfs_paths,
            bfs_query::read_bfs_attr_string,
        )
    }

    pub fn with_backends<Q, A>(max_hits: usize, query_backend: Q, attr_backend: A) -> Self
    where
        Q: Fn(&str, usize, &AtomicBool) -> Vec<PathBuf> + Send + Sync + 'static,
        A: Fn(&Path, &str) -> Option<String> + Send + Sync + 'static,
    {
        Self {
            max_hits,
            query_backend: Box::new(query_backend),
            attr_backend: Box::new(attr_backend),
        }
    }

    pub fn search_parsed(
        &self,
        parsed: &ParsedQuery,
        max_results: usize,
        settings: &SpotlightSettings,
        cancel: &AtomicBool,
    ) -> Vec<SearchResult> {
        if cancel.load(Ordering::Acquire) || max_results == 0 || self.max_hits == 0 {
            return Vec::new();
        }
        let predicates = bfs_query::build_bfs_metadata_predicates(&parsed.text, parsed.kind);
        if predicates.is_empty() {
            return Vec::new();
        }
        let limit = max_results.min(self.max_hits);
        let mut seen = HashSet::new();
        let mut results = Vec::new();

        for (meta_kind, predicate) in predicates {
            if cancel.load(Ordering::Acquire) || results.len() >= limit {
                break;
            }
            let raw_hits = (self.query_backend)(&predicate, limit.saturating_mul(4).min(64), cancel);
            for path in raw_hits {
                if cancel.load(Ordering::Acquire) {
                    return Vec::new();
                }
                if settings.is_excluded(&path) || !seen.insert(path.clone()) {
                    continue;
                }
                if parsed.has_filters() && !parsed.matches_metadata(meta_kind, &path) {
                    continue;
                }
                let (title, subtitle, badge) = self.format_metadata_item(meta_kind, &path);
                let score = if parsed.text.is_empty() {
                    6_500
                } else {
                    let s1 = fuzzy_score(&parsed.text, &title).unwrap_or(0);
                    let s2 = fuzzy_score(&parsed.text, &subtitle).unwrap_or(0);
                    s1.max(s2).max(4_500)
                };
                results.push(SearchResult {
                    title: title.clone(),
                    subtitle,
                    category: ResultCategory::Metadata,
                    score,
                    path: Some(path.clone()),
                    preview_swatch: None,
                    detail_heading: title,
                    detail_lines: Vec::new(),
                    badges: vec![badge.to_string()],
                    action: ResultAction::OpenPath(path),
                });
                if results.len() >= limit {
                    break;
                }
            }
        }
        results.sort_by_key(|a| std::cmp::Reverse(a.score));
        results
    }

    fn format_metadata_item(
        &self,
        kind: MetadataKind,
        path: &Path,
    ) -> (String, String, &'static str) {
        let leaf = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Unknown")
            .to_string();
        match kind {
            MetadataKind::Contact => {
                let name = (self.attr_backend)(path, "META:name").unwrap_or(leaf);
                let email = (self.attr_backend)(path, "META:email");
                let company = (self.attr_backend)(path, "META:company");
                let subtitle = match (email, company) {
                    (Some(e), Some(c)) => format!("{e} · {c}"),
                    (Some(e), None) => e,
                    (None, Some(c)) => c,
                    (None, None) => path.display().to_string(),
                };
                (name, subtitle, "Contact")
            }
            MetadataKind::Mail => {
                let subject = (self.attr_backend)(path, "MAIL:subject").unwrap_or(leaf);
                let from = (self.attr_backend)(path, "MAIL:from");
                let subtitle = match from {
                    Some(f) => format!("{f} · {}", path.display()),
                    None => path.display().to_string(),
                };
                (subject, subtitle, "Mail")
            }
            MetadataKind::Media => {
                let title = (self.attr_backend)(path, "Media:Title").unwrap_or(leaf);
                let artist = (self.attr_backend)(path, "Audio:Artist");
                let album = (self.attr_backend)(path, "Audio:Album");
                let subtitle = match (artist, album) {
                    (Some(ar), Some(al)) => format!("{ar} · {al}"),
                    (Some(ar), None) => ar,
                    (None, Some(al)) => al,
                    (None, None) => path.display().to_string(),
                };
                (title, subtitle, "Media")
            }
        }
    }
}

pub struct SearchEngine {
    devtools: DevToolsProvider,
    calc: CalculatorProvider,
    apps: ApplicationProvider,
    actions: ActionProvider,
    bfs_files: BfsQueryProvider,
    bfs_meta: BfsMetadataProvider,
    plugins: PluginProvider,
}

impl SearchEngine {
    pub fn default_renku() -> Self {
        Self {
            devtools: DevToolsProvider,
            calc: CalculatorProvider,
            apps: ApplicationProvider::scan_system_dirs(),
            actions: ActionProvider,
            bfs_files: BfsQueryProvider::new(20),
            bfs_meta: BfsMetadataProvider::new(10),
            plugins: PluginProvider::default_renku(),
        }
    }

    pub fn with_providers(
        apps: ApplicationProvider,
        bfs_files: BfsQueryProvider,
        bfs_meta: BfsMetadataProvider,
        plugins: PluginProvider,
    ) -> Self {
        Self {
            devtools: DevToolsProvider,
            calc: CalculatorProvider,
            apps,
            actions: ActionProvider,
            bfs_files,
            bfs_meta,
            plugins,
        }
    }

    #[cfg(test)]
    pub fn for_test(
        apps: ApplicationProvider,
        bfs_files: BfsQueryProvider,
        bfs_meta: BfsMetadataProvider,
        plugins: PluginProvider,
    ) -> Self {
        Self::with_providers(apps, bfs_files, bfs_meta, plugins)
    }

    /// Runs fast in-memory providers synchronously (< 0.5 ms) so typing never blocks.
    pub fn search_instant(
        &self,
        raw_query: &str,
        limit_per_provider: usize,
        settings: &SpotlightSettings,
        frecency: &FrecencyStore,
        running_app_paths: &HashSet<PathBuf>,
        now_secs: u64,
    ) -> Vec<SearchResult> {
        let trimmed = raw_query.trim();
        let parsed = ParsedQuery::parse(trimmed);
        let mut out = Vec::new();

        // Empty query: surface Recent Launches first, then starter Apps & Actions.
        if trimmed.is_empty() {
            out.extend(frecency.recent_results_with_running(
                6,
                now_secs,
                settings,
                running_app_paths,
            ));
        }

        // Structured file/metadata filters (`kind:`, `ext:`, `in:`) intentionally
        // narrow results to Files/Metadata instead of cluttering with Apps/Actions.
        if !parsed.has_filters() {
            if settings.enable_calculator {
                out.extend(self.devtools.search(trimmed, limit_per_provider));
                out.extend(self.calc.search(trimmed, limit_per_provider));
            }
            if settings.enable_applications {
                for item in self
                    .apps
                    .search_with_running(trimmed, limit_per_provider, running_app_paths)
                {
                    if item
                        .path
                        .as_deref()
                        .is_some_and(|p| settings.is_excluded(p))
                    {
                        continue;
                    }
                    out.push(item);
                }
            }
            if settings.enable_actions {
                out.extend(self.actions.search(trimmed, limit_per_provider));
            }
        }

        Self::finalize_results(out, frecency, trimmed, now_secs)
    }

    /// Runs slow I/O providers (BFS files, BFS People/Mail/Media metadata, and
    /// timeout-guarded runtime plugins) on a background thread with cancellation.
    pub fn search_slow(
        &self,
        raw_query: &str,
        limit_per_provider: usize,
        settings: &SpotlightSettings,
        cancel: &AtomicBool,
    ) -> Vec<SearchResult> {
        let trimmed = raw_query.trim();
        if trimmed.is_empty() || cancel.load(Ordering::Acquire) {
            return Vec::new();
        }
        let parsed = ParsedQuery::parse(trimmed);
        let mut out = Vec::new();

        if settings.enable_files {
            out.extend(
                self.bfs_files
                    .search_parsed(&parsed, limit_per_provider, settings, cancel),
            );
        }
        if cancel.load(Ordering::Acquire) {
            return Vec::new();
        }
        if settings.enable_metadata {
            out.extend(
                self.bfs_meta
                    .search_parsed(&parsed, limit_per_provider.min(10), settings, cancel),
            );
        }
        if cancel.load(Ordering::Acquire) {
            return Vec::new();
        }
        if settings.enable_plugins && !parsed.has_filters() {
            for item in self
                .plugins
                .search_cancellable(trimmed, limit_per_provider, cancel)
            {
                if item
                    .path
                    .as_deref()
                    .is_some_and(|p| settings.is_excluded(p))
                {
                    continue;
                }
                out.push(item);
            }
        }
        out
    }

    /// Merges instant and background results, deduplicating shared paths and
    /// applying frecency ranking cleanly.
    pub fn merge_results(
        instant: Vec<SearchResult>,
        slow: Vec<SearchResult>,
        frecency: &FrecencyStore,
        raw_query: &str,
        now_secs: u64,
    ) -> Vec<SearchResult> {
        let mut combined = Vec::with_capacity(instant.len() + slow.len());
        combined.extend(instant);
        combined.extend(slow);
        Self::finalize_results(combined, frecency, raw_query.trim(), now_secs)
    }

    fn finalize_results(
        mut items: Vec<SearchResult>,
        frecency: &FrecencyStore,
        query: &str,
        now_secs: u64,
    ) -> Vec<SearchResult> {
        if !query.is_empty() {
            for item in &mut items {
                let boost = frecency.boost_for(item, query, now_secs);
                item.score = item.score.saturating_add(boost);
            }
        }

        items.sort_by(|a, b| {
            a.category
                .cmp(&b.category)
                .then_with(|| b.score.cmp(&a.score))
                .then_with(|| a.title.cmp(&b.title))
        });

        // Deduplicate by canonical path across categories (keeping higher-priority
        // category: Recent > Applications > Files > Metadata > Plugins).
        let mut seen_paths = HashSet::new();
        let mut deduped = Vec::with_capacity(items.len());
        for item in items {
            if let Some(ref p) = item.path
                && !seen_paths.insert(p.clone())
            {
                continue;
            }
            deduped.push(item);
        }
        deduped
    }

    pub fn search_filtered(
        &self,
        query: &str,
        limit_per_provider: usize,
        settings: &SpotlightSettings,
    ) -> Vec<SearchResult> {
        let frecency = FrecencyStore::default();
        let running = HashSet::new();
        let now = now_unix_secs();
        let cancel = AtomicBool::new(false);
        let instant =
            self.search_instant(query, limit_per_provider, settings, &frecency, &running, now);
        let slow = self.search_slow(query, limit_per_provider, settings, &cancel);
        Self::merge_results(instant, slow, &frecency, query, now)
    }

    #[cfg(test)]
    pub fn search(&self, query: &str, limit_per_provider: usize) -> Vec<SearchResult> {
        let empty = SpotlightSettings {
            excluded_dirs: Vec::new(),
            ..SpotlightSettings::default()
        };
        self.search_filtered(query, limit_per_provider, &empty)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_engine(apps: ApplicationProvider) -> SearchEngine {
        SearchEngine::for_test(
            apps,
            BfsQueryProvider::with_backend(10, |_, _, _| Vec::new()),
            BfsMetadataProvider::with_backends(10, |_, _, _| Vec::new(), |_, _| None),
            PluginProvider::from_dirs(Vec::new()),
        )
    }

    #[test]
    fn engine_aggregates_calculator_apps_and_actions_in_category_order() {
        let apps = ApplicationProvider::from_entries(vec![
            (
                "MediaPlayer".into(),
                PathBuf::from("/boot/system/apps/MediaPlayer"),
            ),
            ("Terminal".into(), PathBuf::from("/boot/system/apps/Terminal")),
            (
                "VenusVkBench".into(),
                PathBuf::from("/boot/home/bin/venus_vkbench"),
            ),
        ]);
        let engine = test_engine(apps);

        let hits = engine.search("venus", 6);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "VenusVkBench");
        assert_eq!(hits[0].category, ResultCategory::Applications);

        let calc_hits = engine.search("128 MiB", 6);
        assert_eq!(calc_hits[0].category, ResultCategory::Calculator);
        assert!(calc_hits[0].title.contains("134,217,728"));

        let action_hits = engine.search("dark", 6);
        assert!(
            action_hits
                .iter()
                .any(|r| r.category == ResultCategory::Actions && r.title.contains("Dark Mode"))
        );
    }

    #[test]
    fn empty_query_returns_default_quick_suggestions() {
        let apps = ApplicationProvider::from_entries(vec![
            ("Terminal".into(), PathBuf::from("/boot/system/apps/Terminal")),
            ("Tracker".into(), PathBuf::from("/boot/system/Tracker")),
        ]);
        let engine = test_engine(apps);
        let hits = engine.search("", 4);
        assert!(!hits.is_empty());
    }

    #[test]
    fn resolves_nested_app_directories_like_pe_and_vision_to_executables() {
        let base = std::env::temp_dir().join("renku_spotlight_nested_apps_test");
        let _ = std::fs::remove_dir_all(&base);
        let pe_dir = base.join("Pe");
        let empty_dir = base.join("DocsOnly");
        std::fs::create_dir_all(&pe_dir).unwrap();
        std::fs::create_dir_all(&empty_dir).unwrap();

        let pe_bin = pe_dir.join("Pe");
        std::fs::write(&pe_bin, "#!/bin/sh\n").unwrap();
        let mut perms = std::fs::metadata(&pe_bin).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&pe_bin, perms).unwrap();

        let direct_app = base.join("Terminal");
        std::fs::write(&direct_app, "#!/bin/sh\n").unwrap();
        let mut perms2 = std::fs::metadata(&direct_app).unwrap().permissions();
        perms2.set_mode(0o755);
        std::fs::set_permissions(&direct_app, perms2).unwrap();

        std::fs::write(empty_dir.join("README.txt"), "not executable").unwrap();

        assert_eq!(resolve_app_entry_path(&pe_dir), Some(pe_bin.clone()));
        assert_eq!(resolve_app_entry_path(&direct_app), Some(direct_app.clone()));
        assert_eq!(resolve_app_entry_path(&empty_dir), None);

        let provider = ApplicationProvider::scan_dirs(&[base.to_str().unwrap()]);
        let mut running = HashSet::new();
        running.insert(pe_bin.clone());
        let hits = provider.search_with_running("pe", 5, &running);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "Pe");
        assert_eq!(hits[0].action, ResultAction::OpenPath(pe_bin));
        assert!(hits[0].badges.contains(&"Running".to_string()));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn bfs_query_filters_bounds_and_cancellation_work() {
        let fake_hits = [
            PathBuf::from("/boot/system/packages/administrative/venus_state"),
            PathBuf::from("/boot/system/lib/perl5/venus_internal.pm"),
            PathBuf::from("/boot/home/Desktop/venus_spec.pdf"),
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

        // Structured filter narrows cleanly to PDFs in Desktop
        let pdf_hits = provider.search_cancellable("kind:pdf in:Desktop venus", 5, &settings, &cancel);
        assert_eq!(pdf_hits.len(), 1);
        assert_eq!(pdf_hits[0].title, "venus_spec.pdf");

        cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        let cancelled = provider.search_cancellable("venus", 5, &settings, &cancel);
        assert!(cancelled.is_empty());
    }

    #[test]
    fn bfs_metadata_provider_formats_contacts_mail_and_media() {
        let contact_path = PathBuf::from("/boot/home/people/Alice");
        let mail_path = PathBuf::from("/boot/home/mail/in/msg1");
        let cp = contact_path.clone();
        let mp = mail_path.clone();

        let provider = BfsMetadataProvider::with_backends(
            10,
            move |pred, _limit, _c| {
                if pred.contains("META:name") {
                    vec![cp.clone()]
                } else if pred.contains("MAIL:subject") {
                    vec![mp.clone()]
                } else {
                    Vec::new()
                }
            },
            move |path, attr| {
                if path == Path::new("/boot/home/people/Alice") {
                    match attr {
                        "META:name" => Some("Alice Example".into()),
                        "META:email" => Some("alice@renkuos.org".into()),
                        "META:company" => Some("RenkuOS".into()),
                        _ => None,
                    }
                } else {
                    match attr {
                        "MAIL:subject" => Some("Welcome to RenkuOS".into()),
                        "MAIL:from" => Some("team@renkuos.org".into()),
                        _ => None,
                    }
                }
            },
        );
        let cancel = AtomicBool::new(false);
        let settings = SpotlightSettings::default();
        let contacts =
            provider.search_parsed(&ParsedQuery::parse("kind:contact alice"), 5, &settings, &cancel);
        assert_eq!(contacts.len(), 1);
        assert_eq!(contacts[0].title, "Alice Example");
        assert_eq!(contacts[0].subtitle, "alice@renkuos.org · RenkuOS");
        assert_eq!(contacts[0].badges, vec!["Contact".to_string()]);

        let mails =
            provider.search_parsed(&ParsedQuery::parse("kind:mail renku"), 5, &settings, &cancel);
        assert_eq!(mails.len(), 1);
        assert_eq!(mails[0].title, "Welcome to RenkuOS");
        assert!(mails[0].subtitle.contains("team@renkuos.org"));
        assert_eq!(mails[0].badges, vec!["Mail".to_string()]);
    }

    #[test]
    fn requires_confirmation_flags_only_destructive_system_and_kill_actions() {
        let make = |action: ResultAction| SearchResult {
            title: "x".into(),
            subtitle: "y".into(),
            category: ResultCategory::Actions,
            score: 100,
            path: None,
            preview_swatch: None,
            detail_heading: "x".into(),
            detail_lines: Vec::new(),
            badges: Vec::new(),
            action,
        };
        assert!(requires_confirmation(&make(ResultAction::SystemCommand(
            "empty-trash"
        ))));
        assert!(requires_confirmation(&make(ResultAction::SystemCommand(
            "reboot"
        ))));
        assert!(requires_confirmation(&make(ResultAction::SystemCommand(
            "shutdown"
        ))));
        assert!(requires_confirmation(&make(ResultAction::PluginExecute {
            plugin: PathBuf::from("/boot/system/add-ons/RenkuSpotLight/kill_process_plugin.sh"),
            action_id: "kill:4200".into(),
        })));
        assert!(!requires_confirmation(&make(ResultAction::SystemCommand(
            "toggle-theme"
        ))));
        assert!(!requires_confirmation(&make(ResultAction::PluginExecute {
            plugin: PathBuf::from("/boot/system/add-ons/RenkuSpotLight/clock_uptime_plugin.sh"),
            action_id: "sync".into(),
        })));
    }

    #[test]
    fn actions_exclude_lock_and_sleep_and_include_working_system_actions() {
        let actions = ActionProvider;
        let all = actions.search("", 50);
        assert!(!all.iter().any(|r| matches!(
            r.action,
            ResultAction::SystemCommand("lock-screen" | "sleep")
        )));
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
                all.iter()
                    .any(|r| r.action == ResultAction::SystemCommand(cmd)),
                "missing expected system action `{cmd}`"
            );
        }

        let sample_ifconfig = "\
loop\tHardware type: Local Loopback
\tinet addr: 127.0.0.1, Mask: 255.0.0.0
/dev/net/b43ac/0
\tinet addr: 192.168.86.33, Bcast: 192.168.86.255, Mask: 255.255.255.0
";
        assert_eq!(
            parse_local_ipv4(sample_ifconfig).as_deref(),
            Some("192.168.86.33")
        );
        assert_eq!(
            parse_local_ipv4("inet addr: 127.0.0.1, Mask: 255.0.0.0\n"),
            None
        );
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

        // If the Trash directory itself is replaced with a symlink to a real directory,
        // `empty_trash_dir` MUST refuse without deleting anything inside the target.
        let victim = base.join("victim_dir");
        std::fs::create_dir_all(&victim).unwrap();
        std::fs::write(victim.join("precious.txt"), "keep").unwrap();
        let sym_trash = base.join("SymlinkTrash");
        std::os::unix::fs::symlink(&victim, &sym_trash).unwrap();
        assert!(empty_trash_dir(&sym_trash).is_err());
        assert!(victim.join("precious.txt").exists());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn builtin_actions_contain_zero_pkgman_or_bfs_user_facing_jargon() {
        for action in BUILTIN_ACTIONS {
            let title_low = action.title.to_ascii_lowercase();
            let sub_low = action.subtitle.to_ascii_lowercase();
            assert!(
                !title_low.contains("pkgman")
                    && !sub_low.contains("pkgman")
                    && !sub_low.contains("full-sync"),
                "built-in action `{}` exposes raw CLI jargon in subtitle `{}`",
                action.title,
                action.subtitle
            );
            assert!(
                !title_low.contains("bfs") && !sub_low.contains("bfs"),
                "built-in action `{}` exposes raw BFS jargon in subtitle `{}`",
                action.title,
                action.subtitle
            );
        }
        let updates = BUILTIN_ACTIONS
            .iter()
            .find(|a| a.command == "pkgman-sync")
            .expect("Check System Updates action present");
        assert_eq!(
            updates.subtitle,
            "Packages · Check for and install system updates"
        );
    }
}
