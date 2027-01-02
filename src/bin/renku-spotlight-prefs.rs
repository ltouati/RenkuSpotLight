// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! RenkuOS Spotlight Preferences preflet (`/boot/system/preferences/Spotlight`)
//! built on `renku-kit` (authentic Haiku `BTabView`, `BCheckBox`, `BTextControl`,
//! `BButton`, `BScrollBar`, `HaikuControlLook`) with demand-driven 0% idle CPU.

#![forbid(unsafe_code)]

use gpui::{
    AppContext, Application, Bounds, Context, FocusHandle, Focusable, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Render, ScrollDelta, ScrollEvent, Styled, TitlebarOptions, Window, WindowBounds,
    WindowOptions, div, px, rgb, size,
};
use gpui_renku::RenkuPlatform;
use renku_kit::animation::{Edge, Motion, RenkuAnimateExt, Transition, ms};
use renku_kit::{
    B_DARKEN_2_TINT, ButtonStyle, ControlLookMetrics, ControlState, HaikuTheme, ScrollBarState,
    TabViewState, TextAlignment, TextInputState, recessed_outer_frame, renku_button,
    renku_checkbox, renku_group_frame, renku_separator, renku_string_view, renku_tab_view,
    renku_tab_view_animated, renku_text_control_with_state, renku_vertical_scrollbar, tint_color,
};
use renku_spotlight::anim::SPOTLIGHT_FEEDBACK_APPEAR_MS;
use renku_spotlight::desktop::pick_directory_dialog;
use renku_spotlight::frecency::FrecencyStore;
use renku_spotlight::i18n::Catalog;
use renku_spotlight::plugins::PluginProvider;
use renku_spotlight::quicklook::{feedback_banner_palette, scaled_clamped_window_size};
use renku_spotlight::settings::{ExcludedDirError, SpotlightSettings};
use renku_spotlight::shortcut;
use renku_spotlight::text_edit::{TextEditOutcome, apply_text_edit_key};
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;

const PREFS_SIGNATURE: &str = "application/x-vnd.RenkuOS-SpotlightPrefs";
const PREFS_WINDOW_WIDTH: f32 = 760.0;
const PREFS_WINDOW_HEIGHT: f32 = 590.0;
const LIST_FRAME_BORDER_PX: f32 = 4.0;

/// Computes the exact vertical chrome consumed around the Excluded Directories
/// list in `Privacy & Plugins`, scaled from live `ControlLookMetrics`.
fn privacy_chrome_height(m: &ControlLookMetrics, has_feedback: bool) -> f32 {
    let outer_pad = 2.0 * m.window_spacing;
    let tab_bar_h = (m.plain_font + 18.0).ceil();
    let tab_inner_pad = 2.0 * m.window_spacing + 2.0;
    let header_h = ((m.plain_font + m.sub_font) * 1.45 + 6.0).ceil();
    let input_row_h = m.button_height + 2.0;
    let sep_h = 2.0;
    let bottom_row_h = m.button_height;
    let gaps_h = 40.0; // 4 * 10px vertical gaps inside tab content
    let safety_margin = 8.0;
    let feedback_h = if has_feedback {
        (m.sub_font * 1.45 + 18.0 + 8.0).ceil()
    } else {
        0.0
    };
    outer_pad
        + tab_bar_h
        + tab_inner_pad
        + header_h
        + input_row_h
        + sep_h
        + bottom_row_h
        + gaps_h
        + safety_margin
        + feedback_h
}

/// Computes the exact outer height available for the recessed Excluded Directories
/// list box, snapped cleanly to whole rows so there is zero blank gap beneath
/// the last visible row and scrolling to `max_offset` can never overflow.
fn privacy_list_box_height(vp_h: f32, m: &ControlLookMetrics, has_feedback: bool) -> f32 {
    let row_h = m.plain_font + 20.0;
    let max_box_h = (vp_h - privacy_chrome_height(m, has_feedback)).max(row_h + LIST_FRAME_BORDER_PX);
    let max_inner_h = (max_box_h - LIST_FRAME_BORDER_PX).max(row_h);
    let visible_rows = (max_inner_h / row_h).floor().max(1.0);
    visible_rows * row_h + LIST_FRAME_BORDER_PX
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct StatusFeedback {
    message: String,
    is_error: bool,
}

struct SpotlightPrefsView {
    catalog: Catalog,
    theme: HaikuTheme,
    settings: SpotlightSettings,
    settings_path: PathBuf,
    frecency_path: PathBuf,
    tabs: TabViewState,
    animate_ui: bool,
    plugin_count: usize,
    input: TextInputState,
    scrollbar: ScrollBarState,
    last_track_travel: f32,
    browsing_folder: bool,
    status_feedback: Option<StatusFeedback>,
    focus_handle: FocusHandle,
    #[cfg(test)]
    caret_blink_armed: bool,
}

impl SpotlightPrefsView {
    fn new(
        catalog: Catalog,
        theme: HaikuTheme,
        initial_tab: usize,
        animate_ui: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new_with_paths(
            catalog,
            theme,
            initial_tab,
            animate_ui,
            SpotlightSettings::default_config_path(),
            FrecencyStore::default_path(),
            window,
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn new_with_paths(
        catalog: Catalog,
        theme: HaikuTheme,
        initial_tab: usize,
        animate_ui: bool,
        settings_path: PathBuf,
        frecency_path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_window_appearance(window, |this, _win, cx| {
            this.theme = HaikuTheme::from_system();
            cx.notify();
        })
        .detach();
        cx.observe_window_activation(window, |_this, _win, cx| {
            cx.notify();
        })
        .detach();
        let settings = SpotlightSettings::load_from(&settings_path);
        let plugin_count = PluginProvider::default_renku().discover_plugins().len();
        let scrollbar = ScrollBarState::with_bounds(settings.excluded_dirs.len(), 6);
        let mut tabs = TabViewState::new(vec![
            catalog.tr("General").to_string(),
            catalog.tr("Privacy & Plugins").to_string(),
        ]);
        tabs.select(initial_tab);
        let focus_handle = cx.focus_handle();
        if window.is_window_active() {
            window.focus(&focus_handle, cx);
        }
        Self {
            catalog,
            theme,
            settings,
            settings_path,
            frecency_path,
            tabs,
            animate_ui,
            plugin_count,
            input: TextInputState::new(""),
            scrollbar,
            last_track_travel: 160.0,
            browsing_folder: false,
            status_feedback: None,
            focus_handle,
            #[cfg(test)]
            caret_blink_armed: false,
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

    fn set_feedback(&mut self, message: impl Into<String>, is_error: bool) {
        self.status_feedback = Some(StatusFeedback {
            message: message.into(),
            is_error,
        });
    }

    fn set_catalog_feedback(&mut self, key: &str, is_error: bool) {
        let msg = self.catalog.tr(key).to_string();
        self.set_feedback(msg, is_error);
    }

    fn format_error(&self, err: impl std::fmt::Display) -> String {
        format!("{}: {}", self.catalog.tr("Error"), err)
    }

    fn save(&mut self) {
        match self.settings.save_to(&self.settings_path) {
            Ok(()) => {
                self.set_catalog_feedback("Settings saved.", false);
            }
            Err(e) => {
                let msg = self.format_error(e);
                self.set_feedback(msg, true);
            }
        }
    }

    fn try_add_and_save_excluded_dir(&mut self, raw: &str, clear_input_on_ok: bool) {
        match self.settings.try_add_excluded_dir(raw) {
            Ok(()) => {
                if clear_input_on_ok {
                    self.input.clear();
                    self.input.reset_caret_blink();
                }
                self.save();
            }
            Err(ExcludedDirError::Empty) => {
                self.set_catalog_feedback("Enter an absolute folder path to exclude.", true);
            }
            Err(ExcludedDirError::NotAbsolute | ExcludedDirError::InvalidChars) => {
                self.set_catalog_feedback(
                    "Excluded folder path must be an absolute path starting with '/'.",
                    true,
                );
            }
            Err(ExcludedDirError::Duplicate) => {
                self.set_catalog_feedback("That folder is already in the excluded list.", true);
            }
        }
    }

    fn submit_excluded_dir_input(&mut self) {
        let raw = self.input.text().to_string();
        self.try_add_and_save_excluded_dir(&raw, true);
    }

    fn launch_folder_picker(&mut self, cx: &mut Context<Self>) {
        if self.browsing_folder {
            return;
        }
        self.browsing_folder = true;
        let title = self.catalog.tr("Select Folder to Exclude").to_string();
        let initial_dir = if !self.input.is_empty() && std::path::Path::new(self.input.text()).is_dir() {
            self.input.text().to_string()
        } else {
            "/boot/home".to_string()
        };
        cx.spawn(async move |this, cx| {
            let picked = cx
                .background_executor()
                .spawn(async move { pick_directory_dialog(&initial_dir, &title) })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.browsing_folder = false;
                if let Some(dir) = picked {
                    view.try_add_and_save_excluded_dir(&dir, false);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let mods = &event.keystroke.modifiers;
        let key_low = event.keystroke.key.to_ascii_lowercase();
        if key_low == "escape" {
            cx.quit();
            return;
        }
        if self.tabs.selected != 1 {
            return;
        }
        if key_low == "enter" {
            self.submit_excluded_dir_input();
            cx.notify();
            return;
        }
        let clip_text = if (mods.control || mods.alt || mods.platform) && key_low == "v" {
            cx.read_from_clipboard().and_then(|item| item.text())
        } else {
            None
        };
        if apply_text_edit_key(
            &mut self.input,
            &key_low,
            event.keystroke.key_char.as_deref(),
            mods.control,
            mods.alt,
            mods.platform,
            clip_text.as_deref(),
        ) != TextEditOutcome::Ignored
        {
            self.input.reset_caret_blink();
            cx.notify();
        }
    }

    fn render_general_tab(&self, cx: &mut Context<Self>) -> gpui::Div {
        let m = self.theme.metrics();
        let cat_left = div()
            .flex_1()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(renku_checkbox(
                &self.theme,
                self.catalog.tr("Applications & Settings"),
                self.settings.enable_applications,
                cx.listener(|this, _ev, _win, cx| {
                    this.settings.enable_applications = !this.settings.enable_applications;
                    this.save();
                    cx.notify();
                }),
            ))
            .child(renku_checkbox(
                &self.theme,
                self.catalog.tr("Files & Folders"),
                self.settings.enable_files,
                cx.listener(|this, _ev, _win, cx| {
                    this.settings.enable_files = !this.settings.enable_files;
                    this.save();
                    cx.notify();
                }),
            ))
            .child(renku_checkbox(
                &self.theme,
                self.catalog.tr("Contacts, Mail & Media"),
                self.settings.enable_metadata,
                cx.listener(|this, _ev, _win, cx| {
                    this.settings.enable_metadata = !this.settings.enable_metadata;
                    this.save();
                    cx.notify();
                }),
            ));

        let cat_right = div()
            .flex_1()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(renku_checkbox(
                &self.theme,
                self.catalog.tr("Calculator & Developer Tools"),
                self.settings.enable_calculator,
                cx.listener(|this, _ev, _win, cx| {
                    this.settings.enable_calculator = !this.settings.enable_calculator;
                    this.save();
                    cx.notify();
                }),
            ))
            .child(renku_checkbox(
                &self.theme,
                self.catalog.tr("Capability Plugins"),
                self.settings.enable_plugins,
                cx.listener(|this, _ev, _win, cx| {
                    this.settings.enable_plugins = !this.settings.enable_plugins;
                    this.save();
                    cx.notify();
                }),
            ))
            .child(renku_checkbox(
                &self.theme,
                self.catalog.tr("System Actions & Shortcuts"),
                self.settings.enable_actions,
                cx.listener(|this, _ev, _win, cx| {
                    this.settings.enable_actions = !this.settings.enable_actions;
                    this.save();
                    cx.notify();
                }),
            ));

        let categories_box = renku_group_frame(
            &self.theme,
            div()
                .w_full()
                .p(px(12.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_size(px(m.plain_font))
                        .text_color(rgb(self.theme.panel_text))
                        .child(self.catalog.tr("Search Categories").to_string()),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .gap(px(16.0))
                        .child(cat_left)
                        .child(cat_right),
                ),
        );

        let behavior_box = renku_group_frame(
            &self.theme,
            div()
                .w_full()
                .p(px(12.0))
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_size(px(m.plain_font))
                        .text_color(rgb(self.theme.panel_text))
                        .child(self.catalog.tr("Behavior").to_string()),
                )
                .child(renku_checkbox(
                    &self.theme,
                    self.catalog.tr("Dismiss when clicking outside"),
                    self.settings.dismiss_on_blur,
                    cx.listener(|this, _ev, _win, cx| {
                        this.settings.dismiss_on_blur = !this.settings.dismiss_on_blur;
                        this.save();
                        cx.notify();
                    }),
                ))
                .child(renku_separator(&self.theme))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(renku_button(
                            &self.theme,
                            self.catalog.tr("Clear Recent History"),
                            ButtonStyle::Standard,
                            cx.listener(|this, _ev, _win, cx| {
                                match FrecencyStore::clear_file(&this.frecency_path) {
                                    Ok(()) => {
                                        this.set_catalog_feedback("Recent history cleared.", false);
                                    }
                                    Err(err) => {
                                        let msg = this.format_error(err);
                                        this.set_feedback(msg, true);
                                    }
                                }
                                cx.notify();
                            }),
                        ))
                        .child(renku_button(
                            &self.theme,
                            self.catalog.tr("Install Alt+Space Shortcut"),
                            ButtonStyle::Default,
                            cx.listener(|this, _ev, _win, cx| {
                                let bin = shortcut::resolve_install_binary_path(None);
                                match shortcut::install_global_shortcut(&bin) {
                                    Ok(msg) => this.set_feedback(msg, false),
                                    Err(err) => this.set_feedback(err, true),
                                }
                                cx.notify();
                            }),
                        )),
                ),
        );

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(categories_box)
            .child(behavior_box)
    }

    fn render_privacy_tab(
        &mut self,
        list_box_h: f32,
        input_focused: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let m = self.theme.metrics();
        let border_col = tint_color(self.theme.panel_bg, B_DARKEN_2_TINT);
        let inner_h = (list_box_h - LIST_FRAME_BORDER_PX).max(60.0);
        let row_h = m.plain_font + 20.0;
        let visible_rows = (inner_h / row_h).floor().max(1.0) as usize;
        self.scrollbar
            .update_bounds(self.settings.excluded_dirs.len(), visible_rows);

        let row_divider = if self.theme.is_dark() {
            tint_color(self.theme.doc_bg, 0.85)
        } else {
            tint_color(self.theme.doc_bg, 1.07)
        };

        let mut list_items = div()
            .flex_1()
            .min_w(px(0.0))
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
                    .flex_shrink_0()
                    .px(px(12.0))
                    .border_b_1()
                    .border_color(rgb(row_divider))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .pb(px(2.0))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_size(px(m.plain_font))
                            .text_color(rgb(self.theme.doc_text))
                            .child(dir),
                    )
                    .child(div().flex_shrink_0().child(renku_button(
                        &self.theme,
                        self.catalog.tr("Remove"),
                        ButtonStyle::Compact,
                        cx.listener(move |this, _ev, _win, cx| {
                            this.settings.remove_excluded_dir(idx);
                            this.save();
                            cx.notify();
                        }),
                    ))),
            );
        }

        let mut scroll_inner = div()
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_row()
            .border_1()
            .border_color(rgb(border_col))
            .on_scroll(cx.listener(Self::on_list_scroll))
            .child(list_items);

        if self.scrollbar.is_scrollable() {
            let arrow_count = if self.theme.double_arrows { 4.0 } else { 2.0 };
            let track_h = (inner_h - arrow_count * m.scrollbar_breadth).max(m.min_knob_size);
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
                inner_h,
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

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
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
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .overflow_hidden()
                            .child(renku_text_control_with_state(
                                &self.theme,
                                &self.input,
                                self.catalog.tr("Folder path (e.g. /boot/home/tmp)"),
                                m.plain_font,
                                if input_focused {
                                    ControlState::FOCUSED
                                } else {
                                    ControlState::NORMAL
                                },
                                None,
                            )),
                    )
                    .child(div().flex_shrink_0().child(renku_button(
                        &self.theme,
                        self.catalog.tr("Browse..."),
                        ButtonStyle::Standard,
                        cx.listener(|this, _ev, _win, cx| {
                            this.launch_folder_picker(cx);
                            cx.notify();
                        }),
                    )))
                    .child(div().flex_shrink_0().child(renku_button(
                        &self.theme,
                        self.catalog.tr("Add"),
                        ButtonStyle::Default,
                        cx.listener(|this, _ev, _win, cx| {
                            this.submit_excluded_dir_input();
                            cx.notify();
                        }),
                    ))),
            )
            .child(
                div()
                    .w_full()
                    .h(px(list_box_h))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .child(recessed_outer_frame(&self.theme, true, scroll_inner)),
            )
            .child(renku_separator(&self.theme))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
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
                            let dir = renku_kit::user_home_dir("/boot/home")
                                .join("config/non-packaged/add-ons/RenkuSpotLight");
                            let _ = renku_kit::create_private_dir_all(&dir);
                            let _ = Command::new("/bin/open").arg(&dir).spawn();
                        }),
                    )),
            )
    }
}

impl Focusable for SpotlightPrefsView {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for SpotlightPrefsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        renku_kit::flush_evicted_kit_images(window, cx);
        let window_active = window.is_window_active();
        if window_active && !self.focus_handle.is_focused(window) {
            window.focus(&self.focus_handle, cx);
        }
        let input_focused =
            self.tabs.selected == 1 && window_active && self.focus_handle.is_focused(window);
        self.input.ensure_caret_blink(input_focused, cx);
        #[cfg(test)]
        {
            self.caret_blink_armed = input_focused && !self.input.has_selection();
        }

        let m = self.theme.metrics();
        let vp_h = f32::from(window.viewport_size().height).max(400.0);
        let list_box_h = privacy_list_box_height(vp_h, &m, self.status_feedback.is_some());
        let tab_content = if self.tabs.selected == 0 {
            self.render_general_tab(cx)
        } else {
            self.render_privacy_tab(list_box_h, input_focused, cx)
        };

        let entity = cx.entity().clone();
        let on_tab_select = move |idx: usize, _ev: &MouseDownEvent, _win: &mut Window, app: &mut gpui::App| {
            entity.update(app, |this, cx| {
                this.tabs.select(idx);
                cx.notify();
            });
        };
        let tab_view = if self.animate_ui {
            renku_tab_view_animated(
                "sl-prefs-tabs",
                &self.theme,
                &self.tabs,
                on_tab_select,
                tab_content,
            )
        } else {
            renku_tab_view(&self.theme, &self.tabs, on_tab_select, tab_content)
        };

        let mut root = div()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .size_full()
            .bg(rgb(self.theme.panel_bg))
            .p(px(m.window_spacing))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(tab_view);

        if let Some(feedback) = &self.status_feedback {
            let (banner_bg, banner_border, banner_fg) =
                feedback_banner_palette(&self.theme, feedback.is_error);
            let banner = div()
                .bg(rgb(banner_bg))
                .border_1()
                .border_color(rgb(banner_border))
                .rounded(px(2.0))
                .px(px(10.0))
                .py(px(5.0))
                .text_size(px(m.sub_font))
                .text_color(rgb(banner_fg))
                .child(feedback.message.clone());
            if self.animate_ui {
                root = root.child(div().overflow_hidden().child(
                    banner.with_appear_transition(
                        "sl-prefs-feedback",
                        Transition::move_edge(Edge::Bottom, 6.0).combined(Transition::opacity()),
                        Motion::ease_out(ms(SPOTLIGHT_FEEDBACK_APPEAR_MS)),
                    ),
                ));
            } else {
                root = root.child(banner);
            }
        }

        root
    }
}

fn help_text() -> &'static str {
    concat!(
        "RenkuOS Spotlight Preferences — Configure Spotlight search categories, privacy, and plugins\n\n",
        "Usage: renku-spotlight-prefs [options]\n",
        "  --tab <0|1>              Open directly on General (0) or Privacy & Plugins (1)\n",
        "  --locale <locale>        Override locale (e.g. fr_FR.UTF-8, de_DE.UTF-8)\n",
        "  --headless-frames <N>    Render N frames headlessly for GPU verification\n",
        "  -h, --help               Show this help message"
    )
}

#[derive(Debug, Default, PartialEq, Eq)]
struct PrefsCliArgs {
    show_help: bool,
    headless_frames: Option<u32>,
    locale_override: Option<String>,
    initial_tab: usize,
}

fn parse_prefs_cli_args(args: &[OsString]) -> PrefsCliArgs {
    let mut parsed = PrefsCliArgs::default();
    let mut i = 1;
    while i < args.len() {
        match args[i].to_str() {
            Some("-h" | "--help") => {
                parsed.show_help = true;
                return parsed;
            }
            Some("--headless-frames") if i + 1 < args.len() => {
                parsed.headless_frames = Some(
                    args[i + 1]
                        .to_str()
                        .and_then(|s| s.parse::<u32>().ok())
                        .unwrap_or(10),
                );
                i += 2;
            }
            Some("--locale") if i + 1 < args.len() => {
                if let Some(s) = args[i + 1].to_str() {
                    parsed.locale_override = Some(s.to_string());
                }
                i += 2;
            }
            Some("--tab") if i + 1 < args.len() => {
                parsed.initial_tab = args[i + 1]
                    .to_str()
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(0);
                i += 2;
            }
            _ => i += 1,
        }
    }
    parsed
}

fn main() -> std::process::ExitCode {
    let args: Vec<OsString> = std::env::args_os().collect();
    let cli = parse_prefs_cli_args(&args);
    if cli.show_help {
        println!("{}", help_text());
        return std::process::ExitCode::SUCCESS;
    }
    let headless_frames = cli.headless_frames;
    let locale_override = cli.locale_override;
    let initial_tab = cli.initial_tab;

    let _headless_app = if headless_frames.is_some() {
        renku_window::App::init(PREFS_SIGNATURE).ok()
    } else {
        None
    };

    let platform = if let Some(frames) = headless_frames {
        RenkuPlatform::new_headless(frames)
    } else {
        match RenkuPlatform::new(PREFS_SIGNATURE) {
            Ok(p) => p,
            Err(err) => {
                eprintln!("[ERROR] failed to initialize RenkuPlatform: {err}");
                return std::process::ExitCode::FAILURE;
            }
        }
    };
    let catalog = match locale_override {
        Some(loc) => Catalog::for_locale(&loc),
        None => Catalog::from_environment(),
    };
    let window_title = catalog.tr("Spotlight Preferences").to_string();
    let animate_ui = headless_frames.is_none();
    let theme = HaikuTheme::from_system();

    Application::with_platform(platform).run(move |cx| {
        let m = theme.metrics();
        let display_size = cx.primary_display().map(|d| {
            let b = d.bounds();
            (f32::from(b.size.width), f32::from(b.size.height))
        });
        let (win_w, win_h) = scaled_clamped_window_size(
            PREFS_WINDOW_WIDTH,
            PREFS_WINDOW_HEIGHT,
            m.plain_font,
            display_size,
            48.0,
            72.0,
        );
        let bounds = Bounds::centered(None, size(px(win_w), px(win_h)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(window_title.into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |window, cx| {
                cx.new(|cx| {
                    SpotlightPrefsView::new(catalog, theme, initial_tab, animate_ui, window, cx)
                })
            },
        )
        .detach();
    });
    std::process::ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Keystroke, Modifiers, PlatformInput, Point};

    fn mouse_down(button: MouseButton, x: f32, y: f32) -> PlatformInput {
        PlatformInput::MouseDown(MouseDownEvent {
            button,
            position: Point::new(px(x), px(y)),
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        })
    }

    fn key_down(key: &str, key_char: Option<&str>) -> PlatformInput {
        PlatformInput::KeyDown(KeyDownEvent {
            keystroke: Keystroke {
                modifiers: Modifiers::default(),
                key: key.to_string(),
                key_char: key_char.map(String::from),
            },
            is_held: false,
            prefer_character_input: false,
        })
    }

    fn type_text(
        cx: &mut gpui::AsyncApp,
        any_win: gpui::AnyWindowHandle,
        text: &str,
    ) {
        for ch in text.chars() {
            let s = ch.to_string();
            let _ = cx.update_window(any_win, |_, window, cx| {
                window.dispatch_event(key_down(&s, Some(&s)), cx);
            });
        }
    }

    #[test]
    fn privacy_list_and_scrollbar_never_overflow_viewport_at_any_scroll_offset() {
        for font_size in [12.0_f32, 14.0, 18.0] {
            let mut theme = HaikuTheme::light();
            theme.plain_font_size = font_size;
            let m = theme.metrics();
            for vp_h in [530.0_f32, PREFS_WINDOW_HEIGHT] {
                for has_feedback in [false, true] {
                    let box_h = privacy_list_box_height(vp_h, &m, has_feedback);
                    assert!(
                        privacy_chrome_height(&m, has_feedback) + box_h <= vp_h + 0.5,
                        "chrome + list box overflowed viewport at font={font_size}, vp_h={vp_h}, feedback={has_feedback}"
                    );

                    let inner_h = (box_h - LIST_FRAME_BORDER_PX).max(60.0);
                    let row_h = m.plain_font + 20.0;
                    let visible_rows = (inner_h / row_h).floor().max(1.0) as usize;
                    assert!(
                        (visible_rows as f32) * row_h <= inner_h + 0.01,
                        "rendered rows overflow list box at font={font_size}"
                    );
                    let leftover = inner_h - (visible_rows as f32) * row_h;
                    assert!(
                        leftover < 1.0,
                        "list box has {leftover}px blank gap below last visible row at font={font_size}, vp_h={vp_h}, feedback={has_feedback}"
                    );

                    let mut sb = ScrollBarState::with_bounds(12, visible_rows);
                    let arrow_count = if theme.double_arrows { 4.0 } else { 2.0 };
                    let track_h =
                        (inner_h - arrow_count * m.scrollbar_breadth).max(m.min_knob_size);
                    for offset in 0..=sb.max_offset() {
                        sb.offset = offset;
                        let (thumb_top, thumb_h, _travel) = sb.thumb_geometry(
                            track_h,
                            theme.proportional_scrollbar,
                            m.min_knob_size,
                        );
                        let scrollbar_total =
                            arrow_count * m.scrollbar_breadth + thumb_top + thumb_h;
                        assert!(
                            scrollbar_total <= inner_h + 0.5,
                            "scrollbar expanded past inner_h ({scrollbar_total} > {inner_h}) at font={font_size}, offset={offset}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn headless_prefs_general_and_privacy_tabs_persist_and_validate_inputs() {
        let tmp = std::env::temp_dir().join(format!("renku_spotlight_prefs_e2e_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let settings_path = tmp.join("settings.conf");
        let frecency_path = tmp.join("frecency.conf");
        std::fs::write(&frecency_path, "# dummy frecency\n").unwrap();

        let platform = RenkuPlatform::new_headless_software(2);
        let sp = settings_path.clone();
        let fp = frecency_path.clone();
        let sp_check = settings_path.clone();
        let fp_check = frecency_path.clone();
        let passed = std::rc::Rc::new(std::cell::Cell::new(false));
        let passed_app = passed.clone();

        Application::with_platform(platform).run(move |cx| {
            let bounds = Bounds::centered(
                None,
                size(px(PREFS_WINDOW_WIDTH), px(PREFS_WINDOW_HEIGHT)),
                cx,
            );
            let open_task = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: None,
                    ..Default::default()
                },
                move |window, cx| {
                    let catalog = Catalog::for_locale("en");
                    let theme = HaikuTheme::light();
                    cx.new(|cx| {
                        SpotlightPrefsView::new_with_paths(
                            catalog, theme, 0, false, sp, fp, window, cx,
                        )
                    })
                },
            );

            let passed_win = passed_app.clone();
            cx.spawn(async move |cx| {
                let handle = open_task.await.unwrap();
                let any_win: gpui::AnyWindowHandle = handle.into();
                let draw = |cx: &mut gpui::AsyncApp| {
                    let _ = cx.update_window(any_win, |_, window, cx| {
                        let _ = window.draw(cx);
                    });
                };
                let dispatch = |cx: &mut gpui::AsyncApp, ev: PlatformInput| {
                    let _ = cx.update_window(any_win, |_, window, cx| {
                        window.dispatch_event(ev, cx);
                    });
                };

                draw(cx);

                // Tab 0 (General) does not render the text input -> caret blink must stay disarmed (0 Hz).
                let _ = handle.update(cx, |view, _, _| {
                    assert!(
                        !view.caret_blink_armed,
                        "General tab must keep caret blink disarmed at 0 Hz"
                    );
                });

                // 1. General tab: toggle category checkboxes and dismiss-on-blur via mouse clicks
                // Left column: Applications & Settings (row 0), Files & Folders (row 1), Contacts (row 2)
                dispatch(cx, mouse_down(MouseButton::Left, 70.0, 102.0));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert!(!view.settings.enable_applications, "Applications checkbox should toggle off");
                });
                let saved = SpotlightSettings::load_from(&sp_check);
                assert!(!saved.enable_applications, "settings.conf must persist enable_applications=false");

                // Right column: Calculator & Developer Tools
                dispatch(cx, mouse_down(MouseButton::Left, 410.0, 102.0));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert!(!view.settings.enable_calculator, "Calculator checkbox should toggle off");
                });

                // Dismiss when clicking outside checkbox
                dispatch(cx, mouse_down(MouseButton::Left, 70.0, 352.0));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert!(!view.settings.dismiss_on_blur, "dismiss_on_blur checkbox should toggle off");
                });
                let saved = SpotlightSettings::load_from(&sp_check);
                assert!(!saved.dismiss_on_blur);
                assert!(!saved.enable_calculator);

                // Clear Recent History button removes frecency.conf
                assert!(fp_check.exists());
                dispatch(cx, mouse_down(MouseButton::Left, 100.0, 400.0));
                draw(cx);
                assert!(!fp_check.exists(), "Clear Recent History must remove frecency.conf");
                let _ = handle.update(cx, |view, _, _| {
                    assert!(
                        view.status_feedback
                            .as_ref()
                            .is_some_and(|fb| !fb.is_error && fb.message.contains("Recent history cleared")),
                        "expected cleared feedback, got {:?}",
                        view.status_feedback
                    );
                });

                // 2. Switch to Privacy & Plugins tab via tab bar click
                dispatch(cx, mouse_down(MouseButton::Left, 140.0, 24.0));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert_eq!(view.tabs.selected, 1, "should switch to Privacy & Plugins tab");
                    assert!(
                        view.caret_blink_armed,
                        "Privacy & Plugins tab must arm caret blink timer"
                    );
                    view.status_feedback = None;
                });
                draw(cx);

                // 3. Submit empty input -> must show validation error feedback banner
                dispatch(cx, key_down("enter", None));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert!(
                        view.status_feedback.as_ref().is_some_and(|fb| fb.is_error),
                        "empty excluded dir submission must show validation error feedback, got {:?}",
                        view.status_feedback
                    );
                    view.status_feedback = None;
                });

                // 4. Submit relative directory -> must reject and show error banner
                type_text(cx, any_win, "relative/path");
                dispatch(cx, key_down("enter", None));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert!(
                        !view.settings.excluded_dirs.contains(&"relative/path".to_string()),
                        "relative path must be rejected"
                    );
                    assert!(
                        view.status_feedback.as_ref().is_some_and(|fb| fb.is_error),
                        "relative path rejection must show validation error banner, got {:?}",
                        view.status_feedback
                    );
                    view.input.clear();
                    view.status_feedback = None;
                });

                // 5. Add valid absolute directory -> added & persisted
                type_text(cx, any_win, "/boot/home/e2e_secret/");
                dispatch(cx, key_down("enter", None));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert!(
                        view.settings
                            .excluded_dirs
                            .contains(&"/boot/home/e2e_secret".to_string()),
                        "valid absolute dir must be added"
                    );
                    assert!(view.input.is_empty());
                    assert!(
                        view.status_feedback.as_ref().is_some_and(|fb| !fb.is_error),
                        "valid add must show non-error saved feedback"
                    );
                    view.status_feedback = None;
                });
                let saved = SpotlightSettings::load_from(&sp_check);
                assert!(saved
                    .excluded_dirs
                    .contains(&"/boot/home/e2e_secret".to_string()));

                // 6. Submit duplicate directory via Add button click -> must show error banner
                type_text(cx, any_win, "/boot/home/e2e_secret");
                dispatch(cx, mouse_down(MouseButton::Left, 705.0, 120.0));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert!(
                        view.status_feedback.as_ref().is_some_and(|fb| fb.is_error),
                        "duplicate excluded dir must show error banner, got {:?}",
                        view.status_feedback
                    );
                    view.input.clear();
                });

                // 7. Click Remove on first row -> removes & persists
                let first_dir = handle
                    .update(cx, |view, _, _| view.settings.excluded_dirs[0].clone())
                    .unwrap();
                dispatch(cx, mouse_down(MouseButton::Left, 680.0, 174.0));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert!(
                        !view.settings.excluded_dirs.contains(&first_dir),
                        "Remove button must remove row 0 ({first_dir})"
                    );
                });
                let saved = SpotlightSettings::load_from(&sp_check);
                assert!(!saved.excluded_dirs.contains(&first_dir));

                // 8. Click Reset Defaults -> restores defaults & persists
                dispatch(cx, mouse_down(MouseButton::Left, 90.0, 488.0));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert_eq!(view.settings, SpotlightSettings::default());
                });
                let saved = SpotlightSettings::load_from(&sp_check);
                assert_eq!(saved, SpotlightSettings::default());

                // 9. Switch back to General tab -> caret blink disarms back to 0 Hz
                dispatch(cx, mouse_down(MouseButton::Left, 50.0, 24.0));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert_eq!(view.tabs.selected, 0);
                    assert!(
                        !view.caret_blink_armed,
                        "switching back to General tab must disarm caret blink to 0 Hz"
                    );
                });

                passed_win.set(true);
                cx.update(|app| app.quit());
            })
            .detach();
        });

        let _ = std::fs::remove_dir_all(&tmp);
        assert!(passed.get(), "headless SpotlightPrefs interaction test did not complete");
    }

    #[test]
    fn prefs_cli_parses_help_and_options_cleanly() {
        let h1 = parse_prefs_cli_args(&[OsString::from("renku-spotlight-prefs"), OsString::from("-h")]);
        assert!(h1.show_help);
        let h2 = parse_prefs_cli_args(&[OsString::from("renku-spotlight-prefs"), OsString::from("--help")]);
        assert!(h2.show_help);
        assert!(help_text().contains("--tab"));
        assert!(help_text().contains("--locale"));
        assert!(help_text().contains("--help"));

        let opts = parse_prefs_cli_args(&[
            OsString::from("renku-spotlight-prefs"),
            OsString::from("--tab"),
            OsString::from("1"),
            OsString::from("--locale"),
            OsString::from("fr_FR.UTF-8"),
            OsString::from("--headless-frames"),
            OsString::from("5"),
        ]);
        assert!(!opts.show_help);
        assert_eq!(opts.initial_tab, 1);
        assert_eq!(opts.locale_override.as_deref(), Some("fr_FR.UTF-8"));
        assert_eq!(opts.headless_frames, Some(5));
    }
}
