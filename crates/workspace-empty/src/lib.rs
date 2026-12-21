use osd_core::config::{parse_color, val_bool, OsdConfig, Rgba};
use osd_core::render::{Canvas, Rect};
use serde_json::Value;

#[derive(Clone, Debug)]
pub struct EmptyWorkspaceComponent {
    enabled: bool,
    bg_color: Option<Rgba>,
    border_color: Option<Rgba>,
    window_color: Option<Rgba>,
}

impl EmptyWorkspaceComponent {
    pub fn new() -> Self {
        Self {
            enabled: true,
            bg_color: None,
            border_color: None,
            window_color: None,
        }
    }

    pub fn configure(&mut self, cfg: &Value) {
        let ec = cfg.get("empty_workspace");
        self.enabled = val_bool(ec, "enabled", true);
        self.bg_color = opt_color(ec, "bg_color");
        self.border_color = opt_color(ec, "border_color");
        self.window_color = opt_color(ec, "window_color");
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn handle_width(&self, icon_l: f32) -> f32 {
        if self.enabled {
            icon_l
        } else {
            0.0
        }
    }

    pub fn hit_rect(&self, icon_rect: Rect, pad: f32) -> Rect {
        Rect::new(
            icon_rect.x - pad,
            icon_rect.y - pad,
            icon_rect.w + 2.0 * pad,
            icon_rect.h + 2.0 * pad,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        canvas: &mut Canvas,
        rect: Rect,
        hovered: bool,
        cfg: &OsdConfig,
        focus_bg: Rgba,
        focus_border: Rgba,
    ) {
        if !self.enabled {
            return;
        }
        let text_color = cfg.colors.text;
        let placeholder_border = if hovered {
            focus_border
        } else {
            self.border_color.unwrap_or(Rgba {
                a: 0.30 * text_color.a,
                ..text_color
            })
        };
        let placeholder_bg = if hovered {
            focus_bg
        } else {
            self.bg_color.unwrap_or(Rgba {
                a: 0.05,
                ..text_color
            })
        };
        let w = rect.w;
        let h = rect.h;
        let outer_r = cfg.px(8.0).min(w / 2.0).min(h / 2.0);
        canvas.fill_round_rect(rect.x, rect.y, w, h, outer_r, placeholder_bg);
        canvas.stroke_round_rect(
            rect.x,
            rect.y,
            w,
            h,
            outer_r,
            placeholder_border,
            cfg.px(1.1).max(1.0),
        );
        // Small empty-window glyph inside the placeholder.
        let pad_x = (w * 0.18).max(1.0);
        let pad_y = (h * 0.22).max(1.0);
        let wx = rect.x + pad_x;
        let wy = rect.y + pad_y;
        let ww = (w - 2.0 * pad_x).max(2.0);
        let wh = (h - 2.0 * pad_y).max(2.0);
        let glyph = self.window_color.unwrap_or(Rgba {
            a: (if hovered { 0.95 } else { 0.55 }) * text_color.a,
            ..text_color
        });
        let inner_r = cfg.px(2.2).min(ww / 2.0).min(wh / 2.0);
        canvas.stroke_round_rect(wx, wy, ww, wh, inner_r, glyph, cfg.px(1.0));
        let bar_y = wy + wh * 0.30;
        canvas.fill_rect(
            wx + cfg.px(1.2),
            bar_y,
            (ww - 2.0 * cfg.px(1.2)).max(1.0),
            cfg.px(0.8).max(0.7),
            glyph,
        );
    }
}

impl Default for EmptyWorkspaceComponent {
    fn default() -> Self {
        Self::new()
    }
}

fn opt_color(v: Option<&Value>, key: &str) -> Option<Rgba> {
    v.and_then(|v| v.get(key))
        .and_then(|x| x.as_str())
        .and_then(parse_color)
}
