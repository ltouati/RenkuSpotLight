// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Policy, shortcut, debounce, and pop-out helpers for integrating
//! `RenkuQuickLook` into `RenkuSpotLight`.

use crate::providers::{ResultAction, ResultCategory, SearchResult};
use std::path::Path;
use std::time::Duration;

/// Installed path to the standalone `RenkuQuickLook` binary on RenkuOS.
pub const QUICKLOOK_BINARY_PATH: &str = "/boot/system/apps/RenkuQuickLook";
/// Typing debounce delay before launching background Quick Look decodes so
/// rapid keystrokes never thrash heavy PDF/RAW decoders.
pub const TYPING_DEBOUNCE_DELAY: Duration = Duration::from_millis(90);
/// Hard RAM budget for Spotlight's embedded Quick Look LRU preview cache (16 MiB).
pub const SPOTLIGHT_PREFETCH_BYTES: usize = 16 * 1024 * 1024;

pub fn is_quicklook_previewable(item: &SearchResult) -> bool {
    matches!(item.action, ResultAction::OpenPath(_))
        && item.category != ResultCategory::Applications
        && !item
            .badges
            .iter()
            .any(|b| b == "Application" || b == "Settings" || b == "Running")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EscapeOutcome {
    CancelConfirmation,
    ClearQuery,
    CloseWindow,
}

/// Two-stage Escape policy:
/// 1. If a destructive confirmation is armed -> cancel confirmation only.
/// 2. Else if the search query is non-empty -> clear query only.
/// 3. Else -> close Spotlight.
pub fn resolve_escape_action(has_armed_confirmation: bool, query_non_empty: bool) -> EscapeOutcome {
    if has_armed_confirmation {
        EscapeOutcome::CancelConfirmation
    } else if query_non_empty {
        EscapeOutcome::ClearQuery
    } else {
        EscapeOutcome::CloseWindow
    }
}

/// Returns the singular or plural localization catalog key for the result counter.
pub fn result_count_catalog_key(count: usize) -> &'static str {
    if count == 1 { "result" } else { "results" }
}

pub fn quicklook_popout_args(path: &Path, pdf_page_zero_based: usize) -> Vec<String> {
    let path_str = path.to_string_lossy().into_owned();
    if pdf_page_zero_based > 0 {
        vec![
            "--page".to_string(),
            (pdf_page_zero_based + 1).to_string(),
            path_str,
        ]
    } else {
        vec![path_str]
    }
}

pub fn is_quicklook_popout_shortcut(
    key: &str,
    shift: bool,
    alt: bool,
    ctrl: bool,
    platform: bool,
) -> bool {
    if key == "space" && shift && !alt && !ctrl && !platform {
        return true;
    }
    key.eq_ignore_ascii_case("y") && (alt || platform) && !ctrl
}

pub fn should_request_spotlight_frame(is_animated: bool, show_loading: bool) -> bool {
    is_animated || show_loading
}

pub fn preview_debounce_for_trigger(from_typing: bool) -> Duration {
    if from_typing {
        TYPING_DEBOUNCE_DELAY
    } else {
        Duration::ZERO
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn sample_result(category: ResultCategory, action: ResultAction) -> SearchResult {
        SearchResult {
            title: "item".to_string(),
            subtitle: "/tmp/item".to_string(),
            category,
            score: 100,
            path: match &action {
                ResultAction::OpenPath(p) => Some(p.clone()),
                _ => None,
            },
            preview_swatch: None,
            detail_heading: "item".to_string(),
            detail_lines: Vec::new(),
            badges: Vec::new(),
            action,
        }
    }

    #[test]
    fn quicklook_previewable_matches_files_and_plugin_paths_but_not_applications() {
        let file = sample_result(
            ResultCategory::Files,
            ResultAction::OpenPath(PathBuf::from("/boot/home/Desktop/report.pdf")),
        );
        let plugin_file = sample_result(
            ResultCategory::Plugins,
            ResultAction::OpenPath(PathBuf::from("/boot/home/Desktop/notes.md")),
        );
        let app = sample_result(
            ResultCategory::Applications,
            ResultAction::OpenPath(PathBuf::from("/boot/system/apps/AboutSystem")),
        );
        let calc = sample_result(
            ResultCategory::Calculator,
            ResultAction::CopyValue("42".to_string()),
        );
        let sys_action = sample_result(
            ResultCategory::Actions,
            ResultAction::SystemCommand("toggle-theme"),
        );

        assert!(is_quicklook_previewable(&file));
        assert!(is_quicklook_previewable(&plugin_file));
        assert!(!is_quicklook_previewable(&app));
        assert!(!is_quicklook_previewable(&calc));
        assert!(!is_quicklook_previewable(&sys_action));

        let mut recent_app = sample_result(
            ResultCategory::Recent,
            ResultAction::OpenPath(PathBuf::from("/boot/system/apps/Terminal")),
        );
        recent_app.badges = vec!["Application".to_string()];
        assert!(!is_quicklook_previewable(&recent_app));

        let recent_file = sample_result(
            ResultCategory::Recent,
            ResultAction::OpenPath(PathBuf::from("/boot/home/Desktop/notes.md")),
        );
        assert!(is_quicklook_previewable(&recent_file));
    }

    #[test]
    fn two_stage_escape_and_result_count_pluralization_work() {
        assert_eq!(
            resolve_escape_action(true, true),
            EscapeOutcome::CancelConfirmation
        );
        assert_eq!(
            resolve_escape_action(true, false),
            EscapeOutcome::CancelConfirmation
        );
        assert_eq!(resolve_escape_action(false, true), EscapeOutcome::ClearQuery);
        assert_eq!(
            resolve_escape_action(false, false),
            EscapeOutcome::CloseWindow
        );

        assert_eq!(result_count_catalog_key(0), "results");
        assert_eq!(result_count_catalog_key(1), "result");
        assert_eq!(result_count_catalog_key(2), "results");
    }

    #[test]
    fn popout_args_preserve_nonzero_pdf_page_as_one_indexed_flag() {
        let p = Path::new("/boot/home/Desktop/tracemonkey.pdf");
        assert_eq!(
            quicklook_popout_args(p, 0),
            vec!["/boot/home/Desktop/tracemonkey.pdf".to_string()]
        );
        assert_eq!(
            quicklook_popout_args(p, 3),
            vec![
                "--page".to_string(),
                "4".to_string(),
                "/boot/home/Desktop/tracemonkey.pdf".to_string()
            ]
        );
    }

    #[test]
    fn popout_shortcut_matches_shift_space_and_alt_y_without_hijacking_plain_space() {
        assert!(is_quicklook_popout_shortcut("space", true, false, false, false));
        assert!(is_quicklook_popout_shortcut("y", false, true, false, false));
        assert!(is_quicklook_popout_shortcut("Y", false, false, false, true));

        // Plain space must still type a space in the search box!
        assert!(!is_quicklook_popout_shortcut("space", false, false, false, false));
        // Alt+Space belongs to global Spotlight toggle.
        assert!(!is_quicklook_popout_shortcut("space", false, true, false, false));
        assert!(!is_quicklook_popout_shortcut("space", true, true, false, false));
        // Plain 'y' or Ctrl+Y must not pop out.
        assert!(!is_quicklook_popout_shortcut("y", false, false, false, false));
        assert!(!is_quicklook_popout_shortcut("y", false, false, true, false));
    }

    #[test]
    fn demand_driven_frame_and_debounce_policies_keep_idle_cpu_at_zero() {
        assert!(!should_request_spotlight_frame(false, false));
        assert!(should_request_spotlight_frame(true, false));
        assert!(should_request_spotlight_frame(false, true));
        assert!(should_request_spotlight_frame(true, true));

        assert_eq!(preview_debounce_for_trigger(true), TYPING_DEBOUNCE_DELAY);
        assert_eq!(preview_debounce_for_trigger(false), Duration::ZERO);
    }
}
