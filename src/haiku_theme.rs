// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Native RenkuOS/Haiku theme configuration & HVIF app/file icon loader.

use gpui::RenderImage;
#[cfg(target_os = "haiku")]
use image::{Frame, RgbaImage};
#[cfg(target_os = "haiku")]
use smallvec::smallvec;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HaikuTheme {
    pub panel_bg: u32,
    pub panel_text: u32,
    pub doc_bg: u32,
    pub doc_text: u32,
    pub control_bg: u32,
    pub control_text: u32,
    pub control_border: u32,
    pub control_highlight: u32,
    pub list_bg: u32,
    pub list_selected_bg: u32,
    pub list_text: u32,
    pub list_selected_text: u32,
    pub scrollbar_thumb: u32,
    pub plain_font_size: f32,
    pub bold_font_size: f32,
    pub double_arrows: bool,
    pub proportional_scrollbar: bool,
}

impl Default for HaikuTheme {
    fn default() -> Self {
        // Authentic Haiku/RenkuOS default light palette fallback (for non-Haiku host tests)
        Self {
            panel_bg: 0xd8d8d8,
            panel_text: 0x000000,
            doc_bg: 0xffffff,
            doc_text: 0x000000,
            control_bg: 0xe8e8e8,
            control_text: 0x000000,
            control_border: 0x9e9e9e,
            control_highlight: 0x336698,
            list_bg: 0xffffff,
            list_selected_bg: 0xd4d4d4,
            list_text: 0x000000,
            list_selected_text: 0x000000,
            scrollbar_thumb: 0xd8d8d8,
            plain_font_size: 12.0,
            bold_font_size: 12.0,
            double_arrows: false,
            proportional_scrollbar: true,
        }
    }
}

#[cfg(target_os = "haiku")]
#[repr(C)]
#[derive(Default)]
struct RenkuSystemThemeRaw {
    panel_bg: u32,
    panel_text: u32,
    doc_bg: u32,
    doc_text: u32,
    control_bg: u32,
    control_text: u32,
    control_border: u32,
    control_highlight: u32,
    list_bg: u32,
    list_selected_bg: u32,
    list_text: u32,
    list_selected_text: u32,
    scrollbar_thumb: u32,
    plain_font_size: f32,
    bold_font_size: f32,
    double_arrows: u32,
    proportional: u32,
}

#[cfg(target_os = "haiku")]
unsafe extern "C" {
    fn renku_query_system_theme(out: *mut RenkuSystemThemeRaw) -> i32;
    fn renku_load_node_icon_bgra(
        path: *const std::os::raw::c_char,
        size: u32,
        out_bgra: *mut u8,
        out_len: u32,
    ) -> i32;
}

impl HaikuTheme {
    /// Query live configured Haiku/RenkuOS colors, font sizes, and scrollbar preferences.
    pub fn from_system() -> Self {
        #[cfg(target_os = "haiku")]
        {
            let mut raw = RenkuSystemThemeRaw::default();
            let rc = unsafe { renku_query_system_theme(&mut raw) };
            if rc == 0 {
                return Self {
                    panel_bg: raw.panel_bg,
                    panel_text: raw.panel_text,
                    doc_bg: raw.doc_bg,
                    doc_text: raw.doc_text,
                    control_bg: raw.control_bg,
                    control_text: raw.control_text,
                    control_border: raw.control_border,
                    control_highlight: raw.control_highlight,
                    list_bg: raw.list_bg,
                    list_selected_bg: raw.list_selected_bg,
                    list_text: raw.list_text,
                    list_selected_text: raw.list_selected_text,
                    scrollbar_thumb: raw.scrollbar_thumb,
                    plain_font_size: raw.plain_font_size.clamp(9.0, 24.0),
                    bold_font_size: raw.bold_font_size.clamp(9.0, 24.0),
                    double_arrows: raw.double_arrows != 0,
                    proportional_scrollbar: raw.proportional != 0,
                };
            }
        }
        Self::default()
    }

    /// Subtle tint helper (shifts RGB channels by `delta`, clamped to 0..=255).
    pub fn shade(color: u32, delta: i16) -> u32 {
        let r = (((color >> 16) & 0xff) as i16 + delta).clamp(0, 255) as u32;
        let g = (((color >> 8) & 0xff) as i16 + delta).clamp(0, 255) as u32;
        let b = ((color & 0xff) as i16 + delta).clamp(0, 255) as u32;
        (r << 16) | (g << 8) | b
    }
}

/// Caches rasterized native Haiku HVIF icons (`Arc<RenderImage>`) by `(path, size)`.
pub struct IconCache {
    cache: HashMap<(String, u32), Option<Arc<RenderImage>>>,
}

impl IconCache {
    pub fn new() -> Self {
        Self {
            cache: HashMap::new(),
        }
    }

    pub fn get_or_load(&mut self, path: &Path, size: u32) -> Option<Arc<RenderImage>> {
        let key = (path.display().to_string(), size);
        if let Some(entry) = self.cache.get(&key) {
            return entry.clone();
        }
        let loaded = load_native_icon(path, size);
        self.cache.insert(key, loaded.clone());
        loaded
    }
}

fn load_native_icon(path: &Path, size: u32) -> Option<Arc<RenderImage>> {
    #[cfg(target_os = "haiku")]
    {
        use std::ffi::CString;
        let c_path = CString::new(path.to_string_lossy().as_bytes()).ok()?;
        let mut bgra = vec![0u8; (size * size * 4) as usize];
        let rc = unsafe {
            renku_load_node_icon_bgra(c_path.as_ptr(), size, bgra.as_mut_ptr(), bgra.len() as u32)
        };
        if rc != 0 {
            return None;
        }
        let img = RgbaImage::from_raw(size, size, bgra)?;
        Some(Arc::new(RenderImage::new(smallvec![Frame::new(img)])))
    }
    #[cfg(not(target_os = "haiku"))]
    {
        let _ = (path, size);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shade_clamps_rgb_channels_cleanly() {
        assert_eq!(HaikuTheme::shade(0xd8d8d8, -16), 0xc8c8c8);
        assert_eq!(HaikuTheme::shade(0xf0f0f0, 30), 0xffffff);
        assert_eq!(HaikuTheme::shade(0x101010, -40), 0x000000);
    }
}
