// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Runtime capability plugin loader for RenkuSpotLight.
//!
//! Discovers executable plugins at runtime from:
//! - `/boot/home/config/non-packaged/add-ons/RenkuSpotLight`
//! - `/boot/home/config/add-ons/RenkuSpotLight`
//! - `/boot/system/add-ons/RenkuSpotLight`
//!
//! Each plugin is invoked with `--query <query>` and outputs newline-delimited JSON objects:
//! `{"title":"...","subtitle":"...","category":"Plugins","score":7500,"badges":["..."],"detail_lines":["..."],"copy_value":"..."}`

use crate::providers::{ResultAction, ResultCategory, SearchProvider, SearchResult};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const DEFAULT_PLUGIN_DIRS: &[&str] = &[
    "/boot/home/config/non-packaged/add-ons/RenkuSpotLight",
    "/boot/home/config/add-ons/RenkuSpotLight",
    "/boot/system/add-ons/RenkuSpotLight",
];

pub struct PluginProvider {
    plugin_dirs: Vec<PathBuf>,
}

impl PluginProvider {
    pub fn default_renku() -> Self {
        Self {
            plugin_dirs: DEFAULT_PLUGIN_DIRS.iter().map(PathBuf::from).collect(),
        }
    }

    #[cfg(test)]
    pub fn from_dirs(plugin_dirs: Vec<PathBuf>) -> Self {
        Self { plugin_dirs }
    }

    pub fn discover_plugins(&self) -> Vec<PathBuf> {
        let mut plugins = Vec::new();
        for dir in &self.plugin_dirs {
            if let Ok(rd) = std::fs::read_dir(dir) {
                for entry in rd.flatten() {
                    let path = entry.path();
                    if is_executable_file(&path) {
                        plugins.push(path);
                    }
                }
            }
        }
        plugins.sort();
        plugins
    }
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    meta.is_file() && (meta.permissions().mode() & 0o111) != 0
}

pub fn parse_plugin_line(line: &str) -> Option<SearchResult> {
    let val: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
    let title = val.get("title")?.as_str()?.to_string();
    if title.is_empty() {
        return None;
    }
    let subtitle = val
        .get("subtitle")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let score = val
        .get("score")
        .and_then(|v| v.as_u64())
        .unwrap_or(5000)
        .min(u32::MAX as u64) as u32;
    let badges = val
        .get("badges")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_else(|| vec!["Plugin".to_string()]);
    let detail_lines = val
        .get("detail_lines")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();

    let open_path = val
        .get("open_path")
        .and_then(|v| v.as_str())
        .map(PathBuf::from);
    let copy_value = val
        .get("copy_value")
        .and_then(|v| v.as_str())
        .map(String::from);

    let (path, action) = if let Some(p) = open_path {
        (Some(p.clone()), ResultAction::OpenPath(p))
    } else if let Some(c) = copy_value {
        (None, ResultAction::CopyValue(c))
    } else {
        (None, ResultAction::CopyValue(title.clone()))
    };

    Some(SearchResult {
        title: title.clone(),
        subtitle,
        category: ResultCategory::Plugins,
        score,
        path,
        detail_heading: title,
        detail_lines,
        badges,
        action,
    })
}

impl SearchProvider for PluginProvider {
    fn search(&self, query: &str, max_results: usize) -> Vec<SearchResult> {
        if query.trim().is_empty() || max_results == 0 {
            return Vec::new();
        }
        let mut results = Vec::new();
        for plugin in self.discover_plugins() {
            let Ok(output) = Command::new(&plugin).arg("--query").arg(query).output() else {
                continue;
            };
            if !output.status.success() {
                continue;
            }
            let stdout = String::from_utf8_lossy(&output.stdout);
            for line in stdout.lines().take(max_results) {
                if let Some(res) = parse_plugin_line(line) {
                    results.push(res);
                    if results.len() >= max_results {
                        return results;
                    }
                }
            }
        }
        results
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_and_executes_runtime_plugin_from_directory() {
        let dir = std::env::temp_dir().join("renku_spotlight_plugin_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");

        let script = dir.join("demo_cap.sh");
        std::fs::write(
            &script,
            "#!/bin/sh\nif [ \"$2\" = \"ping\" ]; then\n  printf '{\"title\":\"Pong!\",\"subtitle\":\"Demo Plugin\",\"score\":9000,\"copy_value\":\"pong\"}\\n'\nfi\n",
        )
        .expect("write plugin");
        let mut perms = std::fs::metadata(&script).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&script, perms).expect("chmod");

        let provider = PluginProvider::from_dirs(vec![dir.clone()]);
        assert_eq!(provider.discover_plugins().len(), 1);

        let hits = provider.search("ping", 5);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "Pong!");
        assert_eq!(hits[0].category, ResultCategory::Plugins);
        assert_eq!(hits[0].action, ResultAction::CopyValue("pong".to_string()));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
