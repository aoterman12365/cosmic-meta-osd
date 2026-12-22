use osd_core::config::{parse_color, val_bool, val_f32, OsdConfig, Rgba};
use osd_core::render::{Canvas, Rect, Size};
use osd_core::{DrawEnv, MeasureEnv, Widget, WEIGHT_SEMIBOLD};
use serde_json::Value;

pub struct BarWorkspacesWidget {
    current_only: bool,
    font_size: f32,
    text_color: Option<Rgba>,
    show_empty: bool,
}

impl BarWorkspacesWidget {
    pub fn new() -> Self {
        Self {
            current_only: true,
            font_size: 12.0,
            text_color: None,
            show_empty: true,
        }
    }

    fn size(&self, cfg: &OsdConfig) -> f32 {
        self.font_size * cfg.ui_scale
    }

    fn current_label(&self, state: &osd_core::RuntimeState) -> Option<String> {
        let ws = state.workspaces.iter().find(|w| w.active && !w.hidden)?;
        if !self.show_empty && ws.windows.is_empty() {
            return None;
        }
        let index = if ws.index > 0 { ws.index } else { 1 };
        Some(index.to_string())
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
        self.current_only = val_bool(Some(cfg), "current_only", true);
        self.font_size = val_f32(Some(cfg), "font_size", osd.bar.font_size).clamp(4.0, 48.0);
        self.show_empty = val_bool(Some(cfg), "show_empty", true);
        self.text_color = cfg
            .get("text_color")
            .or_else(|| cfg.get("color"))
            .and_then(|v| v.as_str())
            .and_then(parse_color);
    }

    fn measure(&mut self, env: &mut MeasureEnv) -> Option<Size> {
        if !self.current_only {
            return None;
        }
        let label = self.current_label(&env.state)?;
        let size = self.size(env.cfg);
        let (tw, th) = env
            .text
            .measure(&label, size, WEIGHT_SEMIBOLD, &env.cfg.font_family, None);
        Some(Size::new(tw.ceil().max(size * 0.6), th.ceil().max(size * 1.05)))
    }

    fn draw(&mut self, env: &mut DrawEnv, canvas: &mut Canvas, rect: Rect) {
        if !self.current_only {
            return;
        }
        let Some(label) = self.current_label(&env.state) else {
            return;
        };
        let cfg = env.cfg;
        let size = self.size(cfg);
        let color = self.text_color.unwrap_or(cfg.bar.text_color);
        let (tw, th) = env.text.measure(
            &label,
            size,
            WEIGHT_SEMIBOLD,
            &cfg.font_family,
            None,
        );
        env.text.draw(
            canvas,
            &label,
            rect.x + (rect.w - tw) * 0.5,
            rect.y + (rect.h - th) / 2.0,
            size,
            WEIGHT_SEMIBOLD,
            &cfg.font_family,
            color,
            None,
        );
    }
}
