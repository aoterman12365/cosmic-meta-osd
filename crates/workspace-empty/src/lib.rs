use osd_core::config::{parse_color, val_bool, OsdConfig, Rgba};
use osd_core::render::{Canvas, Rect};
use serde_json::Value;

#[derive(Clone, Debug)]
pub struct EmptyWorkspaceComponent {
    enabled: bool,
    bg_color: Option<Rgba>,
    border_color: Option<Rgba>,
}

impl EmptyWorkspaceComponent {
    pub fn new() -> Self {
        Self {
            enabled: true,
            bg_color: None,
            border_color: None,
        }
    }

    pub fn configure(&mut self, cfg: &Value) {
        let ec = cfg.get("empty_workspace");
        self.enabled = val_bool(ec, "enabled", true);
        self.bg_color = opt_color(ec, "bg_color");
        self.border_color = opt_color(ec, "border_color");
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
        // Vertical capsule outline; its top/bottom match a normal window's
        // focus-ring bounds, so empty workspaces align with occupied ones.
        let capsule_r = (w / 2.0).min(h / 2.0);
        canvas.fill_round_rect(rect.x, rect.y, w, h, capsule_r, placeholder_bg);
        canvas.stroke_round_rect(
            rect.x,
            rect.y,
            w,
            h,
            capsule_r,
            placeholder_border,
            cfg.px(1.1).max(1.0),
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
