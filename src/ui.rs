// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Borderless RenkuOS Spotlight GPUI View built on `renku-kit` (authentic
//! Haiku/RenkuOS Interface Kit widgets: `BTextControl`, `BScrollBar`, `BButton`,
//! `BBox`, `BSeparatorView`, `HaikuControlLook`, and native HVIF icons).

#[cfg(test)]
use crate::commands::execute_system_command_with_trash_dir;
use crate::commands::{
    CommandOutcome, execute_system_command, launch_shell_command, launch_url,
};
use crate::inline_preview::{
    CachedInlinePreview, INLINE_PDF_RENDER_DIM, InlineImageCache, InlineImageKey,
    InlineLoadingState, InlinePreviewPayload, InlinePreviewRequest, MAX_INLINE_GPU_IMAGES,
    execute_inline_preview,
};
use gpui::{
    ClipboardItem, Context, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Render, RenderImage,
    ScrollDelta, ScrollEvent, Styled, Window, div, img, px, rgb,
};
use renku_kit::animation::{Edge, Motion, RenkuAnimateExt, Transition, ms};
use renku_kit::{
    B_DARKEN_1_TINT, B_DARKEN_2_TINT, B_DARKEN_3_TINT, B_LIGHTEN_MAX_TINT, ButtonStyle,
    ControlState, HaikuTheme, IconCache, ScrollBarState, TextInputState, recessed_outer_frame,
    renku_badge, renku_button, renku_group_frame, renku_keycap, renku_separator,
    renku_separator_vertical, renku_text_control_with_state, renku_vertical_scrollbar, tint_color,
};
use renku_spotlight::anim::{
    PreviewSwitchTracker, SPOTLIGHT_APPEAR_MS, SPOTLIGHT_APPEAR_OFFSET_Y,
    SPOTLIGHT_FEEDBACK_APPEAR_MS, SPOTLIGHT_ROW_FADE_MS, result_selection_key, row_anim_key,
    spotlight_preview_switch_timeline,
};
use renku_quicklook::animated::frame_index_for_elapsed;
use renku_quicklook::bridge::DecodedImage;
use renku_quicklook::embed::{
    EmbedRenderCtx, decoded_to_render_image, muted_panel_text, render_compact_tool_button,
    render_embedded_document, render_icon_slot, render_loading_stage, viewport_mat_bg,
};
use renku_quicklook::format::{format_iec_bytes, format_status_location};
use renku_quicklook::loader::{AsyncLoader, LOADING_REVEAL_DELAY, PrefetchCache, PrefetchKey};
use renku_quicklook::providers::{PreviewBody, PreviewDocument, PreviewOptions, QuickLookEngine};
use renku_spotlight::desktop::{
    activate_running_app, list_running_app_paths, reveal_and_select_in_tracker,
};
use renku_spotlight::frecency::{FrecencyStore, now_unix_secs};
use renku_spotlight::i18n::Catalog;
use renku_spotlight::plugins::execute_plugin_action;
use renku_spotlight::providers::{
    ResultAction, ResultCategory, SearchEngine, SearchResult, requires_confirmation,
};
use renku_spotlight::quicklook::{
    EscapeOutcome, QUICKLOOK_BINARY_PATH, SPOTLIGHT_PREFETCH_BYTES, SpotlightPaneMetrics,
    compute_footer_hints, feedback_banner_palette, format_compact_subtitle, inline_pdf_page_delta,
    is_inline_source_toggle_shortcut, is_quicklook_popout_shortcut, is_quicklook_previewable,
    preview_debounce_for_trigger, primary_action_catalog_key, quicklook_popout_args,
    resolve_escape_action, result_count_catalog_key, should_request_spotlight_frame,
    spotlight_pane_metrics,
};
use renku_spotlight::search_worker::AsyncSearchWorker;
use renku_spotlight::settings::SpotlightSettings;
use renku_spotlight::text_edit::{TextEditOutcome, apply_text_edit_key};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

struct SlowSearchRequest {
    query: String,
    settings: SpotlightSettings,
    limit: usize,
}

struct SlowSearchPayload {
    query: String,
    results: Vec<SearchResult>,
}

enum InlinePreviewRunner {
    Sync(Box<QuickLookEngine>),
    Async(AsyncLoader<InlinePreviewRequest, InlinePreviewPayload>),
}

impl InlinePreviewRunner {
    fn is_async(&self) -> bool {
        matches!(self, Self::Async(_))
    }

    fn active_generation(&self) -> u64 {
        match self {
            Self::Async(loader) => loader.active_generation(),
            Self::Sync(_) => 0,
        }
    }

    fn cancel_current(&mut self) {
        if let Self::Async(loader) = self {
            loader.cancel_current();
        }
    }
}

pub struct SpotlightView {
    engine: Arc<SearchEngine>,
    search_worker: AsyncSearchWorker<SlowSearchRequest>,
    async_search: bool,
    animate_ui: bool,
    preview_tracker: PreviewSwitchTracker,
    results_epoch: u64,
    catalog: Catalog,
    ql_catalog: renku_quicklook::i18n::Catalog,
    settings: SpotlightSettings,
    frecency: FrecencyStore,
    #[cfg(test)]
    frecency_path: Option<PathBuf>,
    #[cfg(test)]
    trash_dir_override: Option<PathBuf>,
    running_apps: HashSet<PathBuf>,
    theme: HaikuTheme,
    icons: IconCache,
    input: TextInputState,
    instant_results: Vec<SearchResult>,
    results: Vec<SearchResult>,
    selected_index: usize,
    armed_confirmation: Option<usize>,
    dismiss_on_blur: bool,
    opened_at: Instant,
    has_been_active: bool,
    scrollbar: ScrollBarState,
    last_track_travel: f32,
    preview_scrollbar: ScrollBarState,
    preview_track_travel: f32,
    focus_handle: FocusHandle,
    status_feedback: Option<String>,
    #[cfg(test)]
    last_ql_feedback_rendered: Option<String>,
    #[cfg(test)]
    caret_blink_armed: bool,
    // Embedded Quick Look state
    ql_runner: InlinePreviewRunner,
    ql_target_path: Option<PathBuf>,
    ql_pdf_page: usize,
    ql_show_source: bool,
    ql_document: Option<Arc<PreviewDocument>>,
    ql_rendered_image: Option<Arc<RenderImage>>,
    ql_image_cache: InlineImageCache,
    ql_prefetch: PrefetchCache<CachedInlinePreview>,
    ql_stale_images: Vec<Arc<RenderImage>>,
    ql_loading: Option<InlineLoadingState>,
    ql_debounce_seq: u64,
    ql_anim_started_at: Instant,
    ql_anim_frame_idx: usize,
}

impl SpotlightView {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        engine: SearchEngine,
        catalog: Catalog,
        ql_catalog: renku_quicklook::i18n::Catalog,
        settings: SpotlightSettings,
        theme: HaikuTheme,
        initial_query: String,
        async_mode: bool,
        dismiss_on_blur: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_window_appearance(window, |this, _win, cx| {
            let was_dark = this.theme.is_dark();
            this.theme = HaikuTheme::from_system();
            if this.theme.is_dark() != was_dark {
                this.reload_theme_sensitive_preview(cx);
            }
            cx.notify();
        })
        .detach();

        cx.observe_window_activation(window, |this, win, cx| {
            if win.is_window_active() {
                this.has_been_active = true;
            } else if this.dismiss_on_blur
                && this.has_been_active
                && this.opened_at.elapsed() >= Duration::from_millis(350)
            {
                this.search_worker.cancel_current();
                this.ql_runner.cancel_current();
                cx.quit();
                return;
            }
            cx.notify();
        })
        .detach();

        let engine = Arc::new(engine);
        let search_engine_worker = Arc::clone(&engine);
        let (search_worker, search_rx) =
            AsyncSearchWorker::new(move |req: SlowSearchRequest, cancel: &AtomicBool| {
                let results =
                    search_engine_worker.search_slow(&req.query, req.limit, &req.settings, cancel);
                SlowSearchPayload {
                    query: req.query,
                    results,
                }
            });

        cx.spawn(async move |this, cx| {
            while let Ok(resp) = search_rx.recv().await {
                let alive = this
                    .update(cx, |view, cx| {
                        if view.search_worker.active_generation() == resp.generation
                            && view.input.text().trim() == resp.payload.query.trim()
                        {
                            view.apply_slow_search_results(resp.payload.results, cx);
                            cx.notify();
                        }
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();

        let mut ql_engine = QuickLookEngine::default_renku();
        let ql_runner = if async_mode {
            let (ql_loader, ql_rx) =
                AsyncLoader::new(move |req: InlinePreviewRequest, cancel: &AtomicBool| {
                    execute_inline_preview(&mut ql_engine, req, cancel)
                });

            cx.spawn(async move |this, cx| {
                while let Ok(output) = ql_rx.recv().await {
                    let alive = this
                        .update(cx, |view, cx| {
                            if !output.is_prefetch
                                && view.ql_runner.active_generation() == output.generation
                            {
                                view.apply_inline_payload(output.payload);
                                cx.notify();
                            }
                        })
                        .is_ok();
                    if !alive {
                        break;
                    }
                }
            })
            .detach();
            InlinePreviewRunner::Async(ql_loader)
        } else {
            InlinePreviewRunner::Sync(Box::new(ql_engine))
        };

        let frecency = FrecencyStore::load_default();
        let running_apps = list_running_app_paths();
        let input = TextInputState::new(initial_query);
        let focus_handle = cx.focus_handle();
        if window.is_window_active() {
            window.focus(&focus_handle, cx);
        }
        let scrollbar = ScrollBarState::new();

        let mut view = Self {
            engine,
            search_worker,
            async_search: async_mode,
            animate_ui: async_mode,
            preview_tracker: PreviewSwitchTracker::new(),
            results_epoch: 0,
            catalog,
            ql_catalog,
            settings,
            frecency,
            #[cfg(test)]
            frecency_path: None,
            #[cfg(test)]
            trash_dir_override: None,
            running_apps,
            theme,
            icons: IconCache::new(),
            input,
            instant_results: Vec::new(),
            results: Vec::new(),
            selected_index: 0,
            armed_confirmation: None,
            dismiss_on_blur,
            opened_at: Instant::now(),
            has_been_active: window.is_window_active(),
            scrollbar,
            last_track_travel: 200.0,
            preview_scrollbar: ScrollBarState::new(),
            preview_track_travel: 200.0,
            focus_handle,
            status_feedback: None,
            #[cfg(test)]
            last_ql_feedback_rendered: None,
            #[cfg(test)]
            caret_blink_armed: false,
            ql_runner,
            ql_target_path: None,
            ql_pdf_page: 0,
            ql_show_source: false,
            ql_document: None,
            ql_rendered_image: None,
            ql_image_cache: InlineImageCache::new(MAX_INLINE_GPU_IMAGES),
            ql_prefetch: PrefetchCache::new(SPOTLIGHT_PREFETCH_BYTES),
            ql_stale_images: Vec::new(),
            ql_loading: None,
            ql_debounce_seq: 0,
            ql_anim_started_at: Instant::now(),
            ql_anim_frame_idx: 0,
        };
        view.refresh_results(false, cx);
        if !async_mode {
            println!(
                "[headless] query={:?} results={}",
                view.input.text(),
                view.results.len()
            );
            for item in &view.results {
                println!(
                    "[headless] hit: {:?} | {} | {}",
                    item.category, item.title, item.subtitle
                );
            }
        }
        view
    }

    fn reload_theme_sensitive_preview(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = self.ql_target_path.clone()
            && matches!(
                self.ql_document.as_ref().map(|d| &d.body),
                Some(
                    PreviewBody::Text { .. }
                        | PreviewBody::Markdown { .. }
                        | PreviewBody::Svg { .. }
                        | PreviewBody::Font { .. }
                        | PreviewBody::Table { .. }
                )
            )
        {
            self.dispatch_quicklook_load(path, self.ql_pdf_page, cx);
        }
    }

    fn sync_preview_tracker(&mut self) {
        let key = self
            .results
            .get(self.selected_index)
            .map(result_selection_key);
        self.preview_tracker.sync(key.as_deref());
    }

    fn clear_quicklook_preview(&mut self) {
        self.ql_debounce_seq = self.ql_debounce_seq.wrapping_add(1);
        self.ql_runner.cancel_current();
        self.ql_target_path = None;
        self.ql_pdf_page = 0;
        self.ql_show_source = false;
        self.ql_loading = None;
        self.preview_scrollbar.offset = 0;
        self.preview_scrollbar.update_bounds(0, 1);
        if self
            .ql_document
            .as_deref()
            .is_some_and(PreviewDocument::is_animated)
            && let Some(old_anim) = self.ql_rendered_image.take()
        {
            self.ql_stale_images.push(old_anim);
        } else {
            self.ql_rendered_image = None;
        }
        self.ql_document = None;
    }

    fn sync_quicklook_selection(&mut self, from_typing: bool, cx: &mut Context<Self>) {
        self.sync_preview_tracker();
        let preview_path = self.results.get(self.selected_index).and_then(|item| {
            if is_quicklook_previewable(item)
                && let ResultAction::OpenPath(ref p) = item.action
            {
                Some(p.clone())
            } else {
                None
            }
        });

        let Some(path) = preview_path else {
            self.clear_quicklook_preview();
            return;
        };

        if self.ql_target_path.as_deref() == Some(path.as_path()) {
            return;
        }

        self.ql_target_path = Some(path.clone());
        self.ql_pdf_page = 0;
        self.ql_show_source = false;
        self.preview_scrollbar.offset = 0;
        self.ql_debounce_seq = self.ql_debounce_seq.wrapping_add(1);
        let seq = self.ql_debounce_seq;

        // Instant promotion from 16 MiB LRU cache (zero debounce, zero flicker).
        let dark_mode = self.theme.is_dark();
        if let Some(key) = PrefetchKey::from_path(&path, 0, dark_mode, INLINE_PDF_RENDER_DIM)
            && let Some(cached) = self.ql_prefetch.get(&key)
        {
            self.ql_runner.cancel_current();
            self.apply_cached_inline_preview(cached);
            return;
        }

        let delay = preview_debounce_for_trigger(from_typing);
        if !self.ql_runner.is_async() || delay.is_zero() {
            self.dispatch_quicklook_load(path, 0, cx);
            return;
        }

        // Cancel any in-flight decode immediately while the user is typing and
        // wait `TYPING_DEBOUNCE_DELAY` (90 ms) before decoding the settled hit.
        self.ql_runner.cancel_current();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |view, cx| {
                if view.ql_debounce_seq == seq
                    && view.ql_target_path.as_deref() == Some(path.as_path())
                {
                    view.dispatch_quicklook_load(path, 0, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn dispatch_quicklook_load(&mut self, path: PathBuf, page: usize, cx: &mut Context<Self>) {
        self.ql_pdf_page = page;
        self.preview_scrollbar.offset = 0;
        let dark_mode = self.theme.is_dark();

        if let Some(key) = PrefetchKey::from_path(&path, page, dark_mode, INLINE_PDF_RENDER_DIM)
            && let Some(cached) = self.ql_prefetch.get(&key)
        {
            self.ql_runner.cancel_current();
            self.apply_cached_inline_preview(cached);
            return;
        }

        let req = InlinePreviewRequest {
            path: path.clone(),
            opts: PreviewOptions {
                page,
                dark_mode,
                render_max_dim: Some(INLINE_PDF_RENDER_DIM),
            },
        };

        let req_gen = match &mut self.ql_runner {
            InlinePreviewRunner::Sync(engine) => {
                let cancel = AtomicBool::new(false);
                let payload = execute_inline_preview(engine, req, &cancel);
                self.apply_inline_payload(payload);
                return;
            }
            InlinePreviewRunner::Async(loader) => loader.submit(req),
        };
        let size_label = std::fs::metadata(&path)
            .ok()
            .filter(|m| !m.is_dir())
            .map(|m| format_iec_bytes(m.len()));
        self.ql_loading = Some(InlineLoadingState {
            generation: req_gen,
            path,
            size_label,
            started_at: Instant::now(),
            reveal_indicator: self.ql_document.is_none(),
        });

        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LOADING_REVEAL_DELAY).await;
            let _ = this.update(cx, |view, cx| {
                if let Some(ref mut loading) = view.ql_loading
                    && loading.generation == req_gen
                {
                    loading.reveal_indicator = true;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn promote_inline_image(
        &mut self,
        d: &PreviewDocument,
        predecoded: Option<&Arc<RenderImage>>,
    ) -> Option<Arc<RenderImage>> {
        if let PreviewBody::AnimatedImage { frames, .. } = &d.body {
            return predecoded
                .cloned()
                .or_else(|| frames.first().and_then(|f| decoded_to_render_image(f)));
        }
        let (decoded, cache_page): (&DecodedImage, usize) = match &d.body {
            PreviewBody::Image { image, .. } => (image.as_ref(), 0),
            PreviewBody::Svg { image, .. } => (image.as_ref(), 0),
            PreviewBody::Font { specimen, .. } => (specimen.as_ref(), 0),
            PreviewBody::Pdf {
                page: clamped_page,
                rendered: Some(img),
                ..
            } => (img.as_ref(), *clamped_page),
            PreviewBody::Media {
                cover_art: Some(art),
                ..
            } => (art, 0),
            _ => return None,
        };
        let key = InlineImageKey::from_path(&d.path, d.size_bytes, cache_page, self.theme.is_dark());
        if let Some(hit) = self.ql_image_cache.get(&key) {
            return Some(hit);
        }
        let handle = predecoded
            .cloned()
            .or_else(|| decoded_to_render_image(decoded))?;
        if let Some(evicted) = self.ql_image_cache.insert(key, Arc::clone(&handle)) {
            self.ql_stale_images.push(evicted);
        }
        Some(handle)
    }

    fn apply_cached_inline_preview(&mut self, cached: CachedInlinePreview) {
        self.ql_loading = None;
        self.ql_anim_started_at = Instant::now();
        self.ql_anim_frame_idx = 0;
        if self
            .ql_document
            .as_deref()
            .is_some_and(PreviewDocument::is_animated)
            && let Some(old_anim) = self.ql_rendered_image.take()
        {
            self.ql_stale_images.push(old_anim);
        }
        self.ql_rendered_image =
            self.promote_inline_image(&cached.document, cached.predecoded_image.as_ref());
        self.ql_pdf_page = match &cached.document.body {
            PreviewBody::Pdf { page, .. } => *page,
            _ => cached.page,
        };
        self.ql_document = Some(cached.document);
    }

    fn apply_inline_payload(&mut self, payload: InlinePreviewPayload) {
        self.ql_loading = None;
        self.ql_anim_started_at = Instant::now();
        self.ql_anim_frame_idx = 0;
        if self
            .ql_document
            .as_deref()
            .is_some_and(PreviewDocument::is_animated)
            && let Some(old_anim) = self.ql_rendered_image.take()
        {
            self.ql_stale_images.push(old_anim);
        }
        let doc = payload.document;
        self.ql_rendered_image = doc
            .as_ref()
            .and_then(|d| self.promote_inline_image(d, payload.predecoded_image.as_ref()));
        let effective_page = match doc.as_ref().map(|d| &d.body) {
            Some(PreviewBody::Pdf { page, .. }) => *page,
            _ => payload.page,
        };
        self.ql_pdf_page = effective_page;
        let doc_arc = doc.map(Arc::new);
        if let Some(ref d) = doc_arc
            && let Some(key) = PrefetchKey::from_path(
                &d.path,
                effective_page,
                payload.dark_mode,
                INLINE_PDF_RENDER_DIM,
            )
        {
            let base = d.estimated_memory_bytes();
            let mem = if payload.predecoded_image.is_some() {
                base.saturating_mul(2)
            } else {
                base
            };
            self.ql_prefetch.insert(
                key,
                CachedInlinePreview {
                    document: Arc::clone(d),
                    predecoded_image: payload.predecoded_image,
                    page: effective_page,
                },
                mem,
            );
        }
        let _ = payload.path;
        self.ql_document = doc_arc;
    }

    fn advance_inline_animation(&mut self) {
        let Some(doc) = self.ql_document.as_deref() else {
            return;
        };
        let PreviewBody::AnimatedImage {
            frames, delays_ms, ..
        } = &doc.body
        else {
            return;
        };
        if frames.len() <= 1 {
            return;
        }
        let elapsed_ms = self.ql_anim_started_at.elapsed().as_millis() as u64;
        let next_idx = frame_index_for_elapsed(delays_ms, elapsed_ms).min(frames.len() - 1);
        if next_idx != self.ql_anim_frame_idx
            && let Some(next_handle) = decoded_to_render_image(&frames[next_idx])
        {
            if let Some(prev) = self.ql_rendered_image.replace(next_handle) {
                self.ql_stale_images.push(prev);
            }
            self.ql_anim_frame_idx = next_idx;
        }
    }

    fn step_inline_pdf_page(&mut self, delta: isize, cx: &mut Context<Self>) -> bool {
        let Some(doc) = self.ql_document.as_deref() else {
            return false;
        };
        let PreviewBody::Pdf { total_pages, .. } = &doc.body else {
            return false;
        };
        if *total_pages <= 1 {
            return false;
        }
        let next =
            (self.ql_pdf_page as isize + delta).clamp(0, (*total_pages - 1) as isize) as usize;
        if next != self.ql_pdf_page
            && let Some(path) = self.ql_target_path.clone()
        {
            self.dispatch_quicklook_load(path, next, cx);
        }
        true
    }

    fn toggle_inline_source_view(&mut self) -> bool {
        if self
            .ql_document
            .as_deref()
            .is_some_and(PreviewDocument::has_source_toggle)
        {
            self.ql_show_source = !self.ql_show_source;
            self.preview_scrollbar.offset = 0;
            true
        } else {
            false
        }
    }

    fn popout_quicklook(&mut self, idx: usize, cx: &mut Context<Self>) {
        let Some(item) = self.results.get(idx) else {
            return;
        };
        if !is_quicklook_previewable(item) {
            return;
        }
        let ResultAction::OpenPath(ref path) = item.action else {
            return;
        };
        let page = if self.ql_target_path.as_deref() == Some(path.as_path()) {
            self.ql_pdf_page
        } else {
            0
        };
        let args = quicklook_popout_args(path, page);
        self.search_worker.cancel_current();
        self.ql_runner.cancel_current();
        // Never fall back to an untrusted relative `$PATH` lookup.
        let bin = if Path::new(QUICKLOOK_BINARY_PATH).exists() {
            Some(PathBuf::from(QUICKLOOK_BINARY_PATH))
        } else {
            std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(|d| d.join("QuickLook")))
                .filter(|p| p.exists())
        };
        if let Some(bin) = bin {
            let _ = Command::new(bin).args(&args).spawn();
        }
        cx.quit();
    }

    fn apply_slow_search_results(&mut self, slow: Vec<SearchResult>, cx: &mut Context<Self>) {
        let prev_selected_action = self
            .results
            .get(self.selected_index)
            .map(|r| r.action.clone());
        let now = now_unix_secs();
        let merged = SearchEngine::merge_results(
            self.instant_results.clone(),
            slow,
            &self.frecency,
            self.input.text(),
            now,
        );
        let list_changed = merged.len() != self.results.len()
            || merged
                .iter()
                .zip(self.results.iter())
                .any(|(a, b)| a.action != b.action);
        self.results = merged;
        if list_changed {
            self.results_epoch = self.results_epoch.wrapping_add(1);
        }
        self.armed_confirmation = None;
        if let Some(prev_act) = prev_selected_action
            && let Some(pos) = self.results.iter().position(|r| r.action == prev_act)
        {
            self.selected_index = pos;
        } else {
            self.selected_index = 0;
            self.scrollbar.offset = 0;
        }
        self.scrollbar
            .update_bounds(self.results.len(), self.scrollbar.visible_items.max(1));
        self.scrollbar.ensure_visible(self.selected_index);
        self.sync_quicklook_selection(false, cx);
    }

    fn refresh_results(&mut self, from_typing: bool, cx: &mut Context<Self>) {
        let query = self.input.text().to_string();
        let now = now_unix_secs();
        self.instant_results = self.engine.search_instant(
            &query,
            15,
            &self.settings,
            &self.frecency,
            &self.running_apps,
            now,
        );
        self.results = self.instant_results.clone();
        self.results_epoch = self.results_epoch.wrapping_add(1);
        self.selected_index = 0;
        self.armed_confirmation = None;
        self.scrollbar.offset = 0;
        self.scrollbar
            .update_bounds(self.results.len(), self.scrollbar.visible_items.max(1));
        self.status_feedback = None;

        if query.trim().is_empty() {
            self.search_worker.cancel_current();
        } else if self.async_search {
            self.search_worker.submit(SlowSearchRequest {
                query,
                settings: self.settings.clone(),
                limit: 15,
            });
        } else {
            let cancel = AtomicBool::new(false);
            let slow = self.engine.search_slow(&query, 15, &self.settings, &cancel);
            self.results = SearchEngine::merge_results(
                self.instant_results.clone(),
                slow,
                &self.frecency,
                &query,
                now,
            );
            self.scrollbar
                .update_bounds(self.results.len(), self.scrollbar.visible_items.max(1));
        }

        self.sync_quicklook_selection(from_typing, cx);
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        self.armed_confirmation = None;
        if self.results.is_empty() {
            self.selected_index = 0;
            self.scrollbar.offset = 0;
            self.sync_preview_tracker();
            self.clear_quicklook_preview();
            return;
        }
        let len = self.results.len() as isize;
        let next = (self.selected_index as isize + delta).rem_euclid(len);
        self.selected_index = next as usize;
        self.scrollbar.ensure_visible(self.selected_index);
        self.sync_quicklook_selection(false, cx);
    }

    fn record_frecency_launch(&mut self, item: &SearchResult) {
        self.frecency
            .record_launch(item, self.input.text(), now_unix_secs());
        #[cfg(test)]
        if let Some(ref p) = self.frecency_path {
            let _ = self.frecency.save_to(p);
            return;
        }
        let _ = self.frecency.save_default();
    }

    fn execute_index(&mut self, idx: usize, reveal_in_tracker: bool, cx: &mut Context<Self>) {
        let Some(item) = self.results.get(idx).cloned() else {
            return;
        };
        if !reveal_in_tracker && requires_confirmation(&item) {
            if self.armed_confirmation != Some(idx) {
                self.armed_confirmation = Some(idx);
                self.status_feedback = None;
                return;
            }
            self.armed_confirmation = None;
        } else {
            self.armed_confirmation = None;
        }

        match item.action.clone() {
            ResultAction::OpenPath(path) => {
                if !path.is_absolute() || !path.exists() {
                    self.status_feedback = Some(self.catalog.tr("Path not found").to_string());
                    return;
                }
                self.search_worker.cancel_current();
                self.ql_runner.cancel_current();
                if reveal_in_tracker {
                    let _ = reveal_and_select_in_tracker(&path);
                } else {
                    self.record_frecency_launch(&item);
                    if !self.running_apps.contains(&path) || !activate_running_app(&path) {
                        let _ = Command::new("/bin/open").arg(&path).spawn();
                    }
                }
                cx.quit();
            }
            ResultAction::CopyValue(val) => {
                cx.write_to_clipboard(ClipboardItem::new_string(val.clone()));
                self.status_feedback = Some(format!("{}: {}", self.catalog.tr("Copied"), val));
            }
            ResultAction::PluginExecute { plugin, action_id } => {
                // Execute plugin actions off the GPUI UI thread so slow plugins
                // never block rendering or keyboard responsiveness.
                let done_label = self.catalog.tr("Done").to_string();
                self.status_feedback = Some(self.ql_catalog.tr("Loading…").to_string());
                cx.spawn(async move |this, cx| {
                    let outcome = cx
                        .background_executor()
                        .spawn(async move { execute_plugin_action(&plugin, &action_id) })
                        .await;
                    let _ = this.update(cx, |view, cx| {
                        view.status_feedback = Some(match outcome {
                            Ok(msg) if !msg.is_empty() => msg,
                            Ok(_) => done_label,
                            Err(err) => err,
                        });
                        cx.notify();
                    });
                })
                .detach();
            }
            ResultAction::ShellCommand(cmd) => {
                launch_shell_command(&cmd);
                cx.quit();
            }
            ResultAction::OpenUrl(url) => {
                launch_url(&url);
                cx.quit();
            }
            ResultAction::SystemCommand(cmd) => {
                self.record_frecency_launch(&item);
                #[cfg(test)]
                let outcome = match self.trash_dir_override.as_deref() {
                    Some(dir) => {
                        execute_system_command_with_trash_dir(cmd, &item.title, &self.catalog, dir)
                    }
                    None => execute_system_command(cmd, &item.title, &self.catalog),
                };
                #[cfg(not(test))]
                let outcome = execute_system_command(cmd, &item.title, &self.catalog);
                match outcome {
                    CommandOutcome::Quit => cx.quit(),
                    CommandOutcome::ToggleTheme => {
                        self.theme = HaikuTheme::toggle_system_light_dark(self.theme.is_dark());
                        self.reload_theme_sensitive_preview(cx);
                        let label = if self.theme.is_dark() {
                            "Dark Mode"
                        } else {
                            "Light Mode"
                        };
                        self.status_feedback = Some(self.catalog.tr(label).to_string());
                    }
                    CommandOutcome::CopyAndNotify { value, feedback } => {
                        cx.write_to_clipboard(ClipboardItem::new_string(value));
                        self.status_feedback = Some(feedback);
                    }
                    CommandOutcome::Feedback(msg) => {
                        self.status_feedback = Some(msg);
                    }
                }
            }
        }
    }

    fn copy_selected_or_query(&mut self, cx: &mut Context<Self>) {
        let copy_str = self.results.get(self.selected_index).and_then(|item| {
            match &item.action {
                ResultAction::CopyValue(v) => Some(v.clone()),
                ResultAction::OpenPath(p) => Some(p.display().to_string()),
                ResultAction::OpenUrl(u) => Some(u.clone()),
                ResultAction::ShellCommand(c) => Some(c.clone()),
                _ => None,
            }
        }).or_else(|| {
            (!self.input.is_empty()).then(|| self.input.text().to_string())
        });
        if let Some(val) = copy_str {
            cx.write_to_clipboard(ClipboardItem::new_string(val.clone()));
            self.status_feedback = Some(format!("{}: {}", self.catalog.tr("Copied"), val));
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let mods = &event.keystroke.modifiers;
        let cmd_mod = mods.control || mods.alt || mods.platform;
        if is_quicklook_popout_shortcut(
            event.keystroke.key.as_str(),
            mods.shift,
            mods.alt,
            mods.control,
            mods.platform,
        ) {
            self.popout_quicklook(self.selected_index, cx);
            return;
        }
        let key_low = event.keystroke.key.to_ascii_lowercase();
        if cmd_mod && key_low == "c" {
            self.copy_selected_or_query(cx);
            cx.notify();
            return;
        }
        if let Some(delta) = inline_pdf_page_delta(&key_low, mods.alt, mods.control, mods.platform)
            && self.step_inline_pdf_page(delta, cx)
        {
            cx.notify();
            return;
        }
        if is_inline_source_toggle_shortcut(&key_low, mods.alt, mods.control, mods.platform)
            && self.toggle_inline_source_view()
        {
            cx.notify();
            return;
        }
        match key_low.as_str() {
            "up" => {
                self.move_selection(-1, cx);
                cx.notify();
                return;
            }
            "down" => {
                self.move_selection(1, cx);
                cx.notify();
                return;
            }
            "pageup" => {
                let step = -(self.scrollbar.visible_items.max(1) as isize);
                self.move_selection(step, cx);
                cx.notify();
                return;
            }
            "pagedown" => {
                let step = self.scrollbar.visible_items.max(1) as isize;
                self.move_selection(step, cx);
                cx.notify();
                return;
            }
            "enter" => {
                let reveal = mods.alt || mods.platform;
                self.execute_index(self.selected_index, reveal, cx);
                cx.notify();
                return;
            }
            "escape" => {
                self.handle_escape(cx);
                return;
            }
            _ => {}
        }

        let clip_text = if cmd_mod && key_low == "v" {
            cx.read_from_clipboard().and_then(|item| item.text())
        } else {
            None
        };
        match apply_text_edit_key(
            &mut self.input,
            &key_low,
            event.keystroke.key_char.as_deref(),
            mods.control,
            mods.alt,
            mods.platform,
            clip_text.as_deref(),
        ) {
            TextEditOutcome::TextChanged => {
                self.input.reset_caret_blink();
                self.refresh_results(true, cx);
                cx.notify();
            }
            TextEditOutcome::CursorMoved => {
                self.input.reset_caret_blink();
                cx.notify();
            }
            TextEditOutcome::Ignored => {}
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

    fn on_preview_scroll(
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
            self.preview_scrollbar.scroll_by(-3);
            cx.notify();
        } else if dy < -0.1 {
            self.preview_scrollbar.scroll_by(3);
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
            return;
        }
        if self.preview_scrollbar.is_dragging() {
            let y = f32::from(event.position.y);
            if self
                .preview_scrollbar
                .drag_to(y, self.preview_track_travel)
            {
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
        if self.preview_scrollbar.is_dragging() {
            self.preview_scrollbar.end_drag();
            cx.notify();
        }
    }

    fn localized_subtitle(&self, item: &SearchResult) -> String {
        if matches!(item.action, ResultAction::SystemCommand(_)) {
            self.catalog.tr(&item.subtitle).to_string()
        } else {
            item.subtitle.clone()
        }
    }

    fn handle_escape(&mut self, cx: &mut Context<Self>) {
        match resolve_escape_action(self.armed_confirmation.is_some(), !self.input.is_empty()) {
            EscapeOutcome::CancelConfirmation => {
                self.armed_confirmation = None;
                cx.notify();
            }
            EscapeOutcome::ClearQuery => {
                self.input.clear();
                self.input.reset_caret_blink();
                self.refresh_results(false, cx);
                cx.notify();
            }
            EscapeOutcome::CloseWindow => {
                self.search_worker.cancel_current();
                self.ql_runner.cancel_current();
                cx.quit();
            }
        }
    }

    fn badge_color(&self, cat: ResultCategory) -> u32 {
        match cat {
            ResultCategory::Recent => 0x2f855a,
            ResultCategory::Calculator => 0x16a394,
            ResultCategory::Applications => self.theme.control_highlight,
            ResultCategory::Files => 0xd98a12,
            ResultCategory::Metadata => 0x00897b,
            ResultCategory::Plugins => 0x7e57c2,
            ResultCategory::Actions => 0x5c6bc0,
        }
    }

    fn badge_glyph(cat: ResultCategory) -> &'static str {
        match cat {
            ResultCategory::Recent => "*",
            ResultCategory::Calculator => "=",
            ResultCategory::Applications => "A",
            ResultCategory::Files => "F",
            ResultCategory::Metadata => "@",
            ResultCategory::Plugins => "P",
            ResultCategory::Actions => ">",
        }
    }

    fn sync_caret_blink(&mut self, focused: bool, cx: &mut Context<Self>) {
        self.input.ensure_caret_blink(focused, cx);
        #[cfg(test)]
        {
            self.caret_blink_armed = focused && !self.input.has_selection();
        }
    }

    fn render_results_list(
        &mut self,
        list_height: f32,
        pm: SpotlightPaneMetrics,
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
                let icon_px = pm.row_icon_px;
                let icon_img = item
                    .path
                    .as_deref()
                    .and_then(|p| self.icons.get_or_load(p, icon_px as u32));

                let icon_el = if let Some(swatch) = item.preview_swatch {
                    div()
                        .w(px(icon_px))
                        .h(px(icon_px))
                        .rounded(px(3.0))
                        .bg(rgb(swatch))
                        .border_1()
                        .border_color(rgb(self.theme.control_border))
                } else if let Some(handle) = icon_img {
                    div()
                        .w(px(icon_px))
                        .h(px(icon_px))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(img(handle).w(px(icon_px)).h(px(icon_px)))
                } else {
                    div()
                        .w(px(icon_px))
                        .h(px(icon_px))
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
                let is_running = item.badges.iter().any(|b| b == "Running");
                let raw_sub = self.localized_subtitle(&item);
                // Reserve width for icon, gaps/padding, optional scrollbar,
                // and optional "Running" pill so characters never clip mid-glyph.
                let avail_sub_px = pm.list_width
                    - (96.0 * pm.font_scale)
                    - if self.scrollbar.is_scrollable() {
                        m.scrollbar_breadth
                    } else {
                        0.0
                    }
                    - if is_running {
                        88.0 * pm.font_scale
                    } else {
                        0.0
                    };
                let max_sub_chars = (avail_sub_px / (m.sub_font * 0.54)).floor().max(16.0) as usize;
                let display_sub = format_compact_subtitle(&raw_sub, max_sub_chars);

                let mut row_el = div()
                    .w_full()
                    .h(px(m.list_row_height))
                    .px(px(14.0))
                    .py(px(9.0))
                    .border_b_1()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.0))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _win, cx| {
                            this.selected_index = idx;
                            if this.armed_confirmation != Some(idx) {
                                this.armed_confirmation = None;
                            }
                            this.sync_quicklook_selection(false, cx);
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
                            .min_w(px(0.0))
                            .pr(px(6.0))
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .justify_center()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .text_size(px(m.plain_font))
                                    .text_color(rgb(title_fg))
                                    .child(title),
                            )
                            .child(
                                div()
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .pb(px(3.0))
                                    .text_size(px(m.sub_font))
                                    .text_color(rgb(sub_fg))
                                    .child(display_sub),
                            ),
                    );
                if is_running {
                    let dot_col = if self.theme.is_dark() {
                        0x4ade80
                    } else {
                        0x15803d
                    };
                    let pill_fg = if selected {
                        self.theme.list_selected_text
                    } else if self.theme.is_dark() {
                        0x4ade80
                    } else {
                        0x15803d
                    };
                    row_el = row_el.child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(5.0))
                            .child(div().w(px(6.0)).h(px(6.0)).rounded(px(3.0)).bg(rgb(dot_col)))
                            .child(
                                div()
                                    .pb(px(2.0))
                                    .text_size(px(m.sub_font))
                                    .text_color(rgb(pill_fg))
                                    .child(self.catalog.tr("Running").to_string()),
                            ),
                    );
                }
                if self.animate_ui {
                    items_col = items_col.child(
                        row_el
                            .animated(
                                ("sl-row-bg", row_anim_key(self.results_epoch, idx)),
                                Motion::ease_out(ms(SPOTLIGHT_ROW_FADE_MS)),
                            )
                            .bg(row_bg)
                            .border_color(row_divider),
                    );
                } else {
                    items_col = items_col.child(
                        row_el.bg(rgb(row_bg)).border_color(rgb(row_divider)),
                    );
                }
            }
        }

        let mut container = div()
            .w(px(pm.list_width))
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

    fn render_preview_pane(
        &mut self,
        pane_w: f32,
        pane_h: f32,
        pm: SpotlightPaneMetrics,
        show_loading: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let pane_el = self.build_preview_pane_inner(pane_w, pane_h, pm, show_loading, cx);
        if self.animate_ui {
            let switch_gen = self.preview_tracker.generation();
            let tl = spotlight_preview_switch_timeline();
            div()
                .flex_1()
                .h_full()
                .overflow_hidden()
                .child(pane_el.size_full().with_keyframes(
                    "sl-preview-switch",
                    switch_gen,
                    tl,
                    |el, (alpha, dx)| {
                        if dx.abs() < 0.01 && (alpha - 1.0).abs() < 0.001 {
                            el
                        } else {
                            el.relative().left(px(dx)).opacity(alpha.clamp(0.0, 1.0))
                        }
                    },
                ))
        } else {
            pane_el
        }
    }

    fn build_preview_pane_inner(
        &mut self,
        pane_w: f32,
        pane_h: f32,
        pm: SpotlightPaneMetrics,
        show_loading: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let Some(selected) = self.results.get(self.selected_index).cloned() else {
            let m = self.theme.metrics();
            let mut empty_pane = div()
                .flex_1()
                .h_full()
                .bg(rgb(self.theme.doc_bg))
                .p(px(m.window_spacing + 8.0))
                .flex()
                .flex_col()
                .items_start()
                .justify_center()
                .gap(px(10.0))
                .overflow_hidden()
                .child(
                    div()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_size(px(m.heading_font))
                        .text_color(rgb(self.theme.doc_text))
                        .child(self.catalog.tr("Try a different search").to_string()),
                )
                .child(
                    div()
                        .text_size(px(m.plain_font))
                        .text_color(rgb(muted_panel_text(&self.theme)))
                        .child(
                            self.catalog
                                .tr("Use a shorter keyword, or filter with kind:pdf or in:Desktop")
                                .to_string(),
                        ),
                );
            if !self.input.is_empty() {
                empty_pane = empty_pane.child(div().pt(px(4.0)).child(renku_button(
                    &self.theme,
                    self.catalog.tr("Clear"),
                    ButtonStyle::Standard,
                    cx.listener(|this, _ev, _win, cx| {
                        this.input.clear();
                        this.refresh_results(false, cx);
                        cx.notify();
                    }),
                )));
            }
            return empty_pane;
        };

        if is_quicklook_previewable(&selected)
            && let ResultAction::OpenPath(ref file_path) = selected.action
        {
            return self.render_quicklook_preview_pane(
                &selected,
                file_path,
                pane_w,
                pane_h,
                pm,
                show_loading,
                cx,
            );
        }

        self.render_standard_preview_pane(&selected, cx)
    }

    #[allow(clippy::too_many_arguments)]
    fn render_quicklook_preview_pane(
        &mut self,
        selected: &SearchResult,
        file_path: &Path,
        pane_w: f32,
        pane_h: f32,
        pm: SpotlightPaneMetrics,
        show_loading: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let m = self.theme.metrics();
        let selected_idx = self.selected_index;
        let border_col = tint_color(self.theme.panel_bg, B_DARKEN_2_TINT);
        let mat_bg = viewport_mat_bg(&self.theme);
        let muted_fg = muted_panel_text(&self.theme);

        let header_icon = self.icons.get_or_load(file_path, pm.row_icon_px as u32);
        let file_name = selected.title.clone();
        let subtitle = if show_loading {
            self.ql_loading
                .as_ref()
                .and_then(|l| l.size_label.clone())
                .unwrap_or_else(|| self.ql_catalog.tr("Loading…").to_string())
        } else {
            self.ql_document
                .as_ref()
                .map(|d| d.toolbar_subtitle(&self.ql_catalog))
                .unwrap_or_else(|| format_status_location(file_path))
        };

        let has_source_toggle = !show_loading
            && self
                .ql_document
                .as_deref()
                .is_some_and(PreviewDocument::has_source_toggle);
        let pdf_pages = if !show_loading {
            self.ql_document.as_deref().and_then(|d| match &d.body {
                PreviewBody::Pdf {
                    page, total_pages, ..
                } if *total_pages > 1 => Some((*page, *total_pages)),
                _ => None,
            })
        } else {
            None
        };

        let mut hdr_controls = div().flex().flex_row().items_center().gap(px(4.0));
        if has_source_toggle {
            let toggle_label = if self.ql_show_source {
                self.ql_catalog.tr("Preview").to_string()
            } else {
                self.ql_catalog.tr("Source").to_string()
            };
            hdr_controls = hdr_controls.child(renku_button(
                &self.theme,
                toggle_label,
                ButtonStyle::Compact,
                cx.listener(|this, _ev, _win, cx| {
                    if this.toggle_inline_source_view() {
                        cx.notify();
                    }
                }),
            ));
        }
        if let Some((cur_page, total_pages)) = pdf_pages {
            hdr_controls = hdr_controls.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(2.0))
                    .child(render_compact_tool_button(
                        &self.theme,
                        pm.ql_tool_btn_size,
                        div().child("<"),
                        cx.listener(|this, _ev, _win, cx| {
                            this.step_inline_pdf_page(-1, cx);
                            cx.notify();
                        }),
                    ))
                    .child(
                        div()
                            .px(px(5.0))
                            .whitespace_nowrap()
                            .text_size(px(m.sub_font))
                            .text_color(rgb(muted_fg))
                            .child(format!("{}/{total_pages}", cur_page + 1)),
                    )
                    .child(render_compact_tool_button(
                        &self.theme,
                        pm.ql_tool_btn_size,
                        div().child(">"),
                        cx.listener(|this, _ev, _win, cx| {
                            this.step_inline_pdf_page(1, cx);
                            cx.notify();
                        }),
                    )),
            );
        }

        // Viewport dimensions inside the Preview-First pane scaled by `font_scale`:
        // header + action bar + vertical padding/frames + optional status feedback banner.
        let feedback_h = if self.status_feedback.is_some() {
            (m.sub_font * 1.45 + 18.0).ceil()
        } else {
            0.0
        };
        let vp_w = (pane_w - 22.0).max(200.0);
        let vp_h = (pane_h - pm.ql_vp_deduction - feedback_h).max(140.0);

        let content_el: gpui::Div = if show_loading
            && let Some((lpath, started_at)) = self
                .ql_loading
                .as_ref()
                .map(|l| (l.path.clone(), l.started_at))
        {
            let mut rctx = EmbedRenderCtx {
                theme: &self.theme,
                catalog: &self.ql_catalog,
                icons: &mut self.icons,
                scrollbar: &mut self.preview_scrollbar,
            };
            render_loading_stage(&mut rctx, &lpath, started_at)
        } else if let Some(doc) = self.ql_document.clone() {
            let rendered_img = self.ql_rendered_image.clone();
            let anim_idx = self.ql_anim_frame_idx;
            let show_src = self.ql_show_source;
            let mut rctx = EmbedRenderCtx {
                theme: &self.theme,
                catalog: &self.ql_catalog,
                icons: &mut self.icons,
                scrollbar: &mut self.preview_scrollbar,
            };
            render_embedded_document(
                &mut rctx,
                &doc,
                rendered_img,
                anim_idx,
                show_src,
                (vp_w, vp_h),
            )
        } else {
            self.preview_scrollbar.update_bounds(0, 1);
            div().size_full().bg(rgb(mat_bg))
        };

        let mut scroll_inner = div()
            .size_full()
            .flex()
            .flex_row()
            .border_1()
            .border_color(rgb(border_col))
            .on_scroll(cx.listener(Self::on_preview_scroll))
            .child(div().flex_1().h_full().overflow_hidden().child(content_el));

        if self.preview_scrollbar.is_scrollable() {
            let arrow_count = if self.theme.double_arrows { 4.0 } else { 2.0 };
            let track_h = (vp_h - arrow_count * m.scrollbar_breadth).max(m.min_knob_size);
            let (_, _, travel) = self.preview_scrollbar.thumb_geometry(
                track_h,
                self.theme.proportional_scrollbar,
                m.min_knob_size,
            );
            self.preview_track_travel = travel;

            let entity = cx.entity().clone();
            let entity_page = entity.clone();
            scroll_inner = scroll_inner.child(renku_vertical_scrollbar(
                &self.theme,
                &self.preview_scrollbar,
                vp_h,
                move |delta, _win, app| {
                    entity.update(app, |this, cx| {
                        this.preview_scrollbar.scroll_by(delta);
                        cx.notify();
                    });
                },
                move |delta, _win, app| {
                    entity_page.update(app, |this, cx| {
                        this.preview_scrollbar.scroll_by(delta);
                        cx.notify();
                    });
                },
                cx.listener(|this, ev: &MouseDownEvent, _win, cx| {
                    this.preview_scrollbar.begin_drag(f32::from(ev.position.y));
                    cx.notify();
                }),
            ));
        }

        let actions_row = div()
            .w_full()
            .h(px(pm.ql_action_bar_h))
            .flex_shrink_0()
            .px(px(10.0))
            .bg(rgb(self.theme.panel_bg))
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .child(renku_button(
                &self.theme,
                self.catalog.tr("Quick Look"),
                ButtonStyle::Compact,
                cx.listener(move |this, _ev, _win, cx| {
                    this.popout_quicklook(selected_idx, cx);
                }),
            ))
            .child(renku_button(
                &self.theme,
                self.catalog.tr("Reveal in Tracker"),
                ButtonStyle::Compact,
                cx.listener(move |this, _ev, _win, cx| {
                    this.execute_index(selected_idx, true, cx);
                    cx.notify();
                }),
            ))
            .child(renku_button(
                &self.theme,
                self.catalog.tr("Open"),
                ButtonStyle::Default,
                cx.listener(move |this, _ev, _win, cx| {
                    this.execute_index(selected_idx, false, cx);
                    cx.notify();
                }),
            ));

        let mut ql_pane = div()
            .flex_1()
            .h_full()
            .bg(rgb(self.theme.panel_bg))
            .flex()
            .flex_col()
            .overflow_hidden()
            // Compact Preview-First Header
            .child(
                div()
                    .w_full()
                    .h(px(pm.ql_header_h))
                    .flex_shrink_0()
                    .px(px(10.0))
                    .py(px(4.0))
                    .bg(rgb(self.theme.panel_bg))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .overflow_hidden()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(render_icon_slot(
                                header_icon,
                                pm.row_icon_px,
                                self.theme.control_highlight,
                                "F",
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .overflow_hidden()
                                    .flex()
                                    .flex_col()
                                    .justify_center()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_size(px(m.plain_font))
                                            .text_color(rgb(self.theme.panel_text))
                                            .child(file_name),
                                    )
                                    .child(
                                        div()
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .text_size(px(m.sub_font))
                                            .text_color(rgb(muted_fg))
                                            .child(subtitle),
                                    ),
                            ),
                    )
                    .child(hdr_controls),
            )
            // Recessed Quick Look Canvas (~75% of right pane)
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .px(px(8.0))
                    .pb(px(4.0))
                    .overflow_hidden()
                    .child(recessed_outer_frame(&self.theme, true, scroll_inner)),
            );

        if let Some(banner) = self.render_status_feedback_banner(m.sub_font) {
            #[cfg(test)]
            {
                self.last_ql_feedback_rendered = self.status_feedback.clone();
            }
            ql_pane = ql_pane.child(
                div()
                    .w_full()
                    .flex_shrink_0()
                    .px(px(8.0))
                    .pt(px(2.0))
                    .child(banner),
            );
        } else {
            #[cfg(test)]
            {
                self.last_ql_feedback_rendered = None;
            }
        }

        // Compact Action Bar
        ql_pane.child(actions_row)
    }

    fn render_status_feedback_banner(&self, font_size: f32) -> Option<gpui::AnyElement> {
        let feedback = self.status_feedback.as_ref()?;
        let (banner_bg, banner_border, banner_fg) = feedback_banner_palette(&self.theme, false);
        let banner = div()
            .w_full()
            .bg(rgb(banner_bg))
            .border_1()
            .border_color(rgb(banner_border))
            .rounded(px(2.0))
            .px(px(10.0))
            .py(px(6.0))
            .text_size(px(font_size))
            .text_color(rgb(banner_fg))
            .child(feedback.clone());
        if self.animate_ui {
            Some(
                div()
                    .overflow_hidden()
                    .child(banner.with_appear_transition(
                        "sl-feedback-appear",
                        Transition::move_edge(Edge::Bottom, 6.0).combined(Transition::opacity()),
                        Motion::ease_out(ms(SPOTLIGHT_FEEDBACK_APPEAR_MS)),
                    ))
                    .into_any_element(),
            )
        } else {
            Some(banner.into_any_element())
        }
    }

    fn render_standard_preview_pane(
        &mut self,
        selected: &SearchResult,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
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

        let heading = self.catalog.tr(&selected.detail_heading).to_string();
        let selected_idx = self.selected_index;
        let is_armed = self.armed_confirmation == Some(selected_idx);
        let primary_label = self
            .catalog
            .tr(primary_action_catalog_key(selected, is_armed))
            .to_string();
        let display_subtitle = self.localized_subtitle(selected);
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
                                .child(display_subtitle),
                        ),
                )),
            );

        if is_armed {
            let warn_bg = if self.theme.is_dark() {
                0x451a1a
            } else {
                0xfef2f2
            };
            let warn_border = if self.theme.is_dark() {
                0xef4444
            } else {
                0xdc2626
            };
            let warn_fg = if self.theme.is_dark() {
                0xfecaca
            } else {
                0x991b1b
            };
            pane = pane.child(
                div()
                    .w_full()
                    .bg(rgb(warn_bg))
                    .border_1()
                    .border_color(rgb(warn_border))
                    .rounded(px(2.0))
                    .px(px(10.0))
                    .py(px(7.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_size(px(m.plain_font))
                            .text_color(rgb(warn_fg))
                            .child(format!(
                                "{}: {}",
                                self.catalog.tr("Press Enter again to confirm"),
                                self.catalog.tr(&selected.title)
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(m.sub_font))
                            .text_color(rgb(warn_fg))
                            .child(self.catalog.tr("Esc to cancel").to_string()),
                    ),
            );
        }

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

        if is_armed {
            actions_row = actions_row.child(renku_button(
                &self.theme,
                self.catalog.tr("Cancel"),
                ButtonStyle::Standard,
                cx.listener(|this, _ev, _win, cx| {
                    this.armed_confirmation = None;
                    cx.notify();
                }),
            ));
        }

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

        let extra_lines: Vec<&String> = selected
            .detail_lines
            .iter()
            .filter(|line| line.as_str() != selected.subtitle.as_str())
            .take(10)
            .collect();
        if !extra_lines.is_empty() {
            let mut body = div().flex().flex_col().gap(px(4.0));
            for line in extra_lines {
                body = body.child(
                    div()
                        .text_size(px(m.plain_font))
                        .text_color(rgb(doc_text))
                        .child(line.clone()),
                );
            }
            pane = pane.child(body);
        }

        if let Some(banner) = self.render_status_feedback_banner(m.plain_font) {
            pane = pane.child(div().mt(px(4.0)).child(banner));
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
        renku_kit::flush_evicted_kit_images(window, cx);
        for evicted in self.icons.take_evicted() {
            let _ = window.drop_image(evicted);
        }
        let window_active = window.is_window_active();
        if window_active && !self.focus_handle.is_focused(window) {
            window.focus(&self.focus_handle, cx);
        }
        let focused = window_active && self.focus_handle.is_focused(window);
        self.sync_caret_blink(focused, cx);
        self.advance_inline_animation();
        for old in self.ql_stale_images.drain(..) {
            let _ = window.drop_image(old);
        }

        let has_existing_doc = self.ql_document.is_some();
        let show_loading = self
            .ql_loading
            .as_ref()
            .is_some_and(|l| l.is_indicator_visible(has_existing_doc));
        let is_animated_active = !show_loading
            && self
                .ql_document
                .as_deref()
                .is_some_and(PreviewDocument::is_animated);
        if should_request_spotlight_frame(is_animated_active, show_loading) {
            window.request_animation_frame();
        }

        let m = self.theme.metrics();
        let vp_size = window.viewport_size();
        let vp_w = f32::from(vp_size.width).max(640.0);
        let vp_h = f32::from(vp_size.height).max(360.0);
        let pm = spotlight_pane_metrics(m.plain_font, vp_w);
        let list_h = (vp_h - pm.list_chrome_h).max(160.0);
        let right_w = (vp_w - (pm.list_width + 4.0)).max(240.0);
        let visible_rows =
            (((list_h - (m.sub_font + 22.0)) / m.list_row_height).floor() as usize).max(3);
        self.scrollbar.update_bounds(self.results.len(), visible_rows);

        let footer = compute_footer_hints(
            self.results.get(self.selected_index),
            self.armed_confirmation == Some(self.selected_index),
            !self.input.is_empty(),
        );

        let panel_bg = self.theme.panel_bg;
        let outer_border = tint_color(panel_bg, B_DARKEN_3_TINT);
        let divider_col = tint_color(panel_bg, B_DARKEN_2_TINT);
        let bevel_hi = tint_color(panel_bg, B_LIGHTEN_MAX_TINT);
        let input_fs = m.plain_font + 4.0;
        let input_state = if focused {
            ControlState::FOCUSED
        } else {
            ControlState::NORMAL
        };

        let clear_btn = if !self.input.is_empty() {
            Some(renku_button(
                &self.theme,
                self.catalog.tr("Clear"),
                ButtonStyle::Compact,
                cx.listener(|this, _ev, _win, cx| {
                    this.input.clear();
                    this.input.reset_caret_blink();
                    this.refresh_results(false, cx);
                    cx.notify();
                }),
            ))
        } else {
            None
        };

        let left = self.render_results_list(list_h, pm, cx);
        let right = self.render_preview_pane(right_w, list_h, pm, show_loading, cx);

        let content_col = div()
            .size_full()
            .flex()
            .flex_col()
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
                        input_state,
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
                        div()
                            .w(px(pm.list_width))
                            .h_full()
                            .child(recessed_outer_frame(&self.theme, true, left)),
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
                    .child({
                        let mut footer_hints = div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(14.0));
                        if let Some(enter_key) = footer.enter_label_key {
                            let idx = self.selected_index;
                            footer_hints = footer_hints.child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _ev, _win, cx| {
                                            this.execute_index(idx, false, cx);
                                            cx.notify();
                                        }),
                                    )
                                    .child(renku_keycap(&self.theme, self.catalog.tr("Enter")))
                                    .child(
                                        div()
                                            .pb(px(3.0))
                                            .text_size(px(m.sub_font))
                                            .text_color(rgb(self.theme.panel_text))
                                            .child(self.catalog.tr(enter_key).to_string()),
                                    ),
                            );
                        }
                        if footer.show_quicklook {
                            let idx = self.selected_index;
                            footer_hints = footer_hints.child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _ev, _win, cx| {
                                            this.popout_quicklook(idx, cx);
                                        }),
                                    )
                                    .child(renku_keycap(&self.theme, self.catalog.tr("Shift+Space")))
                                    .child(
                                        div()
                                            .pb(px(3.0))
                                            .text_size(px(m.sub_font))
                                            .text_color(rgb(self.theme.panel_text))
                                            .child(
                                                self.catalog.tr("Quick Look").to_string(),
                                            ),
                                    ),
                            );
                        }
                        if footer.show_reveal {
                            let idx = self.selected_index;
                            footer_hints = footer_hints.child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _ev, _win, cx| {
                                            this.execute_index(idx, true, cx);
                                            cx.notify();
                                        }),
                                    )
                                    .child(renku_keycap(&self.theme, self.catalog.tr("Alt+Enter")))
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
                            );
                        }
                        footer_hints.child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _ev, _win, cx| {
                                        this.handle_escape(cx);
                                    }),
                                )
                                .child(renku_keycap(&self.theme, self.catalog.tr("Esc")))
                                .child(
                                    div()
                                        .pb(px(3.0))
                                        .text_size(px(m.sub_font))
                                        .text_color(rgb(self.theme.panel_text))
                                        .child(
                                            self.catalog
                                                .tr(footer.esc_label_key)
                                                .to_string(),
                                        ),
                                ),
                        )
                    })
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
                                                self.catalog.tr(result_count_catalog_key(
                                                    self.results.len()
                                                ))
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
            );

        let body_el: gpui::AnyElement = if self.animate_ui {
            content_col
                .with_appear_transition(
                    "sl-launcher-appear",
                    Transition::move_edge(Edge::Top, SPOTLIGHT_APPEAR_OFFSET_Y)
                        .combined(Transition::opacity()),
                    Motion::ease_out_cubic(ms(SPOTLIGHT_APPEAR_MS)).warmup_frames(1),
                )
                .into_any_element()
        } else {
            content_col.into_any_element()
        };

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
                    .overflow_hidden()
                    .border_t_1()
                    .border_l_1()
                    .border_color(rgb(bevel_hi))
                    .child(body_el),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{
        AppContext, Application, Bounds, Keystroke, Modifiers, PlatformInput, Point, WindowBounds,
        WindowOptions, size,
    };
    use gpui_renku::RenkuPlatform;
    use renku_spotlight::plugins::PluginProvider;
    use renku_spotlight::providers::{
        ApplicationProvider, BfsMetadataProvider, BfsQueryProvider,
    };

    fn mouse_down_clicks(button: MouseButton, x: f32, y: f32, click_count: usize) -> PlatformInput {
        PlatformInput::MouseDown(MouseDownEvent {
            button,
            position: Point::new(px(x), px(y)),
            modifiers: Modifiers::default(),
            click_count,
            first_mouse: false,
        })
    }

    fn mouse_down(button: MouseButton, x: f32, y: f32) -> PlatformInput {
        mouse_down_clicks(button, x, y, 1)
    }

    fn mouse_move(pressed: Option<MouseButton>, x: f32, y: f32) -> PlatformInput {
        PlatformInput::MouseMove(MouseMoveEvent {
            position: Point::new(px(x), px(y)),
            pressed_button: pressed,
            modifiers: Modifiers::default(),
        })
    }

    fn mouse_up(button: MouseButton, x: f32, y: f32) -> PlatformInput {
        PlatformInput::MouseUp(MouseUpEvent {
            button,
            position: Point::new(px(x), px(y)),
            modifiers: Modifiers::default(),
            click_count: 1,
        })
    }

    fn key_event(key: &str, key_char: Option<&str>, modifiers: Modifiers) -> PlatformInput {
        PlatformInput::KeyDown(KeyDownEvent {
            keystroke: Keystroke {
                modifiers,
                key: key.to_string(),
                key_char: key_char.map(String::from),
            },
            is_held: false,
            prefer_character_input: false,
        })
    }

    fn key_down(key: &str) -> PlatformInput {
        key_event(key, None, Modifiers::default())
    }

    fn key_ctrl(key: &str) -> PlatformInput {
        key_event(
            key,
            None,
            Modifiers {
                control: true,
                ..Default::default()
            },
        )
    }

    fn key_alt(key: &str) -> PlatformInput {
        key_event(
            key,
            None,
            Modifiers {
                alt: true,
                ..Default::default()
            },
        )
    }

    fn type_query(cx: &mut gpui::AsyncApp, any_win: gpui::AnyWindowHandle, text: &str) {
        for ch in text.chars() {
            let s = ch.to_string();
            let key = if ch == ' ' { "space".to_string() } else { s.clone() };
            let _ = cx.update_window(any_win, |_, window, cx| {
                window.dispatch_event(key_event(&key, Some(&s), Modifiers::default()), cx);
            });
        }
    }

    fn test_engine_with_files(files: Vec<PathBuf>) -> SearchEngine {
        let mut apps_list = Vec::new();
        for i in 0..14 {
            apps_list.push((
                format!("AppItem{i:02}"),
                PathBuf::from(format!("/boot/system/apps/AppItem{i:02}")),
            ));
        }
        SearchEngine::with_providers(
            ApplicationProvider::from_entries(apps_list),
            BfsQueryProvider::with_backend(20, move |_pred, _limit, _cancel| files.clone()),
            BfsMetadataProvider::with_backends(10, |_, _, _| Vec::new(), |_, _| None),
            PluginProvider::from_dirs(Vec::new()),
        )
    }

    #[test]
    fn headless_core_queries_navigation_escape_clear_and_scrollbar() {
        let tmp = std::env::temp_dir().join(format!(
            "renku_spotlight_core_ui_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let frecency_path = tmp.join("frecency.conf");

        let platform = RenkuPlatform::new_headless_software(2);
        let passed = std::rc::Rc::new(std::cell::Cell::new(false));
        let passed_app = passed.clone();

        Application::with_platform(platform).run(move |cx| {
            let bounds = Bounds::centered(None, size(px(920.0), px(580.0)), cx);
            let fp = frecency_path.clone();
            let open_task = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: None,
                    ..Default::default()
                },
                move |window, cx| {
                    let engine = test_engine_with_files(Vec::new());
                    let catalog = Catalog::for_locale("en");
                    let ql_catalog = renku_quicklook::i18n::Catalog::for_locale("en");
                    let settings = SpotlightSettings {
                        excluded_dirs: Vec::new(),
                        ..SpotlightSettings::default()
                    };
                    let theme = HaikuTheme::light();
                    cx.new(|cx| {
                        let mut view = SpotlightView::new(
                            engine,
                            catalog,
                            ql_catalog,
                            settings,
                            theme,
                            String::new(),
                            false,
                            false,
                            window,
                            cx,
                        );
                        view.frecency = FrecencyStore::default();
                        view.frecency_path = Some(fp);
                        view.refresh_results(false, cx);
                        view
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

                // 1. Core query types: 2+2, #336698, 0xff, uuid, > echo hi, ? haiku
                type QueryCheck = (&'static str, fn(&SearchResult) -> bool);
                let queries_and_checks: &[QueryCheck] = &[
                    ("2+2", |r| r.category == ResultCategory::Calculator && r.title == "4"),
                    ("#336698", |r| r.preview_swatch == Some(0x336698)),
                    ("0xff", |r| r.title.contains("255") || r.subtitle.contains("255")),
                    ("uuid", |r| r.badges.iter().any(|b| b == "UUID")),
                    ("> echo hi", |r| matches!(&r.action, ResultAction::ShellCommand(c) if c == "echo hi")),
                    ("? haiku", |r| matches!(&r.action, ResultAction::OpenUrl(u) if u.contains("haiku"))),
                ];
                for &(q, check) in queries_and_checks {
                    let _ = handle.update(cx, |view, _, cx| {
                        view.input.clear();
                        view.refresh_results(false, cx);
                    });
                    type_query(cx, any_win, q);
                    draw(cx);
                    let _ = handle.update(cx, |view, _, _| {
                        assert!(
                            view.results.iter().any(check),
                            "query {q:?} did not yield expected hit; got {:?}",
                            view.results.iter().map(|r| (&r.title, &r.action)).collect::<Vec<_>>()
                        );
                    });
                }

                // 2. Ctrl+C copies selected value and populates status_feedback
                let _ = handle.update(cx, |view, _, cx| {
                    view.input.clear();
                    view.refresh_results(false, cx);
                });
                type_query(cx, any_win, "2+2");
                draw(cx);
                dispatch(cx, key_ctrl("c"));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert_eq!(view.status_feedback.as_deref(), Some("Copied: 4"));
                });

                // 3. Clear button clears non-empty query
                dispatch(cx, mouse_down(MouseButton::Left, 878.0, 32.0));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert!(view.input.is_empty(), "Clear button must empty the search query");
                });

                // 4. List navigation: Up/Down/PageDown/PageUp + scrollbar arrow/page/thumb drag
                type_query(cx, any_win, "AppItem");
                draw(cx);
                let total_hits = handle
                    .update(cx, |view, _, _| {
                        assert!(view.results.len() >= 12, "expected scrollable app list");
                        assert!(view.scrollbar.is_scrollable(), "list scrollbar must be active");
                        assert_eq!(view.selected_index, 0);
                        view.results.len()
                    })
                    .unwrap();

                dispatch(cx, key_down("down"));
                let _ = handle.update(cx, |view, _, _| assert_eq!(view.selected_index, 1));
                dispatch(cx, key_down("up"));
                let _ = handle.update(cx, |view, _, _| assert_eq!(view.selected_index, 0));
                dispatch(cx, key_down("up"));
                let _ = handle.update(cx, |view, _, _| assert_eq!(view.selected_index, total_hits - 1));
                dispatch(cx, key_down("down"));
                let _ = handle.update(cx, |view, _, _| assert_eq!(view.selected_index, 0));

                dispatch(cx, key_down("pagedown"));
                let after_pgdn = handle.update(cx, |view, _, _| view.selected_index).unwrap();
                assert!(after_pgdn > 1, "PageDown must advance selection");
                dispatch(cx, key_down("pageup"));
                let _ = handle.update(cx, |view, _, _| assert_eq!(view.selected_index, 0));
                draw(cx);

                // Scrollbar down arrow click
                dispatch(cx, mouse_down(MouseButton::Left, 382.0, 535.0));
                draw(cx);
                let off_after_arrow = handle.update(cx, |view, _, _| view.scrollbar.offset).unwrap();
                assert!(off_after_arrow >= 1, "scrollbar down arrow must scroll list");

                // Scrollbar up arrow click
                dispatch(cx, mouse_down(MouseButton::Left, 382.0, 74.0));
                draw(cx);
                let off_after_up = handle.update(cx, |view, _, _| view.scrollbar.offset).unwrap();
                assert_eq!(off_after_up, 0, "scrollbar up arrow must scroll back to 0");

                // Scrollbar track page-down click (below thumb)
                dispatch(cx, mouse_down(MouseButton::Left, 382.0, 460.0));
                draw(cx);
                let off_after_page = handle.update(cx, |view, _, _| view.scrollbar.offset).unwrap();
                assert!(off_after_page > 1, "scrollbar track click must page down");

                // Reset offset to 0, then thumb drag downwards
                let _ = handle.update(cx, |view, _, cx| {
                    view.scrollbar.offset = 0;
                    cx.notify();
                });
                draw(cx);
                dispatch(cx, mouse_down(MouseButton::Left, 382.0, 120.0));
                dispatch(cx, mouse_move(Some(MouseButton::Left), 382.0, 320.0));
                dispatch(cx, mouse_up(MouseButton::Left, 382.0, 320.0));
                draw(cx);
                let off_after_drag = handle.update(cx, |view, _, _| view.scrollbar.offset).unwrap();
                assert!(off_after_drag > 0, "scrollbar thumb drag must scroll list");

                // 5. 3-stage Escape: disarm confirm -> clear query -> quit
                let _ = handle.update(cx, |view, _, cx| {
                    view.input.clear();
                    view.refresh_results(false, cx);
                });
                type_query(cx, any_win, "empty trash");
                draw(cx);
                // Enter arms destructive confirmation
                dispatch(cx, key_down("enter"));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert_eq!(view.armed_confirmation, Some(0));
                    assert!(!view.input.is_empty());
                });
                // Escape #1: disarms confirmation only, keeps query!
                dispatch(cx, key_down("escape"));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert_eq!(view.armed_confirmation, None);
                    assert_eq!(view.input.text(), "empty trash");
                });
                // Escape #2: clears query only, does NOT quit!
                dispatch(cx, key_down("escape"));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert!(view.input.is_empty());
                });
                // Escape #3: quits application cleanly!
                passed_win.set(true);
                dispatch(cx, key_down("escape"));
            })
            .detach();
        });

        let _ = std::fs::remove_dir_all(&tmp);
        assert!(passed.get(), "headless core Spotlight test did not complete");
    }

    #[test]
    fn headless_destructive_confirmation_keyboard_buttons_and_double_click() {
        let tmp = std::env::temp_dir().join(format!(
            "renku_spotlight_destructive_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        let trash_dir = tmp.join("Trash");
        std::fs::create_dir_all(&trash_dir).unwrap();
        let frecency_path = tmp.join("frecency.conf");

        let platform = RenkuPlatform::new_headless_software(2);
        let passed = std::rc::Rc::new(std::cell::Cell::new(false));
        let passed_app = passed.clone();
        let td = trash_dir.clone();

        Application::with_platform(platform).run(move |cx| {
            let bounds = Bounds::centered(None, size(px(920.0), px(580.0)), cx);
            let fp = frecency_path.clone();
            let td_open = td.clone();
            let open_task = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: None,
                    ..Default::default()
                },
                move |window, cx| {
                    let engine = test_engine_with_files(Vec::new());
                    let catalog = Catalog::for_locale("en");
                    let ql_catalog = renku_quicklook::i18n::Catalog::for_locale("en");
                    let settings = SpotlightSettings::default();
                    let theme = HaikuTheme::light();
                    cx.new(|cx| {
                        let mut view = SpotlightView::new(
                            engine,
                            catalog,
                            ql_catalog,
                            settings,
                            theme,
                            "empty trash".to_string(),
                            false,
                            false,
                            window,
                            cx,
                        );
                        view.frecency = FrecencyStore::default();
                        view.frecency_path = Some(fp);
                        view.trash_dir_override = Some(td_open);
                        view
                    })
                },
            );

            let passed_win = passed_app.clone();
            let td_check = td.clone();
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
                let _ = handle.update(cx, |view, _, _| {
                    assert_eq!(
                        view.results.first().map(|r| &r.action),
                        Some(&ResultAction::SystemCommand("empty-trash"))
                    );
                });

                // 1. Enter arms banner -> Cancel button disarms
                dispatch(cx, key_down("enter"));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert_eq!(view.armed_confirmation, Some(0));
                });
                // Click Cancel button in preview pane
                dispatch(cx, mouse_down(MouseButton::Left, 535.0, 312.0));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert_eq!(view.armed_confirmation, None, "Cancel button must disarm confirmation");
                });

                // 2. Re-arm via Enter -> Confirm via Enter executes on temp trash dir
                std::fs::write(td_check.join("junk1.txt"), "bye").unwrap();
                dispatch(cx, key_down("enter"));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| assert_eq!(view.armed_confirmation, Some(0)));
                dispatch(cx, key_down("enter"));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert_eq!(view.armed_confirmation, None);
                    assert_eq!(view.status_feedback.as_deref(), Some("Trash emptied (1)"));
                });
                assert!(!td_check.join("junk1.txt").exists());

                // 3. Re-arm via Enter -> Confirm button click executes
                std::fs::write(td_check.join("junk2.txt"), "bye").unwrap();
                dispatch(cx, key_down("enter"));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| assert_eq!(view.armed_confirmation, Some(0)));
                dispatch(cx, mouse_down(MouseButton::Left, 450.0, 312.0));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert_eq!(view.armed_confirmation, None);
                    assert_eq!(view.status_feedback.as_deref(), Some("Trash emptied (1)"));
                });
                assert!(!td_check.join("junk2.txt").exists());

                // 4. Bug 2 regression: Re-arm via Enter -> clicking a different row clears armed_confirmation,
                // whereas double-clicking the armed row MUST confirm & execute!
                std::fs::write(td_check.join("junk3.txt"), "bye").unwrap();
                dispatch(cx, key_down("enter"));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| assert_eq!(view.armed_confirmation, Some(0)));
                // Clicking a different row (row 1, if present) disarms confirmation.
                let has_second_row = handle.update(cx, |view, _, _| view.results.len() > 1).unwrap();
                if has_second_row {
                    dispatch(cx, mouse_down(MouseButton::Left, 180.0, 166.0));
                    draw(cx);
                    let _ = handle.update(cx, |view, _, _| {
                        assert_eq!(view.selected_index, 1);
                        assert_eq!(view.armed_confirmation, None, "clicking another row must disarm confirmation");
                    });
                    dispatch(cx, mouse_down(MouseButton::Left, 180.0, 114.0));
                    draw(cx);
                    dispatch(cx, key_down("enter"));
                    draw(cx);
                    let _ = handle.update(cx, |view, _, _| assert_eq!(view.armed_confirmation, Some(0)));
                }
                // Simulate real OS double-click sequence: click_count=1 followed by click_count=2 on row 0
                dispatch(cx, mouse_down_clicks(MouseButton::Left, 180.0, 114.0, 1));
                dispatch(cx, mouse_down_clicks(MouseButton::Left, 180.0, 114.0, 2));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert_eq!(
                        view.armed_confirmation, None,
                        "double-clicking an armed destructive row must confirm instead of re-arming"
                    );
                    assert_eq!(view.status_feedback.as_deref(), Some("Trash emptied (1)"));
                });
                assert!(!td_check.join("junk3.txt").exists());

                passed_win.set(true);
                cx.update(|app| app.quit());
            })
            .detach();
        });

        let _ = std::fs::remove_dir_all(&tmp);
        assert!(passed.get(), "headless destructive confirmation test did not complete");
    }

    #[test]
    fn headless_quicklook_markdown_pdf_shortcuts_scrollbar_and_feedback_banner() {
        let tmp = std::env::temp_dir().join(format!(
            "renku_spotlight_ql_ui_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let frecency_path = tmp.join("frecency.conf");

        let md_path = tmp.join("guide.md");
        let mut md_body = String::from("# Spotlight Inline Preview Guide\n\n");
        for i in 1..=80 {
            md_body.push_str(&format!("- Bullet item {i}: testing preview scrolling and markdown toggle.\n"));
        }
        std::fs::write(&md_path, &md_body).unwrap();

        let pdf_path = tmp.join("manual.pdf");
        std::fs::write(
            &pdf_path,
            b"%PDF-1.7\n1 0 obj << /Type /Pages /Count 3 >>\n2 0 obj << /Type /Page >>\n3 0 obj << /Type /Page >>\n4 0 obj << /Type /Page >>\n",
        )
        .unwrap();

        let platform = RenkuPlatform::new_headless_software(2);
        let passed = std::rc::Rc::new(std::cell::Cell::new(false));
        let passed_app = passed.clone();
        let md_p = md_path.clone();
        let pdf_p = pdf_path.clone();

        Application::with_platform(platform).run(move |cx| {
            let bounds = Bounds::centered(None, size(px(920.0), px(580.0)), cx);
            let fp = frecency_path.clone();
            let files = vec![md_p.clone(), pdf_p.clone()];
            let open_task = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: None,
                    ..Default::default()
                },
                move |window, cx| {
                    let engine = test_engine_with_files(files);
                    let catalog = Catalog::for_locale("en");
                    let ql_catalog = renku_quicklook::i18n::Catalog::for_locale("en");
                    let settings = SpotlightSettings {
                        excluded_dirs: Vec::new(),
                        ..SpotlightSettings::default()
                    };
                    let theme = HaikuTheme::light();
                    cx.new(|cx| {
                        let mut view = SpotlightView::new(
                            engine,
                            catalog,
                            ql_catalog,
                            settings,
                            theme,
                            "guide".to_string(),
                            false,
                            false,
                            window,
                            cx,
                        );
                        view.frecency = FrecencyStore::default();
                        view.frecency_path = Some(fp);
                        view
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

                // 1. Markdown file selected -> Quick Look preview loaded & scrollable
                let _ = handle.update(cx, |view, _, _| {
                    assert_eq!(view.ql_target_path.as_deref(), Some(md_p.as_path()));
                    assert!(
                        view.ql_document
                            .as_deref()
                            .is_some_and(PreviewDocument::has_source_toggle),
                        "Markdown preview must expose Source/Preview toggle"
                    );
                    assert!(!view.ql_show_source);
                    assert!(
                        view.preview_scrollbar.is_scrollable(),
                        "80-line markdown preview must have an active preview scrollbar"
                    );
                });

                // 2. Bug 1 regression: Ctrl+C on Quick Look previewable file MUST render status_feedback in Quick Look pane!
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert_eq!(view.last_ql_feedback_rendered, None);
                });
                dispatch(cx, key_ctrl("c"));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert!(
                        view.status_feedback
                            .as_deref()
                            .is_some_and(|s| s.starts_with("Copied:") && s.contains("guide.md")),
                        "Ctrl+C must set Copied feedback, got {:?}",
                        view.status_feedback
                    );
                    assert_eq!(
                        view.last_ql_feedback_rendered, view.status_feedback,
                        "Quick Look preview pane must render status_feedback banner"
                    );
                });

                // 3. Markdown Source/Preview toggle via button click AND keyboard shortcut (Alt+M)
                dispatch(cx, mouse_down(MouseButton::Left, 875.0, 87.0));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert!(view.ql_show_source, "Source button click must toggle to source view");
                });
                dispatch(cx, key_alt("m"));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert!(!view.ql_show_source, "Alt+M must toggle back to rendered preview");
                });
                dispatch(cx, key_alt("m"));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert!(view.ql_show_source, "Alt+M must toggle to source view");
                });

                // 4. Preview scrollbar interaction (scroll down via arrow button)
                dispatch(cx, mouse_down(MouseButton::Left, 898.0, 455.0));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert!(
                        view.preview_scrollbar.offset > 0,
                        "preview scrollbar down arrow must scroll preview content"
                    );
                });

                // 5. Switch query to multi-page PDF -> test < / > buttons AND Alt+Right / Alt+Left shortcuts
                let _ = handle.update(cx, |view, _, cx| {
                    view.input.clear();
                    view.refresh_results(false, cx);
                });
                type_query(cx, any_win, "manual");
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert_eq!(view.ql_target_path.as_deref(), Some(pdf_p.as_path()));
                    assert_eq!(view.ql_pdf_page, 0);
                });

                // Click '>' button to advance to page 1
                dispatch(cx, mouse_down(MouseButton::Left, 896.0, 87.0));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert_eq!(view.ql_pdf_page, 1, "'>' button must advance PDF page to 1");
                });

                // Alt+Right advances to page 2
                dispatch(cx, key_alt("right"));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert_eq!(view.ql_pdf_page, 2, "Alt+Right must advance PDF page to 2");
                });

                // Alt+Left goes back to page 1
                dispatch(cx, key_alt("left"));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert_eq!(view.ql_pdf_page, 1, "Alt+Left must return PDF page to 1");
                });

                // Click '<' button to return to page 0
                dispatch(cx, mouse_down(MouseButton::Left, 838.0, 87.0));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert_eq!(view.ql_pdf_page, 0, "'<' button must return PDF page to 0");
                });

                // Unmodified Left/Right arrows must still move search-bar caret (not change PDF page)
                let caret_before = handle
                    .update(cx, |view, _, _| view.input.cursor_char_index())
                    .unwrap();
                dispatch(cx, key_down("left"));
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert_eq!(view.ql_pdf_page, 0);
                    assert_eq!(
                        view.input.cursor_char_index(),
                        caret_before.saturating_sub(1)
                    );
                });

                passed_win.set(true);
                cx.update(|app| app.quit());
            })
            .detach();
        });

        let _ = std::fs::remove_dir_all(&tmp);
        assert!(passed.get(), "headless Quick Look preview test did not complete");
    }

    #[test]
    fn headless_caret_blink_arms_resets_disarms_and_18pt_hidpi_renders_cleanly() {
        let tmp = std::env::temp_dir().join(format!(
            "renku_spotlight_caret_18pt_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let md_path = tmp.join("hidpi_notes.md");
        std::fs::write(&md_path, "# 18pt HiDPI Preview\n\nRendered cleanly.\n").unwrap();

        let platform = RenkuPlatform::new_headless_software(2);
        let passed = std::rc::Rc::new(std::cell::Cell::new(false));
        let passed_app = passed.clone();
        let md_p = md_path.clone();

        Application::with_platform(platform).run(move |cx| {
            let mut theme = HaikuTheme::light();
            theme.plain_font_size = 18.0;
            let (win_w, win_h) = renku_spotlight::quicklook::scaled_clamped_window_size(
                920.0,
                580.0,
                theme.metrics().plain_font,
                Some((2880.0, 1800.0)),
                48.0,
                64.0,
            );
            assert_eq!((win_w, win_h), (1380.0, 870.0));
            let bounds = Bounds::centered(None, size(px(win_w), px(win_h)), cx);
            let files = vec![md_p.clone()];
            let open_task = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: None,
                    ..Default::default()
                },
                move |window, cx| {
                    let engine = test_engine_with_files(files);
                    let catalog = Catalog::for_locale("fr_FR.UTF-8");
                    let ql_catalog = renku_quicklook::i18n::Catalog::for_locale("fr_FR.UTF-8");
                    let settings = SpotlightSettings {
                        excluded_dirs: Vec::new(),
                        ..SpotlightSettings::default()
                    };
                    cx.new(|cx| {
                        let mut view = SpotlightView::new(
                            engine,
                            catalog,
                            ql_catalog,
                            settings,
                            theme,
                            String::new(),
                            false,
                            false,
                            window,
                            cx,
                        );
                        view.frecency = FrecencyStore::default();
                        view.refresh_results(false, cx);
                        view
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

                // 1. Focused render arms caret blink on 500ms Haiku cadence.
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert!(
                        view.caret_blink_armed,
                        "focused SpotlightView must arm caret blink timer"
                    );
                    assert!(view.input.caret_visible());
                });

                // 2. Typing resets caret blink and renders embedded QuickLook cleanly at 18pt.
                type_query(cx, any_win, "hidpi_notes");
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert!(view.caret_blink_armed);
                    assert!(view.input.caret_visible());
                    assert_eq!(view.ql_target_path.as_deref(), Some(md_p.as_path()));
                });

                // 3. Selection disarms caret blink (0 Hz while selected), typing re-arms.
                let _ = handle.update(cx, |view, _, cx| {
                    view.input.select_all();
                    cx.notify();
                });
                draw(cx);
                let _ = handle.update(cx, |view, _, _| {
                    assert!(
                        !view.caret_blink_armed,
                        "text selection must disarm caret blink to 0 Hz"
                    );
                });

                // 4. Unfocused state disarms caret blink to 0 Hz.
                let _ = handle.update(cx, |view, _, cx| {
                    view.input.clear_selection();
                    view.sync_caret_blink(false, cx);
                    assert!(
                        !view.caret_blink_armed,
                        "unfocused SpotlightView must disarm caret blink to 0 Hz"
                    );
                });

                passed_win.set(true);
                cx.update(|app| app.quit());
            })
            .detach();
        });

        let _ = std::fs::remove_dir_all(&tmp);
        assert!(
            passed.get(),
            "headless caret blink + 18pt HiDPI test did not complete"
        );
    }
}
