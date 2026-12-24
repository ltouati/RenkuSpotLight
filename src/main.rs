// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! RenkuOS Spotlight — Unified GPUI (`gpui.rs`) Launcher & BFS Live Search.

mod calc;
mod fuzzy;
mod i18n;
mod preview;
mod providers;
mod ui;

use crate::i18n::{APP_SIGNATURE, Catalog};
use crate::providers::SearchEngine;
use crate::ui::SpotlightView;
use gpui::{AppContext, Application, Bounds, WindowBounds, WindowOptions, px, size};
use gpui_renku::RenkuPlatform;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut headless_frames: Option<u32> = None;
    let mut initial_query = String::new();
    let mut locale_override: Option<String> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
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

    println!("============================================================");
    println!("  RenkuOS Spotlight (GPUI + Blade/Vulkan + BFS)");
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
    let engine = SearchEngine::default_renku();

    Application::with_platform(platform).run(move |cx| {
        let bounds = Bounds::centered(None, size(px(860.0), px(520.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                // Borderless RenkuOS Spotlight panel (NO title tab per §1.1 spec)
                titlebar: None,
                ..Default::default()
            },
            |_window, cx| cx.new(|cx| SpotlightView::new(engine, catalog, initial_query, cx)),
        )
        .detach();
    });

    println!("============================================================");
    println!("  RenkuOS Spotlight exited cleanly.");
    println!("============================================================");
}
