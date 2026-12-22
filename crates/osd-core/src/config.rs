use serde_json::Value;
use std::fs;
use std::path::Path;

pub const MAX_CONFIG_ICONS: i64 = 16;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub fn with_alpha(mut self, a: f32) -> Self {
        self.a = a.clamp(0.0, 1.0);
        self
    }

    pub fn to_color(self) -> tiny_skia::Color {
        tiny_skia::Color::from_rgba(self.r, self.g, self.b, self.a)
            .unwrap_or(tiny_skia::Color::TRANSPARENT)
    }
}

impl Default for Rgba {
    fn default() -> Self {
        Self::new(0.0, 0.0, 0.0, 1.0)
    }
}

#[derive(Clone, Debug)]
pub struct OsdColors {
    pub background: Rgba,
    pub border: Rgba,
    pub pill: Rgba,
    pub pill_border: Rgba,
    pub pill_active: Rgba,
    pub pill_active_border: Rgba,
    pub urgent: Rgba,
    pub text: Rgba,
    pub text_active: Rgba,
}

impl Default for OsdColors {
    fn default() -> Self {
        Self {
            background: Rgba::new(18.0 / 255.0, 19.0 / 255.0, 24.0 / 255.0, 0.88),
            border: Rgba::new(1.0, 1.0, 1.0, 0.10),
            pill: Rgba::new(1.0, 1.0, 1.0, 0.08),
            pill_border: Rgba::new(1.0, 1.0, 1.0, 0.04),
            pill_active: Rgba::new(0xa1 as f32 / 255.0, 0xc0 as f32 / 255.0, 0xeb as f32 / 255.0, 1.0),
            pill_active_border: Rgba::new(1.0, 1.0, 1.0, 0.30),
            urgent: Rgba::new(0xe0 as f32 / 255.0, 0x6c as f32 / 255.0, 0x75 as f32 / 255.0, 1.0),
            text: Rgba::new(1.0, 1.0, 1.0, 0.92),
            text_active: Rgba::new(0x12 as f32 / 255.0, 0x14 as f32 / 255.0, 0x1a as f32 / 255.0, 1.0),
        }
    }
}

#[derive(Clone, Debug)]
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

#[derive(Clone, Debug)]
pub struct OsdConfig {
    pub position: String,
    pub margin_top: i32,
    pub margin_bottom: i32,
    pub margin_left: i32,
    pub margin_right: i32,
    pub ui_scale: f32,
    pub icon_size: f32,
    pub max_icons: usize,
    pub font_family: String,
    pub number_font_size: f32,
    pub more_font_size: f32,
    pub padding_x: f32,
    pub padding_y: f32,
    pub pill_padding_x: f32,
    pub pill_padding_y: f32,
    pub pill_gap: f32,
    pub item_gap: f32,
    pub osd_radius: f32,
    pub pill_radius: f32,
    pub border_width: f32,
    pub minimized_opacity: f32,
    pub meta_hide_delay_ms: i64,
    pub colors: OsdColors,
    pub layout: Vec<String>,
    pub widgets: serde_json::Map<String, Value>,
    pub hot_edge: HotEdgeConfig,
}

pub const DEFAULT_LAYOUT: &[&str] = &["system", "separator", "workspaces", "separator", "media"];

impl Default for OsdConfig {
    fn default() -> Self {
        Self {
            position: "top-center".into(),
            margin_top: 48,
            margin_bottom: 48,
            margin_left: 24,
            margin_right: 24,
            ui_scale: 1.0,
            icon_size: 22.0,
            max_icons: 5,
            font_family: "Sans".into(),
            number_font_size: 15.0,
            more_font_size: 11.0,
            padding_x: 10.0,
            padding_y: 8.0,
            pill_padding_x: 10.0,
            pill_padding_y: 5.0,
            pill_gap: 6.0,
            item_gap: 5.0,
            osd_radius: 18.0,
            pill_radius: 13.0,
            border_width: 1.0,
            minimized_opacity: 0.45,
            meta_hide_delay_ms: 150,
            colors: OsdColors::default(),
            layout: DEFAULT_LAYOUT.iter().map(|s| s.to_string()).collect(),
            widgets: serde_json::Map::new(),
            hot_edge: HotEdgeConfig::default(),
        }
    }
}

impl OsdConfig {
    /// Scale a logical configuration value by `ui_scale`.
    pub fn px(&self, v: f32) -> f32 {
        v * self.ui_scale
    }

    pub fn icon_px(&self) -> f32 {
        self.icon_size * self.ui_scale
    }
}

fn hex_digit(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

pub fn parse_color(s: &str) -> Option<Rgba> {
    let s = s.trim();
    if s.eq_ignore_ascii_case("transparent") {
        return Some(Rgba::new(0.0, 0.0, 0.0, 0.0));
    }
    if let Some(hex) = s.strip_prefix('#') {
        let bytes = hex.as_bytes();
        let d = |i: usize| -> Option<u8> { bytes.get(i).copied().and_then(hex_digit) };
        return match bytes.len() {
            3 => Some(Rgba::new(
                (d(0)? * 17) as f32 / 255.0,
                (d(1)? * 17) as f32 / 255.0,
                (d(2)? * 17) as f32 / 255.0,
                1.0,
            )),
            6 => Some(Rgba::new(
                (d(0)? * 16 + d(1)?) as f32 / 255.0,
                (d(2)? * 16 + d(3)?) as f32 / 255.0,
                (d(4)? * 16 + d(5)?) as f32 / 255.0,
                1.0,
            )),
            8 => Some(Rgba::new(
                (d(0)? * 16 + d(1)?) as f32 / 255.0,
                (d(2)? * 16 + d(3)?) as f32 / 255.0,
                (d(4)? * 16 + d(5)?) as f32 / 255.0,
                (d(6)? * 16 + d(7)?) as f32 / 255.0,
            )),
            _ => None,
        };
    }
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("rgb(") || lower.starts_with("rgba(") {
        let open = s.find('(')?;
        let close = s.find(')')?;
        if close < open {
            return None;
        }
        let inner = &s[open + 1..close];
        let mut vals = [0.0f32; 4];
        let mut pct = [false; 4];
        let mut n = 0usize;
        for part in inner.split(|c: char| c == ',' || c.is_whitespace()) {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            if n >= 4 {
                break;
            }
            let (num, is_pct) = match part.strip_suffix('%') {
                Some(v) => (v, true),
                None => (part, false),
            };
            let v: f32 = num.trim().parse().ok()?;
            vals[n] = v;
            pct[n] = is_pct;
            n += 1;
        }
        if n < 3 {
            return None;
        }
        let comp = |i: usize| -> f32 {
            let v = if pct[i] { vals[i] / 100.0 } else { vals[i] / 255.0 };
            v.clamp(0.0, 1.0)
        };
        let a = if n >= 4 {
            let mut a = if pct[3] { vals[3] / 100.0 } else { vals[3] };
            if a > 1.0 {
                a /= 255.0;
            }
            a.clamp(0.0, 1.0)
        } else {
            1.0
        };
        return Some(Rgba::new(comp(0), comp(1), comp(2), a));
    }
    None
}

fn j_f64(v: &Value, key: &str, def: f32) -> f32 {
    match v.get(key) {
        Some(Value::Number(n)) => n.as_f64().map(|x| x as f32).unwrap_or(def),
        Some(Value::String(s)) => s.parse::<f32>().unwrap_or(def),
        _ => def,
    }
}

fn j_i64(v: &Value, key: &str, def: i64) -> i64 {
    match v.get(key) {
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|x| x as i64)).unwrap_or(def),
        Some(Value::String(s)) => s.parse::<i64>().unwrap_or(def),
        _ => def,
    }
}

fn j_str(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(|x| x.as_str()).map(|s| s.to_string())
}

fn set_color(colors: &Value, key: &str, dst: &mut Rgba) {
    if let Some(s) = colors.get(key).and_then(|v| v.as_str()) {
        if let Some(c) = parse_color(s) {
            *dst = c;
        }
    }
}

pub fn load_config(path: &Path) -> OsdConfig {
    match fs::read_to_string(path) {
        Ok(text) => parse_config(&text),
        Err(_) => OsdConfig::default(),
    }
}

pub fn parse_config(text: &str) -> OsdConfig {
    let mut c = OsdConfig::default();
    let Ok(root) = serde_json::from_str::<Value>(text) else {
        return c;
    };
    if !root.is_object() {
        return c;
    }
    if let Some(v) = j_str(&root, "position") {
        c.position = v;
    }
    c.margin_top = j_i64(&root, "margin_top", c.margin_top as i64) as i32;
    c.margin_bottom = j_i64(&root, "margin_bottom", c.margin_bottom as i64) as i32;
    c.margin_left = j_i64(&root, "margin_left", c.margin_left as i64) as i32;
    c.margin_right = j_i64(&root, "margin_right", c.margin_right as i64) as i32;
    c.ui_scale = j_f64(&root, "ui_scale", c.ui_scale);
    c.icon_size = j_f64(&root, "icon_size", c.icon_size);
    c.max_icons = j_i64(&root, "max_icons", c.max_icons as i64) as usize;
    if let Some(v) = j_str(&root, "font_family") {
        c.font_family = v;
    }
    c.number_font_size = j_f64(&root, "number_font_size", c.number_font_size);
    c.more_font_size = j_f64(&root, "more_font_size", c.more_font_size);
    c.padding_x = j_f64(&root, "padding_x", c.padding_x);
    c.padding_y = j_f64(&root, "padding_y", c.padding_y);
    c.pill_padding_x = j_f64(&root, "pill_padding_x", c.pill_padding_x);
    c.pill_padding_y = j_f64(&root, "pill_padding_y", c.pill_padding_y);
    c.pill_gap = j_f64(&root, "pill_gap", c.pill_gap);
    c.item_gap = j_f64(&root, "item_gap", c.item_gap);
    c.osd_radius = j_f64(&root, "osd_radius", c.osd_radius);
    c.pill_radius = j_f64(&root, "pill_radius", c.pill_radius);
    c.border_width = j_f64(&root, "border_width", c.border_width);
    c.minimized_opacity = j_f64(&root, "minimized_opacity", c.minimized_opacity);
    c.meta_hide_delay_ms = j_i64(&root, "meta_hide_delay_ms", c.meta_hide_delay_ms);
    if let Some(colors) = root.get("colors") {
        if colors.is_object() {
            set_color(colors, "background", &mut c.colors.background);
            set_color(colors, "border", &mut c.colors.border);
            set_color(colors, "pill", &mut c.colors.pill);
            set_color(colors, "pill_border", &mut c.colors.pill_border);
            set_color(colors, "pill_active", &mut c.colors.pill_active);
            set_color(colors, "pill_active_border", &mut c.colors.pill_active_border);
            set_color(colors, "urgent", &mut c.colors.urgent);
            set_color(colors, "text", &mut c.colors.text);
            set_color(colors, "text_active", &mut c.colors.text_active);
        }
    }
    if let Some(arr) = root.get("layout").and_then(|v| v.as_array()) {
        let list: Vec<String> = arr
            .iter()
            .filter_map(|v| v.as_str())
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .collect();
        if !list.is_empty() {
            c.layout = list;
        }
    }
    if let Some(obj) = root.get("widgets").and_then(|v| v.as_object()) {
        c.widgets = obj.clone();
    }
    if let Some(he) = root.get("hot_edge").filter(|v| v.is_object()) {
        let he = Some(he);
        c.hot_edge.enabled = val_bool(he, "enabled", c.hot_edge.enabled);
        let edge = val_str(he, "edge", &c.hot_edge.edge).to_ascii_lowercase();
        c.hot_edge.edge = match edge.as_str() {
            "left" | "right" | "bottom" | "top" => edge,
            _ => "top".into(),
        };
        c.hot_edge.size = val_f32(he, "size", c.hot_edge.size).clamp(1.0, 32.0);
        c.hot_edge.length = val_f32(he, "length", c.hot_edge.length).clamp(32.0, 4096.0);
        c.hot_edge.hide_delay_ms = val_i64(he, "hide_delay_ms", c.hot_edge.hide_delay_ms).clamp(0, 5000);
    }

    // Clamp to sensible ranges (same policy as the C frontend).
    c.margin_top = c.margin_top.max(0);
    c.margin_bottom = c.margin_bottom.max(0);
    c.margin_left = c.margin_left.max(0);
    c.margin_right = c.margin_right.max(0);
    c.padding_x = c.padding_x.max(0.0);
    c.padding_y = c.padding_y.max(0.0);
    c.pill_padding_x = c.pill_padding_x.max(0.0);
    c.pill_padding_y = c.pill_padding_y.max(0.0);
    c.pill_gap = c.pill_gap.max(0.0);
    c.item_gap = c.item_gap.max(0.0);
    c.osd_radius = c.osd_radius.max(0.0);
    c.pill_radius = c.pill_radius.max(0.0);
    c.border_width = c.border_width.max(0.0);
    c.number_font_size = c.number_font_size.max(1.0);
    c.more_font_size = c.more_font_size.max(1.0);
    c.ui_scale = c.ui_scale.clamp(0.25, 4.0);
    c.icon_size = c.icon_size.clamp(4.0, 128.0);
    c.max_icons = c.max_icons.clamp(1, MAX_CONFIG_ICONS as usize);
    c.minimized_opacity = c.minimized_opacity.clamp(0.0, 1.0);
    c.meta_hide_delay_ms = c.meta_hide_delay_ms.clamp(0, 2000);
    if c.position.is_empty() {
        c.position = "top-center".into();
    }
    if c.font_family.is_empty() {
        c.font_family = "Sans".into();
    }
    c
}

pub fn widget_config<'a>(cfg: &'a OsdConfig, name: &str) -> Option<&'a Value> {
    if let Some(v) = cfg.widgets.get(name) {
        return Some(v);
    }
    let base = name.split(':').next().unwrap_or(name);
    if base != name {
        if let Some(v) = cfg.widgets.get(base) {
            return Some(v);
        }
    }
    None
}

// Small JSON helpers shared by widget crates.
pub fn val_f32(v: Option<&Value>, key: &str, def: f32) -> f32 {
    match v.and_then(|v| v.get(key)) {
        Some(Value::Number(n)) => n.as_f64().map(|x| x as f32).unwrap_or(def),
        Some(Value::String(s)) => s.parse::<f32>().unwrap_or(def),
        _ => def,
    }
}

pub fn val_i64(v: Option<&Value>, key: &str, def: i64) -> i64 {
    match v.and_then(|v| v.get(key)) {
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|x| x as i64)).unwrap_or(def),
        Some(Value::String(s)) => s.parse::<i64>().unwrap_or(def),
        _ => def,
    }
}

pub fn val_bool(v: Option<&Value>, key: &str, def: bool) -> bool {
    match v.and_then(|v| v.get(key)) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        Some(Value::String(s)) => matches!(s.as_str(), "true" | "1" | "yes" | "on"),
        _ => def,
    }
}

pub fn val_str(v: Option<&Value>, key: &str, def: &str) -> String {
    v.and_then(|v| v.get(key))
        .and_then(|x| x.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| def.to_string())
}
