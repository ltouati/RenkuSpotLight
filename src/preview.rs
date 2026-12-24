// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Bounded file preview loader for RenkuOS Spotlight.

use std::fs::File;
use std::io::Read;
use std::path::Path;

pub const MAX_PREVIEW_BYTES: usize = 8 * 1024;
const MAX_PREVIEW_LINES: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilePreview {
    pub title: String,
    pub path: String,
    pub size_label: String,
    pub kind_label: String,
    pub lines: Vec<String>,
    pub truncated: bool,
}

pub fn load_file_preview(path: &Path) -> Option<FilePreview> {
    let meta = std::fs::metadata(path).ok()?;
    let title = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    let path_str = path.display().to_string();

    if meta.is_dir() {
        let mut entries = Vec::new();
        if let Ok(rd) = std::fs::read_dir(path) {
            for entry in rd.flatten().take(MAX_PREVIEW_LINES) {
                entries.push(format!("- {}", entry.file_name().to_string_lossy()));
            }
        }
        return Some(FilePreview {
            title,
            path: path_str,
            size_label: format!("{} items", entries.len()),
            kind_label: "Folder".to_string(),
            lines: entries,
            truncated: false,
        });
    }

    let size_bytes = meta.len();
    let kind_label = classify_extension(path);
    let mut file = File::open(path).ok()?;
    let mut buf = vec![0u8; MAX_PREVIEW_BYTES];
    let n = file.read(&mut buf).ok()?;
    buf.truncate(n);

    let truncated = size_bytes > MAX_PREVIEW_BYTES as u64;
    let is_binary = buf.iter().take(512).any(|&b| b == 0);
    let lines = if is_binary {
        vec![format!("Binary file ({})", format_byte_size(size_bytes))]
    } else {
        let text = String::from_utf8_lossy(&buf);
        text.lines()
            .take(MAX_PREVIEW_LINES)
            .map(|l| l.chars().take(120).collect())
            .collect()
    };

    Some(FilePreview {
        title,
        path: path_str,
        size_label: format_byte_size(size_bytes),
        kind_label,
        lines,
        truncated,
    })
}

pub fn format_byte_size(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.1} GiB", b / GIB)
    } else if b >= MIB {
        format!("{:.1} MiB", b / MIB)
    } else if b >= KIB {
        format!("{:.1} KiB", b / KIB)
    } else {
        format!("{} B", bytes)
    }
}

fn classify_extension(path: &Path) -> String {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("md") => "Markdown".to_string(),
        Some("rs") => "Rust Source".to_string(),
        Some("c" | "cpp" | "h" | "hpp") => "C/C++ Source".to_string(),
        Some("txt" | "log") => "Plain Text".to_string(),
        Some("toml" | "json" | "yaml" | "yml") => "Config".to_string(),
        Some("pdf") => "PDF Document".to_string(),
        Some("png" | "jpg" | "jpeg" | "webp" | "svg") => "Image".to_string(),
        _ => "File".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn formats_iec_sizes_cleanly() {
        assert_eq!(format_byte_size(512), "512 B");
        assert_eq!(format_byte_size(2048), "2.0 KiB");
        assert_eq!(format_byte_size(3 * 1024 * 1024), "3.0 MiB");
    }

    #[test]
    fn caps_large_files_at_max_preview_bytes() {
        let dir = std::env::temp_dir().join("renku_spotlight_preview_test");
        let _ = fs::create_dir_all(&dir);
        let file = dir.join("large_notes.md");
        let payload = "RenkuOS Reverse Venus Architecture\n".repeat(400);
        fs::write(&file, &payload).expect("write temp file");

        let preview = load_file_preview(&file).expect("preview loaded");
        assert_eq!(preview.title, "large_notes.md");
        assert!(preview.truncated);
        assert!(!preview.lines.is_empty());
        assert!(preview.lines[0].contains("RenkuOS Reverse Venus Architecture"));

        let _ = fs::remove_dir_all(&dir);
    }
}
