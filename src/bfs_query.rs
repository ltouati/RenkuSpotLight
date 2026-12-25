// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Native RenkuOS BFS `BQuery` bridge with bounded hit caps and cancellation.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

/// Sanitizes a user query token and builds a safe BFS `name == "*...*"`
/// predicate. Returns `None` if fewer than 2 valid characters remain.
pub fn build_bfs_name_predicate(query: &str) -> Option<String> {
    let cleaned: String = query
        .trim()
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ' '))
        .collect();
    if cleaned.len() < 2 {
        return None;
    }
    Some(format!("name == \"*{cleaned}*\""))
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
        // SAFETY: `user_data` points to `CollectCtx` on the caller stack for the
        // duration of the synchronous `renku_bfs_query_paths` call.
        let ctx = unsafe { &mut *(user_data as *mut CollectCtx<'_>) };
        if ctx.cancel.load(Ordering::Relaxed) || ctx.out.len() >= ctx.limit {
            return 0;
        }
        // SAFETY: `path` is a valid NUL-terminated C string from `BPath::Path()`.
        let s = unsafe { CStr::from_ptr(path) }.to_string_lossy();
        ctx.out.push(PathBuf::from(s.into_owned()));
        if ctx.out.len() >= ctx.limit || ctx.cancel.load(Ordering::Relaxed) {
            0
        } else {
            1
        }
    }

    pub fn query_native(predicate: &str, max_hits: usize, cancel: &AtomicBool) -> Vec<PathBuf> {
        if max_hits == 0 || cancel.load(Ordering::Relaxed) {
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
    if cancel.load(Ordering::Relaxed) || max_hits == 0 {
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
