// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Pure, testable animation helpers and selection-change tracking for
//! RenkuSpotLight's interactive appear transition, result row selection fade,
//! and inline preview cross-fade.

#![forbid(unsafe_code)]

use crate::providers::{ResultAction, SearchResult};
use renku_kit::animation::{Curve, KeyframeTimeline, ms};
use std::time::Duration;

/// Vertical travel (in px) for the launcher's interactive appear glide.
pub const SPOTLIGHT_APPEAR_OFFSET_Y: f32 = 10.0;
/// Duration (in ms) for the launcher's interactive appear glide.
pub const SPOTLIGHT_APPEAR_MS: u64 = 160;
/// Duration (in ms) for the result row selection highlight background fade.
pub const SPOTLIGHT_ROW_FADE_MS: u64 = 110;
/// Horizontal glide (in px) when switching the inline preview pane to a new item.
pub const SPOTLIGHT_PREVIEW_OFFSET_X: f32 = 6.0;
/// Duration (in ms) for the inline preview pane cross-fade + glide.
pub const SPOTLIGHT_PREVIEW_SWITCH_MS: u64 = 130;
/// Duration (in ms) for status feedback banners ("Copied: …") appearing.
pub const SPOTLIGHT_FEEDBACK_APPEAR_MS: u64 = 140;

/// Produces a stable identity key for a [`SearchResult`] so the inline preview
/// cross-fade only retriggers when the selected item actually changes (not on
/// every keystroke where the top hit remains identical).
pub fn result_selection_key(item: &SearchResult) -> String {
    match &item.action {
        ResultAction::OpenPath(path) => format!("path:{}", path.display()),
        ResultAction::CopyValue(val) => format!("copy:{val}"),
        ResultAction::SystemCommand(cmd) => format!("sys:{cmd:?}"),
        ResultAction::OpenUrl(url) => format!("url:{url}"),
        ResultAction::ShellCommand(cmd) => format!("sh:{cmd}"),
        ResultAction::PluginExecute { plugin, action_id } => {
            format!("plugin:{}\0{action_id}", plugin.display())
        }
    }
}

/// Packs `(results_epoch, row_idx)` into a unique `u64` GPUI `ElementId`
/// suffix so replacing or asynchronously merging `results` starts fresh row
/// states instead of flashing stale highlights onto unrelated items.
#[inline]
pub const fn row_anim_key(results_epoch: u64, row_idx: usize) -> u64 {
    (results_epoch << 32) | ((row_idx as u64) & 0xFFFF_FFFF)
}

/// Tracks the currently previewed item key and increments a monotonic
/// generation counter whenever the selection moves to a different result.
///
/// Generation stays at `0` on the initial mount so the right-hand preview pane
/// never double-animates alongside the launcher's own appear transition.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PreviewSwitchTracker {
    initialized: bool,
    last_key: Option<String>,
    generation: u64,
}

impl PreviewSwitchTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Synchronizes the tracker with the currently selected item key and
    /// returns the current transition generation (`0` until the first actual
    /// selection switch after initial mount).
    pub fn sync(&mut self, key: Option<&str>) -> u64 {
        if !self.initialized {
            self.initialized = true;
            self.last_key = key.map(str::to_string);
            return self.generation;
        }
        if self.last_key.as_deref() != key {
            self.last_key = key.map(str::to_string);
            let next = self.generation.wrapping_add(1);
            self.generation = if next == 0 { 1 } else { next };
        }
        self.generation
    }

    pub const fn generation(&self) -> u64 {
        self.generation
    }
}

/// Keyframe timeline `(opacity, offset_x)` for the right-hand preview pane.
///
/// Rests at `(1.0, 0.0)` before any trigger (initial mount) and transitions
/// `(0.42, +6px) -> (1.0, 0px)` over `130 ms EaseOutCubic` whenever the
/// selected item changes.
pub fn spotlight_preview_switch_timeline() -> KeyframeTimeline<(f32, f32)> {
    KeyframeTimeline::new((1.0_f32, 0.0_f32))
        .then((0.42, SPOTLIGHT_PREVIEW_OFFSET_X), Duration::ZERO, Curve::Linear)
        .then((1.0, 0.0), ms(SPOTLIGHT_PREVIEW_SWITCH_MS), Curve::EaseOutCubic)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::ResultCategory;
    use std::path::PathBuf;

    fn make_result(action: ResultAction) -> SearchResult {
        SearchResult {
            title: "Item".into(),
            subtitle: "Sub".into(),
            category: ResultCategory::Files,
            action,
            score: 100,
            path: None,
            detail_heading: "Item".into(),
            detail_lines: Vec::new(),
            badges: Vec::new(),
            preview_swatch: None,
        }
    }

    #[test]
    fn preview_switch_tracker_skips_initial_mount_and_dedups_identical_hits() {
        let mut tracker = PreviewSwitchTracker::new();
        assert_eq!(tracker.generation(), 0);

        // Initial selection stays at generation 0 (no double-animation on open).
        assert_eq!(tracker.sync(Some("path:/boot/home/a.txt")), 0);
        // Repeating the same top hit while typing does not retrigger.
        assert_eq!(tracker.sync(Some("path:/boot/home/a.txt")), 0);

        // Moving to a different hit advances generation.
        assert_eq!(tracker.sync(Some("path:/boot/home/b.txt")), 1);
        assert_eq!(tracker.sync(Some("path:/boot/home/b.txt")), 1);

        // Switching to empty state (no results) and back advances cleanly.
        assert_eq!(tracker.sync(None), 2);
        assert_eq!(tracker.sync(None), 2);
        assert_eq!(tracker.sync(Some("path:/boot/home/a.txt")), 3);
    }

    #[test]
    fn preview_switch_tracker_never_wraps_generation_back_to_zero() {
        let mut tracker = PreviewSwitchTracker {
            initialized: true,
            last_key: Some("a".into()),
            generation: u64::MAX,
        };
        assert_eq!(tracker.sync(Some("b")), 1);
    }

    #[test]
    fn result_selection_key_distinguishes_distinct_actions() {
        let k1 = result_selection_key(&make_result(ResultAction::OpenPath(PathBuf::from(
            "/boot/home/a.pdf",
        ))));
        let k2 = result_selection_key(&make_result(ResultAction::OpenPath(PathBuf::from(
            "/boot/home/b.pdf",
        ))));
        let k3 = result_selection_key(&make_result(ResultAction::CopyValue("42".into())));
        let k4 = result_selection_key(&make_result(ResultAction::PluginExecute {
            plugin: PathBuf::from("/boot/system/notes"),
            action_id: "open".into(),
        }));
        assert_ne!(k1, k2);
        assert_ne!(k1, k3);
        assert_ne!(k3, k4);
    }

    #[test]
    fn preview_switch_timeline_rests_static_and_glides_cleanly_on_trigger() {
        let tl = spotlight_preview_switch_timeline();
        assert_eq!(tl.start_value(), (1.0, 0.0));
        assert_eq!(tl.end_value(), (1.0, 0.0));
        assert_eq!(tl.total_duration(), ms(SPOTLIGHT_PREVIEW_SWITCH_MS));

        let (a0, dx0) = tl.sample(Duration::ZERO);
        assert!((a0 - 0.42).abs() < 1e-4, "expected 0.42 at t=0, got {a0}");
        assert!(
            (dx0 - SPOTLIGHT_PREVIEW_OFFSET_X).abs() < 1e-4,
            "expected {} at t=0, got {dx0}",
            SPOTLIGHT_PREVIEW_OFFSET_X
        );

        let (a_mid, dx_mid) = tl.sample(ms(SPOTLIGHT_PREVIEW_SWITCH_MS / 2));
        assert!(a_mid > 0.42 && a_mid < 1.0);
        assert!(dx_mid > 0.0 && dx_mid < SPOTLIGHT_PREVIEW_OFFSET_X);

        let (a_end, dx_end) = tl.sample(ms(SPOTLIGHT_PREVIEW_SWITCH_MS));
        assert!((a_end - 1.0).abs() < 1e-4);
        assert!(dx_end.abs() < 1e-4);
    }

    #[test]
    fn row_anim_key_separates_result_epochs_and_indices() {
        assert_ne!(row_anim_key(0, 0), row_anim_key(0, 1));
        assert_ne!(row_anim_key(0, 3), row_anim_key(1, 3));
        assert_ne!(row_anim_key(1, 0), row_anim_key(2, 0));
    }
}
