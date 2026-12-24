// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Borderless RenkuOS Spotlight GPUI View.
//!
//! Reuses live configured Haiku/RenkuOS system colors (`ui_color`), font sizes
//! (`be_plain_font`), scrollbar preferences (`get_scroll_bar_info`), and native
//! HVIF app/file icons (`BNodeInfo::GetTrackerIcon`).

use crate::haiku_theme::{HaikuTheme, IconCache};
use crate::i18n::Catalog;
use crate::providers::{ResultAction, ResultCategory, SearchEngine, SearchResult};
use crate::settings::SpotlightSettings;
use crate::shortcut;
use gpui::{
    Context, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, ParentElement, Render, ScrollDelta, ScrollEvent, Styled, Window, div, img,
    prelude::FluentBuilder, px, rgb,
};
use std::process::Command;

pub struct SpotlightView {
    engine: SearchEngine,
    catalog: Catalog,
    settings: SpotlightSettings,
    theme: HaikuTheme,
    icons: IconCache,
    query: String,
    results: Vec<SearchResult>,
    selected_index: usize,
    scroll_offset: usize,
    last_visible_rows: usize,
    show_settings: bool,
    new_dir_input: String,
    focus_handle: FocusHandle,
    status_feedback: Option<String>,
}

impl SpotlightView {
    pub fn new(
        engine: SearchEngine,
        catalog: Catalog,
        settings: SpotlightSettings,
        theme: HaikuTheme,
        initial_query: String,
        open_settings: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let results = engine.search_filtered(&initial_query, 15, &settings);
        let focus_handle = cx.focus_handle();
        Self {
            engine,
            catalog,
            settings,
            theme,
            icons: IconCache::new(),
            query: initial_query,
            results,
            selected_index: 0,
            scroll_offset: 0,
            last_visible_rows: 7,
            show_settings: open_settings,
            new_dir_input: String::new(),
            focus_handle,
            status_feedback: None,
        }
    }

    fn row_height(&self) -> f32 {
        (self.theme.plain_font_size * 3.8).clamp(44.0, 56.0)
    }

    fn refresh_results(&mut self) {
        self.results = self.engine.search_filtered(&self.query, 15, &self.settings);
        self.selected_index = 0;
        self.scroll_offset = 0;
        self.status_feedback = None;
    }

    fn save_settings_and_refresh(&mut self) {
        let _ = self.settings.save_default();
        self.refresh_results();
    }

    fn clamp_scroll(&mut self, visible_rows: usize) {
        let max_scroll = self.results.len().saturating_sub(visible_rows);
        if self.scroll_offset > max_scroll {
            self.scroll_offset = max_scroll;
        }
    }

    fn ensure_selected_visible(&mut self, visible_rows: usize) {
        if self.selected_index < self.scroll_offset {
            self.scroll_offset = self.selected_index;
        } else if visible_rows > 0 && self.selected_index >= self.scroll_offset + visible_rows {
            self.scroll_offset = self.selected_index + 1 - visible_rows;
        }
        self.clamp_scroll(visible_rows);
    }

    fn move_selection(&mut self, delta: isize) {
        if self.results.is_empty() {
            self.selected_index = 0;
            self.scroll_offset = 0;
            return;
        }
        let len = self.results.len() as isize;
        let next = (self.selected_index as isize + delta).rem_euclid(len);
        self.selected_index = next as usize;
        let vis = self.last_visible_rows.max(1);
        self.ensure_selected_visible(vis);
    }

    fn scroll_by(&mut self, delta: isize) {
        let vis = self.last_visible_rows.max(1);
        let max_scroll = self.results.len().saturating_sub(vis) as isize;
        let next = (self.scroll_offset as isize + delta).clamp(0, max_scroll);
        self.scroll_offset = next as usize;
    }

    fn execute_index(&mut self, idx: usize, reveal_in_tracker: bool, cx: &mut Context<Self>) {
        let Some(item) = self.results.get(idx).cloned() else {
            return;
        };
        match item.action {
            ResultAction::OpenPath(path) => {
                let target = if reveal_in_tracker {
                    path.parent().unwrap_or(&path).to_path_buf()
                } else {
                    path
                };
                let _ = Command::new("/bin/open").arg(&target).spawn();
                cx.quit();
            }
            ResultAction::CopyValue(val) => {
                self.status_feedback = Some(format!("{}: {}", self.catalog.tr("Copied"), val));
            }
            ResultAction::SystemCommand(cmd) => match cmd {
                "open-settings" => {
                    let _ = Command::new("/bin/open")
                        .arg("/boot/system/preferences/Appearance")
                        .spawn();
                    cx.quit();
                }
                "reboot" => {
                    let _ = Command::new("/bin/shutdown").arg("-r").spawn();
                    cx.quit();
                }
                _ => {
                    self.status_feedback = Some(self.catalog.tr(&item.title).to_string());
                }
            },
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if self.show_settings {
            match event.keystroke.key.as_str() {
                "escape" => {
                    self.show_settings = false;
                    cx.notify();
                }
                "backspace" => {
                    self.new_dir_input.pop();
                    cx.notify();
                }
                "enter" => {
                    if self.settings.add_excluded_dir(&self.new_dir_input) {
                        self.new_dir_input.clear();
                        self.save_settings_and_refresh();
                    }
                    cx.notify();
                }
                _ => {
                    if let Some(ch) = &event.keystroke.key_char {
                        if !event.keystroke.modifiers.control && !event.keystroke.modifiers.alt {
                            self.new_dir_input.push_str(ch);
                            cx.notify();
                        }
                    }
                }
            }
            return;
        }

        match event.keystroke.key.as_str() {
            "up" => {
                self.move_selection(-1);
                cx.notify();
            }
            "down" => {
                self.move_selection(1);
                cx.notify();
            }
            "backspace" => {
                self.query.pop();
                self.refresh_results();
                cx.notify();
            }
            "enter" => {
                let reveal = event.keystroke.modifiers.alt || event.keystroke.modifiers.platform;
                self.execute_index(self.selected_index, reveal, cx);
                cx.notify();
            }
            "escape" => {
                cx.quit();
            }
            _ => {
                if let Some(ch) = &event.keystroke.key_char {
                    if !event.keystroke.modifiers.control && !event.keystroke.modifiers.alt {
                        self.query.push_str(ch);
                        self.refresh_results();
                        cx.notify();
                    }
                }
            }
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
            self.scroll_by(-1);
            cx.notify();
        } else if dy < -0.1 {
            self.scroll_by(1);
            cx.notify();
        }
    }

    fn badge_color(&self, cat: ResultCategory) -> u32 {
        match cat {
            ResultCategory::Calculator => 0x16a394,
            ResultCategory::Applications => self.theme.control_highlight,
            ResultCategory::Files => 0xd98a12,
            ResultCategory::Plugins => 0x7e57c2,
            ResultCategory::Actions => 0x5c6bc0,
        }
    }

    fn badge_glyph(cat: ResultCategory) -> &'static str {
        match cat {
            ResultCategory::Calculator => "=",
            ResultCategory::Applications => "A",
            ResultCategory::Files => "F",
            ResultCategory::Plugins => "P",
            ResultCategory::Actions => ">",
        }
    }

    fn keycap(&self, label: &str) -> impl IntoElement {
        let cap_fs = (self.theme.plain_font_size - 2.0).max(10.0);
        div()
            .h(px(cap_fs + 10.0))
            .px(px(7.0))
            .pb(px(3.0))
            .bg(rgb(self.theme.control_bg))
            .border_1()
            .border_color(rgb(self.theme.control_border))
            .rounded(px(2.0))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(cap_fs))
            .text_color(rgb(self.theme.control_text))
            .child(label.to_string())
    }

    /// Native Haiku-style vertical scrollbar matching `HaikuControlLook` & `scroll_bar_info`:
    /// - Clickable track segments above/below thumb for instant page jump
    /// - Respects configured `double_arrows`, `proportional_scrollbar`, and `B_SCROLL_BAR_THUMB_COLOR`
    fn render_scrollbar(
        &self,
        total: usize,
        visible: usize,
        track_height: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let arrow_count = if self.theme.double_arrows { 4.0 } else { 2.0 };
        let inner_h = (track_height - arrow_count * 14.0).max(40.0);
        let max_scroll = total.saturating_sub(visible).max(1);
        let thumb_h = if self.theme.proportional_scrollbar {
            ((visible as f32 / total.max(1) as f32) * inner_h).clamp(24.0, inner_h)
        } else {
            32.0_f32.min(inner_h)
        };
        let thumb_top = (self.scroll_offset as f32 / max_scroll as f32) * (inner_h - thumb_h);
        let track_bg = HaikuTheme::shade(self.theme.panel_bg, -12);
        let border_col = HaikuTheme::shade(self.theme.panel_bg, -48);
        let thumb_bg = self.theme.scrollbar_thumb;
        let thumb_hi = HaikuTheme::shade(thumb_bg, 22);
        let arrow_bg = self.theme.control_bg;
        let arrow_fg = self.theme.control_text;
        let page = visible.max(1) as isize;

        let make_arrow = |glyph: &'static str, delta: isize, cx: &mut Context<Self>| {
            div()
                .w_full()
                .h(px(14.0))
                .pb(px(1.0))
                .bg(rgb(arrow_bg))
                .border_b_1()
                .border_color(rgb(border_col))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(9.0))
                .text_color(rgb(arrow_fg))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev, _win, cx| {
                        this.scroll_by(delta);
                        cx.notify();
                    }),
                )
                .child(glyph)
        };

        let mut bar = div()
            .w(px(14.0))
            .h_full()
            .bg(rgb(track_bg))
            .border_l_1()
            .border_color(rgb(border_col))
            .flex()
            .flex_col()
            .child(make_arrow("^", -1, cx));

        if self.theme.double_arrows {
            bar = bar.child(make_arrow("v", 1, cx));
        }

        // Track with clickable page-up above thumb, beveled Haiku thumb, and clickable page-down below
        bar = bar.child(
            div()
                .flex_1()
                .w_full()
                .bg(rgb(track_bg))
                .flex()
                .flex_col()
                .child(
                    div()
                        .w_full()
                        .h(px(thumb_top))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _ev, _win, cx| {
                                this.scroll_by(-page);
                                cx.notify();
                            }),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(thumb_h))
                        .bg(rgb(thumb_bg))
                        .border_1()
                        .border_color(rgb(border_col))
                        .child(
                            div()
                                .size_full()
                                .border_t_1()
                                .border_l_1()
                                .border_color(rgb(thumb_hi))
                                .flex()
                                .flex_col()
                                .items_center()
                                .justify_center()
                                .gap(px(2.0))
                                .child(div().w(px(6.0)).h(px(1.0)).bg(rgb(border_col)))
                                .child(div().w(px(6.0)).h(px(1.0)).bg(rgb(border_col))),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .w_full()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _ev, _win, cx| {
                                this.scroll_by(page);
                                cx.notify();
                            }),
                        ),
                ),
        );

        if self.theme.double_arrows {
            bar = bar.child(make_arrow("^", -1, cx));
        }
        bar.child(make_arrow("v", 1, cx))
    }

    fn render_results_list(
        &mut self,
        visible_rows: usize,
        list_height: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let list_bg = self.theme.list_bg;
        let header_bg = HaikuTheme::shade(self.theme.panel_bg, 6);
        let border_col = HaikuTheme::shade(self.theme.panel_bg, -24);
        let row_h = self.row_height();
        let body_fs = self.theme.plain_font_size;
        let sub_fs = (body_fs - 1.5).max(10.0);

        let mut items_col = div()
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(list_bg))
            .overflow_hidden();

        if self.results.is_empty() {
            items_col = items_col.child(
                div()
                    .p(px(18.0))
                    .text_size(px(body_fs))
                    .text_color(rgb(HaikuTheme::shade(self.theme.list_text, 90)))
                    .child(self.catalog.tr("No matching results").to_string()),
            );
        } else {
            let start = self.scroll_offset;
            let end = (start + visible_rows).min(self.results.len());
            let mut last_category: Option<ResultCategory> = None;

            for idx in start..end {
                let item = self.results[idx].clone();
                if last_category != Some(item.category) {
                    last_category = Some(item.category);
                    let header_label = self.catalog.tr(item.category.catalog_key()).to_string();
                    items_col = items_col.child(
                        div()
                            .w_full()
                            .h(px(22.0))
                            .pb(px(1.0))
                            .bg(rgb(header_bg))
                            .border_b_1()
                            .border_color(rgb(border_col))
                            .px(px(10.0))
                            .flex()
                            .items_center()
                            .text_size(px((body_fs - 2.0).max(9.5)))
                            .text_color(rgb(HaikuTheme::shade(self.theme.panel_text, 80)))
                            .child(header_label),
                    );
                }

                let selected = idx == self.selected_index;
                let row_bg = if selected {
                    self.theme.list_selected_bg
                } else {
                    list_bg
                };
                let title_fg = if selected {
                    self.theme.list_selected_text
                } else {
                    self.theme.list_text
                };
                let sub_fg = if selected {
                    HaikuTheme::shade(self.theme.list_selected_text, 40)
                } else {
                    HaikuTheme::shade(self.theme.list_text, 92)
                };
                let title = self.catalog.tr(&item.title).to_string();
                let icon_img = item
                    .path
                    .as_deref()
                    .and_then(|p| self.icons.get_or_load(p, 24));

                let icon_el = if let Some(handle) = icon_img {
                    div()
                        .w(px(24.0))
                        .h(px(24.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(img(handle).w(px(24.0)).h(px(24.0)))
                } else {
                    div()
                        .w(px(24.0))
                        .h(px(24.0))
                        .pb(px(2.0))
                        .rounded(px(3.0))
                        .bg(rgb(self.badge_color(item.category)))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(sub_fs))
                        .text_color(rgb(0xffffff))
                        .child(Self::badge_glyph(item.category))
                };

                items_col = items_col.child(
                    div()
                        .w_full()
                        .h(px(row_h))
                        .px(px(10.0))
                        .py(px(5.0))
                        .bg(rgb(row_bg))
                        .border_b_1()
                        .border_color(rgb(HaikuTheme::shade(row_bg, -14)))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(9.0))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, ev: &MouseDownEvent, _win, cx| {
                                this.selected_index = idx;
                                if ev.click_count >= 2 {
                                    let reveal = ev.modifiers.alt || ev.modifiers.platform;
                                    this.execute_index(idx, reveal, cx);
                                }
                                cx.notify();
                            }),
                        )
                        .child(icon_el)
                        .child(
                            div()
                                .flex_1()
                                .pr(px(4.0))
                                .overflow_hidden()
                                .flex()
                                .flex_col()
                                .justify_center()
                                .gap(px(1.0))
                                .child(
                                    div()
                                        .text_size(px(body_fs))
                                        .text_color(rgb(title_fg))
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .text_size(px(sub_fs))
                                        .text_color(rgb(sub_fg))
                                        .child(item.subtitle),
                                ),
                        ),
                );
            }
        }

        let mut container = div()
            .w(px(384.0))
            .h_full()
            .flex()
            .flex_row()
            .on_scroll(cx.listener(Self::on_list_scroll))
            .child(items_col);

        if self.results.len() > visible_rows {
            container = container.child(self.render_scrollbar(
                self.results.len(),
                visible_rows,
                list_height,
                cx,
            ));
        }

        container
    }

    fn render_preview_pane(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let doc_bg = self.theme.doc_bg;
        let doc_text = self.theme.doc_text;
        let body_fs = self.theme.plain_font_size;
        let sub_fs = (body_fs - 1.5).max(10.0);
        let head_fs = body_fs + 5.0;

        let mut pane = div()
            .flex_1()
            .h_full()
            .bg(rgb(doc_bg))
            .p(px(20.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            .overflow_hidden();

        let Some(selected) = self.results.get(self.selected_index).cloned() else {
            return pane.child(
                div()
                    .text_size(px(body_fs))
                    .text_color(rgb(HaikuTheme::shade(doc_text, 90)))
                    .child(self.catalog.tr("No matching results").to_string()),
            );
        };

        let heading = self.catalog.tr(&selected.detail_heading).to_string();
        let selected_idx = self.selected_index;
        let primary_label = match selected.action {
            ResultAction::OpenPath(_) => self.catalog.tr("Open").to_string(),
            ResultAction::CopyValue(_) => self.catalog.tr("Copy").to_string(),
            ResultAction::SystemCommand(_) => self.catalog.tr("Run").to_string(),
        };
        let has_path = matches!(selected.action, ResultAction::OpenPath(_));

        let large_icon = selected
            .path
            .as_deref()
            .and_then(|p| self.icons.get_or_load(p, 48));

        let icon_el = if let Some(handle) = large_icon {
            div()
                .w(px(48.0))
                .h(px(48.0))
                .flex()
                .items_center()
                .justify_center()
                .child(img(handle).w(px(48.0)).h(px(48.0)))
        } else {
            div()
                .w(px(44.0))
                .h(px(48.0))
                .pb(px(3.0))
                .rounded(px(3.0))
                .bg(rgb(self.badge_color(selected.category)))
                .border_1()
                .border_color(rgb(self.theme.control_border))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(head_fs))
                .text_color(rgb(0xffffff))
                .child(Self::badge_glyph(selected.category))
        };

        let badge_fs = (body_fs - 2.5).max(10.0);
        let mut badge_row = div().flex().flex_row().items_center().gap(px(6.0));
        for b in &selected.badges {
            badge_row = badge_row.child(
                div()
                    .h(px(badge_fs + 10.0))
                    .bg(rgb(self.theme.control_bg))
                    .border_1()
                    .border_color(rgb(self.theme.control_border))
                    .rounded(px(2.0))
                    .px(px(8.0))
                    .pb(px(3.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(badge_fs))
                    .text_color(rgb(self.theme.control_text))
                    .child(self.catalog.tr(b).to_string()),
            );
        }

        pane = pane
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(14.0))
                    .child(icon_el)
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .items_start()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(head_fs))
                                    .text_color(rgb(doc_text))
                                    .child(heading),
                            )
                            .child(badge_row),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .h(px(1.0))
                    .bg(rgb(HaikuTheme::shade(self.theme.panel_bg, -8))),
            )
            .child(
                div()
                    .w_full()
                    .bg(rgb(HaikuTheme::shade(doc_bg, -8)))
                    .border_1()
                    .border_color(rgb(HaikuTheme::shade(self.theme.panel_bg, -8)))
                    .rounded(px(2.0))
                    .p(px(10.0))
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .child(
                        div()
                            .text_size(px(sub_fs))
                            .text_color(rgb(HaikuTheme::shade(doc_text, 85)))
                            .child(self.catalog.tr(selected.category.catalog_key()).to_string()),
                    )
                    .child(
                        div()
                            .text_size(px(body_fs))
                            .text_color(rgb(doc_text))
                            .child(selected.subtitle.clone()),
                    ),
            );

        let btn_h = body_fs + 16.0;
        let mut actions_row = div().flex().flex_row().items_center().gap(px(8.0)).child(
            div()
                .h(px(btn_h))
                .px(px(16.0))
                .pb(px(4.0))
                .bg(rgb(self.theme.control_highlight))
                .border_1()
                .border_color(rgb(HaikuTheme::shade(self.theme.control_highlight, -24)))
                .rounded(px(2.0))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(body_fs))
                .text_color(rgb(0xffffff))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev, _win, cx| {
                        this.execute_index(selected_idx, false, cx);
                        cx.notify();
                    }),
                )
                .child(primary_label),
        );

        if has_path {
            actions_row = actions_row.child(
                div()
                    .h(px(btn_h))
                    .px(px(14.0))
                    .pb(px(4.0))
                    .bg(rgb(self.theme.control_bg))
                    .border_1()
                    .border_color(rgb(self.theme.control_border))
                    .rounded(px(2.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(body_fs))
                    .text_color(rgb(self.theme.control_text))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _ev, _win, cx| {
                            this.execute_index(selected_idx, true, cx);
                            cx.notify();
                        }),
                    )
                    .child(self.catalog.tr("Reveal in Tracker").to_string()),
            );
        }

        pane = pane.child(actions_row);

        if !selected.detail_lines.is_empty() {
            let mut body = div().flex().flex_col().gap(px(4.0));
            for line in selected.detail_lines.iter().take(10) {
                body = body.child(
                    div()
                        .text_size(px(body_fs))
                        .text_color(rgb(doc_text))
                        .child(line.clone()),
                );
            }
            pane = pane.child(body);
        }

        if let Some(feedback) = &self.status_feedback {
            pane = pane.child(
                div()
                    .mt(px(4.0))
                    .bg(rgb(0xeaf3fb))
                    .border_1()
                    .border_color(rgb(self.theme.control_highlight))
                    .rounded(px(2.0))
                    .px(px(10.0))
                    .py(px(6.0))
                    .text_size(px(body_fs))
                    .text_color(rgb(self.theme.control_highlight))
                    .child(feedback.clone()),
            );
        }

        pane
    }

    fn render_settings_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let body_fs = self.theme.plain_font_size;
        let sub_fs = (body_fs - 1.5).max(10.0);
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

        for (idx, dir) in self.settings.excluded_dirs.iter().enumerate().take(8) {
            list = list.child(
                div()
                    .w_full()
                    .h(px(30.0))
                    .px(px(12.0))
                    .border_b_1()
                    .border_color(rgb(HaikuTheme::shade(self.theme.doc_bg, -18)))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(body_fs))
                            .text_color(rgb(self.theme.doc_text))
                            .child(dir.clone()),
                    )
                    .child(
                        div()
                            .h(px(22.0))
                            .px(px(8.0))
                            .pb(px(2.0))
                            .bg(rgb(self.theme.control_bg))
                            .border_1()
                            .border_color(rgb(border_col))
                            .rounded(px(2.0))
                            .flex()
                            .items_center()
                            .text_size(px(sub_fs))
                            .text_color(rgb(self.theme.control_text))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _ev, _win, cx| {
                                    this.settings.remove_excluded_dir(idx);
                                    this.save_settings_and_refresh();
                                    cx.notify();
                                }),
                            )
                            .child(self.catalog.tr("Remove").to_string()),
                    ),
            );
        }

        let input_display = if self.new_dir_input.is_empty() {
            self.catalog
                .tr("Type a directory path to exclude (e.g. /boot/home/tmp)...")
                .to_string()
        } else {
            self.new_dir_input.clone()
        };
        let input_color = if self.new_dir_input.is_empty() {
            HaikuTheme::shade(self.theme.doc_text, 110)
        } else {
            self.theme.doc_text
        };

        let mut panel = div()
            .flex_1()
            .w_full()
            .bg(rgb(self.theme.panel_bg))
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .overflow_hidden()
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(body_fs + 3.0))
                                    .text_color(rgb(self.theme.panel_text))
                                    .child(self.catalog.tr("Excluded Directories").to_string()),
                            )
                            .child(
                                div()
                                    .text_size(px(sub_fs))
                                    .text_color(rgb(HaikuTheme::shade(self.theme.panel_text, 80)))
                                    .child(
                                        self.catalog
                                            .tr("Directories skipped during live search.")
                                            .to_string(),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .h(px(26.0))
                            .px(px(12.0))
                            .pb(px(2.0))
                            .bg(rgb(self.theme.control_highlight))
                            .border_1()
                            .border_color(rgb(HaikuTheme::shade(
                                self.theme.control_highlight,
                                -24,
                            )))
                            .rounded(px(2.0))
                            .flex()
                            .items_center()
                            .text_size(px(body_fs))
                            .text_color(rgb(0xffffff))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _ev, _win, cx| {
                                    this.show_settings = false;
                                    cx.notify();
                                }),
                            )
                            .child(self.catalog.tr("Done").to_string()),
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
                            .h(px(30.0))
                            .px(px(10.0))
                            .bg(rgb(self.theme.doc_bg))
                            .border_1()
                            .border_color(rgb(border_col))
                            .rounded(px(2.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .child(
                                div()
                                    .text_size(px(body_fs))
                                    .text_color(rgb(input_color))
                                    .child(input_display),
                            ),
                    )
                    .child(
                        div()
                            .h(px(30.0))
                            .px(px(14.0))
                            .pb(px(2.0))
                            .bg(rgb(self.theme.control_bg))
                            .border_1()
                            .border_color(rgb(border_col))
                            .rounded(px(2.0))
                            .flex()
                            .items_center()
                            .text_size(px(body_fs))
                            .text_color(rgb(self.theme.control_text))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _ev, _win, cx| {
                                    if this.settings.add_excluded_dir(&this.new_dir_input) {
                                        this.new_dir_input.clear();
                                        this.save_settings_and_refresh();
                                    }
                                    cx.notify();
                                }),
                            )
                            .child(self.catalog.tr("Add").to_string()),
                    ),
            )
            .child(list)
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .h(px(26.0))
                            .px(px(12.0))
                            .pb(px(2.0))
                            .bg(rgb(self.theme.control_bg))
                            .border_1()
                            .border_color(rgb(border_col))
                            .rounded(px(2.0))
                            .flex()
                            .items_center()
                            .text_size(px(sub_fs))
                            .text_color(rgb(self.theme.control_text))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _ev, _win, cx| {
                                    this.settings.reset_defaults();
                                    this.save_settings_and_refresh();
                                    cx.notify();
                                }),
                            )
                            .child(self.catalog.tr("Reset Defaults").to_string()),
                    )
                    .child(
                        div()
                            .h(px(26.0))
                            .px(px(12.0))
                            .pb(px(2.0))
                            .bg(rgb(self.theme.control_bg))
                            .border_1()
                            .border_color(rgb(border_col))
                            .rounded(px(2.0))
                            .flex()
                            .items_center()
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
            panel = panel.child(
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

        panel
    }
}

impl Focusable for SpotlightView {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for SpotlightView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focus_handle.is_focused(window) {
            window.focus(&self.focus_handle, cx);
        }

        let vp_h = f32::from(window.viewport_size().height);
        let list_h = (vp_h - 114.0).max(160.0);
        let row_h = self.row_height();
        let visible_rows = (((list_h - 46.0) / row_h).floor() as usize).max(3);
        self.last_visible_rows = visible_rows;
        self.clamp_scroll(visible_rows);

        let is_empty = self.query.is_empty();
        let placeholder = self
            .catalog
            .tr("Search apps, files, or calculate...")
            .to_string();
        let shortcut_badge = self.catalog.tr("Alt+Space").to_string();
        let panel_bg = self.theme.panel_bg;
        let border_col = self.theme.control_border;
        let outer_border = HaikuTheme::shade(panel_bg, -60);
        let bevel_hi = HaikuTheme::shade(panel_bg, 32);
        let body_fs = self.theme.plain_font_size;
        let sub_fs = (body_fs - 1.5).max(10.0);
        let input_fs = body_fs + 5.0;

        let main_body = if self.show_settings {
            div()
                .flex_1()
                .w_full()
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(self.render_settings_panel(cx))
        } else {
            let left = self.render_results_list(visible_rows, list_h, cx);
            let right = self.render_preview_pane(cx);
            div()
                .flex_1()
                .w_full()
                .flex()
                .flex_row()
                .overflow_hidden()
                .child(left)
                .child(div().w(px(1.0)).h_full().bg(rgb(border_col)))
                .child(right)
        };

        div()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .size_full()
            .bg(rgb(panel_bg))
            .border_1()
            .border_color(rgb(outer_border))
            .child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .border_t_1()
                    .border_l_1()
                    .border_color(rgb(bevel_hi))
                    // Subtle 12px top drag handle strip
                    .child(
                        div()
                            .w_full()
                            .h(px(12.0))
                            .bg(rgb(panel_bg))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .w(px(28.0))
                                    .h(px(2.0))
                                    .bg(rgb(border_col))
                                    .rounded(px(1.0)),
                            ),
                    )
                    // Top Search Bar
                    .child(
                        div()
                            .w_full()
                            .px(px(10.0))
                            .pb(px(10.0))
                            .pt(px(2.0))
                            .bg(rgb(panel_bg))
                            .border_b_1()
                            .border_color(rgb(border_col))
                            .child(
                                div()
                                    .w_full()
                                    .h(px(44.0))
                                    .px(px(12.0))
                                    .bg(rgb(self.theme.doc_bg))
                                    .border_1()
                                    .border_color(rgb(border_col))
                                    .rounded(px(2.0))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(10.0))
                                    .child(if is_empty {
                                        div()
                                            .flex_1()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .child(
                                                div()
                                                    .w(px(1.5))
                                                    .h(px(input_fs + 4.0))
                                                    .bg(rgb(self.theme.control_highlight))
                                                    .mr(px(4.0)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(input_fs - 1.0))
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
                                                    .text_size(px(input_fs))
                                                    .text_color(rgb(self.theme.doc_text))
                                                    .child(self.query.clone()),
                                            )
                                            .child(
                                                div()
                                                    .w(px(1.5))
                                                    .h(px(input_fs + 4.0))
                                                    .bg(rgb(self.theme.doc_text))
                                                    .ml(px(2.0)),
                                            )
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.0))
                                            .when(!is_empty, |row| {
                                                row.child(
                                                    div()
                                                        .h(px(sub_fs + 12.0))
                                                        .px(px(9.0))
                                                        .pb(px(3.0))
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
                                                                this.query.clear();
                                                                this.refresh_results();
                                                                cx.notify();
                                                            }),
                                                        )
                                                        .child(self.catalog.tr("Clear").to_string()),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .h(px(sub_fs + 12.0))
                                                    .px(px(9.0))
                                                    .pb(px(3.0))
                                                    .bg(rgb(if self.show_settings {
                                                        self.theme.control_highlight
                                                    } else {
                                                        self.theme.control_bg
                                                    }))
                                                    .border_1()
                                                    .border_color(rgb(if self.show_settings {
                                                        HaikuTheme::shade(
                                                            self.theme.control_highlight,
                                                            -24,
                                                        )
                                                    } else {
                                                        border_col
                                                    }))
                                                    .rounded(px(2.0))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_size(px(sub_fs))
                                                    .text_color(rgb(if self.show_settings {
                                                        0xffffff
                                                    } else {
                                                        self.theme.control_text
                                                    }))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _ev, _win, cx| {
                                                            this.show_settings =
                                                                !this.show_settings;
                                                            cx.notify();
                                                        }),
                                                    )
                                                    .child(self.catalog.tr("Settings").to_string()),
                                            )
                                            .child(
                                                div()
                                                    .h(px(sub_fs + 12.0))
                                                    .px(px(9.0))
                                                    .pb(px(3.0))
                                                    .bg(rgb(self.theme.control_bg))
                                                    .border_1()
                                                    .border_color(rgb(border_col))
                                                    .rounded(px(2.0))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_size(px(sub_fs))
                                                    .text_color(rgb(self.theme.control_text))
                                                    .child(shortcut_badge),
                                            ),
                                    ),
                            ),
                    )
                    .child(main_body)
                    // Bottom Status Bar
                    .child(
                        div()
                            .w_full()
                            .h(px(sub_fs + 18.0))
                            .pl(px(12.0))
                            .pr(px(4.0))
                            .bg(rgb(panel_bg))
                            .border_t_1()
                            .border_color(rgb(border_col))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(5.0))
                                            .child(self.keycap("Enter"))
                                            .child(
                                                div()
                                                    .text_size(px(sub_fs))
                                                    .text_color(rgb(self.theme.panel_text))
                                                    .child(self.catalog.tr("Open").to_string()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(5.0))
                                            .child(self.keycap("Alt+Enter"))
                                            .child(
                                                div()
                                                    .text_size(px(sub_fs))
                                                    .text_color(rgb(self.theme.panel_text))
                                                    .child(
                                                        self.catalog
                                                            .tr("Reveal in Tracker")
                                                            .to_string(),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(5.0))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|_this, _ev, _win, cx| {
                                                    cx.quit();
                                                }),
                                            )
                                            .child(self.keycap("Esc"))
                                            .child(
                                                div()
                                                    .text_size(px(sub_fs))
                                                    .text_color(rgb(self.theme.panel_text))
                                                    .child(self.catalog.tr("Close").to_string()),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .text_size(px(sub_fs))
                                            .text_color(rgb(HaikuTheme::shade(
                                                self.theme.panel_text,
                                                75,
                                            )))
                                            .child(format!(
                                                "{} {}",
                                                self.results.len(),
                                                self.catalog.tr("results")
                                            )),
                                    )
                                    .child(
                                        div()
                                            .w(px(16.0))
                                            .h(px(16.0))
                                            .flex()
                                            .flex_col()
                                            .items_end()
                                            .justify_end()
                                            .gap(px(2.0))
                                            .pb(px(2.0))
                                            .pr(px(2.0))
                                            .child(div().w(px(10.0)).h(px(1.5)).bg(rgb(border_col)))
                                            .child(div().w(px(7.0)).h(px(1.5)).bg(rgb(border_col)))
                                            .child(div().w(px(4.0)).h(px(1.5)).bg(rgb(border_col))),
                                    ),
                            ),
                    ),
            )
    }
}
