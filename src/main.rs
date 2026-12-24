// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! RenkuOS Spotlight — Unified GPUI (`gpui.rs`) Launcher & Live Search.

mod calc;
mod fuzzy;
mod haiku_theme;
mod i18n;
mod instance;
mod plugins;
mod preview;
mod providers;
mod settings;
mod shortcut;
mod ui;

use crate::haiku_theme::HaikuTheme;
use crate::i18n::{APP_SIGNATURE, Catalog};
use crate::instance::{DEFAULT_PID_PATH, ToggleOutcome, toggle_or_acquire};
use crate::providers::SearchEngine;
use crate::settings::SpotlightSettings;
use crate::ui::SpotlightView;
use gpui::{AppContext, Application, Bounds, WindowBounds, WindowOptions, px, size};
use gpui_renku::RenkuPlatform;
use std::path::Path;

fn print_help() {
    println!("RenkuSpotLight — Unified launcher for RenkuOS");
    println!();
    println!("Usage: renku-spotlight [options]");
    println!("  --install-shortcut       Register global Alt+Space shortcut in shortcuts_settings");
    println!("  --settings               Open directly to the Excluded Directories settings panel");
    println!("  --query <text>           Pre-fill the search query on startup");
    println!("  --locale <locale>        Override locale (e.g. fr_FR.UTF-8, de_DE.UTF-8)");
    println!("  --no-toggle              Skip single-instance toggle (allow multiple instances)");
    println!("  --headless-frames <N>    Render N frames headlessly for GPU verification");
    println!("  -h, --help               Show this help message");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut headless_frames: Option<u32> = None;
    let mut initial_query = String::new();
    let mut locale_override: Option<String> = None;
    let mut open_settings = false;
    let mut no_toggle = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                print_help();
                return;
            }
            "--install-shortcut" => {
                let bin = shortcut::resolve_install_binary_path(None);
                match shortcut::install_global_shortcut(&bin) {
                    Ok(msg) => println!("[OK] {}", msg),
                    Err(err) => {
                        eprintln!("[ERROR] {}", err);
                        std::process::exit(1);
                    }
                }
                return;
            }
            "--settings" => {
                open_settings = true;
                i += 1;
            }
            "--no-toggle" => {
                no_toggle = true;
                i += 1;
            }
            "--headless-frames" if i + 1 < args.len() => {
                headless_frames = Some(args[i + 1].parse::<u32>().unwrap_or(10));
                i += 2;
            }
            "--query" if i + 1 < args.len() => {
                initial_query = args[i + 1].clone();
                i += 2;
            }
            "--locale" if i + 1 < args.len() => {
                locale_override = Some(args[i + 1].clone());
                i += 2;
            }
            _ => i += 1,
        }
    }

    // Single-instance toggle: pressing Alt+Space while open dismisses the existing window.
    let _instance_guard = if headless_frames.is_none() && !no_toggle {
        match toggle_or_acquire(Path::new(DEFAULT_PID_PATH), std::process::id()) {
            ToggleOutcome::DismissedExisting(pid) => {
                println!("RenkuSpotLight toggled closed (dismissed PID {}).", pid);
                return;
            }
            ToggleOutcome::Started(guard) => Some(guard),
        }
    } else {
        None
    };

    println!("============================================================");
    println!("  RenkuOS Spotlight (GPUI + Blade/Vulkan)");
    println!("============================================================");

    let platform = if let Some(frames) = headless_frames {
        RenkuPlatform::new_headless(frames)
    } else {
        RenkuPlatform::new(APP_SIGNATURE).expect("failed to initialize RenkuPlatform")
    };

    let catalog = match locale_override {
        Some(loc) => Catalog::for_locale(&loc),
        None => Catalog::from_environment(),
    };
    let settings = SpotlightSettings::load_default();
    let theme = HaikuTheme::from_system();
    let engine = SearchEngine::default_renku();

    Application::with_platform(platform).run(move |cx| {
        let bounds = Bounds::centered(None, size(px(860.0), px(520.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                // Borderless RenkuOS Spotlight panel (NO title tab)
                titlebar: None,
                ..Default::default()
            },
            move |_window, cx| {
                cx.new(|cx| {
                    SpotlightView::new(
                        engine,
                        catalog,
                        settings,
                        theme,
                        initial_query,
                        open_settings,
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
}
