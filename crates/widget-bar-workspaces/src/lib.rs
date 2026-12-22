use osd_core::config::{parse_color, val_bool, val_f32, val_str, OsdConfig, Rgba};
use osd_core::render::{Canvas, Rect, Size};
use osd_core::{DrawEnv, MeasureEnv, Widget, WEIGHT_SEMIBOLD};
use serde_json::Value;

pub struct BarWorkspacesWidget {
    label_mode: String,
    label_separator: String,
    font_size: f32,
    show_empty: bool,
    active_bg: Rgba,
    active_border: Rgba,
    text_color: Option<Rgba>,
}

struct Entry {
    label: String,
    active: bool,
    urgent: bool,
    w: f32,
    h: f32,
}

impl BarWorkspacesWidget {
    pub fn new() -> Self {
        Self {
            label_mode: "name".into(),
            label_separator: " ".into(),
            font_size: 12.0,
            show_empty: true,
            active_bg: Rgba::new(0xa1 as f32 / 255.0, 0xc0 as f32 / 255.0, 0xeb as f32 / 255.0, 0.24),
            active_border: Rgba::new(0xa1 as f32 / 255.0, 0xc0 as f32 / 255.0, 0xeb as f32 / 255.0, 1.0),
            text_color: None,
        }
    }

    fn size(&self, cfg: &OsdConfig) -> f32 {
        self.font_size * cfg.ui_scale
    }

    fn label_for(&self, index: i64, name: &str) -> String {
        let idx = index.to_string();
        let name = name.trim();
        match self.label_mode.as_str() {
            "index" | "number" => idx,
            "both" => {
                if name.is_empty() || name == idx {
                    idx
                } else {
                    format!("{idx}{}{name}", self.label_separator)
                }
            }
            _ => {
                if name.is_empty() {
                    idx
                } else {
                    name.to_string()
                }
            }
        }
    }

    fn build_entries(&self, env: &mut MeasureEnv) -> Vec<Entry> {
        let cfg = env.cfg;
        let size = self.size(cfg);
        let pad_x = size * 0.42;
        let mut ordered: Vec<(usize, &osd_core::WorkspaceInfo)> = env
            .state
            .workspaces
            .iter()
            .enumerate()
            .filter(|(_, w)| !w.hidden)
            .collect();
        ordered.sort_by_key(|(i, w)| (if w.index > 0 { w.index } else { *i as i64 + 1 }, *i));
        if ordered.is_empty() {
            return Vec::new();
        }
        let mut entries = Vec::new();
        for (i, ws) in ordered {
            if !self.show_empty && ws.windows.is_empty() {
                continue;
            }
            let index = if ws.index > 0 { ws.index } else { i as i64 + 1 };
            let label = self.label_for(index, &ws.name);
            let (tw, th) = env
                .text
                .measure(&label, size, WEIGHT_SEMIBOLD, &cfg.font_family, None);
            entries.push(Entry {
                label,
                active: ws.active,
                urgent: ws.urgent,
                w: tw + 2.0 * pad_x,
                h: th,
            });
        }
        entries
    }
}

impl Default for BarWorkspacesWidget {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for BarWorkspacesWidget {
    fn name(&self) -> &'static str {
        "bar-workspaces"
    }

    fn configure(&mut self, cfg: &Value, osd: &OsdConfig) {
        self.label_mode = val_str(Some(cfg), "label_mode", "name").to_ascii_lowercase();
        if !matches!(self.label_mode.as_str(), "index" | "number" | "name" | "both") {
            self.label_mode = "name".into();
        }
        self.label_separator = val_str(Some(cfg), "label_separator", " ");
        self.font_size = val_f32(Some(cfg), "font_size", osd.bar.font_size).clamp(4.0, 48.0);
        self.show_empty = val_bool(Some(cfg), "show_empty", true);
        if let Some(c) = cfg
            .get("active_bg_color")
            .or_else(|| cfg.get("focus_bg_color"))
            .and_then(|v| v.as_str())
            .and_then(parse_color)
        {
            self.active_bg = c;
        }
        if let Some(c) = cfg
            .get("active_border_color")
            .or_else(|| cfg.get("focus_border_color"))
            .and_then(|v| v.as_str())
            .and_then(parse_color)
        {
            self.active_border = c;
        }
        self.text_color = cfg
            .get("text_color")
            .or_else(|| cfg.get("color"))
            .and_then(|v| v.as_str())
            .and_then(parse_color);
    }

    fn measure(&mut self, env: &mut MeasureEnv) -> Option<Size> {
        let entries = self.build_entries(env);
        if entries.is_empty() {
            return None;
        }
        let size = self.size(env.cfg);
        let gap = size * 0.32;
        let total_w: f32 = entries.iter().map(|e| e.w).sum::<f32>()
            + gap * entries.len().saturating_sub(1) as f32;
        let text_h = entries.iter().map(|e| e.h).fold(0.0f32, f32::max);
        Some(Size::new(
            total_w.ceil(),
            (text_h + size * 0.36).max(size * 1.05).ceil(),
        ))
    }

    fn draw(&mut self, env: &mut DrawEnv, canvas: &mut Canvas, rect: Rect) {
        let entries = self.build_entries_env(env);
        if entries.is_empty() {
            return;
        }
        let cfg = env.cfg;
        let size = self.size(cfg);
        let gap = size * 0.32;
        let pad_x = size * 0.42;
        let pill_h = rect.h;
        let radius = (pill_h * 0.42).min(size * 0.6);
        let border_w = cfg.px(cfg.border_width).max(1.0);
        let text_color = self.text_color.unwrap_or(cfg.bar.text_color);
        let mut x = rect.x;
        for entry in &entries {
            let pw = entry.w;
            if entry.active {
                canvas.fill_round_rect(x, rect.y, pw, pill_h, radius, self.active_bg);
                canvas.stroke_round_rect(
                    x + border_w * 0.5,
                    rect.y + border_w * 0.5,
                    (pw - border_w).max(1.0),
                    (pill_h - border_w).max(1.0),
                    (radius - border_w * 0.5).max(0.0),
                    self.active_border.with_alpha(self.active_border.a * 0.9),
                    border_w,
                );
            }
            let color = if entry.urgent {
                cfg.colors.urgent
            } else if entry.active {
                text_color
            } else {
                Rgba { a: text_color.a * 0.58, ..text_color }
            };
            let (tw, th) = env.text.measure(
                &entry.label,
                size,
                WEIGHT_SEMIBOLD,
                &cfg.font_family,
                None,
            );
            let _ = tw;
            env.text.draw(
                canvas,
                &entry.label,
                x + pad_x,
                rect.y + (rect.h - th) / 2.0,
                size,
                WEIGHT_SEMIBOLD,
                &cfg.font_family,
                color,
                None,
            );
            x += pw + gap;
        }
    }
}

impl BarWorkspacesWidget {
    fn build_entries_env(&self, env: &mut DrawEnv) -> Vec<Entry> {
        let cfg = env.cfg;
        let size = self.size(cfg);
        let pad_x = size * 0.42;
        let mut ordered: Vec<(usize, &osd_core::WorkspaceInfo)> = env
            .state
            .workspaces
            .iter()
            .enumerate()
            .filter(|(_, w)| !w.hidden)
            .collect();
        ordered.sort_by_key(|(i, w)| (if w.index > 0 { w.index } else { *i as i64 + 1 }, *i));
        let mut entries = Vec::new();
        for (i, ws) in ordered {
            if !self.show_empty && ws.windows.is_empty() {
                continue;
            }
            let index = if ws.index > 0 { ws.index } else { i as i64 + 1 };
            let label = self.label_for(index, &ws.name);
            let (tw, th) = env
                .text
                .measure(&label, size, WEIGHT_SEMIBOLD, &cfg.font_family, None);
            entries.push(Entry {
                label,
                active: ws.active,
                urgent: ws.urgent,
                w: tw + 2.0 * pad_x,
                h: th,
            });
        }
        entries
    }
}
