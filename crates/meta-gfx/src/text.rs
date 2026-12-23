use crate::color::Rgba;
use crate::render::{Canvas, RENDER_SCALE};
use cosmic_text::{
    fontdb, Attrs, Buffer, Color, Ellipsize, EllipsizeHeightLimit, Family, FontSystem, Metrics,
    Shaping, SwashCache, Weight,
};
use std::collections::{HashMap, HashSet};
use tiny_skia::Pixmap;

pub const WEIGHT_NORMAL: u16 = 400;
pub const WEIGHT_MEDIUM: u16 = 500;
pub const WEIGHT_SEMIBOLD: u16 = 600;
pub const WEIGHT_BOLD: u16 = 700;

#[derive(Clone, PartialEq, Eq, Hash)]
struct MeasureKey {
    text: String,
    size_c: u32,
    weight: u16,
    family: String,
    max_width_c: Option<u32>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct DrawKey {
    text: String,
    size_c: u32,
    weight: u16,
    family: String,
    max_width_c: Option<u32>,
    color: [u8; 4],
}

const MEASURE_CACHE_MAX: usize = 512;
const DRAW_CACHE_MAX: usize = 128;
const DRAW_CACHE_BYTES_BUDGET: usize = 6 * 1024 * 1024;

struct DrawCacheEntry {
    pixmap: Option<Pixmap>,
    off_x: i32,
    off_y: i32,
    bytes: usize,
    tick: u64,
}

pub struct TextEngine {
    font_system: FontSystem,
    cache: SwashCache,
    measure_cache: HashMap<MeasureKey, (f32, f32)>,
    draw_cache: HashMap<DrawKey, DrawCacheEntry>,
    draw_cache_bytes: usize,
    draw_tick: u64,
    pub scale: f32,
}

impl TextEngine {
    pub fn new() -> Self {
        let mut font_system = Self::new_filtered_font_system();
        let preferred = [
            "Sarasa UI J",
            "Sarasa Gothic SC",
            "Noto Sans CJK SC",
            "Noto Sans",
            "DejaVu Sans",
            "Liberation Sans",
            "Fira Sans",
        ];
        let mut chosen: Option<String> = None;
        {
            let db = font_system.db();
            for pref in preferred {
                if db.faces().any(|face| {
                    face.families
                        .iter()
                        .any(|(family, _)| family.eq_ignore_ascii_case(pref))
                }) {
                    chosen = Some(pref.to_string());
                    break;
                }
            }
        }
        if let Some(family) = chosen {
            font_system.db_mut().set_sans_serif_family(family);
        }
        Self {
            font_system,
            cache: SwashCache::new(),
            measure_cache: HashMap::new(),
            draw_cache: HashMap::new(),
            draw_cache_bytes: 0,
            draw_tick: 0,
            scale: RENDER_SCALE as f32,
        }
    }

    fn new_filtered_font_system() -> FontSystem {
        // Avoid scanning/loading every installed font on large font sets. Resolve
        // the small set of families we actually use via fontconfig and load just
        // those files into a dedicated fontdb. Fall back to cosmic-text's full
        // system scan when fontconfig/fc-match is unavailable.
        let mut db = fontdb::Database::new();
        let mut seen = HashSet::new();
        for query in [
            "Sarasa UI J:weight=regular",
            "Sarasa UI J:weight=demibold",
            "Sarasa UI J:weight=bold",
            "Noto Sans",
            "Noto Sans Mono",
            "Noto Sans Symbols",
            "Noto Sans Symbols2",
            "Noto Color Emoji",
            "Maple Mono NL NF CN:weight=regular",
            "Maple Mono NL NF CN:weight=demibold",
            "DejaVu Sans",
        ] {
            let Ok(out) = std::process::Command::new("fc-match")
                .args(["-f", "%{file}\n", query])
                .output()
            else {
                continue;
            };
            if !out.status.success() {
                continue;
            }
            let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if path.is_empty() || !seen.insert(path.clone()) {
                continue;
            }
            let _ = db.load_font_file(&path);
        }
        if db.is_empty() {
            return FontSystem::new();
        }
        db.set_monospace_family("Maple Mono NL NF CN");
        let locale = std::env::var("LC_ALL")
            .or_else(|_| std::env::var("LANG"))
            .ok()
            .and_then(|s| s.split('.').next().map(|x| x.replace('_', "-")))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "en-US".to_string());
        FontSystem::new_with_locale_and_db(locale, db)
    }

    fn family<'a>(family: &'a str) -> Family<'a> {
        match family.to_ascii_lowercase().as_str() {
            "" | "sans" | "sans-serif" => Family::SansSerif,
            "serif" => Family::Serif,
            "monospace" | "mono" => Family::Monospace,
            "cursive" => Family::Cursive,
            "fantasy" => Family::Fantasy,
            _ => Family::Name(family),
        }
    }

    pub fn measure(
        &mut self,
        text: &str,
        size: f32,
        weight: u16,
        family: &str,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        let key = MeasureKey {
            text: text.to_string(),
            size_c: (size * 100.0).round().max(0.0) as u32,
            weight,
            family: family.to_string(),
            max_width_c: max_width.map(|w| (w * 100.0).round().max(0.0) as u32),
        };
        if let Some(v) = self.measure_cache.get(&key) {
            return *v;
        }
        let px_size = (size * self.scale).max(1.0);
        let line_height = (px_size * 1.30).max(1.0);
        let metrics = Metrics::new(px_size, line_height);
        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        let attrs = Attrs::new()
            .family(Self::family(family))
            .weight(Weight(weight));
        let mut buffer = buffer.borrow_with(&mut self.font_system);
        if let Some(w) = max_width {
            buffer.set_size(Some((w * self.scale).max(0.0)), None);
            buffer.set_ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1)));
        } else {
            buffer.set_size(None, None);
        }
        buffer.set_text(text, &attrs, Shaping::Advanced, None);
        let mut max_w = 0.0f32;
        let mut total_h = 0.0f32;
        for run in buffer.layout_runs() {
            max_w = max_w.max(run.line_w);
            total_h = total_h.max(run.line_top + run.line_height);
            if max_width.is_none() && run.line_top > 0.0 {
                break;
            }
        }
        if total_h <= 0.0 {
            total_h = line_height;
        }
        let result = (max_w / self.scale, total_h / self.scale);
        if self.measure_cache.len() > MEASURE_CACHE_MAX {
            self.measure_cache.clear();
        }
        self.measure_cache.insert(key, result);
        result
    }

    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        text: &str,
        x: f32,
        y: f32,
        size: f32,
        weight: u16,
        family: &str,
        color: Rgba,
        max_width: Option<f32>,
    ) {
        if text.is_empty() || color.a <= 0.0 {
            return;
        }
        let color_u8 = [
            (color.r.clamp(0.0, 1.0) * 255.0).round() as u8,
            (color.g.clamp(0.0, 1.0) * 255.0).round() as u8,
            (color.b.clamp(0.0, 1.0) * 255.0).round() as u8,
            (color.a.clamp(0.0, 1.0) * 255.0).round() as u8,
        ];
        let key = DrawKey {
            text: text.to_string(),
            size_c: (size * 100.0).round().max(0.0) as u32,
            weight,
            family: family.to_string(),
            max_width_c: max_width.map(|w| (w * 100.0).round().max(0.0) as u32),
            color: color_u8,
        };
        if !self.draw_cache.contains_key(&key) {
            let entry = self.render_text_pixmap(text, size, weight, family, color_u8, max_width);
            self.insert_draw_cache(key.clone(), entry);
        } else if let Some(entry) = self.draw_cache.get_mut(&key) {
            self.draw_tick += 1;
            entry.tick = self.draw_tick;
        }
        let dest_x = (x * self.scale).round() as i32;
        let dest_y = (y * self.scale).round() as i32;
        if let Some(entry) = self.draw_cache.get(&key) {
            if let Some(pix) = &entry.pixmap {
                canvas.draw_pixmap_px(
                    dest_x + entry.off_x,
                    dest_y + entry.off_y,
                    pix,
                    1.0,
                );
            }
        }
    }

    /// Actual glyph ink bounds in logical pixels: (width, height, off_x, off_y).
    /// `off_y` is the glyph top offset relative to the requested draw y.
    pub fn visual_bounds(
        &mut self,
        text: &str,
        size: f32,
        weight: u16,
        family: &str,
    ) -> Option<(f32, f32, f32, f32)> {
        let key = DrawKey {
            text: text.to_string(),
            size_c: (size * 100.0).round().max(0.0) as u32,
            weight,
            family: family.to_string(),
            max_width_c: None,
            color: [255, 255, 255, 255],
        };
        if !self.draw_cache.contains_key(&key) {
            let entry = self.render_text_pixmap(text, size, weight, family, [255, 255, 255, 255], None);
            self.insert_draw_cache(key.clone(), entry);
        } else if let Some(entry) = self.draw_cache.get_mut(&key) {
            self.draw_tick += 1;
            entry.tick = self.draw_tick;
        }
        let entry = self.draw_cache.get(&key)?;
        let pix = entry.pixmap.as_ref()?;
        Some((
            pix.width() as f32 / self.scale,
            pix.height() as f32 / self.scale,
            entry.off_x as f32 / self.scale,
            entry.off_y as f32 / self.scale,
        ))
    }

    fn insert_draw_cache(&mut self, key: DrawKey, entry: DrawCacheEntry) {
        self.draw_tick += 1;
        let mut entry = entry;
        entry.tick = self.draw_tick;
        if let Some(old) = self.draw_cache.remove(&key) {
            self.draw_cache_bytes = self.draw_cache_bytes.saturating_sub(old.bytes);
        }
        self.draw_cache_bytes += entry.bytes;
        self.draw_cache.insert(key.clone(), entry);
        while self.draw_cache.len() > 1
            && (self.draw_cache.len() > DRAW_CACHE_MAX
                || self.draw_cache_bytes > DRAW_CACHE_BYTES_BUDGET)
        {
            let victim = self
                .draw_cache
                .iter()
                .filter(|(k, _)| **k != key)
                .min_by_key(|(_, e)| e.tick)
                .map(|(k, _)| k.clone());
            let Some(victim) = victim else {
                break;
            };
            if let Some(removed) = self.draw_cache.remove(&victim) {
                self.draw_cache_bytes = self.draw_cache_bytes.saturating_sub(removed.bytes);
            }
        }
    }

    fn render_text_pixmap(
        &mut self,
        text: &str,
        size: f32,
        weight: u16,
        family: &str,
        color: [u8; 4],
        max_width: Option<f32>,
    ) -> DrawCacheEntry {
        let px_size = (size * self.scale).max(1.0);
        let line_height = (px_size * 1.30).max(1.0);
        let metrics = Metrics::new(px_size, line_height);
        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        let attrs = Attrs::new()
            .family(Self::family(family))
            .weight(Weight(weight));
        if let Some(w) = max_width {
            buffer.set_size(Some((w * self.scale).max(0.0)), None);
            buffer.set_ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1)));
        } else {
            buffer.set_size(None, None);
        }
        buffer.set_text(text, &attrs, Shaping::Advanced, None);
        let base = Color::rgba(color[0], color[1], color[2], color[3]);
        let mut glyphs: Vec<(i32, i32, u8, u8, u8, u8)> = Vec::new();
        let cache = &mut self.cache;
        let font_system = &mut self.font_system;
        buffer.draw(font_system, cache, base, |gx, gy, _gw, _gh, c| {
            let (r, g, b, a) = c.as_rgba_tuple();
            if a > 0 {
                glyphs.push((gx, gy, r, g, b, a));
            }
        });
        if glyphs.is_empty() {
            return DrawCacheEntry {
                pixmap: None,
                off_x: 0,
                off_y: 0,
                bytes: 0,
                tick: 0,
            };
        }
        let mut min_x = i32::MAX;
        let mut min_y = i32::MAX;
        let mut max_x = i32::MIN;
        let mut max_y = i32::MIN;
        for (gx, gy, _, _, _, _) in &glyphs {
            min_x = min_x.min(*gx);
            min_y = min_y.min(*gy);
            max_x = max_x.max(*gx);
            max_y = max_y.max(*gy);
        }
        let w = (max_x - min_x + 1) as u32;
        let h = (max_y - min_y + 1) as u32;
        let Some(mut pixmap) = Pixmap::new(w, h) else {
            return DrawCacheEntry {
                pixmap: None,
                off_x: 0,
                off_y: 0,
                bytes: 0,
                tick: 0,
            };
        };
        {
            let pw = pixmap.width() as i32;
            let ph = pixmap.height() as i32;
            let data = pixmap.data_mut();
            for (gx, gy, r, g, b, a) in glyphs {
                let lx = gx - min_x;
                let ly = gy - min_y;
                if lx < 0 || ly < 0 || lx >= pw || ly >= ph {
                    continue;
                }
                let sa = a as f32 / 255.0;
                let inv = 1.0 - sa;
                let idx = ((ly as u32 * pw as u32 + lx as u32) * 4) as usize;
                let sr = r as f32 * sa;
                let sg = g as f32 * sa;
                let sb = b as f32 * sa;
                let dr = data[idx] as f32;
                let dg = data[idx + 1] as f32;
                let db = data[idx + 2] as f32;
                let da = data[idx + 3] as f32;
                let oa = sa + (da / 255.0) * inv;
                data[idx] = (sr + dr * inv).round().clamp(0.0, 255.0) as u8;
                data[idx + 1] = (sg + dg * inv).round().clamp(0.0, 255.0) as u8;
                data[idx + 2] = (sb + db * inv).round().clamp(0.0, 255.0) as u8;
                data[idx + 3] = (oa * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
        let bytes = pixmap.data().len();
        DrawCacheEntry {
            pixmap: Some(pixmap),
            off_x: min_x,
            off_y: min_y,
            bytes,
            tick: 0,
        }
    }

    /// Draw a single line with ellipsis clipped to `max_width`, returning its logical height.
    pub fn draw_clipped(
        &mut self,
        canvas: &mut Canvas,
        text: &str,
        x: f32,
        y: f32,
        size: f32,
        weight: u16,
        family: &str,
        color: Rgba,
        max_width: f32,
    ) -> f32 {
        self.draw(canvas, text, x, y, size, weight, family, color, Some(max_width));
        self.measure(text, size, weight, family, Some(max_width)).1
    }
}
