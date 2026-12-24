// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Borderless RenkuOS Spotlight GPUI View (matches §1.1 visual & layout spec).
//!
//! Layout (`860px x 520px`, centered at 21% from top, borderless beveled `#D8D8D8`/`#E6E6E6` panel):
//! - Outer `1px #7A7A7A` border + inner `1px #FFFFFF` top/left RenkuOS bevel highlight
//! - Top search bar (`60px`, inset `#FFFFFF` field, `1px #A8A8A8`, search glyph, crisp caret, `Alt+Space` cap)
//! - 44% / 56% split body with `1px #BDBDBD` vertical divider:
//!   - Left: `#F4F4F4` categorized results list (`#E6E6E6` headers, `48px` unclipped rows, `#336698` selection)
//!   - Right: `#FFFFFF` live preview pane (icon badge, title, metadata pills, structured info & snippet)
//! - Bottom status bar (`32px`, `#E0E0E0`, beveled keycap pills + hit counter)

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
                    self.status_feedback = Some(format!("Action queued: {}", cmd));
                }
            },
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

    fn keycap(label: &str) -> impl IntoElement {
        div()
            .h(px(20.0))
            .px(px(6.0))
            .bg(rgb(0xeeeeee))
            .border_1()
            .border_color(rgb(0x9e9e9e))
            .rounded(px(2.0))
            .flex()
            .items_center()
            .justify_center()
            .text_xs()
            .text_color(rgb(0x222222))
            .child(label.to_string())
    }

    fn render_results_list(&self) -> impl IntoElement {
        let mut list = div()
            .w(px(376.0))
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(0xf4f4f4))
            .overflow_hidden();

        if self.results.is_empty() {
            return list.child(
                div()
                    .p(px(18.0))
                    .text_sm()
                    .text_color(rgb(0x666666))
                    .child(self.catalog.tr("No matching results").to_string()),
            );
        }

        let mut last_category: Option<ResultCategory> = None;
        for (idx, item) in self.results.iter().enumerate().take(7) {
            if last_category != Some(item.category) {
                last_category = Some(item.category);
                let header_label = self.catalog.tr(item.category.catalog_key()).to_string();
                list = list.child(
                    div()
                        .w_full()
                        .h(px(24.0))
                        .bg(rgb(0xe6e6e6))
                        .border_b_1()
                        .border_color(rgb(0xd4d4d4))
                        .px(px(12.0))
                        .flex()
                        .items_center()
                        .text_xs()
                        .text_color(rgb(0x555555))
                        .child(header_label),
                );
            }

            let selected = idx == self.selected_index;
            let row_bg = if selected { 0x336698 } else { 0xf4f4f4 };
            let title_fg = if selected { 0xffffff } else { 0x000000 };
            let sub_fg = if selected { 0xdce8f5 } else { 0x5c5c5c };
            let title = self.catalog.tr(&item.title).to_string();

            list = list.child(
                div()
                    .w_full()
                    .h(px(52.0))
                    .px(px(12.0))
                    .py(px(6.0))
                    .bg(rgb(row_bg))
                    .border_b_1()
                    .border_color(rgb(if selected { 0x28527a } else { 0xebebeb }))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .w(px(24.0))
                            .h(px(24.0))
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
                            .justify_center()
                            .gap(px(1.0))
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
            .p(px(22.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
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
                    .bg(rgb(0xeaeaea))
                    .border_1()
                    .border_color(rgb(0xc0c0c0))
                    .rounded(px(2.0))
                    .px(px(7.0))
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
                    .gap(px(14.0))
                    .child(
                        div()
                            .w(px(44.0))
                            .h(px(50.0))
                            .rounded(px(3.0))
                            .bg(rgb(Self::badge_color(selected.category)))
                            .border_1()
                            .border_color(rgb(0x7a7a7a))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xl()
                            .text_color(rgb(0xffffff))
                            .child(Self::badge_glyph(selected.category)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_xl()
                                    .line_height(px(24.0))
                                    .text_color(rgb(0x000000))
                                    .child(heading),
                            )
                            .child(badge_row),
                    ),
            )
            // 1px #DCDCDC horizontal divider
            .child(div().w_full().h(px(1.0)).bg(rgb(0xdcdcdc)));

        // Subtle inset metadata card for path/category
        pane = pane.child(
            div()
                .w_full()
                .bg(rgb(0xf7f7f7))
                .border_1()
                .border_color(rgb(0xdddddd))
                .rounded(px(2.0))
                .p(px(10.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(0x555555))
                        .child(self.catalog.tr(selected.category.catalog_key()).to_string()),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(0x111111))
                        .child(selected.subtitle.clone()),
                ),
        );

        // Preview body lines
        let mut body = div().flex().flex_col().gap(px(6.0));
        for line in selected.detail_lines.iter().take(10) {
            body = body.child(
                div()
                    .text_sm()
                    .line_height(px(20.0))
                    .text_color(rgb(0x222222))
                    .child(line.clone()),
            );
        }
        pane = pane.child(body);

        if let Some(feedback) = &self.status_feedback {
            pane = pane.child(
                div()
                    .mt(px(6.0))
                    .bg(rgb(0xeaf3fb))
                    .border_1()
                    .border_color(rgb(0x336698))
                    .rounded(px(2.0))
                    .px(px(10.0))
                    .py(px(6.0))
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

        let is_empty = self.query.is_empty();
        let placeholder = self
            .catalog
            .tr("Search applications, files, BFS queries, or math...")
            .to_string();
        let shortcut_badge = self.catalog.tr("Alt+Space").to_string();

        // Outer 1px #7A7A7A frame + inner 1px #FFFFFF top/left RenkuOS bevel
        div()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .size_full()
            .bg(rgb(0xd8d8d8))
            .border_1()
            .border_color(rgb(0x7a7a7a))
            .child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .border_t_1()
                    .border_l_1()
                    .border_color(rgb(0xffffff))
                    // Top Search Bar (inset #FFFFFF field, 1px #A8A8A8, search glyph + real caret + Alt+Space badge)
                    .child(
                        div()
                            .w_full()
                            .p(px(10.0))
                            .bg(rgb(0xe6e6e6))
                            .border_b_1()
                            .border_color(rgb(0xbdbdbd))
                            .child(
                                div()
                                    .w_full()
                                    .h(px(48.0))
                                    .px(px(12.0))
                                    .bg(rgb(0xffffff))
                                    .border_1()
                                    .border_color(rgb(0x9e9e9e))
                                    .rounded(px(2.0))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(10.0))
                                    .child(
                                        // Crisp RenkuOS steel-blue search emblem
                                        div()
                                            .w(px(24.0))
                                            .h(px(24.0))
                                            .rounded(px(12.0))
                                            .bg(rgb(0x336698))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_xs()
                                            .text_color(rgb(0xffffff))
                                            .child("S"),
                                    )
                                    .child(if is_empty {
                                        div()
                                            .flex_1()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .child(
                                                div()
                                                    .w(px(1.5))
                                                    .h(px(22.0))
                                                    .bg(rgb(0x336698))
                                                    .mr(px(4.0)),
                                            )
                                            .child(
                                                div()
                                                    .text_lg()
                                                    .text_color(rgb(0x777777))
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
                                                    .text_xl()
                                                    .text_color(rgb(0x000000))
                                                    .child(self.query.clone()),
                                            )
                                            .child(
                                                div()
                                                    .w(px(1.5))
                                                    .h(px(22.0))
                                                    .bg(rgb(0x000000))
                                                    .ml(px(2.0)),
                                            )
                                    })
                                    .child(
                                        div()
                                            .h(px(26.0))
                                            .px(px(9.0))
                                            .bg(rgb(0xe8e8e8))
                                            .border_1()
                                            .border_color(rgb(0x9a9a9a))
                                            .rounded(px(2.0))
                                            .flex()
                                            .items_center()
                                            .text_xs()
                                            .text_color(rgb(0x333333))
                                            .child(shortcut_badge),
                                    ),
                            ),
                    )
                    // 44% / 56% Split Body with 1px #BDBDBD vertical divider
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
                    // Bottom Status Bar (32px, #E0E0E0, beveled keycaps + hit counter)
                    .child(
                        div()
                            .w_full()
                            .h(px(32.0))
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
                                            .child(Self::keycap("Enter"))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(0x333333))
                                                    .child(self.catalog.tr("Open").to_string()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(5.0))
                                            .child(Self::keycap("Alt+Enter"))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(0x333333))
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
                                            .child(Self::keycap("Esc"))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(0x333333))
                                                    .child(self.catalog.tr("Close").to_string()),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(0x555555))
                                    .child(format!(
                                        "{} {}",
                                        self.results.len(),
                                        self.catalog.tr("results")
                                    )),
                            ),
                    ),
            )
    }
}
