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
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

/// Hard per-plugin timeout during live search so a slow or hung plugin never
/// stalls typing or background search workers.
pub const PLUGIN_SEARCH_TIMEOUT: Duration = Duration::from_millis(400);
const MAX_PLUGIN_STDOUT_BYTES: u64 = 64 * 1024;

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

pub fn parse_plugin_line(line: &str, plugin_path: &Path) -> Option<SearchResult> {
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

    let execute_action = val
        .get("execute_action")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(String::from);
    let open_path = val
        .get("open_path")
        .and_then(|v| v.as_str())
        .map(PathBuf::from);
    let copy_value = val
        .get("copy_value")
        .and_then(|v| v.as_str())
        .map(String::from);

    let (path, action) = if let Some(action_id) = execute_action {
        (
            None,
            ResultAction::PluginExecute {
                plugin: plugin_path.to_path_buf(),
                action_id,
            },
        )
    } else if let Some(p) = open_path {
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
        preview_swatch: None,
        detail_heading: title,
        detail_lines,
        badges,
        action,
    })
}

/// Invokes a capability plugin's custom `--execute <action_id>` handler.
pub fn execute_plugin_action(plugin: &Path, action_id: &str) -> Result<String, String> {
    if action_id.is_empty() || !is_executable_file(plugin) {
        return Err("invalid plugin action".to_string());
    }
    let output = Command::new(plugin)
        .arg("--execute")
        .arg(action_id)
        .output()
        .map_err(|e| format!("failed to execute plugin: {e}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if stderr.is_empty() {
            Err(format!("plugin exited with {}", output.status))
        } else {
            Err(stderr)
        }
    }
}

/// Runs a plugin's `--query` command with bounded stdout, cancellation, and a
/// strict wall-clock timeout. Kills and reaps the subprocess on cancel/timeout.
pub fn run_plugin_query_bounded(
    plugin: &Path,
    query: &str,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Option<String> {
    if cancel.load(Ordering::Acquire) {
        return None;
    }
    let mut cmd = Command::new(plugin);
    cmd.arg("--query")
        .arg(query)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // SAFETY: `setpgid(0, 0)` is async-signal-safe and isolates the plugin
    // subprocess tree in its own process group so timeouts terminate any
    // grandchild processes (e.g. shell subcommands) cleanly.
    unsafe {
        cmd.pre_exec(|| {
            let _ = libc::setpgid(0, 0);
            Ok(())
        });
    }
    let mut child = cmd.spawn().ok()?;
    let child_pid = child.id() as libc::pid_t;

    let stdout_pipe = child.stdout.take()?;
    let reader = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout_pipe
            .take(MAX_PLUGIN_STDOUT_BYTES)
            .read_to_end(&mut buf);
        buf
    });

    let kill_group = |child: &mut std::process::Child| {
        if child_pid > 1 {
            // SAFETY: signals only the isolated process group we created above.
            unsafe {
                let _ = libc::kill(-child_pid, libc::SIGKILL);
            }
        }
        let _ = child.kill();
        let _ = child.wait();
    };

    let start = Instant::now();
    let succeeded = loop {
        if cancel.load(Ordering::Acquire) || start.elapsed() >= timeout {
            kill_group(&mut child);
            break false;
        }
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) => thread::sleep(Duration::from_millis(10)),
            Err(_) => {
                kill_group(&mut child);
                break false;
            }
        }
    };

    if !succeeded {
        return None;
    }
    let bytes = reader.join().unwrap_or_default();
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

impl PluginProvider {
    pub fn search_cancellable(
        &self,
        query: &str,
        max_results: usize,
        cancel: &AtomicBool,
    ) -> Vec<SearchResult> {
        self.search_cancellable_with_timeout(query, max_results, PLUGIN_SEARCH_TIMEOUT, cancel)
    }

    pub fn search_cancellable_with_timeout(
        &self,
        query: &str,
        max_results: usize,
        timeout: Duration,
        cancel: &AtomicBool,
    ) -> Vec<SearchResult> {
        if query.trim().is_empty() || max_results == 0 || cancel.load(Ordering::Acquire) {
            return Vec::new();
        }
        let mut results = Vec::new();
        for plugin in self.discover_plugins() {
            if cancel.load(Ordering::Acquire) {
                return Vec::new();
            }
            let Some(stdout) = run_plugin_query_bounded(&plugin, query, timeout, cancel) else {
                continue;
            };
            for line in stdout.lines().take(max_results) {
                if let Some(res) = parse_plugin_line(line, &plugin) {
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

impl SearchProvider for PluginProvider {
    fn search(&self, query: &str, max_results: usize) -> Vec<SearchResult> {
        let cancel = AtomicBool::new(false);
        self.search_cancellable(query, max_results, &cancel)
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

    #[test]
    fn parses_and_executes_custom_plugin_action() {
        let dir = std::env::temp_dir().join("renku_spotlight_plugin_exec_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");

        let script = dir.join("exec_cap.sh");
        std::fs::write(
            &script,
            "#!/bin/sh\nif [ \"$1\" = \"--query\" ] && [ \"$2\" = \"flush\" ]; then\n  printf '{\"title\":\"Flush Cache\",\"subtitle\":\"Custom Action\",\"execute_action\":\"flush-now\"}\\n'\nelif [ \"$1\" = \"--execute\" ] && [ \"$2\" = \"flush-now\" ]; then\n  printf 'Cache flushed!\\n'\nelse\n  exit 1\nfi\n",
        )
        .expect("write plugin");
        let mut perms = std::fs::metadata(&script).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&script, perms).expect("chmod");

        let provider = PluginProvider::from_dirs(vec![dir.clone()]);
        let hits = provider.search("flush", 5);
        assert_eq!(hits.len(), 1);
        assert_eq!(
            hits[0].action,
            ResultAction::PluginExecute {
                plugin: script.clone(),
                action_id: "flush-now".to_string(),
            }
        );

        let feedback = execute_plugin_action(&script, "flush-now").expect("execute action");
        assert_eq!(feedback, "Cache flushed!");
        assert!(execute_plugin_action(&script, "unknown").is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn slow_hanging_plugin_times_out_and_does_not_block() {
        let dir = std::env::temp_dir().join("renku_spotlight_plugin_timeout_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");

        let script = dir.join("hang_cap.sh");
        std::fs::write(&script, "#!/bin/sh\nsleep 5\n").expect("write plugin");
        let mut perms = std::fs::metadata(&script).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&script, perms).expect("chmod");

        let provider = PluginProvider::from_dirs(vec![dir.clone()]);
        let cancel = AtomicBool::new(false);
        let start = Instant::now();
        let hits = provider.search_cancellable_with_timeout(
            "anything",
            5,
            Duration::from_millis(80),
            &cancel,
        );
        assert!(hits.is_empty());
        assert!(
            start.elapsed() < Duration::from_millis(700),
            "slow plugin should be killed promptly, elapsed={:?}",
            start.elapsed()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
