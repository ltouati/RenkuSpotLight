// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! RenkuOS Spotlight Preferences preflet (`/boot/system/preferences/Spotlight`)
//! built on `renku-kit` (authentic Haiku `BTextControl`, `BButton`, `HaikuControlLook`).

use gpui::{
    AppContext, Application, Bounds, Context, FocusHandle, Focusable, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Render, ScrollDelta, ScrollEvent, Styled, TitlebarOptions, Window, WindowBounds,
    WindowOptions, div, px, rgb, size,
};
use gpui_renku::RenkuPlatform;
use renku_kit::{
    B_DARKEN_2_TINT, ButtonStyle, ControlState, HaikuTheme, ScrollBarState, TextAlignment,
    TextInputState, recessed_outer_frame, renku_button, renku_separator, renku_string_view,
    renku_text_control_with_state, renku_vertical_scrollbar, tint_color,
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
    scrollbar: ScrollBarState,
    last_track_travel: f32,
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
        let scrollbar = ScrollBarState::with_bounds(settings.excluded_dirs.len(), 7);
        Self {
            catalog,
            theme,
            settings,
            plugin_count,
            input: TextInputState::new(""),
            scrollbar,
            last_track_travel: 160.0,
            status_feedback: None,
            focus_handle: cx.focus_handle(),
        }
    }

    fn on_list_scroll(
        &mut self,
        event: &ScrollEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dy = match event.delta {
            ScrollDelta::Lines(p) => p.y,
            ScrollDelta::Pixels(p) => f32::from(p.y) / 24.0,
        };
        if dy > 0.1 {
            self.scrollbar.scroll_by(-1);
            cx.notify();
        } else if dy < -0.1 {
            self.scrollbar.scroll_by(1);
            cx.notify();
        }
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.scrollbar.is_dragging() {
            let y = f32::from(event.position.y);
            if self.scrollbar.drag_to(y, self.last_track_travel) {
                cx.notify();
            }
        }
    }

    fn on_mouse_up(
        &mut self,
        _event: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.scrollbar.is_dragging() {
            self.scrollbar.end_drag();
            cx.notify();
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
        let row_h = m.plain_font + 22.0;
        let list_h = 250.0_f32;
        let visible_rows = (list_h / row_h).floor().max(1.0) as usize;
        self.scrollbar
            .update_bounds(self.settings.excluded_dirs.len(), visible_rows);

        let row_divider = if self.theme.is_dark() {
            tint_color(self.theme.doc_bg, 0.85)
        } else {
            tint_color(self.theme.doc_bg, 1.07)
        };

        let mut list_items = div()
            .flex_1()
            .h_full()
            .bg(rgb(self.theme.doc_bg))
            .flex()
            .flex_col()
            .overflow_hidden();

        let start = self.scrollbar.offset;
        let end = (start + self.scrollbar.visible_items).min(self.settings.excluded_dirs.len());
        for idx in start..end {
            let dir = self.settings.excluded_dirs[idx].clone();
            list_items = list_items.child(
                div()
                    .w_full()
                    .h(px(row_h))
                    .px(px(14.0))
                    .border_b_1()
                    .border_color(rgb(row_divider))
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
                            .child(dir),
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

        let mut scroll_inner = div()
            .size_full()
            .flex()
            .flex_row()
            .border_1()
            .border_color(rgb(border_col))
            .on_scroll(cx.listener(Self::on_list_scroll))
            .child(list_items);

        if self.scrollbar.is_scrollable() {
            let arrow_count = if self.theme.double_arrows { 4.0 } else { 2.0 };
            let track_h = (list_h - arrow_count * m.scrollbar_breadth).max(m.min_knob_size);
            let (_, _, travel) = self.scrollbar.thumb_geometry(
                track_h,
                self.theme.proportional_scrollbar,
                m.min_knob_size,
            );
            self.last_track_travel = travel;

            let entity = cx.entity().clone();
            let entity_page = entity.clone();
            scroll_inner = scroll_inner.child(renku_vertical_scrollbar(
                &self.theme,
                &self.scrollbar,
                list_h,
                move |delta, _win, app| {
                    entity.update(app, |this, cx| {
                        this.scrollbar.scroll_by(delta);
                        cx.notify();
                    });
                },
                move |delta, _win, app| {
                    entity_page.update(app, |this, cx| {
                        this.scrollbar.scroll_by(delta);
                        cx.notify();
                    });
                },
                cx.listener(|this, ev: &MouseDownEvent, _win, cx| {
                    this.scrollbar.begin_drag(f32::from(ev.position.y));
                    cx.notify();
                }),
            ));
        }

        let list = div().flex_1().w_full().child(recessed_outer_frame(
            &self.theme,
            true,
            scroll_inner,
        ));

        let mut root = div()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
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
                    .child(renku_string_view(
                        &self.theme,
                        self.catalog.tr("Excluded Directories"),
                        TextAlignment::Left,
                    ))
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
                    .child(div().flex_1().child(renku_text_control_with_state(
                        &self.theme,
                        &self.input,
                        self.catalog
                            .tr("Type a directory path to exclude (e.g. /boot/home/tmp)..."),
                        m.plain_font,
                        ControlState::FOCUSED,
                        None,
                    )))
                    .child(renku_button(
                        &self.theme,
                        self.catalog.tr("Add"),
                        ButtonStyle::Default,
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
            .child(renku_separator(&self.theme))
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
            let banner_bg = if self.theme.is_dark() {
                self.theme.control_bg
            } else {
                tint_color(self.theme.control_highlight, 0.14)
            };
            let banner_fg = if self.theme.is_dark() {
                self.theme.control_text
            } else {
                self.theme.control_highlight
            };
            root = root.child(
                div()
                    .bg(rgb(banner_bg))
                    .border_1()
                    .border_color(rgb(self.theme.control_highlight))
                    .rounded(px(2.0))
                    .px(px(10.0))
                    .py(px(5.0))
                    .text_size(px(m.sub_font))
                    .text_color(rgb(banner_fg))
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
