// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Pluggable Spotlight SearchProvider trait and built-in providers:
//! ApplicationProvider, BfsQueryProvider, CalculatorProvider, ActionProvider.

use crate::calc;
use crate::fuzzy::fuzzy_score;
use crate::plugins::PluginProvider;
use crate::preview::load_file_preview;
use crate::settings::SpotlightSettings;
use std::path::{Path, PathBuf};
use std::process::Command;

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
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchResult {
    pub title: String,
    pub subtitle: String,
    pub category: ResultCategory,
    pub score: u32,
    pub path: Option<PathBuf>,
    pub detail_heading: String,
    pub detail_lines: Vec<String>,
    pub badges: Vec<String>,
    pub action: ResultAction,
}

pub trait SearchProvider: Send + Sync {
    fn search(&self, query: &str, max_results: usize) -> Vec<SearchResult>;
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
                    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                        if !name.starts_with('.') {
                            entries.push((name.to_string(), path));
                        }
                    }
                }
            }
        }
        entries.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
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
    BuiltinAction {
        title: "Toggle Light / Dark Mode",
        subtitle: "Appearance · Switch semantic theme",
        keywords: "dark light theme appearance color",
        command: "toggle-theme",
    },
    BuiltinAction {
        title: "Open System Settings",
        subtitle: "Preferences · Appearance, Display, Network",
        keywords: "settings preferences config system",
        command: "open-settings",
    },
    BuiltinAction {
        title: "Lock Screen",
        subtitle: "Session · Lock current RenkuOS session",
        keywords: "lock screen security sleep",
        command: "lock-screen",
    },
    BuiltinAction {
        title: "Sleep System",
        subtitle: "Power · Suspend to RAM (S3)",
        keywords: "sleep suspend power",
        command: "sleep",
    },
    BuiltinAction {
        title: "Restart RenkuOS",
        subtitle: "Power · Reboot system cleanly",
        keywords: "restart reboot power",
        command: "reboot",
    },
];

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
        scored.sort_by(|a, b| b.0.cmp(&a.0));

        scored
            .into_iter()
            .take(max_results)
            .map(|(score, a)| SearchResult {
                title: a.title.to_string(),
                subtitle: a.subtitle.to_string(),
                category: ResultCategory::Actions,
                score,
                path: None,
                detail_heading: a.title.to_string(),
                detail_lines: vec![a.subtitle.to_string()],
                badges: vec!["System".to_string()],
                action: ResultAction::SystemCommand(a.command),
            })
            .collect()
    }
}

pub struct BfsQueryProvider {
    pub max_query_hits: usize,
}

impl BfsQueryProvider {
    pub fn new(max_query_hits: usize) -> Self {
        Self { max_query_hits }
    }

    fn sanitize_query_token(query: &str) -> String {
        query
            .chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ' '))
            .collect()
    }
}

impl SearchProvider for BfsQueryProvider {
    fn search(&self, query: &str, max_results: usize) -> Vec<SearchResult> {
        let cleaned = Self::sanitize_query_token(query.trim());
        if cleaned.len() < 2 || !Path::new("/bin/query").exists() {
            return Vec::new();
        }
        let expr = format!("name == *{}*", cleaned);
        let output = match Command::new("/bin/query").arg(&expr).output() {
            Ok(o) if o.status.success() => o,
            _ => return Vec::new(),
        };
        let stdout = String::from_utf8_lossy(&output.stdout);
        let limit = max_results.min(self.max_query_hits);
        let mut results = Vec::new();

        for line in stdout.lines().take(limit * 2) {
            let unescaped = line.trim().replace("\\ ", " ");
            let path = PathBuf::from(unescaped);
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
                detail_heading: name.to_string(),
                detail_lines,
                badges,
                action: ResultAction::OpenPath(path),
            });
            if results.len() >= limit {
                break;
            }
        }
        results.sort_by(|a, b| b.score.cmp(&a.score));
        results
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
            for item in p.search(query, limit_per_provider) {
                if let Some(ref path) = item.path {
                    if settings.is_excluded(path) {
                        continue;
                    }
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
}
