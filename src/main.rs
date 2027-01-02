// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! RenkuOS Spotlight — Unified GPUI (`gpui.rs`) Launcher & Live Search.

#![forbid(unsafe_code)]

mod commands;
mod inline_preview;
mod ui;

use crate::ui::SpotlightView;
use gpui::{AppContext, Application, Bounds, WindowBounds, WindowOptions, point, px, size};
use gpui_renku::RenkuPlatform;
use renku_kit::HaikuTheme;
use renku_spotlight::i18n::{APP_SIGNATURE, Catalog};
use renku_spotlight::instance::{ToggleOutcome, default_pid_path, toggle_or_acquire};
use renku_spotlight::providers::SearchEngine;
use renku_spotlight::quicklook::{launcher_window_origin, scaled_clamped_window_size};
use renku_spotlight::settings::SpotlightSettings;
use renku_spotlight::shortcut;
use renku_window::WindowFlags;
use std::ffi::OsString;

fn print_help() {
    println!("RenkuSpotLight — Unified launcher for RenkuOS");
    println!();
    println!("Usage: renku-spotlight [options]");
    println!("  --install-shortcut       Register global Alt+Space shortcut in shortcuts_settings");
    println!("  --query <text>           Pre-fill the search query on startup");
    println!("  --locale <locale>        Override locale (e.g. fr_FR.UTF-8, de_DE.UTF-8)");
    println!("  --no-toggle              Skip single-instance toggle (allow multiple instances)");
    println!("  --keep-open              Keep window open when it loses focus (ignore dismiss-on-blur)");
    println!("  --headless-frames <N>    Render N frames headlessly for GPU verification");
    println!("  -h, --help               Show this help message");
}

fn main() -> std::process::ExitCode {
    let args: Vec<OsString> = std::env::args_os().collect();
    let mut headless_frames: Option<u32> = None;
    let mut initial_query = String::new();
    let mut locale_override: Option<String> = None;
    let mut no_toggle = false;
    let mut keep_open = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].to_str() {
            Some("-h" | "--help") => {
                print_help();
                return std::process::ExitCode::SUCCESS;
            }
            Some("--install-shortcut") => {
                let bin = shortcut::resolve_install_binary_path(None);
                match shortcut::install_global_shortcut(&bin) {
                    Ok(msg) => println!("[OK] {}", msg),
                    Err(err) => {
                        eprintln!("[ERROR] {}", err);
                        return std::process::ExitCode::FAILURE;
                    }
                }
                return std::process::ExitCode::SUCCESS;
            }
            Some("--no-toggle") => {
                no_toggle = true;
                i += 1;
            }
            Some("--keep-open") => {
                keep_open = true;
                i += 1;
            }
            Some("--headless-frames") if i + 1 < args.len() => {
                headless_frames = Some(
                    args[i + 1]
                        .to_str()
                        .and_then(|s| s.parse::<u32>().ok())
                        .unwrap_or(10),
                );
                i += 2;
            }
            Some("--query") if i + 1 < args.len() => {
                initial_query = args[i + 1].to_string_lossy().into_owned();
                i += 2;
            }
            Some("--locale") if i + 1 < args.len() => {
                if let Some(s) = args[i + 1].to_str() {
                    locale_override = Some(s.to_string());
                }
                i += 2;
            }
            _ => i += 1,
        }
    }

    let _instance_guard = if headless_frames.is_none() && !no_toggle {
        let pid_path = default_pid_path();
        match toggle_or_acquire(&pid_path, std::process::id()) {
            ToggleOutcome::DismissedExisting(pid) => {
                println!("RenkuSpotLight toggled closed (dismissed PID {}).", pid);
                return std::process::ExitCode::SUCCESS;
            }
            ToggleOutcome::Started(guard) => Some(guard),
        }
    } else {
        None
    };

    println!("============================================================");
    println!("  RenkuOS Spotlight (GPUI + Blade/Vulkan)");
    println!("============================================================");

    let _headless_app = if headless_frames.is_some() {
        renku_window::App::init(APP_SIGNATURE).ok()
    } else {
        None
    };

    let platform = if let Some(frames) = headless_frames {
        RenkuPlatform::new_headless(frames)
    } else {
        match RenkuPlatform::new(APP_SIGNATURE) {
            Ok(p) => p,
            Err(err) => {
                eprintln!("[ERROR] failed to initialize RenkuPlatform: {err}");
                return std::process::ExitCode::FAILURE;
            }
        }
    };

    let active_locale = renku_kit::detect_system_locale(locale_override.as_deref());
    let catalog = Catalog::for_locale(&active_locale);
    let ql_catalog = renku_quicklook::i18n::Catalog::for_locale(&active_locale);
    let async_mode = headless_frames.is_none();
    let settings = SpotlightSettings::load_default();
    let dismiss_on_blur = settings.dismiss_on_blur && !keep_open && async_mode;
    let theme = HaikuTheme::from_system();
    let engine = SearchEngine::default_renku();

    let platform_for_window = platform.clone();
    Application::with_platform(platform).run(move |cx| {
        let m = theme.metrics();
        let display_bounds = cx.primary_display().map(|d| d.bounds());
        let display_size = display_bounds
            .map(|b| (f32::from(b.size.width), f32::from(b.size.height)));
        let (win_w, win_h) = scaled_clamped_window_size(
            920.0,
            580.0,
            m.plain_font,
            display_size,
            48.0,
            64.0,
        );
        let bounds = if let Some(db) = display_bounds {
            let (x, y) = launcher_window_origin(
                win_w,
                win_h,
                (f32::from(db.origin.x), f32::from(db.origin.y)),
                (f32::from(db.size.width), f32::from(db.size.height)),
            );
            Bounds::new(point(px(x), px(y)), size(px(win_w), px(win_h)))
        } else {
            Bounds::centered(None, size(px(win_w), px(win_h)), cx)
        };
        platform_for_window
            .open_window_with_flags(
                WindowFlags(
                    WindowFlags::BORDERLESS.0
                        | WindowFlags::FLOATING.0
                        | WindowFlags::SHADOW.0,
                ),
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: None,
                    ..Default::default()
                },
                cx,
                move |window, cx| {
                    cx.new(|cx| {
                        SpotlightView::new(
                            engine,
                            catalog,
                            ql_catalog,
                            settings,
                            theme,
                            initial_query,
                            async_mode,
                            dismiss_on_blur,
                            window,
                            cx,
                        )
                    })
                },
            )
            .detach();
    });

    println!("============================================================");
    println!("  RenkuOS Spotlight exited cleanly.");
    println!("============================================================");
    std::process::ExitCode::SUCCESS
}
