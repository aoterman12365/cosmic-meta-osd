use osd_core::config::{parse_color, val_bool, val_f32, val_str, OsdConfig, Rgba};
use osd_core::render::{Canvas, Rect, Size};
use osd_core::{DrawEnv, MeasureEnv, Widget, WEIGHT_SEMIBOLD};
use serde_json::Value;

pub struct VolumeWidget {
    prefix: String,
    suffix: String,
    muted_label: String,
    unavailable_label: String,
    show_icon: bool,
    icon_scale: f32,
    font_size: f32,
    text_color: Option<Rgba>,
    state_color: Option<Rgba>,
    text: String,
    muted: bool,
}

impl VolumeWidget {
    pub fn new() -> Self {
        Self {
            prefix: String::new(),
            suffix: String::new(),
            muted_label: "MUTED".into(),
            unavailable_label: "--".into(),
            show_icon: true,
            icon_scale: 1.0,
            font_size: 12.0,
            text_color: None,
            state_color: None,
            text: "--".into(),
            muted: false,
        }
    }

    fn update_text(&mut self, env: &mut MeasureEnv) {
        let fresh = env.state.system.is_fresh(env.now_ms);
        let sys = &env.state.system;
        if !fresh || !sys.volume_available {
            self.muted = false;
            self.text = self.unavailable_label.clone();
        } else if sys.volume_muted {
            self.muted = true;
            self.text = self.muted_label.clone();
        } else {
            self.muted = false;
            let pct = sys.volume_percent.round() as i32;
            self.text = format!("{}{}{}", self.prefix, pct, self.suffix);
        }
    }

    fn size(&self, cfg: &OsdConfig) -> f32 {
        self.font_size * cfg.ui_scale
    }

    fn icon_width(&self, cfg: &OsdConfig) -> f32 {
        if self.show_icon {
            self.size(cfg) * 1.55 * self.icon_scale
        } else {
            0.0
        }
    }

    fn draw_icon(&self, canvas: &mut Canvas, x: f32, rect: Rect, size: f32, color: Rgba) {
        let w = size * 1.55 * self.icon_scale;
        let cx = x + w * 0.5;
        let cy = rect.y + rect.h * 0.5;
        let s = size * self.icon_scale;
        let lw = (s * 0.13).max(1.0);
        // speaker box + cone
        canvas.fill_round_rect(cx - s * 0.55, cy - s * 0.18, s * 0.28, s * 0.36, s * 0.06, color);
        canvas.fill_polygon(
            &[
                (cx - s * 0.32, cy - s * 0.18),
                (cx - s * 0.02, cy - s * 0.44),
                (cx - s * 0.02, cy + s * 0.44),
                (cx - s * 0.32, cy + s * 0.18),
            ],
            color,
        );
        if self.muted || self.text == "--" {
            canvas.draw_line(
                cx + s * 0.06,
                cy - s * 0.24,
                cx + s * 0.48,
                cy + s * 0.24,
                color,
                lw,
            );
            canvas.draw_line(
                cx + s * 0.48,
                cy - s * 0.24,
                cx + s * 0.06,
                cy + s * 0.24,
                color,
                lw,
            );
        } else {
            let base = (cx + s * 0.10, cy);
            for k in 0..2 {
                let r = s * (0.30 + 0.22 * k as f32);
                let a0 = (-42.0f32).to_radians();
                let a1 = 42.0f32.to_radians();
                let steps = 6;
                let mut prev: Option<(f32, f32)> = None;
                for i in 0..=steps {
                    let t = i as f32 / steps as f32;
                    let a = a0 + (a1 - a0) * t;
                    let p = (base.0 + r * a.cos(), base.1 + r * a.sin());
                    if let Some(q) = prev {
                        canvas.draw_line(q.0, q.1, p.0, p.1, color, lw * 0.9);
                    }
                    prev = Some(p);
                }
            }
        }
    }
}

impl Default for VolumeWidget {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for VolumeWidget {
    fn name(&self) -> &'static str {
        "volume"
    }

    fn configure(&mut self, cfg: &Value, osd: &OsdConfig) {
        let c = Some(cfg);
        self.prefix = val_str(c, "prefix", "");
        self.suffix = val_str(c, "suffix", "");
        self.muted_label = val_str(c, "muted_label", "MUTED");
        self.unavailable_label = val_str(c, "unavailable_label", "--");
        self.show_icon = val_bool(c, "show_icon", true);
        self.icon_scale = val_f32(c, "icon_scale", 1.0).clamp(0.5, 2.5);
        self.font_size = val_f32(c, "font_size", osd.bar.font_size).clamp(4.0, 64.0);
        self.text_color = cfg
            .get("text_color")
            .or_else(|| cfg.get("color"))
            .and_then(|v| v.as_str())
            .and_then(parse_color);
        self.state_color = None;
    }

    fn measure(&mut self, env: &mut MeasureEnv) -> Option<Size> {
        self.update_text(env);
        let size = self.size(env.cfg);
        let (_, text_h) = env.text.measure("0", size, WEIGHT_SEMIBOLD, &env.cfg.font_family, None);
        let (tw, th) = env.text.measure(&self.text, size, WEIGHT_SEMIBOLD, &env.cfg.font_family, None);
        let icon_w = self.icon_width(env.cfg);
        let gap = if icon_w > 0.0 && !self.text.is_empty() { size * 0.35 } else { 0.0 };
        Some(Size::new(
            (icon_w + gap + tw).ceil(),
            text_h.max(th).max(size * 1.05).ceil(),
        ))
    }

    fn draw(&mut self, env: &mut DrawEnv, canvas: &mut Canvas, rect: Rect) {
        let size = self.size(env.cfg);
        let color = self.state_color.or(self.text_color).unwrap_or(env.cfg.bar.text_color);
        let icon_w = self.icon_width(env.cfg);
        if icon_w > 0.0 {
            self.draw_icon(canvas, rect.x, rect, size, color);
        }
        let gap = if icon_w > 0.0 && !self.text.is_empty() { size * 0.35 } else { 0.0 };
        let (_, th) = env.text.measure(&self.text, size, WEIGHT_SEMIBOLD, &env.cfg.font_family, None);
        env.text.draw(
            canvas,
            &self.text,
            rect.x + icon_w + gap,
            rect.y + (rect.h - th) / 2.0,
            size,
            WEIGHT_SEMIBOLD,
            &env.cfg.font_family,
            color,
            None,
        );
    }

    fn set_state_color(&mut self, color: Option<osd_core::Rgba>) {
        self.state_color = color;
    }

    fn display_text(&self) -> Option<String> {
        if self.text.is_empty() { None } else { Some(self.text.clone()) }
    }
}
