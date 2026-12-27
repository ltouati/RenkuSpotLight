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
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Hard per-plugin timeout during live search so a slow or hung plugin never
/// stalls typing or background search workers.
pub const PLUGIN_SEARCH_TIMEOUT: Duration = Duration::from_millis(400);
/// Hard timeout for plugin `--execute <action_id>` invocations so a hung action
/// never leaves an orphaned process or stalls user feedback.
pub const PLUGIN_EXECUTE_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_PLUGIN_STDOUT_BYTES: usize = 64 * 1024;
const MAX_DISCOVERED_PLUGINS: usize = 32;
const MAX_PLUGIN_BADGES: usize = 8;
const MAX_PLUGIN_DETAIL_LINES: usize = 32;
const MAX_PLUGIN_TEXT_BYTES: usize = 512;

pub const DEFAULT_PLUGIN_DIRS: &[&str] = &[
    "/boot/home/config/non-packaged/add-ons/RenkuSpotLight",
    "/boot/home/config/add-ons/RenkuSpotLight",
    "/boot/system/add-ons/RenkuSpotLight",
];

fn default_trusted_plugin_dirs() -> Vec<PathBuf> {
    let home = renku_kit::user_home_dir("/boot/home");
    let mut dirs = vec![
        home.join("config/non-packaged/add-ons/RenkuSpotLight"),
        home.join("config/add-ons/RenkuSpotLight"),
    ];
    for &d in DEFAULT_PLUGIN_DIRS {
        let p = PathBuf::from(d);
        if !dirs.contains(&p) {
            dirs.push(p);
        }
    }
    dirs
}

pub struct PluginProvider {
    plugin_dirs: Vec<PathBuf>,
}

impl PluginProvider {
    pub fn default_renku() -> Self {
        Self {
            plugin_dirs: default_trusted_plugin_dirs(),
        }
    }

    #[cfg(test)]
    pub fn from_dirs(plugin_dirs: Vec<PathBuf>) -> Self {
        Self { plugin_dirs }
    }

    pub fn discover_plugins(&self) -> Vec<PathBuf> {
        let mut plugins = Vec::new();
        for dir in &self.plugin_dirs {
            if !is_safe_plugin_dir(dir) {
                continue;
            }
            if let Ok(rd) = std::fs::read_dir(dir) {
                for entry in rd.flatten() {
                    let path = entry.path();
                    if is_safe_plugin_executable(&path) {
                        plugins.push(path);
                        if plugins.len() >= MAX_DISCOVERED_PLUGINS {
                            break;
                        }
                    }
                }
            }
            if plugins.len() >= MAX_DISCOVERED_PLUGINS {
                break;
            }
        }
        plugins.sort();
        plugins
    }
}

fn is_safe_plugin_dir(dir: &Path) -> bool {
    if !dir.is_absolute()
        || dir
            .components()
            .any(|c| matches!(c, Component::ParentDir))
    {
        return false;
    }
    let Ok(meta) = std::fs::symlink_metadata(dir) else {
        return false;
    };
    if !meta.file_type().is_dir() {
        return false;
    }
    let mode = meta.permissions().mode();
    // Reject group- or world-writable plugin directories.
    (mode & 0o022) == 0
}

fn is_safe_plugin_executable(path: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if !meta.file_type().is_file() {
        return false;
    }
    let mode = meta.permissions().mode();
    // Require executable bit, forbid group/world-writable and setuid/setgid binaries.
    (mode & 0o111) != 0 && (mode & 0o022) == 0 && (mode & 0o6000) == 0
}

fn is_confined_to_dirs(plugin: &Path, allowed_dirs: &[PathBuf]) -> bool {
    let Some(parent) = plugin.parent() else {
        return false;
    };
    if !is_safe_plugin_dir(parent) || !is_safe_plugin_executable(plugin) {
        return false;
    }
    let Ok(canon_parent) = std::fs::canonicalize(parent) else {
        return false;
    };
    allowed_dirs.iter().any(|dir| {
        is_safe_plugin_dir(dir)
            && std::fs::canonicalize(dir).is_ok_and(|canon_dir| canon_dir == canon_parent)
    })
}

fn clamp_plugin_text(s: &str) -> String {
    let end = if s.len() > MAX_PLUGIN_TEXT_BYTES {
        s.floor_char_boundary(MAX_PLUGIN_TEXT_BYTES)
    } else {
        s.len()
    };
    s[..end]
        .chars()
        .filter(|&c| !c.is_control() || c == ' ')
        .collect()
}

fn is_safe_action_id(action_id: &str) -> bool {
    !action_id.is_empty()
        && action_id.len() <= 128
        && !action_id.starts_with('-')
        && action_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':'))
}

pub fn parse_plugin_line(line: &str, plugin_path: &Path) -> Option<SearchResult> {
    let val: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
    let title = clamp_plugin_text(val.get("title")?.as_str()?);
    if title.is_empty() {
        return None;
    }
    let subtitle = val
        .get("subtitle")
        .and_then(|v| v.as_str())
        .map(clamp_plugin_text)
        .unwrap_or_default();
    let score = val
        .get("score")
        .and_then(|v| v.as_u64())
        .unwrap_or(5000)
        .min(u32::MAX as u64) as u32;
    let badges: Vec<String> = val
        .get("badges")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(clamp_plugin_text))
                .filter(|s| !s.is_empty())
                .take(MAX_PLUGIN_BADGES)
                .collect()
        })
        .filter(|v: &Vec<String>| !v.is_empty())
        .unwrap_or_else(|| vec!["Plugin".to_string()]);
    let detail_lines: Vec<String> = val
        .get("detail_lines")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(clamp_plugin_text))
                .take(MAX_PLUGIN_DETAIL_LINES)
                .collect()
        })
        .unwrap_or_default();

    let execute_action = val
        .get("execute_action")
        .and_then(|v| v.as_str())
        .filter(|s| is_safe_action_id(s))
        .map(String::from);
    // Only accept absolute local paths without NUL bytes for `open_path`
    // (rejects URLs, relative paths, and option-like flags passed to `/bin/open`).
    let open_path = val
        .get("open_path")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty() && !s.contains('\0') && Path::new(s).is_absolute())
        .map(PathBuf::from);
    let copy_value = val
        .get("copy_value")
        .and_then(|v| v.as_str())
        .map(clamp_plugin_text);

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

struct BoundedCommandOutput {
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    status: std::process::ExitStatus,
}

fn set_nonblocking_fd(fd: libc::c_int) {
    // SAFETY: `fcntl(F_GETFL/F_SETFL)` on a valid owned pipe fd sets `O_NONBLOCK`.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags >= 0 {
            let _ = libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
    }
}

const MAX_DRAIN_CHUNKS_PER_TURN: usize = 16;
const MAX_PLUGIN_DRAIN_BYTES: usize = MAX_PLUGIN_STDOUT_BYTES * 8; // 512 KiB hard wire cap

/// Drains up to `MAX_DRAIN_CHUNKS_PER_TURN` non-blocking chunks from `pipe`
/// without exceeding `deadline`, retrying on `EINTR`. Returns `true` if total
/// drained bytes exceeded `max_drain` (flood/infinite-stdout DoS guard, SL-H1).
fn drain_pipe_nonblocking<R: Read>(
    pipe: &mut Option<R>,
    buf: &mut Vec<u8>,
    cap: usize,
    total_drained: &mut usize,
    max_drain: usize,
    deadline: Instant,
) -> bool {
    let Some(reader) = pipe.as_mut() else {
        return false;
    };
    let mut chunk = [0u8; 4096];
    for _ in 0..MAX_DRAIN_CHUNKS_PER_TURN {
        if Instant::now() >= deadline {
            break;
        }
        match reader.read(&mut chunk) {
            Ok(0) => {
                *pipe = None;
                break;
            }
            Ok(n) => {
                let remain = cap.saturating_sub(buf.len());
                if remain > 0 {
                    buf.extend_from_slice(&chunk[..n.min(remain)]);
                }
                *total_drained = total_drained.saturating_add(n);
                if *total_drained > max_drain {
                    return true;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
            Err(_) => {
                *pipe = None;
                break;
            }
        }
    }
    false
}

/// Runs a plugin subprocess in its own isolated process group with sanitized
/// environment, bounded non-blocking `poll` stdout/stderr capture (immune to
/// `setsid()` grandchild pipe hangs), cancellation support, and strict wall-clock timeout.
fn run_plugin_command_bounded(
    plugin: &Path,
    args: &[&str],
    timeout: Duration,
    cancel: &AtomicBool,
    capture_stderr: bool,
) -> Result<BoundedCommandOutput, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("plugin execution cancelled".to_string());
    }
    if !is_safe_plugin_executable(plugin) {
        return Err("untrusted or non-executable plugin".to_string());
    }
    let mut cmd = Command::new(plugin);
    cmd.args(args)
        .current_dir("/")
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(if capture_stderr {
            Stdio::piped()
        } else {
            Stdio::null()
        });
    for key in [
        "PATH",
        "HOME",
        "USER",
        "LANG",
        "LC_ALL",
        "LC_MESSAGES",
        "TERM",
        "TMPDIR",
    ] {
        if let Ok(val) = std::env::var(key) {
            cmd.env(key, val);
        }
    }
    // SAFETY: `setpgid(0, 0)` is async-signal-safe and isolates the plugin
    // subprocess tree in its own process group so timeouts terminate any
    // grandchild processes cleanly.
    unsafe {
        cmd.pre_exec(|| {
            if libc::setpgid(0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to execute plugin: {e}"))?;
    let child_pid = child.id() as libc::pid_t;

    let mut stdout_pipe = child.stdout.take();
    if let Some(ref p) = stdout_pipe {
        set_nonblocking_fd(p.as_raw_fd());
    }
    let mut stderr_pipe = child.stderr.take();
    if let Some(ref p) = stderr_pipe {
        set_nonblocking_fd(p.as_raw_fd());
    }

    let kill_group = |child: &mut std::process::Child, exited: bool| {
        if !exited && child_pid > 1 {
            // SAFETY: `child` has not been reaped yet, so `child_pid` still
            // refers exclusively to our isolated process group.
            unsafe {
                let _ = libc::kill(-child_pid, libc::SIGKILL);
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    };

    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let mut stdout_drained = 0usize;
    let mut stderr_drained = 0usize;
    let mut exit_status: Option<std::process::ExitStatus> = None;
    let deadline = Instant::now() + timeout;

    loop {
        let out_flood = drain_pipe_nonblocking(
            &mut stdout_pipe,
            &mut stdout,
            MAX_PLUGIN_STDOUT_BYTES,
            &mut stdout_drained,
            MAX_PLUGIN_DRAIN_BYTES,
            deadline,
        );
        let err_flood = drain_pipe_nonblocking(
            &mut stderr_pipe,
            &mut stderr,
            MAX_PLUGIN_STDOUT_BYTES,
            &mut stderr_drained,
            MAX_PLUGIN_DRAIN_BYTES,
            deadline,
        );
        if out_flood || err_flood {
            kill_group(&mut child, exit_status.is_some());
            return Err("plugin exceeded output limit".to_string());
        }

        if exit_status.is_none() {
            match child.try_wait() {
                Ok(Some(st)) => exit_status = Some(st),
                Ok(None) => {}
                Err(e) => {
                    kill_group(&mut child, false);
                    return Err(format!("plugin wait error: {e}"));
                }
            }
        }

        if exit_status.is_some() && stdout_pipe.is_none() && stderr_pipe.is_none() {
            break;
        }
        if cancel.load(Ordering::Acquire) {
            kill_group(&mut child, exit_status.is_some());
            return Err("plugin execution cancelled".to_string());
        }
        let now = Instant::now();
        if now >= deadline {
            if let Some(st) = exit_status {
                // Child already exited, only a detached grandchild kept a pipe open:
                // stop draining at deadline and return collected output instead of hanging.
                return Ok(BoundedCommandOutput {
                    stdout,
                    stderr,
                    status: st,
                });
            }
            kill_group(&mut child, false);
            return Err("plugin timed out".to_string());
        }

        let mut fds = [
            libc::pollfd {
                fd: stdout_pipe.as_ref().map_or(-1, AsRawFd::as_raw_fd),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: stderr_pipe.as_ref().map_or(-1, AsRawFd::as_raw_fd),
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        let rem_ms = deadline
            .saturating_duration_since(now)
            .min(Duration::from_millis(20))
            .as_millis() as libc::c_int;
        // SAFETY: `fds` is a valid 2-element `pollfd` array; invalid fds (`-1`) are ignored by POSIX `poll`.
        let _ = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, rem_ms.max(1)) };
    }

    let status = match exit_status {
        Some(st) => st,
        None => {
            kill_group(&mut child, false);
            return Err("plugin wait failed".to_string());
        }
    };
    Ok(BoundedCommandOutput {
        stdout,
        stderr,
        status,
    })
}

/// Invokes a trusted capability plugin's custom `--execute <action_id>` handler
/// confined strictly to RenkuSpotLight's trusted add-on directories.
pub fn execute_plugin_action(plugin: &Path, action_id: &str) -> Result<String, String> {
    let trusted = default_trusted_plugin_dirs();
    execute_plugin_action_in_dirs(plugin, action_id, &trusted, PLUGIN_EXECUTE_TIMEOUT)
}

/// Invokes a capability plugin's `--execute <action_id>` handler confined to
/// `allowed_dirs` with a custom timeout and bounded stdout/stderr capture.
pub fn execute_plugin_action_in_dirs(
    plugin: &Path,
    action_id: &str,
    allowed_dirs: &[PathBuf],
    timeout: Duration,
) -> Result<String, String> {
    if !is_safe_action_id(action_id) || !is_confined_to_dirs(plugin, allowed_dirs) {
        return Err("invalid or untrusted plugin action".to_string());
    }
    let cancel = AtomicBool::new(false);
    let output = run_plugin_command_bounded(
        plugin,
        &["--execute", action_id],
        timeout,
        &cancel,
        true,
    )?;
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
    let output = run_plugin_command_bounded(
        plugin,
        &["--query", query],
        timeout,
        cancel,
        false,
    )
    .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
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

    fn mk_safe_test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).expect("chmod dir");
        dir
    }

    #[test]
    fn discovers_and_executes_runtime_plugin_from_directory() {
        let dir = mk_safe_test_dir("renku_spotlight_plugin_test");

        let script = dir.join("demo_cap.sh");
        std::fs::write(
            &script,
            "#!/bin/sh\nif [ \"$2\" = \"ping\" ]; then\n  printf '{\"title\":\"Pong!\",\"subtitle\":\"Demo Plugin\",\"score\":9000,\"copy_value\":\"pong\"}\\n'\nfi\n",
        )
        .expect("write plugin");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("chmod");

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
    fn parses_and_executes_custom_plugin_action_and_rejects_unconfined_paths() {
        let dir = mk_safe_test_dir("renku_spotlight_plugin_exec_test");

        let script = dir.join("exec_cap.sh");
        std::fs::write(
            &script,
            "#!/bin/sh\nif [ \"$1\" = \"--query\" ] && [ \"$2\" = \"flush\" ]; then\n  printf '{\"title\":\"Flush Cache\",\"subtitle\":\"Custom Action\",\"execute_action\":\"flush-now\"}\\n'\nelif [ \"$1\" = \"--execute\" ] && [ \"$2\" = \"flush-now\" ]; then\n  printf 'Cache flushed!\\n'\nelse\n  exit 1\nfi\n",
        )
        .expect("write plugin");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("chmod");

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

        // SL-H4: executing a binary outside DEFAULT_PLUGIN_DIRS must be rejected.
        assert!(execute_plugin_action(&script, "flush-now").is_err());

        // Confined to `dir` succeeds cleanly.
        let feedback = execute_plugin_action_in_dirs(
            &script,
            "flush-now",
            std::slice::from_ref(&dir),
            PLUGIN_EXECUTE_TIMEOUT,
        )
        .expect("execute action");
        assert_eq!(feedback, "Cache flushed!");
        assert!(
            execute_plugin_action_in_dirs(
                &script,
                "unknown",
                std::slice::from_ref(&dir),
                PLUGIN_EXECUTE_TIMEOUT
            )
            .is_err()
        );

        // SL-H4: symlinks, world-writable plugins, and non-absolute open_path are rejected.
        let link = dir.join("symlink_cap.sh");
        std::os::unix::fs::symlink(&script, &link).unwrap();
        assert!(!is_safe_plugin_executable(&link));

        let writable = dir.join("writable_cap.sh");
        std::fs::write(&writable, "#!/bin/sh\necho hi\n").unwrap();
        std::fs::set_permissions(&writable, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(!is_safe_plugin_executable(&writable));

        let url_line = r#"{"title":"Evil","open_path":"https://example.com"}"#;
        let parsed = parse_plugin_line(url_line, &script).expect("parsed");
        assert!(matches!(parsed.action, ResultAction::CopyValue(_)));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn slow_hanging_plugin_times_out_and_does_not_block() {
        let dir = mk_safe_test_dir("renku_spotlight_plugin_timeout_test");

        let script = dir.join("hang_cap.sh");
        std::fs::write(&script, "#!/bin/sh\nsleep 5\n").expect("write plugin");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("chmod");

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

    #[test]
    fn hanging_execute_action_times_out_cleanly_and_caps_output() {
        let dir = mk_safe_test_dir("renku_spotlight_plugin_exec_timeout_test");

        let hang_script = dir.join("hang_exec.sh");
        std::fs::write(&hang_script, "#!/bin/sh\nsleep 5\n").expect("write plugin");
        std::fs::set_permissions(&hang_script, std::fs::Permissions::from_mode(0o755))
            .expect("chmod");

        let start = Instant::now();
        let res = execute_plugin_action_in_dirs(
            &hang_script,
            "hang",
            std::slice::from_ref(&dir),
            Duration::from_millis(80),
        );
        assert!(res.is_err(), "hanging --execute must fail with timeout");
        assert!(
            start.elapsed() < Duration::from_millis(700),
            "hanging --execute took too long: {:?}",
            start.elapsed()
        );

        let exact_script = dir.join("exact_exec.sh");
        std::fs::write(
            &exact_script,
            "#!/bin/sh\ndd if=/dev/zero bs=1024 count=64 2>/dev/null | tr '\\0' 'A'\n",
        )
        .expect("write exact plugin");
        std::fs::set_permissions(&exact_script, std::fs::Permissions::from_mode(0o755))
            .expect("chmod");

        let out = execute_plugin_action_in_dirs(
            &exact_script,
            "exact",
            std::slice::from_ref(&dir),
            Duration::from_secs(2),
        )
        .expect("exact 64 KiB stdout should succeed");
        assert_eq!(out.len(), MAX_PLUGIN_STDOUT_BYTES);

        let flood_script = dir.join("flood_exec.sh");
        std::fs::write(
            &flood_script,
            "#!/bin/sh\ndd if=/dev/zero bs=1024 count=256 2>/dev/null | tr '\\0' 'B'\n",
        )
        .expect("write flood plugin");
        std::fs::set_permissions(&flood_script, std::fs::Permissions::from_mode(0o755))
            .expect("chmod");

        let flood_start = Instant::now();
        let flood_res = execute_plugin_action_in_dirs(
            &flood_script,
            "flood",
            std::slice::from_ref(&dir),
            Duration::from_secs(2),
        );
        assert!(flood_start.elapsed() < Duration::from_secs(1));
        if let Ok(text) = flood_res {
            assert!(
                text.len() <= MAX_PLUGIN_STDOUT_BYTES,
                "stdout exceeded cap: {}",
                text.len()
            );
        }

        // Regression for SL-H1: infinite-stdout plugin must NOT live-lock drain loop
        // past timeout or output limit.
        let inf_script = dir.join("infinite_stdout.sh");
        std::fs::write(
            &inf_script,
            "#!/bin/sh\nwhile :; do printf 'AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\\n'; done\n",
        )
        .expect("write infinite stdout plugin");
        std::fs::set_permissions(&inf_script, std::fs::Permissions::from_mode(0o755))
            .expect("chmod");

        let inf_start = Instant::now();
        let inf_res = execute_plugin_action_in_dirs(
            &inf_script,
            "inf",
            std::slice::from_ref(&dir),
            Duration::from_millis(120),
        );
        assert!(inf_res.is_err(), "infinite-stdout plugin must be terminated");
        assert!(
            inf_start.elapsed() < Duration::from_millis(800),
            "infinite-stdout plugin took too long to terminate: {:?}",
            inf_start.elapsed()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
