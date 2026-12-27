// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Native RenkuOS BFS `BQuery` bridge with bounded hit caps and cancellation.

use crate::query_filter::{FileKindFilter, MetadataKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Hard cap on sanitized query characters to keep BFS predicates compact even
/// if the user pastes a multi-kilobyte clipboard buffer.
pub const MAX_BFS_QUERY_CHARS: usize = 64;

/// Converts an ASCII query fragment into a BFS case-insensitive glob pattern
/// (e.g. `readme` -> `[rR][eE][aA][dD][mM][eE]`) while keeping non-ASCII letters
/// and safe punctuation intact, bounded to `MAX_BFS_QUERY_CHARS`.
pub fn sanitize_bfs_glob_ci(term: &str) -> String {
    let mut out = String::with_capacity(term.len().min(MAX_BFS_QUERY_CHARS) * 4);
    let mut emitted = 0usize;
    for ch in term.trim().chars() {
        if emitted >= MAX_BFS_QUERY_CHARS {
            break;
        }
        if ch.is_ascii_alphabetic() {
            let lo = ch.to_ascii_lowercase();
            let hi = ch.to_ascii_uppercase();
            out.push('[');
            out.push(lo);
            out.push(hi);
            out.push(']');
            emitted += 1;
        } else if ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.' | ' ' | '@') {
            out.push(ch);
            emitted += 1;
        }
    }
    out
}

/// Sanitizes a user query token and builds a safe, case-insensitive BFS
/// `name == "*...*"` predicate. Returns `None` if fewer than 2 valid characters remain.
pub fn build_bfs_name_predicate(query: &str) -> Option<String> {
    let valid_chars = query
        .trim()
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ' '))
        .count();
    if valid_chars < 2 {
        return None;
    }
    let ci = sanitize_bfs_glob_ci(query);
    Some(format!("name == \"*{ci}*\""))
}

/// Builds a case-insensitive BFS extension predicate (`name == "*.[pP][dD][fF]"`).
pub fn build_bfs_ext_predicate(ext: &str) -> Option<String> {
    let clean = ext.trim().trim_start_matches('.');
    if clean.is_empty() || !clean.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let ci = sanitize_bfs_glob_ci(clean);
    Some(format!("name == \"*.{ci}\""))
}

/// Builds native indexed BFS attribute predicates for People contacts, Mail,
/// and Media files using the attributes indexed on RenkuOS `/boot` (`META:*`,
/// `MAIL:*`, `Audio:*`, `Media:*`).
pub fn build_bfs_metadata_predicates(
    term: &str,
    kind_filter: Option<FileKindFilter>,
) -> Vec<(MetadataKind, String)> {
    let valid_chars = term
        .trim()
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ' ' | '@'))
        .count();
    let ci = sanitize_bfs_glob_ci(term);
    let mut preds = Vec::new();

    match kind_filter {
        Some(FileKindFilter::Contact) => {
            if valid_chars >= 2 {
                preds.push((
                    MetadataKind::Contact,
                    format!(
                        "(META:name == \"*{ci}*\" || META:email == \"*{ci}*\" || META:company == \"*{ci}*\")"
                    ),
                ));
            } else {
                preds.push((MetadataKind::Contact, "META:name == \"*\"".to_string()));
            }
        }
        Some(FileKindFilter::Mail) => {
            if valid_chars >= 2 {
                preds.push((
                    MetadataKind::Mail,
                    format!("(MAIL:subject == \"*{ci}*\" || MAIL:from == \"*{ci}*\")"),
                ));
            } else {
                preds.push((MetadataKind::Mail, "MAIL:subject == \"*\"".to_string()));
            }
        }
        Some(FileKindFilter::Audio | FileKindFilter::Video) if valid_chars >= 2 => {
            preds.push((
                MetadataKind::Media,
                format!(
                    "(Audio:Artist == \"*{ci}*\" || Audio:Album == \"*{ci}*\" || Media:Title == \"*{ci}*\")"
                ),
            ));
        }
        None if valid_chars >= 2 => {
            preds.push((
                MetadataKind::Contact,
                format!(
                    "(META:name == \"*{ci}*\" || META:email == \"*{ci}*\" || META:company == \"*{ci}*\")"
                ),
            ));
            preds.push((
                MetadataKind::Mail,
                format!("(MAIL:subject == \"*{ci}*\" || MAIL:from == \"*{ci}*\")"),
            ));
            preds.push((
                MetadataKind::Media,
                format!(
                    "(Audio:Artist == \"*{ci}*\" || Audio:Album == \"*{ci}*\" || Media:Title == \"*{ci}*\")"
                ),
            ));
        }
        _ => {}
    }

    preds
}

#[cfg(target_os = "haiku")]
mod sys {
    use std::ffi::{CStr, CString};
    use std::os::raw::{c_char, c_void};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};

    type HitCallback = unsafe extern "C" fn(path: *const c_char, user_data: *mut c_void) -> i32;

    unsafe extern "C" {
        fn renku_bfs_query_paths(
            predicate: *const c_char,
            max_hits: u32,
            cb: HitCallback,
            user_data: *mut c_void,
        ) -> i32;
        pub(super) fn renku_bfs_read_attr_string(
            path: *const c_char,
            attr_name: *const c_char,
            out_buf: *mut c_char,
            out_cap: u32,
        ) -> i32;
    }

    struct CollectCtx<'a> {
        out: Vec<PathBuf>,
        limit: usize,
        cancel: &'a AtomicBool,
    }

    unsafe extern "C" fn on_hit(path: *const c_char, user_data: *mut c_void) -> i32 {
        if path.is_null() || user_data.is_null() {
            return 0;
        }
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // SAFETY: `user_data` points to `CollectCtx` on the caller stack for the
            // duration of the synchronous `renku_bfs_query_paths` call.
            let ctx = unsafe { &mut *(user_data as *mut CollectCtx<'_>) };
            if ctx.cancel.load(Ordering::Acquire) || ctx.out.len() >= ctx.limit {
                return 0;
            }
            // SAFETY: `path` is a valid NUL-terminated C string from `BPath::Path()`.
            let s = unsafe { CStr::from_ptr(path) }.to_string_lossy();
            ctx.out.push(PathBuf::from(s.into_owned()));
            if ctx.out.len() >= ctx.limit || ctx.cancel.load(Ordering::Acquire) {
                0
            } else {
                1
            }
        }))
        .unwrap_or(0)
    }

    pub fn query_native(predicate: &str, max_hits: usize, cancel: &AtomicBool) -> Vec<PathBuf> {
        if max_hits == 0 || cancel.load(Ordering::Acquire) {
            return Vec::new();
        }
        let Ok(c_pred) = CString::new(predicate) else {
            return Vec::new();
        };
        let capped = max_hits.min(u32::MAX as usize);
        let mut ctx = CollectCtx {
            out: Vec::with_capacity(capped.min(64)),
            limit: capped,
            cancel,
        };
        // SAFETY: `c_pred` and `ctx` remain valid for the entire synchronous call.
        unsafe {
            renku_bfs_query_paths(
                c_pred.as_ptr(),
                capped as u32,
                on_hit,
                (&mut ctx as *mut CollectCtx<'_>).cast::<c_void>(),
            );
        }
        ctx.out
    }
}

/// Runs a bounded, cancellable native BFS `BQuery` across all mounted queryable
/// RenkuOS volumes. Returns empty on non-Haiku hosts.
pub fn query_bfs_paths(predicate: &str, max_hits: usize, cancel: &AtomicBool) -> Vec<PathBuf> {
    if cancel.load(Ordering::Acquire) || max_hits == 0 {
        return Vec::new();
    }
    #[cfg(target_os = "haiku")]
    {
        sys::query_native(predicate, max_hits, cancel)
    }
    #[cfg(not(target_os = "haiku"))]
    {
        let _ = predicate;
        Vec::new()
    }
}

/// Reads a UTF-8 BFS string attribute (e.g. `META:name`, `MAIL:subject`,
/// `Audio:Artist`) from `path` via `BNode::ReadAttrString`.
pub fn read_bfs_attr_string(path: &Path, attr_name: &str) -> Option<String> {
    #[cfg(target_os = "haiku")]
    {
        use std::ffi::CString;
        use std::os::raw::c_char;
        use std::os::unix::ffi::OsStrExt;
        let c_path = CString::new(path.as_os_str().as_bytes()).ok()?;
        let c_attr = CString::new(attr_name).ok()?;
        let mut buf = [0u8; 256];
        // SAFETY: `c_path`, `c_attr`, and `buf` are valid for the duration of the call.
        let rc = unsafe {
            sys::renku_bfs_read_attr_string(
                c_path.as_ptr(),
                c_attr.as_ptr(),
                buf.as_mut_ptr().cast::<c_char>(),
                buf.len() as u32,
            )
        };
        if rc == 0 {
            let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
            let s = String::from_utf8_lossy(&buf[..end]).trim().to_string();
            if !s.is_empty() {
                return Some(s);
            }
        }
        None
    }
    #[cfg(not(target_os = "haiku"))]
    {
        let _ = (path, attr_name);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_case_insensitive_bfs_name_ext_and_metadata_predicates() {
        assert_eq!(build_bfs_name_predicate("a"), None);
        assert_eq!(
            build_bfs_name_predicate("Readme\"*"),
            Some("name == \"*[rR][eE][aA][dD][mM][eE]*\"".to_string())
        );
        assert_eq!(
            build_bfs_ext_predicate(".pdf"),
            Some("name == \"*.[pP][dD][fF]\"".to_string())
        );
        assert_eq!(build_bfs_ext_predicate(".."), None);

        let all = build_bfs_metadata_predicates("alice", None);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].0, MetadataKind::Contact);
        assert!(all[0].1.contains("META:name"));
        assert!(all[0].1.contains("[aA][lL][iI][cC][eE]"));
        assert_eq!(all[1].0, MetadataKind::Mail);
        assert!(all[1].1.contains("MAIL:subject"));
        assert_eq!(all[2].0, MetadataKind::Media);
        assert!(all[2].1.contains("Audio:Artist"));

        let contact_wild = build_bfs_metadata_predicates("", Some(FileKindFilter::Contact));
        assert_eq!(contact_wild, vec![(MetadataKind::Contact, "META:name == \"*\"".to_string())]);
    }

    #[test]
    fn sanitize_bfs_glob_ci_caps_long_input_at_64_chars() {
        let huge = "a".repeat(500);
        let out = sanitize_bfs_glob_ci(&huge);
        assert_eq!(out.len(), 64 * 4, "expected 64 capped ASCII chars -> 256 bytes");
    }
}
