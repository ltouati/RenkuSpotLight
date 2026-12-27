// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Embedded Quick Look worker payload, GPU image LRU cache, and loading-state
//! helpers for `RenkuSpotLight`.

use gpui::RenderImage;
use renku_quicklook::bridge::DecodedImage;
use renku_quicklook::embed::decoded_to_render_image;
use renku_quicklook::loader::should_reveal_loading_indicator;
use renku_quicklook::providers::{PreviewBody, PreviewDocument, PreviewOptions, QuickLookEngine};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Instant, SystemTime};

/// Cap embedded PDF rasterization for Spotlight's ~520 px pane so decodes are
/// extra snappy while remaining razor-sharp at 1x and 2x HiDPI.
pub const INLINE_PDF_RENDER_DIM: u32 = 1024;
pub const MAX_INLINE_GPU_IMAGES: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineImageKey {
    pub path: PathBuf,
    pub size_bytes: u64,
    pub modified: Option<SystemTime>,
    pub page: usize,
    pub dark_mode: bool,
}

impl InlineImageKey {
    pub fn from_path(path: &Path, size_bytes: u64, page: usize, dark_mode: bool) -> Self {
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

pub struct InlineImageCache {
    capacity: usize,
    entries: VecDeque<(InlineImageKey, Arc<RenderImage>)>,
}

impl InlineImageCache {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            entries: VecDeque::with_capacity(capacity.max(1)),
        }
    }

    pub fn get(&mut self, key: &InlineImageKey) -> Option<Arc<RenderImage>> {
        let pos = self.entries.iter().position(|(k, _)| k == key)?;
        let (k, v) = self.entries.remove(pos)?;
        let out = Arc::clone(&v);
        self.entries.push_front((k, v));
        Some(out)
    }

    pub fn insert(
        &mut self,
        key: InlineImageKey,
        value: Arc<RenderImage>,
    ) -> Option<Arc<RenderImage>> {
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

pub struct InlinePreviewRequest {
    pub path: PathBuf,
    pub opts: PreviewOptions,
}

#[derive(Clone)]
pub struct CachedInlinePreview {
    pub document: Arc<PreviewDocument>,
    pub predecoded_image: Option<Arc<RenderImage>>,
    pub page: usize,
}

pub struct InlinePreviewPayload {
    pub path: PathBuf,
    pub page: usize,
    pub dark_mode: bool,
    pub document: Option<PreviewDocument>,
    pub predecoded_image: Option<Arc<RenderImage>>,
}

pub struct InlineLoadingState {
    pub generation: u64,
    pub path: PathBuf,
    pub size_label: Option<String>,
    pub started_at: Instant,
    pub reveal_indicator: bool,
}

impl InlineLoadingState {
    pub fn is_indicator_visible(&self, has_existing_doc: bool) -> bool {
        self.reveal_indicator
            || should_reveal_loading_indicator(self.started_at.elapsed(), has_existing_doc)
    }
}

/// Decodes a static preview or media cover-art/metadata summary off the UI thread.
/// Intentionally NEVER opens a `MediaSession` so browsing search results never
/// auto-plays audio or touches audio hardware.
pub fn execute_inline_preview(
    engine: &mut QuickLookEngine,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_image() -> Arc<RenderImage> {
        let decoded = DecodedImage {
            width: 2,
            height: 2,
            bgra: vec![255; 16],
            translator_name: "test".to_string(),
        };
        decoded_to_render_image(&decoded).expect("dummy render image")
    }

    #[test]
    fn inline_image_cache_evicts_least_recently_used() {
        let mut cache = InlineImageCache::new(2);
        let k1 = InlineImageKey {
            path: PathBuf::from("/tmp/a.png"),
            size_bytes: 1,
            modified: None,
            page: 0,
            dark_mode: false,
        };
        let k2 = InlineImageKey {
            path: PathBuf::from("/tmp/b.png"),
            ..k1.clone()
        };
        let k3 = InlineImageKey {
            path: PathBuf::from("/tmp/c.png"),
            ..k1.clone()
        };

        assert!(cache.insert(k1.clone(), dummy_image()).is_none());
        assert!(cache.insert(k2.clone(), dummy_image()).is_none());
        // Touch k1 so k2 becomes LRU.
        assert!(cache.get(&k1).is_some());
        assert!(cache.insert(k3.clone(), dummy_image()).is_some());
        assert!(cache.get(&k1).is_some());
        assert!(cache.get(&k2).is_none());
        assert!(cache.get(&k3).is_some());
    }
}
