use osd_core::config::{
    parse_color, val_f32, val_i64, val_str, OsdConfig, Rgba,
};
use osd_core::render::{Canvas, Rect, Size};
use osd_core::runtime::SystemInfo;
use osd_core::{DrawEnv, MeasureEnv, Widget, WEIGHT_SEMIBOLD};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Metric {
    Battery,
    Temperature,
    Cpu,
    Memory,
}

#[derive(Clone, Debug)]
struct Item {
    metric: Metric,
    prefix: String,
    suffix: String,
    min: f32,
    max: f32,
    decimals: usize,
}

impl Item {
    fn default_for(metric: Metric) -> Self {
        match metric {
            Metric::Battery => Self {
                metric,
                prefix: "B".into(),
                suffix: "%".into(),
                min: 0.0,
                max: 100.0,
                decimals: 0,
            },
            Metric::Temperature => Self {
                metric,
                prefix: "T".into(),
                suffix: "°C".into(),
                min: 20.0,
                max: 100.0,
                decimals: 0,
            },
            Metric::Cpu => Self {
                metric,
                prefix: "C".into(),
                suffix: "%".into(),
                min: 0.0,
                max: 100.0,
                decimals: 0,
            },
            Metric::Memory => Self {
                metric,
                prefix: "M".into(),
                suffix: "%".into(),
                min: 0.0,
                max: 100.0,
                decimals: 0,
            },
        }
    }
}

pub struct SystemWidget {
    size: f32,
    padding: f32,
    row_gap: f32,
    row_radius: f32,
    font_size: f32,
    radius: Option<f32>,
    background: Option<Rgba>,
    track_color: Option<Rgba>,
    fill_color: Option<Rgba>,
    text_color: Option<Rgba>,
    items: Vec<Item>,
}

impl SystemWidget {
    pub fn new() -> Self {
        Self {
            size: 68.0,
            padding: 5.0,
            row_gap: 2.5,
            row_radius: 3.0,
            font_size: 10.0,
            radius: None,
            background: None,
            track_color: None,
            fill_color: None,
            text_color: None,
            items: default_items(),
        }
    }
}

impl Default for SystemWidget {
    fn default() -> Self {
        Self::new()
    }
}

fn default_items() -> Vec<Item> {
    vec![
        Item::default_for(Metric::Battery),
        Item::default_for(Metric::Temperature),
        Item::default_for(Metric::Cpu),
        Item::default_for(Metric::Memory),
    ]
}

fn parse_metric(s: &str) -> Option<Metric> {
    match s.to_ascii_lowercase().as_str() {
        "battery" | "bat" => Some(Metric::Battery),
        "temperature" | "temp" => Some(Metric::Temperature),
        "cpu" => Some(Metric::Cpu),
        "memory" | "mem" | "ram" => Some(Metric::Memory),
        _ => None,
    }
}

fn parse_opt_color(v: Option<&Value>, key: &str) -> Option<Rgba> {
    v.and_then(|v| v.get(key))
        .and_then(|x| x.as_str())
        .and_then(parse_color)
}

fn metric_data(metric: Metric, sys: &SystemInfo, fresh: bool) -> (bool, f32) {
    if !fresh {
        return (false, 0.0);
    }
    match metric {
        Metric::Battery => (sys.battery_available, sys.battery_percent),
        Metric::Temperature => (sys.temperature_available, sys.temperature_c),
        Metric::Cpu => (sys.cpu_available, sys.cpu_percent),
        Metric::Memory => (sys.memory_available, sys.memory_percent),
    }
}

fn row_text(item: &Item, available: bool, value: f32) -> String {
    if !available {
        return "--".to_string();
    }
    format!(
        "{}{:.*}{}",
        item.prefix, item.decimals, value, item.suffix
    )
}

impl Widget for SystemWidget {
    fn name(&self) -> &'static str {
        "system"
    }

    fn configure(&mut self, cfg: &Value, _osd: &OsdConfig) {
        self.size = val_f32(Some(cfg), "size", 68.0).clamp(24.0, 256.0);
        self.padding = val_f32(Some(cfg), "padding", 5.0).clamp(0.0, 64.0);
        self.row_gap = val_f32(Some(cfg), "row_gap", 2.5).clamp(0.0, 64.0);
        self.row_radius = val_f32(Some(cfg), "row_radius", 3.0).clamp(0.0, 32.0);
        self.font_size = val_f32(Some(cfg), "font_size", 10.0).clamp(4.0, 48.0);
        self.radius = cfg
            .get("radius")
            .and_then(|v| v.as_f64())
            .map(|v| v as f32)
            .filter(|v| *v >= 0.0);
        self.background = parse_opt_color(Some(cfg), "background");
        self.track_color = parse_opt_color(Some(cfg), "track_color");
        self.fill_color = parse_opt_color(Some(cfg), "fill_color");
        self.text_color = parse_opt_color(Some(cfg), "text_color");

        let mut items = Vec::new();
        if let Some(arr) = cfg.get("items").and_then(|v| v.as_array()) {
            for entry in arr {
                let Some(metric) = entry
                    .get("metric")
                    .and_then(|v| v.as_str())
                    .and_then(parse_metric)
                else {
                    continue;
                };
                let mut item = Item::default_for(metric);
                item.prefix = val_str(Some(entry), "prefix", &item.prefix);
                item.suffix = val_str(Some(entry), "suffix", &item.suffix);
                item.min = val_f32(Some(entry), "min", item.min);
                item.max = val_f32(Some(entry), "max", item.max);
                if item.max <= item.min {
                    item.max = item.min + 1.0;
                }
                item.decimals = val_i64(Some(entry), "decimals", item.decimals as i64).clamp(0, 3)
                    as usize;
                if item.prefix.len() > 32 {
                    item.prefix = item.prefix.chars().take(32).collect();
                }
                if item.suffix.len() > 32 {
                    item.suffix = item.suffix.chars().take(32).collect();
                }
                items.push(item);
            }
        } else if cfg.get("items").is_none() {
            items = default_items();
        }
        self.items = items;
    }

    fn measure(&mut self, env: &mut MeasureEnv) -> Option<Size> {
        if self.items.is_empty() {
            return None;
        }
        let size = env.cfg.px(self.size).max(16.0).ceil();
        Some(Size::new(size, size))
    }

    fn draw(&mut self, env: &mut DrawEnv, canvas: &mut Canvas, rect: Rect) {
        if self.items.is_empty() {
            return;
        }
        let cfg = env.cfg;
        let radius = cfg
            .px(self.radius.unwrap_or(cfg.pill_radius))
            .min(rect.w.min(rect.h) / 2.0);
        let border_w = cfg.px(cfg.border_width);
        let bg = self.background.unwrap_or(cfg.colors.pill);
        canvas.fill_round_rect(rect.x, rect.y, rect.w, rect.h, radius, bg);
        if border_w > 0.0 {
            canvas.stroke_round_rect(
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                radius,
                cfg.colors.pill_border,
                border_w,
            );
        }

        let pad = cfg.px(self.padding);
        let gap = cfg.px(self.row_gap);
        let inner_w = (rect.w - 2.0 * pad).max(1.0);
        let inner_h = (rect.h - 2.0 * pad).max(1.0);
        let n = self.items.len() as f32;
        let row_h = ((inner_h - gap * (n - 1.0)) / n).max(1.0);
        let row_radius = cfg.px(self.row_radius).min(row_h / 2.0).min(inner_w / 2.0);
        let font_px = cfg.px(self.font_size);
        let track = self
            .track_color
            .unwrap_or(Rgba::new(1.0, 1.0, 1.0, 0.10));
        let fill = self.fill_color.unwrap_or(Rgba {
            a: 0.62,
            ..cfg.colors.pill_active
        });
        let text_color = self.text_color.unwrap_or(cfg.colors.text);
        let fresh = env.state.system.is_fresh(env.now_ms);

        for (i, item) in self.items.iter().enumerate() {
            let row_x = rect.x + pad;
            let row_y = rect.y + pad + i as f32 * (row_h + gap);
            canvas.fill_round_rect(row_x, row_y, inner_w, row_h, row_radius, track);
            let (available, value) = metric_data(item.metric, &env.state.system, fresh);
            let ratio = if available {
                ((value - item.min) / (item.max - item.min)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            if ratio > 0.0 {
                let fw = (inner_w * ratio).max(row_h.min(inner_w));
                canvas.fill_round_rect(row_x, row_y, fw, row_h, row_radius, fill);
            }
            let text = row_text(item, available, value);
            let (tw, th) = env.text.measure(
                &text,
                font_px,
                WEIGHT_SEMIBOLD,
                &cfg.font_family,
                Some(inner_w.max(1.0)),
            );
            let tx = row_x + (inner_w - tw).max(0.0) / 2.0;
            let ty = row_y + (row_h - th) / 2.0;
            env.text.draw(
                canvas,
                &text,
                tx,
                ty,
                font_px,
                WEIGHT_SEMIBOLD,
                &cfg.font_family,
                text_color,
                Some(inner_w.max(1.0)),
            );
        }
    }
}
