use serde::{Deserialize, Deserializer};
use serde_json::Value;
use std::fs;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum BarAnchorX {
    #[default]
    Center,
    Left,
    Right,
    Px(f32),
}

fn parse_anchor_x_value(v: &Value, def: BarAnchorX) -> BarAnchorX {
    match v {
        Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "left" => BarAnchorX::Left,
            "right" => BarAnchorX::Right,
            "center" => BarAnchorX::Center,
            other => other.parse::<f32>().map(BarAnchorX::Px).unwrap_or(def),
        },
        Value::Number(n) => n
            .as_f64()
            .map(|x| BarAnchorX::Px(x as f32))
            .unwrap_or(def),
        _ => def,
    }
}

impl<'de> Deserialize<'de> for BarAnchorX {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let v = Value::deserialize(deserializer)?;
        Ok(parse_anchor_x_value(&v, BarAnchorX::Center))
    }
}

#[derive(Clone, Debug, Default)]
pub enum OsdAnchor {
    #[default]
    Legacy,
    Absolute { x: BarAnchorX, y: f32 },
    Bar { dx: f32, dy: f32 },
}

impl<'de> Deserialize<'de> for OsdAnchor {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let v = Value::deserialize(deserializer)?;
        let Some(obj) = v.as_object() else {
            return Ok(OsdAnchor::Legacy);
        };
        let mode = obj
            .get("mode")
            .and_then(|v| v.as_str())
            .unwrap_or("absolute")
            .to_ascii_lowercase();
        if matches!(mode.as_str(), "bar" | "relative" | "relative_to_bar") {
            let num = |key: &str, def: f32| {
                obj.get(key)
                    .and_then(|v| v.as_f64())
                    .map(|x| x as f32)
                    .unwrap_or(def)
            };
            Ok(OsdAnchor::Bar {
                dx: num("dx", 0.0),
                dy: num("dy", 48.0),
            })
        } else {
            let x = obj
                .get("x")
                .map(|v| parse_anchor_x_value(v, BarAnchorX::Center))
                .unwrap_or(BarAnchorX::Center);
            let y = obj.get("y").and_then(|v| v.as_f64()).unwrap_or(48.0) as f32;
            Ok(OsdAnchor::Absolute { x, y })
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct HotEdgeConfig {
    pub enabled: bool,
    pub edge: String,
    pub size: f32,
    pub length: f32,
    pub hide_delay_ms: i64,
}

impl Default for HotEdgeConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            edge: "top".into(),
            size: 2.0,
            length: 320.0,
            hide_delay_ms: 600,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct BarConfig {
    pub enabled: bool,
    pub hide_on_fullscreen: bool,
    pub anchor_x: BarAnchorX,
    pub anchor_y: f32,
    pub left_offset: f32,
    pub right_offset: f32,
    pub click_radius: f32,
    pub dot_opacity: f32,
}

impl Default for BarConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            hide_on_fullscreen: false,
            anchor_x: BarAnchorX::Center,
            anchor_y: 12.0,
            left_offset: 0.0,
            right_offset: 0.0,
            click_radius: 11.0,
            dot_opacity: 0.12,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct ShellConfig {
    pub position: String,
    pub margin_top: i32,
    pub margin_bottom: i32,
    pub margin_left: i32,
    pub margin_right: i32,
    pub ui_scale: f32,
    pub meta_hide_delay_ms: i64,
    pub hot_edge: HotEdgeConfig,
    pub bar: BarConfig,
    pub osd_anchor: OsdAnchor,
}

impl Default for ShellConfig {
    fn default() -> Self {
        Self {
            position: "top-center".into(),
            margin_top: 48,
            margin_bottom: 48,
            margin_left: 24,
            margin_right: 24,
            ui_scale: 1.0,
            meta_hide_delay_ms: 150,
            hot_edge: HotEdgeConfig::default(),
            bar: BarConfig::default(),
            osd_anchor: OsdAnchor::Legacy,
        }
    }
}

impl ShellConfig {
    pub fn px(&self, value: f32) -> f32 {
        value * self.ui_scale
    }
}

pub fn load_config(path: &Path) -> ShellConfig {
    match fs::read_to_string(path) {
        Ok(text) => parse_config(&text),
        Err(_) => ShellConfig::default(),
    }
}

pub fn parse_config(text: &str) -> ShellConfig {
    let mut cfg: ShellConfig = serde_json::from_str(text).unwrap_or_default();
    cfg.margin_top = cfg.margin_top.max(0);
    cfg.margin_bottom = cfg.margin_bottom.max(0);
    cfg.margin_left = cfg.margin_left.max(0);
    cfg.margin_right = cfg.margin_right.max(0);
    cfg.ui_scale = cfg.ui_scale.clamp(0.25, 4.0);
    cfg.meta_hide_delay_ms = cfg.meta_hide_delay_ms.clamp(0, 2000);
    if cfg.position.is_empty() {
        cfg.position = "top-center".into();
    }

    let he = &mut cfg.hot_edge;
    he.edge = match he.edge.to_ascii_lowercase().as_str() {
        "left" | "right" | "bottom" | "top" => he.edge.to_ascii_lowercase(),
        _ => "top".into(),
    };
    he.size = he.size.clamp(1.0, 32.0);
    he.length = he.length.clamp(32.0, 4096.0);
    he.hide_delay_ms = he.hide_delay_ms.clamp(0, 5000);

    cfg.bar.anchor_y = cfg.bar.anchor_y.clamp(-1024.0, 4096.0);
    cfg.bar.left_offset = cfg.bar.left_offset.clamp(-1024.0, 4096.0);
    cfg.bar.right_offset = cfg.bar.right_offset.clamp(-1024.0, 4096.0);
    cfg.bar.click_radius = cfg.bar.click_radius.clamp(4.0, 64.0);
    cfg.bar.dot_opacity = cfg.bar.dot_opacity.clamp(0.0, 1.0);
    if let BarAnchorX::Px(x) = cfg.bar.anchor_x {
        cfg.bar.anchor_x = BarAnchorX::Px(x.clamp(-4096.0, 8192.0));
    }

    match &mut cfg.osd_anchor {
        OsdAnchor::Absolute { x, y } => {
            *y = y.clamp(-1024.0, 8192.0);
            if let BarAnchorX::Px(v) = x {
                *v = v.clamp(-4096.0, 8192.0);
            }
        }
        OsdAnchor::Bar { dx, dy } => {
            *dx = dx.clamp(-8192.0, 8192.0);
            *dy = dy.clamp(-8192.0, 8192.0);
        }
        OsdAnchor::Legacy => {}
    }
    cfg
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_config_reads_host_placement_fields() {
        let cfg = parse_config(
            r##"{
              "ui_scale": 1.5,
              "position": "top-center",
              "osd_anchor": { "mode": "bar", "dx": 4, "dy": 48 },
              "hot_edge": { "enabled": true, "edge": "top", "size": 2, "length": 320 },
              "bar": {
                "enabled": true,
                "anchor_x": "left",
                "anchor_y": 16,
                "left_offset": -4,
                "right_offset": -4,
                "click_radius": 11,
                "dot_opacity": 0.12,
                "legacy_visual_field": "ignored"
              },
              "widgets": { "old": true }
            }"##,
        );
        assert_eq!(cfg.ui_scale, 1.5);
        assert!(cfg.bar.enabled);
        assert_eq!(cfg.bar.anchor_x, BarAnchorX::Left);
        assert_eq!(cfg.bar.anchor_y, 16.0);
        assert_eq!(cfg.bar.left_offset, -4.0);
        assert_eq!(cfg.bar.right_offset, -4.0);
        assert!(matches!(cfg.osd_anchor, OsdAnchor::Bar { dx: 4.0, dy: 48.0 }));
        assert!(cfg.hot_edge.enabled);
        assert_eq!(cfg.hot_edge.hide_delay_ms, 600);
    }

    #[test]
    fn parse_color_accepts_hex_rgba_and_names() {
        let hex = meta_gfx::parse_color("#ff8000").unwrap();
        assert!((hex.r - 1.0).abs() < 1e-3);
        assert!((hex.g - 128.0 / 255.0).abs() < 1e-3);
        let rgba = meta_gfx::parse_color("rgba(255, 128, 0, 0.25)").unwrap();
        assert!((rgba.a - 0.25).abs() < 1e-3);
        assert!(meta_gfx::parse_color("not-a-color").is_none());
    }
}
