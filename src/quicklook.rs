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

/// Returns the Haiku font scale factor relative to the 12 pt default plain font,
/// clamped to `>= 1.0` so UI chrome scales cleanly at 14 pt / 18 pt HiDPI without
/// shrinking below baseline metrics.
pub fn font_scale_for(plain_font: f32) -> f32 {
    if plain_font.is_finite() {
        (plain_font / 12.0).max(1.0)
    } else {
        1.0
    }
}

/// Computes font-scaled `(width, height)` for a window and clamps it cleanly
/// within `display_size` minus `(margin_x, margin_y)` so 18 pt HiDPI windows
/// never overflow smaller screens.
pub fn scaled_clamped_window_size(
    base_w: f32,
    base_h: f32,
    plain_font: f32,
    display_size: Option<(f32, f32)>,
    margin_x: f32,
    margin_y: f32,
) -> (f32, f32) {
    let scale = font_scale_for(plain_font);
    let mut w = (base_w * scale).round();
    let mut h = (base_h * scale).round();
    if let Some((dw, dh)) = display_size
        && dw.is_finite()
        && dh.is_finite()
        && dw > 0.0
        && dh > 0.0
    {
        let max_w = (dw - margin_x).max(320.0).min(dw);
        let max_h = (dh - margin_y).max(240.0).min(dh);
        w = w.min(max_w);
        h = h.min(max_h);
    }
    (w, h)
}

/// Computes the launcher window's top-left origin on the primary display:
/// horizontally centered and positioned ~21% from the top (classic Spotlight
/// upper-center), clamped so the window never extends past the display edges.
pub fn launcher_window_origin(
    win_w: f32,
    win_h: f32,
    display_origin: (f32, f32),
    display_size: (f32, f32),
) -> (f32, f32) {
    let (ox, oy) = display_origin;
    let (dw, dh) = display_size;
    let x = ox + ((dw - win_w) * 0.5).max(0.0);
    let desired_y = oy + (dh * 0.21).round();
    let max_y = oy + (dh - win_h - 24.0).max(0.0);
    let y = desired_y.min(max_y).max(oy);
    (x, y)
}

/// Font-scaled layout geometry for `SpotlightView`'s split results list and
/// embedded Quick Look preview pane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpotlightPaneMetrics {
    pub font_scale: f32,
    pub list_width: f32,
    pub list_chrome_h: f32,
    pub ql_header_h: f32,
    pub ql_action_bar_h: f32,
    pub ql_vp_deduction: f32,
    pub ql_tool_btn_size: f32,
    pub row_icon_px: f32,
}

/// Computes font-scaled split-pane geometry for `SpotlightView` from `plain_font`
/// and the current viewport width `vp_w`.
pub fn spotlight_pane_metrics(plain_font: f32, vp_w: f32) -> SpotlightPaneMetrics {
    let font_scale = font_scale_for(plain_font);
    let safe_vp_w = if vp_w.is_finite() { vp_w.max(640.0) } else { 920.0 };
    let list_width = (390.0 * font_scale)
        .round()
        .min((safe_vp_w * 0.46).max(300.0));
    let list_chrome_h = (120.0 * font_scale).round();
    let ql_header_h = (50.0 * font_scale).round();
    let ql_action_bar_h = (46.0 * font_scale).round();
    let ql_vp_deduction = (118.0 * font_scale).round();
    let ql_tool_btn_size = (24.0 * font_scale).round();
    let row_icon_px = (24.0 * font_scale).round();
    SpotlightPaneMetrics {
        font_scale,
        list_width,
        list_chrome_h,
        ql_header_h,
        ql_action_bar_h,
        ql_vp_deduction,
        ql_tool_btn_size,
        row_icon_px,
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

    #[test]
    fn scaled_clamped_window_size_and_launcher_origin_handle_12pt_and_18pt_hidpi() {
        assert_eq!(font_scale_for(12.0), 1.0);
        assert_eq!(font_scale_for(18.0), 1.5);
        assert_eq!(font_scale_for(f32::NAN), 1.0);

        // 12pt on 1280x800 fits unclamped.
        assert_eq!(
            scaled_clamped_window_size(920.0, 580.0, 12.0, Some((1280.0, 800.0)), 48.0, 64.0),
            (920.0, 580.0)
        );
        // 18pt on Retina 2880x1800 scales cleanly by 1.5x without clamping.
        assert_eq!(
            scaled_clamped_window_size(920.0, 580.0, 18.0, Some((2880.0, 1800.0)), 48.0, 64.0),
            (1380.0, 870.0)
        );
        assert_eq!(
            scaled_clamped_window_size(760.0, 590.0, 18.0, Some((2880.0, 1800.0)), 48.0, 72.0),
            (1140.0, 885.0)
        );
        // 18pt on compact 1280x800 clamps inside display bounds minus margins.
        let (lw, lh) =
            scaled_clamped_window_size(920.0, 580.0, 18.0, Some((1280.0, 800.0)), 48.0, 64.0);
        assert_eq!((lw, lh), (1232.0, 736.0));
        assert!(lw <= 1280.0 - 48.0 && lh <= 800.0 - 64.0);

        let (pw, ph) =
            scaled_clamped_window_size(760.0, 590.0, 18.0, Some((1280.0, 800.0)), 48.0, 72.0);
        assert_eq!((pw, ph), (1140.0, 728.0));
        assert!(pw <= 1280.0 - 48.0 && ph <= 800.0 - 72.0);

        // Launcher origin sits ~21% from top when space allows, and clamps on tight screens.
        let (x, y) = launcher_window_origin(920.0, 580.0, (0.0, 0.0), (1920.0, 1080.0));
        assert_eq!(x, 500.0);
        assert_eq!(y, 227.0);
        let (cx, cy) = launcher_window_origin(1232.0, 736.0, (0.0, 0.0), (1280.0, 800.0));
        assert_eq!(cx, 24.0);
        assert!(cy >= 0.0 && cy + 736.0 <= 800.0 - 24.0);
    }

    #[test]
    fn spotlight_pane_metrics_scale_cleanly_without_clipping_at_18pt() {
        let m12 = spotlight_pane_metrics(12.0, 920.0);
        assert_eq!(m12.font_scale, 1.0);
        assert_eq!(m12.list_width, 390.0);
        assert_eq!(m12.list_chrome_h, 120.0);
        assert_eq!(m12.ql_header_h, 50.0);
        assert_eq!(m12.ql_action_bar_h, 46.0);
        assert_eq!(m12.ql_vp_deduction, 118.0);
        assert_eq!(m12.ql_tool_btn_size, 24.0);
        assert_eq!(m12.row_icon_px, 24.0);

        let mut theme18 = HaikuTheme::light();
        theme18.plain_font_size = 18.0;
        let cm18 = theme18.metrics();
        let m18 = spotlight_pane_metrics(cm18.plain_font, 1380.0);
        assert_eq!(m18.font_scale, 1.5);
        assert_eq!(m18.list_width, 585.0);
        assert_eq!(m18.list_chrome_h, 180.0);
        assert_eq!(m18.ql_header_h, 75.0);
        assert_eq!(m18.ql_action_bar_h, 69.0);
        assert_eq!(m18.ql_vp_deduction, 177.0);
        assert_eq!(m18.ql_tool_btn_size, 36.0);
        assert_eq!(m18.row_icon_px, 36.0);

        // Verify zero clipping against 18pt HaikuControlLook metrics:
        let header_content_h = (cm18.plain_font + cm18.sub_font) * 1.35 + 10.0;
        assert!(
            m18.ql_header_h >= header_content_h,
            "18pt QuickLook header ({}) must fit title+subtitle ({header_content_h})",
            m18.ql_header_h
        );
        assert!(
            m18.ql_action_bar_h >= cm18.button_height + 8.0,
            "18pt QuickLook action bar ({}) must fit default button ({})",
            m18.ql_action_bar_h,
            cm18.button_height
        );
        assert!(
            m18.ql_vp_deduction >= m18.ql_header_h + m18.ql_action_bar_h + 16.0,
            "18pt viewport deduction must cover header + action bar + frame"
        );
        assert!(
            m18.ql_tool_btn_size >= cm18.plain_font * 1.5,
            "18pt PDF tool buttons must not clip '<' / '>'"
        );

        // On a clamped 1232px viewport at 18pt, list width still leaves >= 640px for preview pane.
        let m18_clamped = spotlight_pane_metrics(18.0, 1232.0);
        assert!(m18_clamped.list_width <= 570.0);
        assert!(1232.0 - m18_clamped.list_width >= 640.0);
    }
}
