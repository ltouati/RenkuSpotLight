// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Borderless RenkuOS Spotlight GPUI View built on `renku-kit` (authentic
//! Haiku/RenkuOS Interface Kit widgets: `BTextControl`, `BScrollBar`, `BButton`,
//! `BBox`, `BSeparatorView`, `HaikuControlLook`, and native HVIF icons).

use gpui::{
    ClipboardItem, Context, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Render, RenderImage,
    ScrollDelta, ScrollEvent, Styled, Window, div, img, px, rgb,
};
use renku_kit::{
    B_DARKEN_1_TINT, B_DARKEN_2_TINT, B_DARKEN_3_TINT, B_LIGHTEN_MAX_TINT, ButtonStyle,
    ControlState, HaikuTheme, IconCache, ScrollBarState, TextInputState, recessed_outer_frame,
    renku_badge, renku_button, renku_group_frame, renku_keycap, renku_separator,
    renku_separator_vertical, renku_text_control_with_state, renku_vertical_scrollbar, tint_color,
};
use renku_quicklook::animated::frame_index_for_elapsed;
use renku_quicklook::bridge::DecodedImage;
use renku_quicklook::embed::{
    EmbedRenderCtx, decoded_to_render_image, muted_panel_text, render_compact_tool_button,
    render_embedded_document, render_icon_slot, render_loading_stage, viewport_mat_bg,
};
use renku_quicklook::format::{format_iec_bytes, format_status_location};
use renku_quicklook::loader::{
    AsyncLoader, LOADING_REVEAL_DELAY, PrefetchCache, PrefetchKey, should_reveal_loading_indicator,
};
use renku_quicklook::providers::{PreviewBody, PreviewDocument, PreviewOptions, QuickLookEngine};
use renku_spotlight::desktop::{
    activate_running_app, list_running_app_paths, reveal_and_select_in_tracker,
};
use renku_spotlight::frecency::{FrecencyStore, now_unix_secs};
use renku_spotlight::i18n::Catalog;
use renku_spotlight::plugins::execute_plugin_action;
use renku_spotlight::providers::{
    ResultAction, ResultCategory, SearchEngine, SearchResult, empty_trash_dir, query_local_ipv4,
    requires_confirmation,
};
use renku_spotlight::quicklook::{
    EscapeOutcome, QUICKLOOK_BINARY_PATH, SPOTLIGHT_PREFETCH_BYTES, is_quicklook_popout_shortcut,
    is_quicklook_previewable, preview_debounce_for_trigger, quicklook_popout_args,
    resolve_escape_action, result_count_catalog_key, should_request_spotlight_frame,
};
use renku_spotlight::search_worker::AsyncSearchWorker;
use renku_spotlight::settings::SpotlightSettings;
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

/// Cap embedded PDF rasterization for Spotlight's ~520 px pane so decodes are
/// extra snappy while remaining razor-sharp at 1x and 2x HiDPI.
const INLINE_PDF_RENDER_DIM: u32 = 1024;
const MAX_INLINE_GPU_IMAGES: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
struct InlineImageKey {
    path: PathBuf,
    size_bytes: u64,
    modified: Option<SystemTime>,
    page: usize,
    dark_mode: bool,
}

impl InlineImageKey {
    fn from_path(path: &Path, size_bytes: u64, page: usize, dark_mode: bool) -> Self {
        let modified = std::fs::metadata(path).ok().and_then(|m| m.modified().ok());
        Self {
            path: path.to_path_buf(),
            size_bytes,
            modified,
            page,
            dark_mode,
        }
    }
}

struct InlineImageCache {
    capacity: usize,
    entries: VecDeque<(InlineImageKey, Arc<RenderImage>)>,
}

impl InlineImageCache {
    fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            entries: VecDeque::with_capacity(capacity.max(1)),
        }
    }

    fn get(&mut self, key: &InlineImageKey) -> Option<Arc<RenderImage>> {
        let pos = self.entries.iter().position(|(k, _)| k == key)?;
        let (k, v) = self.entries.remove(pos)?;
        let out = Arc::clone(&v);
        self.entries.push_front((k, v));
        Some(out)
    }

    fn insert(&mut self, key: InlineImageKey, value: Arc<RenderImage>) -> Option<Arc<RenderImage>> {
        if let Some(pos) = self.entries.iter().position(|(k, _)| k == &key)
            && let Some((_, old)) = self.entries.remove(pos)
        {
            self.entries.push_front((key, value));
            return Some(old);
        }
        let evicted = if self.entries.len() >= self.capacity {
            self.entries.pop_back().map(|(_, v)| v)
        } else {
            None
        };
        self.entries.push_front((key, value));
        evicted
    }
}

struct InlinePreviewRequest {
    path: PathBuf,
    opts: PreviewOptions,
}

struct SlowSearchRequest {
    query: String,
    settings: SpotlightSettings,
    limit: usize,
}

struct SlowSearchPayload {
    query: String,
    results: Vec<SearchResult>,
}

#[derive(Clone)]
struct CachedInlinePreview {
    document: Arc<PreviewDocument>,
    predecoded_image: Option<Arc<RenderImage>>,
    page: usize,
}

struct InlinePreviewPayload {
    path: PathBuf,
    page: usize,
    dark_mode: bool,
    document: Option<PreviewDocument>,
    predecoded_image: Option<Arc<RenderImage>>,
}

struct InlineLoadingState {
    generation: u64,
    path: PathBuf,
    size_label: Option<String>,
    started_at: Instant,
    reveal_indicator: bool,
}

impl InlineLoadingState {
    fn is_indicator_visible(&self, has_existing_doc: bool) -> bool {
        self.reveal_indicator
            || should_reveal_loading_indicator(self.started_at.elapsed(), has_existing_doc)
    }
}

/// Decodes a static preview or media cover-art/metadata summary off the UI thread.
/// Intentionally NEVER opens a `MediaSession` so browsing search results never
/// auto-plays audio or touches audio hardware.
fn execute_inline_preview(
    engine: &QuickLookEngine,
    req: InlinePreviewRequest,
    cancel: &AtomicBool,
) -> InlinePreviewPayload {
    let dark_mode = req.opts.dark_mode;
    let doc = engine.load_preview_with_options(&req.path, req.opts, cancel);
    if cancel.load(Ordering::Acquire) {
        return InlinePreviewPayload {
            path: req.path,
            page: req.opts.page,
            dark_mode,
            document: None,
            predecoded_image: None,
        };
    }
    let predecoded_image = doc.as_ref().and_then(|d| {
        let decoded: &DecodedImage = match &d.body {
            PreviewBody::Image { image, .. } => image.as_ref(),
            PreviewBody::AnimatedImage { frames, .. } => frames.first()?.as_ref(),
            PreviewBody::Svg { image, .. } => image.as_ref(),
            PreviewBody::Font { specimen, .. } => specimen.as_ref(),
            PreviewBody::Pdf {
                rendered: Some(img),
                ..
            } => img.as_ref(),
            PreviewBody::Media {
                cover_art: Some(art),
                ..
            } => art,
            _ => return None,
        };
        decoded_to_render_image(decoded)
    });
    InlinePreviewPayload {
        path: req.path,
        page: req.opts.page,
        dark_mode,
        document: doc,
        predecoded_image,
    }
}

pub struct SpotlightView {
    engine: Arc<SearchEngine>,
    search_worker: AsyncSearchWorker<SlowSearchRequest>,
    async_search: bool,
    catalog: Catalog,
    ql_catalog: renku_quicklook::i18n::Catalog,
    settings: SpotlightSettings,
    frecency: FrecencyStore,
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
    // Embedded Quick Look state
    ql_engine: Arc<QuickLookEngine>,
    ql_loader: AsyncLoader<InlinePreviewRequest, InlinePreviewPayload>,
    async_preview: bool,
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
                this.ql_loader.cancel_current();
                cx.quit();
            }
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

        let ql_engine = Arc::new(QuickLookEngine::default_renku());
        let worker_engine = Arc::clone(&ql_engine);
        let (ql_loader, ql_rx) =
            AsyncLoader::new(move |req: InlinePreviewRequest, cancel: &AtomicBool| {
                execute_inline_preview(&worker_engine, req, cancel)
            });

        cx.spawn(async move |this, cx| {
            while let Ok(output) = ql_rx.recv().await {
                let alive = this
                    .update(cx, |view, cx| {
                        if !output.is_prefetch
                            && view.ql_loader.active_generation() == output.generation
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

        let frecency = FrecencyStore::load_default();
        let running_apps = list_running_app_paths();
        let input = TextInputState::new(initial_query);
        let focus_handle = cx.focus_handle();
        let scrollbar = ScrollBarState::new();

        let mut view = Self {
            engine,
            search_worker,
            async_search: async_mode,
            catalog,
            ql_catalog,
            settings,
            frecency,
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
            ql_engine,
            ql_loader,
            async_preview: async_mode,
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

    fn clear_quicklook_preview(&mut self) {
        self.ql_debounce_seq = self.ql_debounce_seq.wrapping_add(1);
        self.ql_loader.cancel_current();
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
            self.ql_loader.cancel_current();
            self.apply_cached_inline_preview(cached);
            return;
        }

        let delay = preview_debounce_for_trigger(from_typing);
        if !self.async_preview || delay.is_zero() {
            self.dispatch_quicklook_load(path, 0, cx);
            return;
        }

        // Cancel any in-flight decode immediately while the user is typing and
        // wait `TYPING_DEBOUNCE_DELAY` (90 ms) before decoding the settled hit.
        self.ql_loader.cancel_current();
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
            self.ql_loader.cancel_current();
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

        if !self.async_preview {
            let cancel = AtomicBool::new(false);
            let payload = execute_inline_preview(&self.ql_engine, req, &cancel);
            self.apply_inline_payload(payload);
            return;
        }

        let req_gen = self.ql_loader.submit(req);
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

    fn step_inline_pdf_page(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(doc) = self.ql_document.as_deref() else {
            return;
        };
        let PreviewBody::Pdf { total_pages, .. } = &doc.body else {
            return;
        };
        if *total_pages <= 1 {
            return;
        }
        let next =
            (self.ql_pdf_page as isize + delta).clamp(0, (*total_pages - 1) as isize) as usize;
        if next != self.ql_pdf_page
            && let Some(path) = self.ql_target_path.clone()
        {
            self.dispatch_quicklook_load(path, next, cx);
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
        self.ql_loader.cancel_current();
        let bin = if Path::new(QUICKLOOK_BINARY_PATH).exists() {
            QUICKLOOK_BINARY_PATH
        } else {
            "renku-quicklook"
        };
        let _ = Command::new(bin).args(&args).spawn();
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
        self.results = merged;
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
                self.search_worker.cancel_current();
                self.ql_loader.cancel_current();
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
            ResultAction::SystemCommand(cmd) => {
                self.record_frecency_launch(&item);
                match cmd {
                "toggle-theme" => {
                    let next = if self.theme.is_dark() {
                        HaikuTheme::light()
                    } else {
                        HaikuTheme::dark()
                    };
                    next.apply_to_system();
                    self.theme = next;
                    self.reload_theme_sensitive_preview(cx);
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
        if cmd_mod {
            match key_low.as_str() {
                "v" => {
                    if let Some(item) = cx.read_from_clipboard()
                        && let Some(text) = item.text()
                        && self.input.insert_sanitized_single_line(&text)
                    {
                        self.refresh_results(true, cx);
                        cx.notify();
                    }
                    return;
                }
                "c" => {
                    self.copy_selected_or_query(cx);
                    cx.notify();
                    return;
                }
                "a" if mods.control => {
                    self.input.move_home();
                    cx.notify();
                    return;
                }
                "e" if mods.control => {
                    self.input.move_end();
                    cx.notify();
                    return;
                }
                "u" if mods.control => {
                    if self.input.delete_to_start() {
                        self.refresh_results(true, cx);
                    }
                    cx.notify();
                    return;
                }
                "k" if mods.control => {
                    if self.input.delete_to_end() {
                        self.refresh_results(true, cx);
                    }
                    cx.notify();
                    return;
                }
                "w" if mods.control => {
                    if self.input.delete_prev_word() {
                        self.refresh_results(true, cx);
                    }
                    cx.notify();
                    return;
                }
                _ => {}
            }
        }
        match key_low.as_str() {
            "up" => {
                self.move_selection(-1, cx);
                cx.notify();
            }
            "down" => {
                self.move_selection(1, cx);
                cx.notify();
            }
            "pageup" => {
                let step = -(self.scrollbar.visible_items.max(1) as isize);
                self.move_selection(step, cx);
                cx.notify();
            }
            "pagedown" => {
                let step = self.scrollbar.visible_items.max(1) as isize;
                self.move_selection(step, cx);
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
            "home" => {
                self.input.move_home();
                cx.notify();
            }
            "end" => {
                self.input.move_end();
                cx.notify();
            }
            "backspace" => {
                if self.input.backspace() {
                    self.refresh_results(true, cx);
                }
                cx.notify();
            }
            "delete" => {
                if self.input.delete() {
                    self.refresh_results(true, cx);
                }
                cx.notify();
            }
            "enter" => {
                let reveal = mods.alt || mods.platform;
                self.execute_index(self.selected_index, reveal, cx);
                cx.notify();
            }
            "escape" => match resolve_escape_action(
                self.armed_confirmation.is_some(),
                !self.input.is_empty(),
            ) {
                EscapeOutcome::CancelConfirmation => {
                    self.armed_confirmation = None;
                    cx.notify();
                }
                EscapeOutcome::ClearQuery => {
                    self.input.clear();
                    self.refresh_results(false, cx);
                    cx.notify();
                }
                EscapeOutcome::CloseWindow => {
                    self.search_worker.cancel_current();
                    self.ql_loader.cancel_current();
                    cx.quit();
                }
            },
            _ => {
                if let Some(ch) = &event.keystroke.key_char
                    && !mods.control
                    && !mods.alt
                {
                    self.input.insert_str(ch);
                    self.refresh_results(true, cx);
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
                let is_running = item.badges.iter().any(|b| b == "Running");

                let mut row_el = div()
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
                            this.armed_confirmation = None;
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
                items_col = items_col.child(row_el);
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

    fn render_preview_pane(
        &mut self,
        pane_w: f32,
        pane_h: f32,
        show_loading: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let Some(selected) = self.results.get(self.selected_index).cloned() else {
            let m = self.theme.metrics();
            return div()
                .flex_1()
                .h_full()
                .bg(rgb(self.theme.doc_bg))
                .p(px(m.window_spacing + 4.0))
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(
                    div()
                        .text_size(px(m.plain_font))
                        .text_color(rgb(muted_panel_text(&self.theme)))
                        .child(self.catalog.tr("No matching results").to_string()),
                );
        };

        if is_quicklook_previewable(&selected)
            && let ResultAction::OpenPath(ref file_path) = selected.action
        {
            return self.render_quicklook_preview_pane(
                &selected,
                file_path,
                pane_w,
                pane_h,
                show_loading,
                cx,
            );
        }

        self.render_standard_preview_pane(&selected, cx)
    }

    fn render_quicklook_preview_pane(
        &mut self,
        selected: &SearchResult,
        file_path: &Path,
        pane_w: f32,
        pane_h: f32,
        show_loading: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let m = self.theme.metrics();
        let selected_idx = self.selected_index;
        let border_col = tint_color(self.theme.panel_bg, B_DARKEN_2_TINT);
        let mat_bg = viewport_mat_bg(&self.theme);
        let muted_fg = muted_panel_text(&self.theme);

        let header_icon = self.icons.get_or_load(file_path, 24);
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
                    this.ql_show_source = !this.ql_show_source;
                    this.preview_scrollbar.offset = 0;
                    cx.notify();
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
                        24.0,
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
                        24.0,
                        div().child(">"),
                        cx.listener(|this, _ev, _win, cx| {
                            this.step_inline_pdf_page(1, cx);
                            cx.notify();
                        }),
                    )),
            );
        }

        // Viewport dimensions inside the Preview-First pane:
        // header (50px) + action bar (46px) + vertical padding/frames (~22px)
        let vp_w = (pane_w - 22.0).max(200.0);
        let vp_h = (pane_h - 118.0).max(160.0);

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
            .h(px(46.0))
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

        div()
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
                    .h(px(50.0))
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
                                24.0,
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
            )
            // Compact Action Bar
            .child(actions_row)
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
        let is_running = selected.badges.iter().any(|b| b == "Running");
        let primary_label = if is_armed {
            self.catalog.tr("Confirm").to_string()
        } else {
            match selected.action {
                ResultAction::OpenPath(_) if is_running => self.catalog.tr("Switch").to_string(),
                ResultAction::OpenPath(_) | ResultAction::OpenUrl(_) => {
                    self.catalog.tr("Open").to_string()
                }
                ResultAction::CopyValue(_) => self.catalog.tr("Copy").to_string(),
                ResultAction::SystemCommand(_)
                | ResultAction::PluginExecute { .. }
                | ResultAction::ShellCommand(_) => self.catalog.tr("Run").to_string(),
            }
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
        let list_h = (vp_h - 120.0).max(160.0);
        let right_w = (vp_w - 394.0).max(240.0);
        let visible_rows =
            (((list_h - (m.sub_font + 22.0)) / m.list_row_height).floor() as usize).max(3);
        self.scrollbar.update_bounds(self.results.len(), visible_rows);

        let selected_previewable = self
            .results
            .get(self.selected_index)
            .is_some_and(is_quicklook_previewable);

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
                    this.refresh_results(false, cx);
                    cx.notify();
                }),
            ))
        } else {
            None
        };

        let left = self.render_results_list(list_h, cx);
        let right = self.render_preview_pane(right_w, list_h, show_loading, cx);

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
                            .child({
                                let mut footer_hints = div()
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
                                    );
                                if selected_previewable {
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
                                            .child(renku_keycap(&self.theme, "Shift+Space"))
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
                                footer_hints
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
                                                cx.listener(|this, _ev, _win, cx| {
                                                    this.search_worker.cancel_current();
                                                    this.ql_loader.cancel_current();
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
                    ),
            )
    }
}
