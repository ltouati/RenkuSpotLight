// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Borderless RenkuOS Spotlight GPUI View built on `renku-kit` (authentic
//! Haiku/RenkuOS Interface Kit widgets: `BTextControl`, `BScrollBar`, `BButton`,
//! `BBox`, `BSeparatorView`, `HaikuControlLook`, and native HVIF icons).

use gpui::{
    ClipboardItem, Context, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Render, ScrollDelta,
    ScrollEvent, Styled, Window, div, img, px, rgb,
};
use renku_kit::{
    B_DARKEN_1_TINT, B_DARKEN_2_TINT, B_DARKEN_3_TINT, B_LIGHTEN_MAX_TINT, ButtonStyle,
    ControlState, HaikuTheme, IconCache, ScrollBarState, TextInputState, recessed_outer_frame,
    renku_badge, renku_button, renku_group_frame, renku_keycap, renku_separator,
    renku_separator_vertical, renku_text_control_with_state, renku_vertical_scrollbar, tint_color,
};
use renku_spotlight::i18n::Catalog;
use renku_spotlight::plugins::execute_plugin_action;
use renku_spotlight::providers::{
    ResultAction, ResultCategory, SearchEngine, SearchResult, empty_trash_dir, query_local_ipv4,
};
use renku_spotlight::settings::SpotlightSettings;
use std::path::Path;
use std::process::Command;

pub struct SpotlightView {
    engine: SearchEngine,
    catalog: Catalog,
    settings: SpotlightSettings,
    theme: HaikuTheme,
    icons: IconCache,
    input: TextInputState,
    results: Vec<SearchResult>,
    selected_index: usize,
    scrollbar: ScrollBarState,
    last_track_travel: f32,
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_window_appearance(window, |this, _win, cx| {
            this.theme = HaikuTheme::from_system();
            cx.notify();
        })
        .detach();
        let input = TextInputState::new(initial_query);
        let results = engine.search_filtered(input.text(), 15, &settings);
        let focus_handle = cx.focus_handle();
        let mut scrollbar = ScrollBarState::new();
        scrollbar.update_bounds(results.len(), 6);
        Self {
            engine,
            catalog,
            settings,
            theme,
            icons: IconCache::new(),
            input,
            results,
            selected_index: 0,
            scrollbar,
            last_track_travel: 200.0,
            focus_handle,
            status_feedback: None,
        }
    }

    fn refresh_results(&mut self) {
        self.results = self
            .engine
            .search_filtered(self.input.text(), 15, &self.settings);
        self.selected_index = 0;
        self.scrollbar.offset = 0;
        self.scrollbar
            .update_bounds(self.results.len(), self.scrollbar.visible_items.max(1));
        self.status_feedback = None;
    }

    fn move_selection(&mut self, delta: isize) {
        if self.results.is_empty() {
            self.selected_index = 0;
            self.scrollbar.offset = 0;
            return;
        }
        let len = self.results.len() as isize;
        let next = (self.selected_index as isize + delta).rem_euclid(len);
        self.selected_index = next as usize;
        self.scrollbar.ensure_visible(self.selected_index);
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
                cx.write_to_clipboard(ClipboardItem::new_string(val.clone()));
                self.status_feedback = Some(format!("{}: {}", self.catalog.tr("Copied"), val));
            }
            ResultAction::PluginExecute { plugin, action_id } => {
                match execute_plugin_action(&plugin, &action_id) {
                    Ok(msg) if !msg.is_empty() => {
                        self.status_feedback = Some(msg);
                    }
                    Ok(_) => {
                        self.status_feedback = Some(self.catalog.tr("Done").to_string());
                    }
                    Err(err) => {
                        self.status_feedback = Some(err);
                    }
                }
            }
            ResultAction::ShellCommand(cmd) => {
                let _ = Command::new("/boot/system/apps/Terminal")
                    .args([
                        "/bin/sh",
                        "-c",
                        "sh -c \"$1\"; printf '\\n[Press Enter to close]'; read _",
                        "_",
                        &cmd,
                    ])
                    .spawn();
                cx.quit();
            }
            ResultAction::OpenUrl(url) => {
                let _ = Command::new("/boot/system/apps/WebPositive")
                    .arg(&url)
                    .spawn();
                cx.quit();
            }
            ResultAction::SystemCommand(cmd) => match cmd {
                "toggle-theme" => {
                    let next = if self.theme.is_dark() {
                        HaikuTheme::light()
                    } else {
                        HaikuTheme::dark()
                    };
                    next.apply_to_system();
                    self.theme = next;
                    let label = if self.theme.is_dark() {
                        "Dark Mode"
                    } else {
                        "Light Mode"
                    };
                    self.status_feedback = Some(self.catalog.tr(label).to_string());
                }
                "screenshot" => {
                    let _ = Command::new("/bin/open")
                        .arg("/boot/system/apps/Screenshot")
                        .spawn();
                    cx.quit();
                }
                "screenshot-delay" => {
                    let _ = Command::new("/boot/system/bin/screenshot")
                        .args(["-d", "3", "-s"])
                        .spawn();
                    cx.quit();
                }
                "open-home" => {
                    let _ = Command::new("/bin/open").arg("/boot/home").spawn();
                    cx.quit();
                }
                "open-desktop" => {
                    let _ = Command::new("/bin/open").arg("/boot/home/Desktop").spawn();
                    cx.quit();
                }
                "open-trash" => {
                    let _ = Command::new("/bin/open")
                        .arg("/boot/home/Desktop/Trash")
                        .spawn();
                    cx.quit();
                }
                "copy-ip" => match query_local_ipv4() {
                    Some(ip) => {
                        cx.write_to_clipboard(ClipboardItem::new_string(ip.clone()));
                        self.status_feedback = Some(format!("{}: {ip}", self.catalog.tr("Copied")));
                    }
                    None => {
                        self.status_feedback =
                            Some(self.catalog.tr("No active IPv4 address found").to_string());
                    }
                },
                "pkgman-sync" => {
                    let _ = Command::new("/boot/system/apps/Terminal")
                        .args([
                            "/bin/sh",
                            "-c",
                            "pkgman full-sync; printf '\\n[Press Enter to close]'; read _",
                        ])
                        .spawn();
                    cx.quit();
                }
                "open-haikudepot" => {
                    let _ = Command::new("/bin/open")
                        .arg("/boot/system/apps/HaikuDepot")
                        .spawn();
                    cx.quit();
                }
                "open-activity-monitor" => {
                    let _ = Command::new("/bin/open")
                        .arg("/boot/system/apps/ActivityMonitor")
                        .spawn();
                    cx.quit();
                }
                "open-terminal" => {
                    let _ = Command::new("/bin/open")
                        .arg("/boot/system/apps/Terminal")
                        .spawn();
                    cx.quit();
                }
                "restart-tracker" => {
                    let _ = Command::new("/bin/sh")
                        .args(["-c", "/boot/system/bin/hey Tracker quit >/dev/null 2>&1; sleep 1; /boot/system/Tracker &"])
                        .spawn();
                    cx.quit();
                }
                "restart-deskbar" => {
                    let _ = Command::new("/bin/sh")
                        .args(["-c", "/boot/system/bin/hey Deskbar quit >/dev/null 2>&1; sleep 1; /boot/system/Deskbar &"])
                        .spawn();
                    cx.quit();
                }
                "spotlight-prefs" => {
                    let _ = Command::new("/bin/open")
                        .arg("/boot/system/preferences/Spotlight")
                        .spawn();
                    cx.quit();
                }
                "open-settings" => {
                    let _ = Command::new("/bin/open")
                        .arg("/boot/system/preferences/Appearance")
                        .spawn();
                    cx.quit();
                }
                "prefs-network" => {
                    let _ = Command::new("/bin/open")
                        .arg("/boot/system/preferences/Network")
                        .spawn();
                    cx.quit();
                }
                "prefs-screen" => {
                    let _ = Command::new("/bin/open")
                        .arg("/boot/system/preferences/Screen")
                        .spawn();
                    cx.quit();
                }
                "prefs-sounds" => {
                    let _ = Command::new("/bin/open")
                        .arg("/boot/system/preferences/Sounds")
                        .spawn();
                    cx.quit();
                }
                "prefs-bluetooth" => {
                    let _ = Command::new("/bin/open")
                        .arg("/boot/system/preferences/Bluetooth")
                        .spawn();
                    cx.quit();
                }
                "prefs-shortcuts" => {
                    let _ = Command::new("/bin/open")
                        .arg("/boot/system/preferences/Shortcuts")
                        .spawn();
                    cx.quit();
                }
                "screensaver" => {
                    let _ = Command::new("/boot/system/bin/screen_blanker").spawn();
                    cx.quit();
                }
                "empty-trash" => match empty_trash_dir(Path::new("/boot/home/Desktop/Trash")) {
                    Ok(0) => {
                        self.status_feedback =
                            Some(self.catalog.tr("Trash is already empty").to_string());
                    }
                    Ok(n) => {
                        self.status_feedback = Some(format!(
                            "{} ({n})",
                            self.catalog.tr("Trash emptied")
                        ));
                    }
                    Err(err) => {
                        self.status_feedback = Some(err);
                    }
                },
                "reboot" => {
                    let _ = Command::new("/bin/shutdown").arg("-r").spawn();
                    cx.quit();
                }
                "shutdown" => {
                    let _ = Command::new("/bin/shutdown").spawn();
                    cx.quit();
                }
                _ => {
                    self.status_feedback = Some(self.catalog.tr(&item.title).to_string());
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
            "left" => {
                self.input.move_left();
                cx.notify();
            }
            "right" => {
                self.input.move_right();
                cx.notify();
            }
            "backspace" => {
                if self.input.backspace() {
                    self.refresh_results();
                }
                cx.notify();
            }
            "delete" => {
                if self.input.delete() {
                    self.refresh_results();
                }
                cx.notify();
            }
            "enter" => {
                let reveal = event.keystroke.modifiers.alt || event.keystroke.modifiers.platform;
                self.execute_index(self.selected_index, reveal, cx);
                cx.notify();
            }
            "escape" => cx.quit(),
            _ => {
                if let Some(ch) = &event.keystroke.key_char
                    && !event.keystroke.modifiers.control
                    && !event.keystroke.modifiers.alt
                {
                    self.input.insert_str(ch);
                    self.refresh_results();
                    cx.notify();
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

    fn render_results_list(
        &mut self,
        list_height: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let m = self.theme.metrics();
        let list_bg = self.theme.list_bg;
        let header_bg = tint_color(self.theme.panel_bg, 0.94);
        let border_col = tint_color(self.theme.panel_bg, B_DARKEN_1_TINT);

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
                    .p(px(m.window_spacing))
                    .text_size(px(m.plain_font))
                    .text_color(rgb(tint_color(self.theme.list_text, 0.55)))
                    .child(self.catalog.tr("No matching results").to_string()),
            );
        } else {
            let start = self.scrollbar.offset;
            let end = (start + self.scrollbar.visible_items).min(self.results.len());
            let mut last_category: Option<ResultCategory> = None;

            for idx in start..end {
                let item = self.results[idx].clone();
                if last_category != Some(item.category) {
                    last_category = Some(item.category);
                    let header_label = self.catalog.tr(item.category.catalog_key()).to_string();
                    items_col = items_col.child(
                        div()
                            .w_full()
                            .h(px(m.sub_font + 14.0))
                            .pb(px(3.0))
                            .bg(rgb(header_bg))
                            .border_b_1()
                            .border_color(rgb(border_col))
                            .px(px(14.0))
                            .flex()
                            .items_center()
                            .text_size(px(m.sub_font))
                            .text_color(rgb(tint_color(self.theme.panel_text, 0.65)))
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
                    tint_color(self.theme.list_selected_text, 0.78)
                } else {
                    tint_color(self.theme.list_text, 0.58)
                };
                let title = self.catalog.tr(&item.title).to_string();
                let icon_img = item
                    .path
                    .as_deref()
                    .and_then(|p| self.icons.get_or_load(p, 24));

                let icon_el = if let Some(swatch) = item.preview_swatch {
                    div()
                        .w(px(24.0))
                        .h(px(24.0))
                        .rounded(px(3.0))
                        .bg(rgb(swatch))
                        .border_1()
                        .border_color(rgb(self.theme.control_border))
                } else if let Some(handle) = icon_img {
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
                        .text_size(px(m.sub_font))
                        .text_color(rgb(0xffffff))
                        .child(Self::badge_glyph(item.category))
                };

                let row_divider = if self.theme.is_dark() {
                    tint_color(row_bg, 0.85)
                } else {
                    tint_color(row_bg, 1.07)
                };

                items_col = items_col.child(
                    div()
                        .w_full()
                        .h(px(m.list_row_height))
                        .px(px(14.0))
                        .py(px(9.0))
                        .bg(rgb(row_bg))
                        .border_b_1()
                        .border_color(rgb(row_divider))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(12.0))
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
                                .pr(px(6.0))
                                .overflow_hidden()
                                .flex()
                                .flex_col()
                                .justify_center()
                                .gap(px(3.0))
                                .child(
                                    div()
                                        .whitespace_nowrap()
                                        .text_size(px(m.plain_font))
                                        .text_color(rgb(title_fg))
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .whitespace_nowrap()
                                        .pb(px(3.0))
                                        .text_size(px(m.sub_font))
                                        .text_color(rgb(sub_fg))
                                        .child(item.subtitle),
                                ),
                        ),
                );
            }
        }

        let mut container = div()
            .w(px(390.0))
            .h_full()
            .flex()
            .flex_row()
            .on_scroll(cx.listener(Self::on_list_scroll))
            .child(items_col);

        if self.scrollbar.is_scrollable() {
            let arrow_count = if self.theme.double_arrows { 4.0 } else { 2.0 };
            let track_h = (list_height - arrow_count * m.scrollbar_breadth).max(m.min_knob_size);
            let (_, _, travel) = self.scrollbar.thumb_geometry(
                track_h,
                self.theme.proportional_scrollbar,
                m.min_knob_size,
            );
            self.last_track_travel = travel;

            let entity = cx.entity().clone();
            let entity_page = entity.clone();
            let sb_el = renku_vertical_scrollbar(
                &self.theme,
                &self.scrollbar,
                list_height,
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
            );
            container = container.child(sb_el);
        }

        container
    }

    fn render_preview_pane(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let m = self.theme.metrics();
        let doc_bg = self.theme.doc_bg;
        let doc_text = self.theme.doc_text;

        let mut pane = div()
            .flex_1()
            .h_full()
            .bg(rgb(doc_bg))
            .p(px(m.window_spacing + 4.0))
            .flex()
            .flex_col()
            .gap(px(m.item_spacing))
            .overflow_hidden();

        let Some(selected) = self.results.get(self.selected_index).cloned() else {
            return pane.child(
                div()
                    .text_size(px(m.plain_font))
                    .text_color(rgb(tint_color(doc_text, 0.55)))
                    .child(self.catalog.tr("No matching results").to_string()),
            );
        };

        let heading = self.catalog.tr(&selected.detail_heading).to_string();
        let selected_idx = self.selected_index;
        let primary_label = match selected.action {
            ResultAction::OpenPath(_) | ResultAction::OpenUrl(_) => {
                self.catalog.tr("Open").to_string()
            }
            ResultAction::CopyValue(_) => self.catalog.tr("Copy").to_string(),
            ResultAction::SystemCommand(_)
            | ResultAction::PluginExecute { .. }
            | ResultAction::ShellCommand(_) => self.catalog.tr("Run").to_string(),
        };
        let has_path = matches!(selected.action, ResultAction::OpenPath(_));

        let large_icon = selected
            .path
            .as_deref()
            .and_then(|p| self.icons.get_or_load(p, 48));

        let icon_el = if let Some(swatch) = selected.preview_swatch {
            div()
                .w(px(48.0))
                .h(px(48.0))
                .rounded(px(3.0))
                .bg(rgb(swatch))
                .border_1()
                .border_color(rgb(tint_color(self.theme.panel_bg, B_DARKEN_3_TINT)))
                .child(
                    div()
                        .size_full()
                        .border_t_1()
                        .border_l_1()
                        .border_color(rgb(tint_color(swatch, 0.55))),
                )
        } else if let Some(handle) = large_icon {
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
                .text_size(px(m.heading_font))
                .text_color(rgb(0xffffff))
                .child(Self::badge_glyph(selected.category))
        };

        let mut badge_row = div().flex().flex_row().items_center().gap(px(6.0));
        for b in &selected.badges {
            badge_row = badge_row.child(renku_badge(&self.theme, self.catalog.tr(b)));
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
                                    .text_size(px(m.heading_font))
                                    .text_color(rgb(doc_text))
                                    .child(heading),
                            )
                            .child(badge_row),
                    ),
            )
            .child(renku_separator(&self.theme))
            .child(
                div().w_full().child(renku_group_frame(
                    &self.theme,
                    div()
                        .w_full()
                        .p(px(10.0))
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(m.sub_font))
                                .text_color(rgb(tint_color(self.theme.panel_text, 0.58)))
                                .child(
                                    self.catalog
                                        .tr(selected.category.catalog_key())
                                        .to_string(),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(m.plain_font))
                                .text_color(rgb(self.theme.panel_text))
                                .child(selected.subtitle.clone()),
                        ),
                )),
            );

        let mut actions_row = div().flex().flex_row().items_center().gap(px(10.0)).child(
            renku_button(
                &self.theme,
                primary_label,
                ButtonStyle::Default,
                cx.listener(move |this, _ev, _win, cx| {
                    this.execute_index(selected_idx, false, cx);
                    cx.notify();
                }),
            ),
        );

        if has_path {
            actions_row = actions_row.child(renku_button(
                &self.theme,
                self.catalog.tr("Reveal in Tracker"),
                ButtonStyle::Standard,
                cx.listener(move |this, _ev, _win, cx| {
                    this.execute_index(selected_idx, true, cx);
                    cx.notify();
                }),
            ));
        }

        pane = pane.child(actions_row);

        if !selected.detail_lines.is_empty() {
            let mut body = div().flex().flex_col().gap(px(4.0));
            for line in selected.detail_lines.iter().take(10) {
                body = body.child(
                    div()
                        .text_size(px(m.plain_font))
                        .text_color(rgb(doc_text))
                        .child(line.clone()),
                );
            }
            pane = pane.child(body);
        }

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
            pane = pane.child(
                div()
                    .mt(px(4.0))
                    .bg(rgb(banner_bg))
                    .border_1()
                    .border_color(rgb(self.theme.control_highlight))
                    .rounded(px(2.0))
                    .px(px(10.0))
                    .py(px(6.0))
                    .text_size(px(m.plain_font))
                    .text_color(rgb(banner_fg))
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
        window.request_animation_frame();

        let m = self.theme.metrics();
        let vp_h = f32::from(window.viewport_size().height);
        let list_h = (vp_h - 120.0).max(160.0);
        let visible_rows = (((list_h - (m.sub_font + 22.0)) / m.list_row_height).floor() as usize).max(3);
        self.scrollbar.update_bounds(self.results.len(), visible_rows);

        let panel_bg = self.theme.panel_bg;
        let outer_border = tint_color(panel_bg, B_DARKEN_3_TINT);
        let divider_col = tint_color(panel_bg, B_DARKEN_2_TINT);
        let bevel_hi = tint_color(panel_bg, B_LIGHTEN_MAX_TINT);
        let input_fs = m.plain_font + 4.0;

        let clear_btn = if !self.input.is_empty() {
            Some(renku_button(
                &self.theme,
                self.catalog.tr("Clear"),
                ButtonStyle::Compact,
                cx.listener(|this, _ev, _win, cx| {
                    this.input.clear();
                    this.refresh_results();
                    cx.notify();
                }),
            ))
        } else {
            None
        };

        let left = self.render_results_list(list_h, cx);
        let right = self.render_preview_pane(cx);

        div()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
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
                    // Dedicated 12px top drag handle strip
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
                                    .bg(rgb(divider_col))
                                    .rounded(px(1.0)),
                            ),
                    )
                    // Authentic BTextControl search bar
                    .child(
                        div()
                            .w_full()
                            .px(px(10.0))
                            .pb(px(10.0))
                            .pt(px(2.0))
                            .bg(rgb(panel_bg))
                            .child(renku_text_control_with_state(
                                &self.theme,
                                &self.input,
                                self.catalog.tr("Search apps, files, or calculate..."),
                                input_fs,
                                ControlState::FOCUSED,
                                clear_btn,
                            )),
                    )
                    .child(renku_separator(&self.theme))
                    // Split Body
                    .child(
                        div()
                            .flex_1()
                            .w_full()
                            .flex()
                            .flex_row()
                            .overflow_hidden()
                            .child(
                                div().w(px(390.0)).h_full().child(recessed_outer_frame(
                                    &self.theme,
                                    true,
                                    left,
                                )),
                            )
                            .child(renku_separator_vertical(&self.theme))
                            .child(right),
                    )
                    .child(renku_separator(&self.theme))
                    // Bottom Status Bar
                    .child(
                        div()
                            .w_full()
                            .h(px(m.sub_font + 20.0))
                            .pl(px(12.0))
                            .pr(px(6.0))
                            .bg(rgb(panel_bg))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(14.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(renku_keycap(&self.theme, "Enter"))
                                            .child(
                                                div()
                                                    .pb(px(3.0))
                                                    .text_size(px(m.sub_font))
                                                    .text_color(rgb(self.theme.panel_text))
                                                    .child(self.catalog.tr("Open").to_string()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(renku_keycap(&self.theme, "Alt+Enter"))
                                            .child(
                                                div()
                                                    .pb(px(3.0))
                                                    .text_size(px(m.sub_font))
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
                                            .gap(px(6.0))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|_this, _ev, _win, cx| {
                                                    cx.quit();
                                                }),
                                            )
                                            .child(renku_keycap(&self.theme, "Esc"))
                                            .child(
                                                div()
                                                    .pb(px(3.0))
                                                    .text_size(px(m.sub_font))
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
                                            .pb(px(3.0))
                                            .text_size(px(m.sub_font))
                                            .text_color(rgb(tint_color(self.theme.panel_text, 0.65)))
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
                                            .child(div().w(px(10.0)).h(px(1.5)).bg(rgb(divider_col)))
                                            .child(div().w(px(7.0)).h(px(1.5)).bg(rgb(divider_col)))
                                            .child(div().w(px(4.0)).h(px(1.5)).bg(rgb(divider_col))),
                                    ),
                            ),
                    ),
            )
    }
}
