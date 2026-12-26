// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Structured Spotlight query parser for `kind:`, `ext:`, and `in:` filters.

use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKindFilter {
    Pdf,
    Image,
    Audio,
    Video,
    Code,
    Document,
    Folder,
    Contact,
    Mail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetadataKind {
    Contact,
    Mail,
    Media,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParsedQuery {
    pub text: String,
    pub kind: Option<FileKindFilter>,
    pub ext: Option<String>,
    pub in_path: Option<String>,
}

impl ParsedQuery {
    pub fn parse(raw: &str) -> Self {
        let mut text_parts = Vec::new();
        let mut kind = None;
        let mut ext = None;
        let mut in_path = None;

        for token in raw.split_whitespace() {
            if let Some(val) = strip_prefix_ignore_ascii_case(token, "kind:")
                && let Some(parsed_kind) = parse_kind_value(val)
            {
                kind = Some(parsed_kind);
                continue;
            }
            if let Some(val) = strip_prefix_ignore_ascii_case(token, "ext:") {
                let clean = val.trim_start_matches('.').to_ascii_lowercase();
                if !clean.is_empty() && clean.chars().all(|c| c.is_ascii_alphanumeric()) {
                    ext = Some(clean);
                    continue;
                }
            }
            if let Some(val) = strip_prefix_ignore_ascii_case(token, "in:") {
                let clean = val.trim().trim_matches('"');
                if !clean.is_empty() {
                    in_path = Some(clean.to_ascii_lowercase());
                    continue;
                }
            }
            text_parts.push(token);
        }

        Self {
            text: text_parts.join(" "),
            kind,
            ext,
            in_path,
        }
    }

    pub fn has_filters(&self) -> bool {
        self.kind.is_some() || self.ext.is_some() || self.in_path.is_some()
    }

    /// Returns whether a filesystem path matches all active `kind:`, `ext:`, and `in:` filters.
    pub fn matches_path(&self, path: &Path, is_dir: bool) -> bool {
        if let Some(ref in_frag) = self.in_path {
            let parent = path
                .parent()
                .map(|p| p.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if !parent.contains(in_frag.as_str()) {
                return false;
            }
        }

        let file_ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase());

        if let Some(ref req_ext) = self.ext
            && (is_dir || file_ext.as_deref() != Some(req_ext.as_str()))
        {
            return false;
        }

        if let Some(kind) = self.kind {
            match kind {
                FileKindFilter::Folder => return is_dir,
                FileKindFilter::Contact | FileKindFilter::Mail => return false,
                _ => {
                    if is_dir {
                        return false;
                    }
                    let Some(ext_s) = file_ext.as_deref() else {
                        return false;
                    };
                    if !kind.matches_extension(ext_s) {
                        return false;
                    }
                }
            }
        }

        true
    }

    /// Returns whether a BFS metadata item (`Contact`, `Mail`, `Media`) is allowed by active filters.
    pub fn matches_metadata(&self, meta_kind: MetadataKind, path: &Path) -> bool {
        if let Some(ref in_frag) = self.in_path {
            let parent = path
                .parent()
                .map(|p| p.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if !parent.contains(in_frag.as_str()) {
                return false;
            }
        }
        if let Some(ref req_ext) = self.ext {
            let file_ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase());
            if file_ext.as_deref() != Some(req_ext.as_str()) {
                return false;
            }
        }
        match self.kind {
            None => true,
            Some(FileKindFilter::Contact) => meta_kind == MetadataKind::Contact,
            Some(FileKindFilter::Mail) => meta_kind == MetadataKind::Mail,
            Some(FileKindFilter::Audio | FileKindFilter::Video) => meta_kind == MetadataKind::Media,
            Some(_) => false,
        }
    }

    /// Returns candidate extensions to seed a BFS name query when the user typed
    /// only `kind:<x>` or `ext:<x>` without a filename fragment.
    pub fn seed_extensions(&self) -> Vec<&str> {
        if let Some(ref e) = self.ext {
            return vec![e.as_str()];
        }
        match self.kind {
            Some(FileKindFilter::Pdf) => vec!["pdf"],
            Some(FileKindFilter::Image) => {
                vec!["png", "jpg", "jpeg", "webp", "gif", "svg", "heic", "avif", "jxl"]
            }
            Some(FileKindFilter::Audio) => vec!["mp3", "flac", "wav", "ogg", "opus", "m4a"],
            Some(FileKindFilter::Video) => vec!["mp4", "mkv", "webm", "mov"],
            Some(FileKindFilter::Code) => {
                vec!["rs", "cpp", "c", "h", "py", "js", "ts", "sh", "toml", "json"]
            }
            Some(FileKindFilter::Document) => vec!["md", "txt", "pdf", "csv", "tsv"],
            _ => Vec::new(),
        }
    }
}

impl FileKindFilter {
    pub fn matches_extension(self, ext_lower: &str) -> bool {
        match self {
            FileKindFilter::Pdf => ext_lower == "pdf",
            FileKindFilter::Image => matches!(
                ext_lower,
                "png"
                    | "jpg"
                    | "jpeg"
                    | "webp"
                    | "gif"
                    | "svg"
                    | "svgz"
                    | "bmp"
                    | "tif"
                    | "tiff"
                    | "heic"
                    | "heif"
                    | "avif"
                    | "jxl"
                    | "psd"
                    | "raw"
                    | "dng"
                    | "cr2"
                    | "nef"
                    | "arw"
                    | "hvif"
                    | "ico"
            ),
            FileKindFilter::Audio => matches!(
                ext_lower,
                "mp3" | "flac" | "wav" | "ogg" | "opus" | "m4a" | "aac" | "aiff" | "mid" | "midi"
            ),
            FileKindFilter::Video => {
                matches!(ext_lower, "mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v" | "ogv")
            }
            FileKindFilter::Code => matches!(
                ext_lower,
                "rs" | "c"
                    | "h"
                    | "cc"
                    | "cpp"
                    | "cxx"
                    | "hpp"
                    | "py"
                    | "js"
                    | "mjs"
                    | "ts"
                    | "tsx"
                    | "jsx"
                    | "go"
                    | "sh"
                    | "bash"
                    | "zsh"
                    | "toml"
                    | "yaml"
                    | "yml"
                    | "json"
                    | "xml"
                    | "html"
                    | "css"
                    | "sql"
                    | "lua"
                    | "rb"
                    | "java"
                    | "kt"
                    | "swift"
                    | "zig"
                    | "md"
                    | "rdef"
                    | "catkeys"
            ),
            FileKindFilter::Document => matches!(
                ext_lower,
                "md" | "txt" | "pdf" | "rtf" | "csv" | "tsv" | "html" | "odt" | "docx"
            ),
            FileKindFilter::Folder | FileKindFilter::Contact | FileKindFilter::Mail => false,
        }
    }
}

fn parse_kind_value(val: &str) -> Option<FileKindFilter> {
    match val.to_ascii_lowercase().as_str() {
        "pdf" => Some(FileKindFilter::Pdf),
        "image" | "images" | "img" | "photo" | "photos" => Some(FileKindFilter::Image),
        "audio" | "music" | "sound" => Some(FileKindFilter::Audio),
        "video" | "videos" | "movie" | "movies" => Some(FileKindFilter::Video),
        "code" | "src" | "source" => Some(FileKindFilter::Code),
        "doc" | "docs" | "document" | "documents" => Some(FileKindFilter::Document),
        "folder" | "folders" | "dir" | "directory" => Some(FileKindFilter::Folder),
        "contact" | "contacts" | "people" | "person" => Some(FileKindFilter::Contact),
        "mail" | "email" | "emails" => Some(FileKindFilter::Mail),
        _ => None,
    }
}

fn strip_prefix_ignore_ascii_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_kind_ext_and_in_filters_with_free_text() {
        let q = ParsedQuery::parse("kind:PDF in:Desktop tracemonkey");
        assert!(q.has_filters());
        assert_eq!(q.kind, Some(FileKindFilter::Pdf));
        assert_eq!(q.in_path.as_deref(), Some("desktop"));
        assert_eq!(q.text, "tracemonkey");

        let e = ParsedQuery::parse("ext:.RS highlighter");
        assert_eq!(e.ext.as_deref(), Some("rs"));
        assert_eq!(e.text, "highlighter");

        let plain = ParsedQuery::parse("Terminal");
        assert!(!plain.has_filters());
        assert_eq!(plain.text, "Terminal");
    }

    #[test]
    fn matches_paths_and_metadata_accurately() {
        let pdf_desk = ParsedQuery::parse("kind:pdf in:Desktop");
        assert!(pdf_desk.matches_path(Path::new("/boot/home/Desktop/report.PDF"), false));
        assert!(!pdf_desk.matches_path(Path::new("/boot/home/Documents/report.pdf"), false));
        assert!(!pdf_desk.matches_path(Path::new("/boot/home/Desktop/photo.png"), false));

        let folder_q = ParsedQuery::parse("kind:folder");
        assert!(folder_q.matches_path(Path::new("/boot/home/Desktop/Projects"), true));
        assert!(!folder_q.matches_path(Path::new("/boot/home/Desktop/notes.md"), false));

        let contact_q = ParsedQuery::parse("kind:contact alice");
        assert!(contact_q.matches_metadata(
            MetadataKind::Contact,
            Path::new("/boot/home/people/Alice")
        ));
        assert!(!contact_q.matches_metadata(
            MetadataKind::Mail,
            Path::new("/boot/home/mail/in/1")
        ));
        assert!(!contact_q.matches_path(Path::new("/boot/home/people/Alice"), false));

        let ext_only = ParsedQuery::parse("ext:rs");
        assert_eq!(ext_only.seed_extensions(), vec!["rs"]);
        assert!(ext_only.matches_path(Path::new("/boot/home/main.rs"), false));
        assert!(!ext_only.matches_path(Path::new("/boot/home/main.cpp"), false));
    }
}
