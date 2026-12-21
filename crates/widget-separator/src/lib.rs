use osd_core::config::{parse_color, val_f32, val_str};
use osd_core::render::{Canvas, Rect, Size};
use osd_core::{DrawEnv, MeasureEnv, Widget};
use serde_json::Value;

pub struct SeparatorWidget {
    spacing: f32,
    line_width: f32,
    height_fraction: f32,
    alpha: f32,
    color_override: Option<osd_core::Rgba>,
}

impl SeparatorWidget {
    pub fn new() -> Self {
        Self {
            spacing: 9.0,
            line_width: 1.0,
            height_fraction: 0.56,
            alpha: 0.55,
            color_override: None,
        }
    }
}

impl Default for SeparatorWidget {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for SeparatorWidget {
    fn name(&self) -> &'static str {
        "separator"
    }

    fn configure(&mut self, cfg: &Value, _osd: &osd_core::OsdConfig) {
        self.spacing = val_f32(Some(cfg), "spacing", 9.0).clamp(0.0, 64.0);
        self.line_width = val_f32(Some(cfg), "line_width", 1.0).clamp(0.0, 8.0);
        self.height_fraction = val_f32(Some(cfg), "height_fraction", 0.56).clamp(0.0, 1.0);
        self.alpha = val_f32(Some(cfg), "alpha", 0.55).clamp(0.0, 1.0);
        let color = val_str(Some(cfg), "color", "");
        self.color_override = if color.is_empty() {
            None
        } else {
            parse_color(&color)
        };
    }

    fn is_separator(&self) -> bool {
        true
    }

    fn measure(&mut self, env: &mut MeasureEnv) -> Option<Size> {
        Some(Size::new(env.cfg.px(self.spacing), 0.0))
    }

    fn draw(&mut self, env: &mut DrawEnv, canvas: &mut Canvas, rect: Rect) {
        let w = env.cfg.px(self.line_width);
        if w <= 0.0 || rect.h <= 0.0 || self.height_fraction <= 0.0 {
            return;
        }
        let color = self.color_override.unwrap_or_else(|| {
            let mut c = env.cfg.colors.border;
            c.a = c.a.max(0.10) * self.alpha / 0.55;
            c.a = c.a.clamp(0.0, 1.0);
            c
        });
        let line_h = rect.h * self.height_fraction;
        let y0 = rect.y + (rect.h - line_h) / 2.0;
        let cx = rect.x + rect.w / 2.0;
        canvas.fill_round_rect(cx - w / 2.0, y0, w, line_h, w / 2.0, color);
    }
}
