use osd_core::config::{parse_color, val_bool, val_f32, val_str, OsdConfig, Rgba};
use osd_core::render::{Canvas, Rect, Size};
use osd_core::{DrawEnv, MeasureEnv, Widget, WEIGHT_SEMIBOLD};
use serde_json::Value;

pub struct NetworkWidget {
    wifi_label: String,
    ethernet_label: String,
    other_label: String,
    offline_label: String,
    unavailable_label: String,
    show_label: bool,
    show_rate: bool,
    rate_suffix: String,
    prefix: String,
    suffix: String,
    font_size: f32,
    text_color: Option<Rgba>,
    state_color: Option<Rgba>,
    label: String,
    base_label: String,
    suffix_text: String,
    connected: bool,
    available: bool,
}

impl NetworkWidget {
    pub fn new() -> Self {
        Self {
            wifi_label: "WLAN".into(),
            ethernet_label: "ETH".into(),
            other_label: "NET".into(),
            offline_label: "OFF".into(),
            unavailable_label: "--".into(),
            show_label: false,
            show_rate: false,
            rate_suffix: "/s".into(),
            prefix: String::new(),
            suffix: String::new(),
            font_size: 12.0,
            text_color: None,
            state_color: None,
            label: String::new(),
            base_label: String::new(),
            suffix_text: String::new(),
            connected: false,
            available: false,
        }
    }

    fn update(&mut self, state: &osd_core::RuntimeState, now_ms: i64) {
        let fresh = state.system.is_fresh(now_ms);
        let sys = &state.system;
        self.available = fresh && sys.network_available;
        self.connected = self.available && sys.network_connected;
        let base = if !self.available {
            self.unavailable_label.clone()
        } else if !self.connected {
            self.offline_label.clone()
        } else {
            match sys.network_kind.as_str() {
                "wifi" => self.wifi_label.clone(),
                "ethernet" => self.ethernet_label.clone(),
                _ => self.other_label.clone(),
            }
        };
        self.base_label = base.clone();
        self.label = if self.show_label {
            format!("{}{}{}", self.prefix, base, self.suffix)
        } else {
            String::new()
        };
        let mut extra = String::new();
        if self.show_rate && self.available && self.connected {
            let rate = (sys.network_rx_bps + sys.network_tx_bps).max(0.0);
            extra.push_str(&format_rate(rate));
            extra.push_str(&self.rate_suffix);
        }
        self.suffix_text = extra;
    }

    fn size(&self, cfg: &OsdConfig) -> f32 {
        self.font_size * cfg.ui_scale
    }

    fn icon_width(&self, cfg: &OsdConfig) -> f32 {
        self.size(cfg) * 1.55
    }

    fn draw_wifi_icon(&self, canvas: &mut Canvas, cx: f32, rect: Rect, size: f32, color: Rgba) {
        let max_r = (rect.h * 0.42).min(size * 0.62).max(3.0);
        let base_y = rect.y + rect.h * 0.72;
        let line_w = (size * 0.14).max(1.0);
        let angles = [36.0f32, 144.0];
        for k in 0..3 {
            let r = max_r * (0.42 + 0.29 * k as f32);
            let steps = 12;
            let mut prev: Option<(f32, f32)> = None;
            for i in 0..=steps {
                let t = i as f32 / steps as f32;
                let a = (angles[0] + (angles[1] - angles[0]) * t).to_radians();
                let p = (cx + r * a.cos(), base_y - r * a.sin());
                if let Some(q) = prev {
                    canvas.draw_line(q.0, q.1, p.0, p.1, color, line_w);
                }
                prev = Some(p);
            }
        }
        canvas.fill_circle(cx, base_y, (size * 0.105).max(1.0), color);
        if !self.connected {
            // small slash to distinguish offline/unavailable
            let s = max_r * 0.78;
            canvas.draw_line(
                cx - s,
                base_y - s,
                cx + s,
                base_y + s,
                color,
                line_w,
            );
        }
    }
}

impl Default for NetworkWidget {
    fn default() -> Self {
        Self::new()
    }
}

fn format_rate(bps: f64) -> String {
    if bps >= 1024.0 * 1024.0 {
        format!("{:.1}M", bps / (1024.0 * 1024.0))
    } else if bps >= 1024.0 {
        format!("{:.1}K", bps / 1024.0)
    } else if bps >= 1.0 {
        format!("{:.0}B", bps)
    } else {
        "0B".into()
    }
}

impl Widget for NetworkWidget {
    fn name(&self) -> &'static str {
        "network"
    }

    fn configure(&mut self, cfg: &Value, osd: &OsdConfig) {
        let c = Some(cfg);
        self.wifi_label = val_str(c, "wifi_label", "WLAN");
        self.ethernet_label = val_str(c, "ethernet_label", "ETH");
        self.other_label = val_str(c, "other_label", "NET");
        self.offline_label = val_str(c, "offline_label", "OFF");
        self.unavailable_label = val_str(c, "unavailable_label", "--");
        self.show_label = val_bool(c, "show_label", false);
        self.show_rate = val_bool(c, "show_rate", false);
        self.rate_suffix = val_str(c, "rate_suffix", "/s");
        self.prefix = val_str(c, "prefix", "");
        self.suffix = val_str(c, "suffix", "");
        self.font_size = val_f32(c, "font_size", osd.bar.font_size).clamp(4.0, 64.0);
        self.text_color = cfg
            .get("text_color")
            .or_else(|| cfg.get("color"))
            .and_then(|v| v.as_str())
            .and_then(parse_color);
        self.state_color = None;
    }

    fn measure(&mut self, env: &mut MeasureEnv) -> Option<Size> {
        self.update(&env.state, env.now_ms);
        let size = self.size(env.cfg);
        let icon_w = self.icon_width(env.cfg);
        let (_, text_h) = env.text.measure("0", size, WEIGHT_SEMIBOLD, &env.cfg.font_family, None);
        let mut text = self.label.clone();
        if !self.suffix_text.is_empty() {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(&self.suffix_text);
        }
        let mut w = icon_w;
        if !text.is_empty() {
            let (tw, _) = env.text.measure(&text, size, WEIGHT_SEMIBOLD, &env.cfg.font_family, None);
            w += size * 0.45 + tw;
        }
        Some(Size::new(w.ceil().max(icon_w), text_h.max(size * 1.05).ceil()))
    }

    fn draw(&mut self, env: &mut DrawEnv, canvas: &mut Canvas, rect: Rect) {
        let size = self.size(env.cfg);
        let icon_w = self.icon_width(env.cfg);
        let mut color = self.state_color.or(self.text_color).unwrap_or(env.cfg.bar.text_color);
        if !self.connected {
            color.a *= 0.55;
        }
        let cx = rect.x + icon_w * 0.5;
        self.draw_wifi_icon(canvas, cx, rect, size, color);
        let mut text = self.label.clone();
        if !self.suffix_text.is_empty() {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(&self.suffix_text);
        }
        if !text.is_empty() {
            let (_, th) = env.text.measure(
                &text,
                size,
                WEIGHT_SEMIBOLD,
                &env.cfg.font_family,
                None,
            );
            env.text.draw(
                canvas,
                &text,
                rect.x + icon_w + size * 0.45,
                rect.y + (rect.h - th) / 2.0,
                size,
                WEIGHT_SEMIBOLD,
                &env.cfg.font_family,
                self.state_color.or(self.text_color).unwrap_or(env.cfg.bar.text_color),
                None,
            );
        }
    }

    fn set_state_color(&mut self, color: Option<osd_core::Rgba>) {
        self.state_color = color;
    }

    fn display_text(&self) -> Option<String> {
        let mut t = if !self.label.is_empty() {
            self.label.clone()
        } else {
            self.base_label.clone()
        };
        if !self.suffix_text.is_empty() {
            if !t.is_empty() { t.push(' '); }
            t.push_str(&self.suffix_text);
        }
        if t.is_empty() { None } else { Some(t) }
    }
}
