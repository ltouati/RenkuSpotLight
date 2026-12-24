// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Borderless RenkuOS Spotlight GPUI View (matches §1.1 visual & layout spec).
//!
//! Layout (`780px x 480px`, borderless beveled `#D8D8D8`/`#E6E6E6` panel, NO title tab):
//! - Top search bar (`52px`, inset `#FFFFFF` field, `1px #A8A8A8`, `Alt+Space` keycap badge)
//! - 45% / 55% split body with `1px #BDBDBD` vertical divider:
//!   - Left: `#F4F4F4` categorized results list (`#E6E6E6` uppercase headers, `#336698` selected row)
//!   - Right: `#FFFFFF` live preview pane (icon badge, title, metadata pills, bounded snippet)
//! - Bottom status bar (`28px`, `#E0E0E0`, `1px #BDBDBD` top hairline, localized hints)

use crate::i18n::Catalog;
use crate::providers::{ResultAction, ResultCategory, SearchEngine, SearchResult};
use gpui::{
    Context, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    Render, Styled, Window, div, px, rgb,
};
use std::process::Command;

pub struct SpotlightView {
    engine: SearchEngine,
    catalog: Catalog,
    query: String,
    results: Vec<SearchResult>,
    selected_index: usize,
    focus_handle: FocusHandle,
    status_feedback: Option<String>,
}

impl SpotlightView {
    pub fn new(
        engine: SearchEngine,
        catalog: Catalog,
        initial_query: String,
        cx: &mut Context<Self>,
    ) -> Self {
        let results = engine.search(&initial_query, 5);
        let focus_handle = cx.focus_handle();
        Self {
            engine,
            catalog,
            query: initial_query,
            results,
            selected_index: 0,
            focus_handle,
            status_feedback: None,
        }
    }

    fn refresh_results(&mut self) {
        self.results = self.engine.search(&self.query, 5);
        if self.selected_index >= self.results.len() {
            self.selected_index = 0;
        }
        self.status_feedback = None;
    }

    fn move_selection(&mut self, delta: isize) {
        if self.results.is_empty() {
            self.selected_index = 0;
            return;
        }
        let len = self.results.len() as isize;
        let next = (self.selected_index as isize + delta).rem_euclid(len);
        self.selected_index = next as usize;
    }

    fn execute_selected(&mut self, reveal_in_tracker: bool, cx: &mut Context<Self>) {
        let Some(item) = self.results.get(self.selected_index).cloned() else {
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
                self.status_feedback = Some(format!("= {}", val));
            }
            ResultAction::SystemCommand(cmd) => {
                match cmd {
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
                        self.status_feedback = Some(format!("Action queued: {}", cmd));
                    }
                }
            }
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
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
                self.execute_selected(reveal, cx);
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

    fn badge_color(cat: ResultCategory) -> u32 {
        match cat {
            ResultCategory::Calculator => 0x16a394,
            ResultCategory::Applications => 0x336698,
            ResultCategory::Files => 0xd98a12,
            ResultCategory::Actions => 0x5c6bc0,
        }
    }

    fn badge_glyph(cat: ResultCategory) -> &'static str {
        match cat {
            ResultCategory::Calculator => "=",
            ResultCategory::Applications => "A",
            ResultCategory::Files => "F",
            ResultCategory::Actions => ">",
        }
    }

    fn render_results_list(&self) -> impl IntoElement {
        let mut list = div()
            .w(px(346.0))
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(0xf4f4f4))
            .overflow_hidden();

        if self.results.is_empty() {
            return list.child(
                div()
                    .p(px(16.0))
                    .text_sm()
                    .text_color(rgb(0x666666))
                    .child(self.catalog.tr("No matching results").to_string()),
            );
        }

        let mut last_category: Option<ResultCategory> = None;
        for (idx, item) in self.results.iter().enumerate().take(9) {
            if last_category != Some(item.category) {
                last_category = Some(item.category);
                let header_label = self.catalog.tr(item.category.catalog_key()).to_string();
                list = list.child(
                    div()
                        .w_full()
                        .bg(rgb(0xe6e6e6))
                        .border_b_1()
                        .border_color(rgb(0xd4d4d4))
                        .px(px(10.0))
                        .py(px(3.0))
                        .text_xs()
                        .text_color(rgb(0x555555))
                        .child(header_label),
                );
            }

            let selected = idx == self.selected_index;
            let row_bg = if selected { 0x336698 } else { 0xf4f4f4 };
            let title_fg = if selected { 0xffffff } else { 0x000000 };
            let sub_fg = if selected { 0xdce8f5 } else { 0x606060 };
            let title = self.catalog.tr(&item.title).to_string();

            list = list.child(
                div()
                    .w_full()
                    .h(px(40.0))
                    .px(px(10.0))
                    .bg(rgb(row_bg))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(9.0))
                    .child(
                        div()
                            .w(px(20.0))
                            .h(px(20.0))
                            .rounded(px(3.0))
                            .bg(rgb(Self::badge_color(item.category)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .text_color(rgb(0xffffff))
                            .child(Self::badge_glyph(item.category)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(title_fg))
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(sub_fg))
                                    .child(item.subtitle.clone()),
                            ),
                    ),
            );
        }

        list
    }

    fn render_preview_pane(&self) -> impl IntoElement {
        let mut pane = div()
            .flex_1()
            .h_full()
            .bg(rgb(0xffffff))
            .p(px(20.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .overflow_hidden();

        let Some(selected) = self.results.get(self.selected_index) else {
            return pane.child(
                div()
                    .text_sm()
                    .text_color(rgb(0x666666))
                    .child(self.catalog.tr("No matching results").to_string()),
            );
        };

        let heading = self.catalog.tr(&selected.detail_heading).to_string();

        // Top header: icon badge + title + metadata pills
        let mut badge_row = div().flex().flex_row().gap(px(6.0));
        for b in &selected.badges {
            badge_row = badge_row.child(
                div()
                    .bg(rgb(0xe8e8e8))
                    .border_1()
                    .border_color(rgb(0xc0c0c0))
                    .rounded(px(2.0))
                    .px(px(6.0))
                    .py(px(2.0))
                    .text_xs()
                    .text_color(rgb(0x333333))
                    .child(b.clone()),
            );
        }

        pane = pane
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .w(px(38.0))
                            .h(px(44.0))
                            .rounded(px(3.0))
                            .bg(rgb(Self::badge_color(selected.category)))
                            .border_1()
                            .border_color(rgb(0x888888))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_lg()
                            .text_color(rgb(0xffffff))
                            .child(Self::badge_glyph(selected.category)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .text_lg()
                                    .text_color(rgb(0x000000))
                                    .child(heading),
                            )
                            .child(badge_row),
                    ),
            )
            // 1px #DCDCDC horizontal divider
            .child(div().w_full().h(px(1.0)).bg(rgb(0xdcdcdc)));

        // Preview body lines
        let mut body = div().flex().flex_col().gap(px(5.0));
        for line in selected.detail_lines.iter().take(12) {
            body = body.child(
                div()
                    .text_sm()
                    .text_color(rgb(0x222222))
                    .child(line.clone()),
            );
        }
        pane = pane.child(body);

        if let Some(feedback) = &self.status_feedback {
            pane = pane.child(
                div()
                    .mt(px(8.0))
                    .bg(rgb(0xeaf3fb))
                    .border_1()
                    .border_color(rgb(0x336698))
                    .rounded(px(2.0))
                    .px(px(8.0))
                    .py(px(4.0))
                    .text_sm()
                    .text_color(rgb(0x1f4970))
                    .child(feedback.clone()),
            );
        }

        pane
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

        let display_query = if self.query.is_empty() {
            self.catalog
                .tr("Search applications, files, BFS queries, or math...")
                .to_string()
        } else {
            format!("{}|", self.query)
        };
        let query_color = if self.query.is_empty() {
            0x777777
        } else {
            0x000000
        };

        let shortcut_badge = self.catalog.tr("Alt+Space").to_string();
        let footer_hints = self
            .catalog
            .tr("Enter Open  ·  Alt+Enter Reveal in Tracker  ·  Esc Close")
            .to_string();

        // Borderless RenkuOS beveled chrome (#D8D8D8 outer frame, #E6E6E6 panel, 1px #888888 border)
        div()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0xd8d8d8))
            .border_1()
            .border_color(rgb(0x888888))
            // Top Search Bar (height: 52px, m: 8px, inset #FFFFFF field, 1px #A8A8A8)
            .child(
                div()
                    .w_full()
                    .p(px(8.0))
                    .bg(rgb(0xe6e6e6))
                    .border_b_1()
                    .border_color(rgb(0xbdbdbd))
                    .child(
                        div()
                            .w_full()
                            .h(px(44.0))
                            .px(px(12.0))
                            .bg(rgb(0xffffff))
                            .border_1()
                            .border_color(rgb(0xa8a8a8))
                            .rounded(px(2.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex_1()
                                    .text_lg()
                                    .text_color(rgb(query_color))
                                    .child(display_query),
                            )
                            .child(
                                div()
                                    .h(px(24.0))
                                    .px(px(8.0))
                                    .bg(rgb(0xe4e4e4))
                                    .border_1()
                                    .border_color(rgb(0x999999))
                                    .rounded(px(2.0))
                                    .flex()
                                    .items_center()
                                    .text_xs()
                                    .text_color(rgb(0x333333))
                                    .child(shortcut_badge),
                            ),
                    ),
            )
            // 45% / 55% Split Body with 1px #BDBDBD vertical divider
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    .child(self.render_results_list())
                    .child(div().w(px(1.0)).h_full().bg(rgb(0xbdbdbd)))
                    .child(self.render_preview_pane()),
            )
            // Bottom Status Bar (height: 28px, #E0E0E0, top hairline 1px #BDBDBD)
            .child(
                div()
                    .w_full()
                    .h(px(28.0))
                    .px(px(12.0))
                    .bg(rgb(0xe0e0e0))
                    .border_t_1()
                    .border_color(rgb(0xbdbdbd))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(0x333333))
                            .child(footer_hints),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(0x555555))
                            .child(format!("{} hits", self.results.len())),
                    ),
            )
    }
}
