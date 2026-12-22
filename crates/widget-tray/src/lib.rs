use osd_core::config::{parse_color, val_f32, val_i64, Rgba};
use osd_core::render::{decode_image_to_pixmap, Canvas, Rect, Size};
use osd_core::{DrawEnv, MeasureEnv, Widget, WEIGHT_SEMIBOLD};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use tiny_skia::Pixmap;

pub struct TrayWidget {
    rows: usize,
    icon_size: f32,
    gap: f32,
    attention_color: Rgba,
    fallback_color: Rgba,
    cache: HashMap<String, Option<Pixmap>>,
}

impl TrayWidget {
    pub fn new() -> Self {
        Self {
            rows: 4,
            icon_size: 18.0,
            gap: 4.0,
            attention_color: Rgba::new(1.0, 0.42, 0.42, 1.0),
            fallback_color: Rgba::new(1.0, 1.0, 1.0, 0.65),
            cache: HashMap::new(),
        }
    }

    fn icon_for(&mut self, path: &str, px: u32) -> Option<&Pixmap> {
        let key = format!("{}@{}", path, px);
        if !self.cache.contains_key(&key) {
            let pix = fs::read(path)
                .ok()
                .and_then(|bytes| decode_image_to_pixmap(&bytes, Some(px)));
            self.cache.insert(key.clone(), pix);
        }
        self.cache.get(&key).and_then(|v| v.as_ref())
    }

    fn dimensions(&self, n: usize, icon: f32, gap: f32) -> (usize, usize, f32, f32) {
        let rows = self.rows.max(1);
        let used_rows = n.min(rows);
        let cols = n.div_ceil(rows);
        let w = cols as f32 * icon + cols.saturating_sub(1) as f32 * gap;
        let h = used_rows as f32 * icon + used_rows.saturating_sub(1) as f32 * gap;
        (cols, rows, w, h)
    }
}

impl Default for TrayWidget {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for TrayWidget {
    fn name(&self) -> &'static str {
        "tray"
    }

    fn configure(&mut self, cfg: &Value, _osd: &osd_core::OsdConfig) {
        let rows = val_i64(Some(cfg), "rows", 4).clamp(1, 16) as usize;
        let icon_size = val_f32(Some(cfg), "icon_size", 18.0).clamp(4.0, 128.0);
        let gap = val_f32(Some(cfg), "gap", 4.0).clamp(0.0, 64.0);
        let attention_color = cfg
            .get("attention_color")
            .and_then(|v| v.as_str())
            .and_then(parse_color)
            .unwrap_or_else(|| Rgba::new(1.0, 0.42, 0.42, 1.0));
        let fallback_color = cfg
            .get("fallback_color")
            .and_then(|v| v.as_str())
            .and_then(parse_color)
            .unwrap_or_else(|| Rgba::new(1.0, 1.0, 1.0, 0.65));
        self.rows = rows;
        self.icon_size = icon_size;
        self.gap = gap;
        self.attention_color = attention_color;
        self.fallback_color = fallback_color;
    }

    fn measure(&mut self, env: &mut MeasureEnv) -> Option<Size> {
        let n = env.state.tray.items.len();
        if !env.state.tray.parsed || n == 0 {
            return None;
        }
        let icon = env.cfg.px(self.icon_size);
        let gap = env.cfg.px(self.gap);
        let (_cols, _rows, w, h) = self.dimensions(n, icon, gap);
        Some(Size::new(w.ceil().max(1.0), h.ceil().max(1.0)))
    }

    fn draw(&mut self, env: &mut DrawEnv, canvas: &mut Canvas, rect: Rect) {
        let n = env.state.tray.items.len();
        if n == 0 {
            return;
        }
        let icon = env.cfg.px(self.icon_size);
        let gap = env.cfg.px(self.gap);
        let rows = self.rows.max(1);
        let icon_px = (icon * canvas.scale).round().max(1.0) as u32;
        let items: Vec<(String, String, String, Option<String>)> = env
            .state
            .tray
            .items
            .iter()
            .take(rows * 16)
            .map(|it| {
                (
                    it.id.clone(),
                    it.title.clone(),
                    it.status.clone(),
                    it.icon_path.clone(),
                )
            })
            .collect();
        let total_rows = n.min(rows);
        let used_h = total_rows as f32 * icon + total_rows.saturating_sub(1) as f32 * gap;
        let start_y = rect.y + (rect.h - used_h).max(0.0) * 0.5;
        let _ = WEIGHT_SEMIBOLD;
        for (idx, (id, _title, status, icon_path)) in items.iter().enumerate() {
            let col = idx / rows;
            let row = idx % rows;
            let x = rect.x + col as f32 * (icon + gap);
            let y = start_y + row as f32 * (icon + gap);
            let wants_attention = status == "NeedsAttention";
            if wants_attention {
                canvas.fill_round_rect(
                    x - env.cfg.px(1.5),
                    y - env.cfg.px(1.5),
                    icon + env.cfg.px(3.0),
                    icon + env.cfg.px(3.0),
                    env.cfg.px(4.0),
                    self.attention_color.with_alpha(0.22),
                );
            }
            let pix = icon_path
                .as_deref()
                .filter(|p| !p.is_empty())
                .and_then(|p| self.icon_for(p, icon_px).cloned());
            if let Some(pix) = pix {
                let dx = (x * canvas.scale).round() as i32;
                let dy = (y * canvas.scale).round() as i32;
                canvas.draw_pixmap_px(dx, dy, &pix, 1.0);
            } else {
                // Fallback: small rounded placeholder with first letter of id.
                let color = if wants_attention { self.attention_color } else { self.fallback_color };
                canvas.fill_round_rect(
                    x + icon * 0.12,
                    y + icon * 0.12,
                    icon * 0.76,
                    icon * 0.76,
                    icon * 0.22,
                    color.with_alpha(color.a * 0.28),
                );
                let label: String = id.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
                if !label.is_empty() {
                    env.text.draw(
                        canvas,
                        &label,
                        x + icon * 0.32,
                        y + icon * 0.20,
                        env.cfg.px(11.0),
                        WEIGHT_SEMIBOLD,
                        &env.cfg.font_family,
                        color,
                        None,
                    );
                }
            }
        }
    }
}
