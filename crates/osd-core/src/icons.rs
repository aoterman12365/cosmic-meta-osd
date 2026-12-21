use crate::render::{decode_image_to_pixmap, rgba_image_to_pixmap};
use crate::runtime::parse_icons;
use std::collections::HashMap;
use std::fs;
use tiny_skia::Pixmap;

pub struct IconStore {
    paths: HashMap<String, String>,
    cache: HashMap<(String, u32), Option<Pixmap>>,
    raw_json: Option<String>,
    source_px: u32,
}

impl Default for IconStore {
    fn default() -> Self {
        Self::new()
    }
}

impl IconStore {
    pub fn new() -> Self {
        Self {
            paths: HashMap::new(),
            cache: HashMap::new(),
            raw_json: None,
            source_px: 64,
        }
    }

    pub fn set_paths(&mut self, icons: HashMap<String, String>) {
        if icons != self.paths {
            self.paths = icons;
            self.cache.clear();
        }
    }

    pub fn apply_icons_json(&mut self, text: &str) -> bool {
        if self.raw_json.as_deref() == Some(text) {
            return false;
        }
        self.raw_json = Some(text.to_string());
        if let Some(file) = parse_icons(text) {
            self.source_px = file.icon_px.clamp(16, 512);
            if file.icons != self.paths {
                self.paths = file.icons;
                self.cache.clear();
                return true;
            }
        }
        false
    }

    pub fn clear(&mut self) {
        self.raw_json = None;
        self.paths.clear();
        self.cache.clear();
    }

    pub fn path_for(&self, app_id: &str) -> Option<&str> {
        self.paths.get(app_id).map(|s| s.as_str())
    }

    /// Return a cached icon pixmap scaled to `px` physical pixels.
    pub fn get_scaled(&mut self, app_id: &str, px: u32) -> Option<&Pixmap> {
        let key = (app_id.to_string(), px);
        if !self.cache.contains_key(&key) {
            let pix = self
                .paths
                .get(app_id)
                .and_then(|path| fs::read(path).ok())
                .and_then(|bytes| decode_image_to_pixmap(&bytes, Some(px)));
            self.cache.insert(key.clone(), pix);
        }
        self.cache.get(&key).and_then(|v| v.as_ref())
    }

    /// Get icon at its source resolution (used if px is not specified).
    pub fn get_native(&mut self, app_id: &str) -> Option<&Pixmap> {
        let key = (app_id.to_string(), 0);
        if !self.cache.contains_key(&key) {
            let pix = self
                .paths
                .get(app_id)
                .and_then(|path| fs::read(path).ok())
                .and_then(|bytes| image::load_from_memory(&bytes).ok())
                .and_then(|img| rgba_image_to_pixmap(&img.to_rgba8()));
            self.cache.insert(key.clone(), pix);
        }
        self.cache.get(&key).and_then(|v| v.as_ref())
    }

    pub fn source_px(&self) -> u32 {
        self.source_px
    }
}
