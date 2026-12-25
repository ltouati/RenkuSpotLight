// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! RenkuOS Spotlight Preferences preflet (`/boot/system/preferences/Spotlight`)
//! built on `renku-kit` (authentic Haiku `BTextControl`, `BButton`, `HaikuControlLook`).

use gpui::{
    AppContext, Application, Bounds, Context, FocusHandle, Focusable, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Render, Styled, TitlebarOptions, Window,
    WindowBounds, WindowOptions, div, px, rgb, size,
};
use gpui_renku::RenkuPlatform;
use renku_kit::{
    B_DARKEN_2_TINT, ButtonStyle, HaikuTheme, TextInputState, renku_button, renku_text_control,
    tint_color,
};
use renku_spotlight::i18n::Catalog;
use renku_spotlight::plugins::{DEFAULT_PLUGIN_DIRS, PluginProvider};
use renku_spotlight::settings::SpotlightSettings;
use renku_spotlight::shortcut;
use std::process::Command;

const PREFS_SIGNATURE: &str = "application/x-vnd.RenkuOS-SpotlightPrefs";

struct SpotlightPrefsView {
    catalog: Catalog,
    theme: HaikuTheme,
    settings: SpotlightSettings,
    plugin_count: usize,
    input: TextInputState,
    status_feedback: Option<String>,
    focus_handle: FocusHandle,
}

impl SpotlightPrefsView {
    fn new(catalog: Catalog, theme: HaikuTheme, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_window_appearance(window, |this, _win, cx| {
            this.theme = HaikuTheme::from_system();
            cx.notify();
        })
        .detach();
        let settings = SpotlightSettings::load_default();
        let plugin_count = PluginProvider::default_renku().discover_plugins().len();
        Self {
            catalog,
            theme,
            settings,
            plugin_count,
            input: TextInputState::new(""),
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
            "left" => {
                self.input.move_left();
                cx.notify();
            }
            "right" => {
                self.input.move_right();
                cx.notify();
            }
            "backspace" => {
                self.input.backspace();
                cx.notify();
            }
            "delete" => {
                self.input.delete();
                cx.notify();
            }
            "enter" => {
                if self.settings.add_excluded_dir(self.input.text()) {
                    self.input.clear();
                    self.save();
                }
                cx.notify();
            }
            _ => {
                if let Some(ch) = &event.keystroke.key_char
                    && !event.keystroke.modifiers.control
                    && !event.keystroke.modifiers.alt
                {
                    self.input.insert_str(ch);
                    cx.notify();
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

        let m = self.theme.metrics();
        let border_col = tint_color(self.theme.panel_bg, B_DARKEN_2_TINT);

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
                    .h(px(m.plain_font + 22.0))
                    .px(px(14.0))
                    .border_b_1()
                    .border_color(rgb(tint_color(self.theme.doc_bg, 1.07)))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .pb(px(3.0))
                            .text_size(px(m.plain_font))
                            .text_color(rgb(self.theme.doc_text))
                            .child(dir.clone()),
                    )
                    .child(renku_button(
                        &self.theme,
                        self.catalog.tr("Remove"),
                        ButtonStyle::Compact,
                        cx.listener(move |this, _ev, _win, cx| {
                            this.settings.remove_excluded_dir(idx);
                            this.save();
                            cx.notify();
                        }),
                    )),
            );
        }

        let mut root = div()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .size_full()
            .bg(rgb(self.theme.panel_bg))
            .p(px(m.window_spacing + 2.0))
            .flex()
            .flex_col()
            .gap(px(m.item_spacing))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(m.plain_font + 2.0))
                            .text_color(rgb(self.theme.panel_text))
                            .child(self.catalog.tr("Excluded Directories").to_string()),
                    )
                    .child(
                        div()
                            .text_size(px(m.sub_font))
                            .text_color(rgb(tint_color(self.theme.panel_text, 0.65)))
                            .child(
                                self.catalog
                                    .tr("Directories skipped during live search.")
                                    .to_string(),
                            ),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .child(div().flex_1().child(renku_text_control(
                        &self.theme,
                        &self.input,
                        self.catalog
                            .tr("Type a directory path to exclude (e.g. /boot/home/tmp)..."),
                        m.plain_font,
                        true,
                        None,
                    )))
                    .child(renku_button(
                        &self.theme,
                        self.catalog.tr("Add"),
                        ButtonStyle::Primary,
                        cx.listener(|this, _ev, _win, cx| {
                            if this.settings.add_excluded_dir(this.input.text()) {
                                this.input.clear();
                                this.save();
                            }
                            cx.notify();
                        }),
                    )),
            )
            .child(list)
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
                            .child(renku_button(
                                &self.theme,
                                self.catalog.tr("Reset Defaults"),
                                ButtonStyle::Standard,
                                cx.listener(|this, _ev, _win, cx| {
                                    this.settings.reset_defaults();
                                    this.save();
                                    cx.notify();
                                }),
                            ))
                            .child(renku_button(
                                &self.theme,
                                format!("{} ({})", self.catalog.tr("Plugins"), self.plugin_count),
                                ButtonStyle::Standard,
                                cx.listener(|_this, _ev, _win, _cx| {
                                    let dir = DEFAULT_PLUGIN_DIRS[0];
                                    let _ = std::fs::create_dir_all(dir);
                                    let _ = Command::new("/bin/open").arg(dir).spawn();
                                }),
                            )),
                    )
                    .child(renku_button(
                        &self.theme,
                        self.catalog.tr("Install Alt+Space Shortcut"),
                        ButtonStyle::Standard,
                        cx.listener(|this, _ev, _win, cx| {
                            let bin = shortcut::resolve_install_binary_path(None);
                            match shortcut::install_global_shortcut(&bin) {
                                Ok(msg) => this.status_feedback = Some(msg),
                                Err(err) => this.status_feedback = Some(err),
                            }
                            cx.notify();
                        }),
                    )),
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
                    .text_size(px(m.sub_font))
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

    let _headless_app = if headless_frames.is_some() {
        renku_window::App::init(PREFS_SIGNATURE).ok()
    } else {
        None
    };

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
        let bounds = Bounds::centered(None, size(px(740.0), px(506.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Spotlight".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |window, cx| cx.new(|cx| SpotlightPrefsView::new(catalog, theme, window, cx)),
        )
        .detach();
    });
}
