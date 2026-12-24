// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! RenkuOS Spotlight Preferences preflet (`/boot/system/preferences/Spotlight`).
//!
//! Native titled Haiku/RenkuOS Preferences window for configuring:
//! - Excluded search directories (with sensible RenkuOS defaults)
//! - Global `Alt+Space` shortcut installation
//! - Runtime capability plugins directory

use gpui::{
    AppContext, Application, Bounds, Context, FocusHandle, Focusable, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, ParentElement, Render, Styled, TitlebarOptions,
    Window, WindowBounds, WindowOptions, div, prelude::FluentBuilder, px, rgb, size,
};
use gpui_renku::RenkuPlatform;
use renku_spotlight::haiku_theme::HaikuTheme;
use renku_spotlight::i18n::Catalog;
use renku_spotlight::plugins::{DEFAULT_PLUGIN_DIRS, PluginProvider};
use renku_spotlight::settings::SpotlightSettings;
use renku_spotlight::shortcut;
use std::process::Command;
use std::time::Instant;

const PREFS_SIGNATURE: &str = "application/x-vnd.RenkuOS-SpotlightPrefs";

struct SpotlightPrefsView {
    catalog: Catalog,
    theme: HaikuTheme,
    settings: SpotlightSettings,
    plugin_count: usize,
    new_dir_input: String,
    last_edit: Instant,
    status_feedback: Option<String>,
    focus_handle: FocusHandle,
}

impl SpotlightPrefsView {
    fn new(catalog: Catalog, theme: HaikuTheme, cx: &mut Context<Self>) -> Self {
        let settings = SpotlightSettings::load_default();
        let plugin_count = PluginProvider::default_renku().discover_plugins().len();
        Self {
            catalog,
            theme,
            settings,
            plugin_count,
            new_dir_input: String::new(),
            last_edit: Instant::now(),
            status_feedback: None,
            focus_handle: cx.focus_handle(),
        }
    }

    fn save(&mut self) {
        match self.settings.save_default() {
            Ok(()) => {
                self.status_feedback = Some(self.catalog.tr("Settings saved.").to_string());
            }
            Err(e) => {
                self.status_feedback = Some(format!("Error: {}", e));
            }
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" => cx.quit(),
            "backspace" => {
                self.new_dir_input.pop();
                self.last_edit = Instant::now();
                cx.notify();
            }
            "enter" => {
                if self.settings.add_excluded_dir(&self.new_dir_input) {
                    self.new_dir_input.clear();
                    self.last_edit = Instant::now();
                    self.save();
                }
                cx.notify();
            }
            _ => {
                if let Some(ch) = &event.keystroke.key_char {
                    if !event.keystroke.modifiers.control && !event.keystroke.modifiers.alt {
                        self.new_dir_input.push_str(ch);
                        self.last_edit = Instant::now();
                        cx.notify();
                    }
                }
            }
        }
    }
}

impl Focusable for SpotlightPrefsView {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for SpotlightPrefsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focus_handle.is_focused(window) {
            window.focus(&self.focus_handle, cx);
        }
        window.request_animation_frame();

        let body_fs = self.theme.plain_font_size;
        let sub_fs = (body_fs - 2.0).max(10.0);
        // BeOS/Haiku HIG: B_USE_WINDOW_SPACING (~0.85 * font_size, min 12px) & generous button padding
        let win_pad = (body_fs * 1.1).clamp(14.0, 22.0);
        let item_gap = (body_fs * 0.85).clamp(10.0, 16.0);
        let btn_h = body_fs + 18.0;
        let small_btn_h = sub_fs + 14.0;
        let border_col = self.theme.control_border;

        let mut list = div()
            .flex_1()
            .w_full()
            .bg(rgb(self.theme.doc_bg))
            .border_1()
            .border_color(rgb(border_col))
            .rounded(px(2.0))
            .flex()
            .flex_col()
            .overflow_hidden();

        for (idx, dir) in self.settings.excluded_dirs.iter().enumerate().take(7) {
            list = list.child(
                div()
                    .w_full()
                    .h(px(body_fs + 22.0))
                    .px(px(14.0))
                    .border_b_1()
                    .border_color(rgb(HaikuTheme::shade(self.theme.doc_bg, -16)))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .pb(px(3.0))
                            .text_size(px(body_fs))
                            .text_color(rgb(self.theme.doc_text))
                            .child(dir.clone()),
                    )
                    .child(
                        div()
                            .h(px(small_btn_h))
                            .px(px(14.0))
                            .pb(px(4.0))
                            .bg(rgb(self.theme.control_bg))
                            .border_1()
                            .border_color(rgb(border_col))
                            .rounded(px(2.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(sub_fs))
                            .text_color(rgb(self.theme.control_text))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _ev, _win, cx| {
                                    this.settings.remove_excluded_dir(idx);
                                    this.save();
                                    cx.notify();
                                }),
                            )
                            .child(self.catalog.tr("Remove").to_string()),
                    ),
            );
        }

        let caret_visible = (self.last_edit.elapsed().as_millis() / 500) % 2 == 0;
        let input_empty = self.new_dir_input.is_empty();
        let placeholder = self
            .catalog
            .tr("Type a directory path to exclude (e.g. /boot/home/tmp)...")
            .to_string();

        let mut root = div()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .size_full()
            .bg(rgb(self.theme.panel_bg))
            .p(px(win_pad))
            .flex()
            .flex_col()
            .gap(px(item_gap))
            // Section 1: Excluded Directories
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(body_fs + 2.0))
                            .text_color(rgb(self.theme.panel_text))
                            .child(self.catalog.tr("Excluded Directories").to_string()),
                    )
                    .child(
                        div()
                            .text_size(px(sub_fs))
                            .text_color(rgb(HaikuTheme::shade(self.theme.panel_text, 75)))
                            .child(
                                self.catalog
                                    .tr("Directories skipped during live search.")
                                    .to_string(),
                            ),
                    ),
            )
            // Add directory input
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex_1()
                            .h(px(btn_h))
                            .px(px(12.0))
                            .bg(rgb(self.theme.doc_bg))
                            .border_1()
                            .border_color(rgb(border_col))
                            .rounded(px(2.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .child(if input_empty {
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .child(
                                        div()
                                            .w(px(1.5))
                                            .h(px(body_fs + 2.0))
                                            .when(caret_visible, |c| c.bg(rgb(self.theme.doc_text)))
                                            .mr(px(4.0)),
                                    )
                                    .child(
                                        div()
                                            .pb(px(4.0))
                                            .text_size(px(body_fs))
                                            .text_color(rgb(HaikuTheme::shade(
                                                self.theme.doc_text,
                                                110,
                                            )))
                                            .child(placeholder),
                                    )
                            } else {
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .child(
                                        div()
                                            .pb(px(4.0))
                                            .text_size(px(body_fs))
                                            .text_color(rgb(self.theme.doc_text))
                                            .child(self.new_dir_input.clone()),
                                    )
                                    .child(
                                        div()
                                            .w(px(1.5))
                                            .h(px(body_fs + 2.0))
                                            .when(caret_visible, |c| c.bg(rgb(self.theme.doc_text)))
                                            .ml(px(2.0)),
                                    )
                            }),
                    )
                    .child(
                        div()
                            .h(px(btn_h))
                            .px(px(18.0))
                            .pb(px(5.0))
                            .bg(rgb(self.theme.control_highlight))
                            .border_1()
                            .border_color(rgb(HaikuTheme::shade(
                                self.theme.control_highlight,
                                -24,
                            )))
                            .rounded(px(2.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(body_fs))
                            .text_color(rgb(0xffffff))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _ev, _win, cx| {
                                    if this.settings.add_excluded_dir(&this.new_dir_input) {
                                        this.new_dir_input.clear();
                                        this.save();
                                    }
                                    cx.notify();
                                }),
                            )
                            .child(self.catalog.tr("Add").to_string()),
                    ),
            )
            .child(list)
            // Section 2: Plugins & Global Shortcut controls
            .child(
                div()
                    .w_full()
                    .pt(px(2.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .h(px(btn_h))
                                    .px(px(16.0))
                                    .pb(px(5.0))
                                    .bg(rgb(self.theme.control_bg))
                                    .border_1()
                                    .border_color(rgb(border_col))
                                    .rounded(px(2.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(sub_fs))
                                    .text_color(rgb(self.theme.control_text))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _ev, _win, cx| {
                                            this.settings.reset_defaults();
                                            this.save();
                                            cx.notify();
                                        }),
                                    )
                                    .child(self.catalog.tr("Reset Defaults").to_string()),
                            )
                            .child(
                                div()
                                    .h(px(btn_h))
                                    .px(px(16.0))
                                    .pb(px(5.0))
                                    .bg(rgb(self.theme.control_bg))
                                    .border_1()
                                    .border_color(rgb(border_col))
                                    .rounded(px(2.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(sub_fs))
                                    .text_color(rgb(self.theme.control_text))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|_this, _ev, _win, _cx| {
                                            let dir = DEFAULT_PLUGIN_DIRS[0];
                                            let _ = std::fs::create_dir_all(dir);
                                            let _ = Command::new("/bin/open").arg(dir).spawn();
                                        }),
                                    )
                                    .child(format!(
                                        "{} ({})",
                                        self.catalog.tr("Plugins"),
                                        self.plugin_count
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .h(px(btn_h))
                            .px(px(16.0))
                            .pb(px(5.0))
                            .bg(rgb(self.theme.control_bg))
                            .border_1()
                            .border_color(rgb(border_col))
                            .rounded(px(2.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(sub_fs))
                            .text_color(rgb(self.theme.control_text))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _ev, _win, cx| {
                                    let bin = shortcut::resolve_install_binary_path(None);
                                    match shortcut::install_global_shortcut(&bin) {
                                        Ok(msg) => this.status_feedback = Some(msg),
                                        Err(err) => this.status_feedback = Some(err),
                                    }
                                    cx.notify();
                                }),
                            )
                            .child(self.catalog.tr("Install Alt+Space Shortcut").to_string()),
                    ),
            );

        if let Some(feedback) = &self.status_feedback {
            root = root.child(
                div()
                    .bg(rgb(0xeaf3fb))
                    .border_1()
                    .border_color(rgb(self.theme.control_highlight))
                    .rounded(px(2.0))
                    .px(px(10.0))
                    .py(px(5.0))
                    .text_size(px(sub_fs))
                    .text_color(rgb(self.theme.control_highlight))
                    .child(feedback.clone()),
            );
        }

        root
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut headless_frames: Option<u32> = None;
    let mut locale_override: Option<String> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--headless-frames" if i + 1 < args.len() => {
                headless_frames = Some(args[i + 1].parse::<u32>().unwrap_or(10));
                i += 2;
            }
            "--locale" if i + 1 < args.len() => {
                locale_override = Some(args[i + 1].clone());
                i += 2;
            }
            _ => i += 1,
        }
    }

    let platform = if let Some(frames) = headless_frames {
        RenkuPlatform::new_headless(frames)
    } else {
        RenkuPlatform::new(PREFS_SIGNATURE).expect("failed to initialize RenkuPlatform")
    };
    let catalog = match locale_override {
        Some(loc) => Catalog::for_locale(&loc),
        None => Catalog::from_environment(),
    };
    let theme = HaikuTheme::from_system();

    Application::with_platform(platform).run(move |cx| {
        let bounds = Bounds::centered(None, size(px(720.0), px(494.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                // Authentic titled Haiku Preferences window!
                titlebar: Some(TitlebarOptions {
                    title: Some("Spotlight".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |_window, cx| cx.new(|cx| SpotlightPrefsView::new(catalog, theme, cx)),
        )
        .detach();
    });
}
