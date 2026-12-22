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
    show_rate: bool,
    rate_suffix: String,
    prefix: String,
    suffix: String,
    font_size: f32,
    text_color: Option<Rgba>,
    text: String,
}

impl NetworkWidget {
    pub fn new() -> Self {
        Self {
            wifi_label: "WLAN".into(),
            ethernet_label: "ETH".into(),
            other_label: "NET".into(),
            offline_label: "OFF".into(),
            unavailable_label: "--".into(),
            show_rate: false,
            rate_suffix: "/s".into(),
            prefix: String::new(),
            suffix: String::new(),
            font_size: 12.0,
            text_color: None,
            text: "WLAN".into(),
        }
    }

    fn update_text(&mut self, env: &mut MeasureEnv) {
        let fresh = env.state.system.is_fresh(env.now_ms);
        let sys = &env.state.system;
        let base = if !fresh || !sys.network_available {
            self.unavailable_label.clone()
        } else if !sys.network_connected {
            self.offline_label.clone()
        } else {
            match sys.network_kind.as_str() {
                "wifi" => self.wifi_label.clone(),
                "ethernet" => self.ethernet_label.clone(),
                _ => self.other_label.clone(),
            }
        };
        let mut text = format!("{}{}{}", self.prefix, base, self.suffix);
        if self.show_rate && fresh && sys.network_available && sys.network_connected {
            let rate = (sys.network_rx_bps + sys.network_tx_bps).max(0.0);
            text.push(' ');
            text.push_str(&format_rate(rate));
            text.push_str(&self.rate_suffix);
        }
        self.text = text;
    }

    fn size(&self, cfg: &OsdConfig) -> f32 {
        self.font_size * cfg.ui_scale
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
        let color = self.text_color.unwrap_or(env.cfg.colors.text);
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
}
