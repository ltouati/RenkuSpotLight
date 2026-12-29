// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Policy, shortcut, debounce, and pop-out helpers for integrating
//! `RenkuQuickLook` into `RenkuSpotLight`.

use crate::providers::{ResultAction, ResultCategory, SearchResult};
use renku_kit::{HaikuTheme, tint_color, wcag_contrast_ratio};
use std::path::Path;
use std::time::Duration;

/// Installed path to the standalone `RenkuQuickLook` binary on RenkuOS.
pub const QUICKLOOK_BINARY_PATH: &str = "/boot/system/apps/QuickLook";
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

/// Returns the catalog key for the primary `[Enter]` action label of `item`.
pub fn primary_action_catalog_key(item: &SearchResult, is_armed: bool) -> &'static str {
    if is_armed {
        return "Confirm";
    }
    let is_running = item.badges.iter().any(|b| b == "Running");
    match item.action {
        ResultAction::OpenPath(_) if is_running => "Switch",
        ResultAction::OpenPath(_) | ResultAction::OpenUrl(_) => "Open",
        ResultAction::CopyValue(_) => "Copy",
        ResultAction::SystemCommand(_)
        | ResultAction::PluginExecute { .. }
        | ResultAction::ShellCommand(_) => "Run",
    }
}

/// Context-aware bottom status-bar keyboard hint visibility and labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FooterHints {
    pub enter_label_key: Option<&'static str>,
    pub show_quicklook: bool,
    pub show_reveal: bool,
    pub esc_label_key: &'static str,
}

/// Computes truthful, context-aware bottom-bar keyboard hints matching the
/// currently selected item, destructive confirmation arming, and query state.
pub fn compute_footer_hints(
    selected: Option<&SearchResult>,
    is_armed: bool,
    query_non_empty: bool,
) -> FooterHints {
    let enter_label_key = selected.map(|item| primary_action_catalog_key(item, is_armed));
    let show_quicklook = !is_armed && selected.is_some_and(is_quicklook_previewable);
    let show_reveal =
        !is_armed && selected.is_some_and(|item| matches!(item.action, ResultAction::OpenPath(_)));
    let esc_label_key = match resolve_escape_action(is_armed, query_non_empty) {
        EscapeOutcome::CancelConfirmation => "Cancel",
        EscapeOutcome::ClearQuery => "Clear",
        EscapeOutcome::CloseWindow => "Close",
    };
    FooterHints {
        enter_label_key,
        show_quicklook,
        show_reveal,
        esc_label_key,
    }
}

/// Formats a result subtitle so long filesystem paths are shortened cleanly
/// with `~/` and a middle ellipsis (`…`) instead of slicing glyphs mid-character.
pub fn format_compact_subtitle(subtitle: &str, max_chars: usize) -> String {
    let home = renku_kit::user_home_dir("/boot/home");
    let home_str = home.to_string_lossy();
    let home_prefix = format!("{home_str}/");
    let normalized = if let Some(rest) = subtitle.strip_prefix(&home_prefix) {
        format!("~/{rest}")
    } else if subtitle == home_str.as_ref() {
        "~".to_string()
    } else if let Some(rest) = subtitle.strip_prefix("/boot/home/") {
        format!("~/{rest}")
    } else if subtitle == "/boot/home" {
        "~".to_string()
    } else {
        subtitle.to_string()
    };

    let limit = max_chars.max(8);
    let chars: Vec<char> = normalized.chars().collect();
    if chars.len() <= limit {
        return normalized;
    }

    let is_path = normalized.starts_with('/') || normalized.starts_with("~/");
    if is_path {
        let keep = limit - 1; // reserve 1 char for '…'
        let head_len = (keep * 2 / 5).max(4);
        let tail_len = keep.saturating_sub(head_len).max(3);
        let head: String = chars[..head_len].iter().collect();
        let tail: String = chars[chars.len().saturating_sub(tail_len)..].iter().collect();
        format!("{head}…{tail}")
    } else {
        let head: String = chars[..limit - 1].iter().collect();
        format!("{}…", head.trim_end())
    }
}

pub fn quicklook_popout_args(path: &Path, pdf_page_zero_based: usize) -> Vec<String> {
    let path_str = path.to_string_lossy().into_owned();
    if pdf_page_zero_based > 0 {
        vec![
            "--page".to_string(),
            (pdf_page_zero_based + 1).to_string(),
            "--".to_string(),
            path_str,
        ]
    } else {
        vec!["--".to_string(), path_str]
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

/// Returns `Some(-1)` for `Alt/Ctrl/Cmd+Left` and `Some(1)` for
/// `Alt/Ctrl/Cmd+Right` (inline Quick Look PDF paging), leaving unmodified
/// Left/Right arrows free for search-bar caret navigation.
pub fn inline_pdf_page_delta(key: &str, alt: bool, ctrl: bool, platform: bool) -> Option<isize> {
    if !(alt || ctrl || platform) {
        return None;
    }
    if key.eq_ignore_ascii_case("left") {
        Some(-1)
    } else if key.eq_ignore_ascii_case("right") {
        Some(1)
    } else {
        None
    }
}

/// Matches `Alt/Ctrl/Cmd+M` for toggling inline Quick Look Markdown/HTML
/// `Source` vs `Preview` mode without hijacking plain `'m'` typing.
pub fn is_inline_source_toggle_shortcut(
    key: &str,
    alt: bool,
    ctrl: bool,
    platform: bool,
) -> bool {
    key.eq_ignore_ascii_case("m") && (alt || ctrl || platform)
}

/// Returns `(background, border, foreground)` `0xRRGGBB` colors for a status
/// or validation error banner that strictly meet WCAG AA (>= 4.5:1) contrast
/// across both Light and Dark themes and every accent preset (including Amber).
pub fn feedback_banner_palette(theme: &HaikuTheme, is_error: bool) -> (u32, u32, u32) {
    if is_error {
        if theme.is_dark() {
            (0x451a1a, 0xef4444, 0xfecaca)
        } else {
            (0xfef2f2, 0xdc2626, 0x991b1b)
        }
    } else if theme.is_dark() {
        let bg = theme.control_bg;
        let fg = if wcag_contrast_ratio(theme.control_text, bg) >= 4.5 {
            theme.control_text
        } else {
            0xf8fafc
        };
        (bg, theme.control_highlight, fg)
    } else {
        let bg = tint_color(theme.control_highlight, 0.14);
        let fg = if wcag_contrast_ratio(theme.panel_text, bg) >= 4.5 {
            theme.panel_text
        } else {
            0x111111
        };
        (bg, theme.control_highlight, fg)
    }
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
            vec!["--".to_string(), "/boot/home/Desktop/tracemonkey.pdf".to_string()]
        );
        assert_eq!(
            quicklook_popout_args(p, 3),
            vec![
                "--page".to_string(),
                "4".to_string(),
                "--".to_string(),
                "/boot/home/Desktop/tracemonkey.pdf".to_string()
            ]
        );
        let dash = Path::new("-flag-looking.pdf");
        assert_eq!(
            quicklook_popout_args(dash, 0),
            vec!["--".to_string(), "-flag-looking.pdf".to_string()]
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

    #[test]
    fn footer_hints_adapt_dynamically_to_selection_armed_and_empty_states() {
        // Zero results with typed query: hide Enter/Reveal, Esc = Clear.
        let empty = compute_footer_hints(None, false, true);
        assert_eq!(empty.enter_label_key, None);
        assert!(!empty.show_quicklook);
        assert!(!empty.show_reveal);
        assert_eq!(empty.esc_label_key, "Clear");

        // Running application: Enter = Switch, Reveal = true, QuickLook = false.
        let mut running_app = sample_result(
            ResultCategory::Applications,
            ResultAction::OpenPath(PathBuf::from("/boot/system/apps/Terminal")),
        );
        running_app.badges.push("Running".to_string());
        let h_run = compute_footer_hints(Some(&running_app), false, false);
        assert_eq!(h_run.enter_label_key, Some("Switch"));
        assert!(!h_run.show_quicklook);
        assert!(h_run.show_reveal);
        assert_eq!(h_run.esc_label_key, "Close");

        // Armed destructive system action: Enter = Confirm, no Reveal, Esc = Cancel.
        let shutdown = sample_result(
            ResultCategory::Actions,
            ResultAction::SystemCommand("shutdown"),
        );
        let h_armed = compute_footer_hints(Some(&shutdown), true, true);
        assert_eq!(h_armed.enter_label_key, Some("Confirm"));
        assert!(!h_armed.show_quicklook);
        assert!(!h_armed.show_reveal);
        assert_eq!(h_armed.esc_label_key, "Cancel");

        // Calculator hit: Enter = Copy, no Reveal.
        let calc = sample_result(
            ResultCategory::Calculator,
            ResultAction::CopyValue("42".to_string()),
        );
        let h_calc = compute_footer_hints(Some(&calc), false, true);
        assert_eq!(h_calc.enter_label_key, Some("Copy"));
        assert!(!h_calc.show_reveal);
        assert_eq!(h_calc.esc_label_key, "Clear");

        // File hit: Enter = Open, QuickLook = true, Reveal = true.
        let file = sample_result(
            ResultCategory::Files,
            ResultAction::OpenPath(PathBuf::from("/boot/home/Desktop/report.pdf")),
        );
        let h_file = compute_footer_hints(Some(&file), false, true);
        assert_eq!(h_file.enter_label_key, Some("Open"));
        assert!(h_file.show_quicklook);
        assert!(h_file.show_reveal);
    }

    #[test]
    fn compact_subtitle_shortens_home_and_middle_ellipsizes_long_paths() {
        assert_eq!(
            format_compact_subtitle("/boot/home/Desktop/notes.md", 40),
            "~/Desktop/notes.md"
        );
        let long_path = "/boot/system/documentation/man/man3/SSL_get_quiet_shutdown.3ossl";
        let short = format_compact_subtitle(long_path, 34);
        assert!(short.chars().count() <= 34, "got {short}");
        assert!(short.contains('…'), "expected middle ellipsis in {short}");
        assert!(
            short.ends_with(".3ossl") || short.ends_with("shutdown.3ossl"),
            "expected leaf suffix preserved in {short}"
        );

        let long_desc = "Appearance · Switch between Light and Dark Mode";
        let short_desc = format_compact_subtitle(long_desc, 24);
        assert!(short_desc.chars().count() <= 24);
        assert!(short_desc.ends_with('…'));
    }

    #[test]
    fn inline_quicklook_shortcuts_do_not_hijack_plain_typing_or_cursor_keys() {
        assert_eq!(inline_pdf_page_delta("left", false, false, false), None);
        assert_eq!(inline_pdf_page_delta("right", false, false, false), None);
        assert_eq!(inline_pdf_page_delta("left", true, false, false), Some(-1));
        assert_eq!(inline_pdf_page_delta("right", true, false, false), Some(1));
        assert_eq!(inline_pdf_page_delta("left", false, true, false), Some(-1));
        assert_eq!(inline_pdf_page_delta("right", false, false, true), Some(1));

        assert!(!is_inline_source_toggle_shortcut("m", false, false, false));
        assert!(is_inline_source_toggle_shortcut("m", true, false, false));
        assert!(is_inline_source_toggle_shortcut("M", false, true, false));
        assert!(is_inline_source_toggle_shortcut("m", false, false, true));
    }

    #[test]
    fn feedback_banner_palette_meets_wcag_aa_across_all_accents_and_modes() {
        use renku_kit::AccentPreset;
        let accents: Vec<u32> = AccentPreset::ALL
            .iter()
            .map(|p| p.rgb())
            .chain(std::iter::once(0xfacc15)) // bright yellow stress case
            .collect();
        for base in [HaikuTheme::light(), HaikuTheme::dark()] {
            for &accent in &accents {
                let theme = base.with_accent(accent);
                for is_error in [false, true] {
                    let (bg, _border, fg) = feedback_banner_palette(&theme, is_error);
                    let ratio = wcag_contrast_ratio(fg, bg);
                    assert!(
                        ratio >= 4.5,
                        "feedback banner contrast {ratio:.2} < 4.5 for dark={} accent=#{accent:06x} error={is_error} (fg=#{fg:06x} bg=#{bg:06x})",
                        theme.is_dark()
                    );
                }
            }
        }
    }
}
