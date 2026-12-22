use osd_core::config::{parse_color, val_bool, val_f32, val_i64, val_str, OsdConfig, Rgba};
use osd_core::render::{Canvas, Rect, Size};
use osd_core::runtime::SystemInfo;
use osd_core::{DrawEnv, MeasureEnv, Widget, WEIGHT_SEMIBOLD};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metric {
    Battery,
    Temperature,
    Cpu,
    Memory,
}

pub struct MetricWidget {
    metric: Metric,
    name: &'static str,
    prefix: String,
    suffix: String,
    min: f32,
    max: f32,
    decimals: usize,
    show_icon: bool,
    pad_zero: bool,
    icon_scale: f32,
    font_size: f32,
    text_color: Option<Rgba>,
    state_color: Option<Rgba>,
    text: String,
    ratio: f32,
}

impl MetricWidget {
    pub fn new(metric: Metric) -> Self {
        let (name, prefix, suffix, min, max, decimals) = match metric {
            Metric::Battery => ("battery", "", "", 0.0, 100.0, 0),
            Metric::Temperature => ("temperature", "", "", 20.0, 100.0, 0),
            Metric::Cpu => ("cpu", "", "", 0.0, 100.0, 0),
            Metric::Memory => ("memory", "", "", 0.0, 32.0, 1),
        };
        Self {
            metric,
            name,
            prefix: prefix.into(),
            suffix: suffix.into(),
            min,
            max,
            decimals,
            show_icon: true,
            pad_zero: matches!(metric, Metric::Cpu | Metric::Memory),
            icon_scale: 1.0,
            font_size: 12.0,
            text_color: None,
            state_color: None,
            text: "--".into(),
            ratio: 0.0,
        }
    }

    fn value(&self, sys: &SystemInfo, fresh: bool) -> (bool, f32) {
        if !fresh {
            return (false, 0.0);
        }
        match self.metric {
            Metric::Battery => (sys.battery_available, sys.battery_percent),
            Metric::Temperature => (sys.temperature_available, sys.temperature_c),
            Metric::Cpu => (sys.cpu_available, sys.cpu_percent),
            Metric::Memory => (
                sys.memory_available && (sys.memory_used_gb > 0.0 || sys.memory_total_gb > 0.0 || sys.memory_percent <= 0.0),
                sys.memory_used_gb,
            ),
        }
    }

    fn update_text(&mut self, env: &mut MeasureEnv) {
        let fresh = env.state.system.is_fresh(env.now_ms);
        let (available, value) = self.value(&env.state.system, fresh);
        if available {
            let range_max = match self.metric {
                Metric::Memory => {
                    if env.state.system.memory_total_gb > 0.0 {
                        env.state.system.memory_total_gb
                    } else {
                        self.max
                    }
                }
                _ => self.max,
            };
            self.ratio = if range_max > self.min {
                ((value - self.min) / (range_max - self.min)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let mut num = format!("{:.*}", self.decimals, value);
            if self.pad_zero {
                let integer_len = num.split('.').next().unwrap_or("").len();
                if integer_len == 1 {
                    num.insert(0, '0');
                }
            }
            self.text = format!("{}{}{}", self.prefix, num, self.suffix);
        } else {
            self.ratio = 0.0;
            self.text = "--".into();
        }
    }

    fn size(&self, cfg: &OsdConfig) -> f32 {
        self.font_size * cfg.ui_scale
    }

    fn icon_width(&self, cfg: &OsdConfig) -> f32 {
        if self.show_icon {
            self.size(cfg) * 1.45 * self.icon_scale
        } else {
            0.0
        }
    }

    fn draw_icon(&self, canvas: &mut Canvas, x: f32, rect: Rect, size: f32, color: Rgba) {
        let w = size * 1.45 * self.icon_scale;
        let h = rect.h;
        let cx = x + w * 0.5;
        let cy = rect.y + h * 0.5;
        let s = size * self.icon_scale;
        let lw = (s * 0.12).max(1.0);
        match self.metric {
            Metric::Battery => {
                let bw = s * 0.95;
                let bh = s * 0.52;
                let bx = cx - bw * 0.5 - s * 0.04;
                let by = cy - bh * 0.5;
                canvas.stroke_round_rect(bx, by, bw, bh, s * 0.2, color, lw);
                canvas.fill_round_rect(
                    bx + bw + s * 0.08,
                    cy - bh * 0.22,
                    s * 0.16,
                    bh * 0.44,
                    s * 0.06,
                    color,
                );
                let inset = lw * 1.1;
                let fill_w = ((bw - 2.0 * inset) * self.ratio.clamp(0.0, 1.0)).max(0.0);
                if fill_w > 0.0 {
                    canvas.fill_round_rect(
                        bx + inset,
                        by + inset,
                        fill_w.max(inset * 1.5),
                        (bh - 2.0 * inset).max(1.0),
                        s * 0.08,
                        color,
                    );
                }
            }
            Metric::Temperature => {
                let stem_w = s * 0.22;
                let top = cy - s * 0.52;
                let bulb_r = s * 0.27;
                let bulb_y = cy + s * 0.34;
                canvas.fill_round_rect(cx - stem_w * 0.5, top, stem_w, s * 0.62, stem_w * 0.5, color);
                canvas.fill_circle(cx, bulb_y, bulb_r, color);
                // tick marks
                for i in 0..3 {
                    let ty = top + s * (0.12 + i as f32 * 0.14);
                    canvas.draw_line(cx + stem_w * 0.9, ty, cx + stem_w * 1.8, ty, color, lw * 0.8);
                }
            }
            Metric::Cpu => {
                let cw = s * 0.68;
                let ch = s * 0.68;
                let bx = cx - cw * 0.5;
                let by = cy - ch * 0.5;
                canvas.stroke_round_rect(bx, by, cw, ch, s * 0.12, color, lw);
                canvas.fill_round_rect(
                    cx - cw * 0.24,
                    cy - ch * 0.24,
                    cw * 0.48,
                    ch * 0.48,
                    s * 0.05,
                    color,
                );
                for i in 0..3 {
                    let off = cw * (-0.24 + i as f32 * 0.24);
                    canvas.draw_line(cx + off, by - s * 0.13, cx + off, by, color, lw * 0.85);
                    canvas.draw_line(cx + off, by + ch, cx + off, by + ch + s * 0.13, color, lw * 0.85);
                    canvas.draw_line(bx - s * 0.13, cy + off, bx, cy + off, color, lw * 0.85);
                    canvas.draw_line(bx + cw, cy + off, bx + cw + s * 0.13, cy + off, color, lw * 0.85);
                }
            }
            Metric::Memory => {
                let mw = s * 0.86;
                let mh = s * 0.48;
                let bx = cx - mw * 0.5;
                let by = cy - mh * 0.5 - s * 0.06;
                canvas.stroke_round_rect(bx, by, mw, mh, s * 0.1, color, lw);
                let chip_w = mw * 0.22;
                for i in 0..3 {
                    let step = mw * 0.29;
                    canvas.fill_round_rect(
                        bx + mw * 0.10 + i as f32 * step,
                        by + mh * 0.25,
                        chip_w.min(mw * 0.2),
                        mh * 0.46,
                        s * 0.03,
                        color,
                    );
                }
                let pins = 5;
                for i in 0..pins {
                    let px = bx + mw * (0.12 + i as f32 * 0.19);
                    canvas.draw_line(px, by + mh, px, by + mh + s * 0.14, color, lw * 0.85);
                }
            }
        }
    }
}

impl Default for MetricWidget {
    fn default() -> Self {
        Self::new(Metric::Cpu)
    }
}

impl Widget for MetricWidget {
    fn name(&self) -> &'static str {
        self.name
    }

    fn configure(&mut self, cfg: &Value, osd: &OsdConfig) {
        let c = Some(cfg);
        self.prefix = val_str(c, "prefix", &self.prefix);
        self.suffix = val_str(c, "suffix", &self.suffix);
        self.min = val_f32(c, "min", self.min);
        self.max = val_f32(c, "max", self.max);
        if self.max <= self.min {
            self.max = self.min + 1.0;
        }
        let def_dec = if self.metric == Metric::Memory { 1 } else { 0 };
        self.decimals = val_i64(c, "decimals", def_dec).clamp(0, 3) as usize;
        self.show_icon = val_bool(c, "show_icon", true);
        self.pad_zero = val_bool(
            c,
            "pad_zero",
            matches!(self.metric, Metric::Cpu | Metric::Memory),
        );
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
        let gap = if icon_w > 0.0 && !self.text.is_empty() { size * 0.4 } else { 0.0 };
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
        let gap = if icon_w > 0.0 && !self.text.is_empty() { size * 0.4 } else { 0.0 };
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

pub fn battery() -> Box<dyn Widget> {
    Box::new(MetricWidget::new(Metric::Battery))
}
pub fn temperature() -> Box<dyn Widget> {
    Box::new(MetricWidget::new(Metric::Temperature))
}
pub fn cpu() -> Box<dyn Widget> {
    Box::new(MetricWidget::new(Metric::Cpu))
}
pub fn memory() -> Box<dyn Widget> {
    Box::new(MetricWidget::new(Metric::Memory))
}
