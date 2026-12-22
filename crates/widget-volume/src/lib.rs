use osd_core::config::{parse_color, val_f32, val_str, OsdConfig, Rgba};
use osd_core::render::{Canvas, Rect, Size};
use osd_core::{DrawEnv, MeasureEnv, Widget, WEIGHT_SEMIBOLD};
use serde_json::Value;

pub struct VolumeWidget {
    prefix: String,
    suffix: String,
    muted_label: String,
    unavailable_label: String,
    font_size: f32,
    text_color: Option<Rgba>,
    state_color: Option<Rgba>,
    text: String,
}

impl VolumeWidget {
    pub fn new() -> Self {
        Self {
            prefix: String::new(),
            suffix: "%".into(),
            muted_label: "MUTED".into(),
            unavailable_label: "--".into(),
            font_size: 12.0,
            text_color: None,
            state_color: None,
            text: "--".into(),
        }
    }

    fn update_text(&mut self, env: &mut MeasureEnv) {
        let fresh = env.state.system.is_fresh(env.now_ms);
        let sys = &env.state.system;
        if !fresh || !sys.volume_available {
            self.text = self.unavailable_label.clone();
        } else if sys.volume_muted {
            self.text = self.muted_label.clone();
        } else {
            let pct = sys.volume_percent.round() as i32;
            self.text = format!("{}{}{}", self.prefix, pct, self.suffix);
        }
    }

    fn size(&self, cfg: &OsdConfig) -> f32 {
        self.font_size * cfg.ui_scale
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
        self.suffix = val_str(c, "suffix", "%");
        self.muted_label = val_str(c, "muted_label", "MUTED");
        self.unavailable_label = val_str(c, "unavailable_label", "--");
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
        let (w, h) = env
            .text
            .measure(&self.text, size, WEIGHT_SEMIBOLD, &env.cfg.font_family, None);
        Some(Size::new(w.ceil(), h.ceil()))
    }

    fn draw(&mut self, env: &mut DrawEnv, canvas: &mut Canvas, rect: Rect) {
        let size = self.size(env.cfg);
        let color = self.state_color.or(self.text_color).unwrap_or(env.cfg.bar.text_color);
        let (_, th) = env.text.measure(
            &self.text,
            size,
            WEIGHT_SEMIBOLD,
            &env.cfg.font_family,
            None,
        );
        env.text.draw(
            canvas,
            &self.text,
            rect.x,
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
        let t = self.text.clone();
        if t.is_empty() { None } else { Some(t) }
    }

}
