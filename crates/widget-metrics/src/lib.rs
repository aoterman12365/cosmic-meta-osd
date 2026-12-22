use osd_core::config::{parse_color, val_f32, val_i64, val_str, OsdConfig, Rgba};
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
    font_size: f32,
    text_color: Option<Rgba>,
    state_color: Option<Rgba>,
    text: String,
}

impl MetricWidget {
    pub fn new(metric: Metric) -> Self {
        let (name, prefix, suffix, min, max) = match metric {
            Metric::Battery => ("battery", "", "%", 0.0, 100.0),
            Metric::Temperature => ("temperature", "", "°C", 20.0, 100.0),
            Metric::Cpu => ("cpu", "", "%", 0.0, 100.0),
            Metric::Memory => ("memory", "", "%", 0.0, 100.0),
        };
        Self {
            metric,
            name,
            prefix: prefix.into(),
            suffix: suffix.into(),
            min,
            max,
            decimals: 0,
            font_size: 12.0,
            text_color: None,
            state_color: None,
            text: "--".into(),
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
            Metric::Memory => (sys.memory_available, sys.memory_percent),
        }
    }

    fn update_text(&mut self, env: &mut MeasureEnv) {
        let fresh = env.state.system.is_fresh(env.now_ms);
        let (available, value) = self.value(&env.state.system, fresh);
        if available {
            let value = value.clamp(self.min, self.max.max(self.min + 1.0));
            self.text = format!("{}{:.*}{}", self.prefix, self.decimals, value, self.suffix);
        } else {
            self.text = "--".into();
        }
    }

    fn size(&self, cfg: &OsdConfig) -> f32 {
        self.font_size * cfg.ui_scale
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
        self.decimals = val_i64(c, "decimals", self.decimals as i64).clamp(0, 3) as usize;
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
