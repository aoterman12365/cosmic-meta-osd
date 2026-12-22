use bar_ripple::{RippleField, RippleSource};
use osd_core::config::{
    parse_color, val_bool, val_f32, val_i64, widget_config, BarAnchorX, OsdConfig, Rgba,
};
use osd_core::render::{Canvas, Rect, Size};
use osd_core::runtime::RuntimeState;
use osd_core::{DrawEnv, IconStore, MeasureEnv, TextEngine, Widget, WidgetRegistry};
use serde_json::Value;
use std::collections::HashMap;

pub const SIDES: usize = 3;
pub const SIDE_LEFT: usize = 0;
pub const SIDE_CENTER: usize = 1;
pub const SIDE_RIGHT: usize = 2;

#[derive(Clone, Debug, Default)]
pub struct SideLayout {
    pub widgets: Vec<(String, Rect)>,
    pub content_w: f32,
    pub content_h: f32,
    pub body_w: f32,
    pub body_h: f32,
}

struct TriggerState {
    baseline: Option<f32>,
    last_scalar: Option<f32>,
    last_bool: Option<bool>,
    last_kind: Option<String>,
    cooldown_until: i64,
    initialized: bool,
}

impl Default for TriggerState {
    fn default() -> Self {
        Self {
            baseline: None,
            last_scalar: None,
            last_bool: None,
            last_kind: None,
            cooldown_until: 0,
            initialized: false,
        }
    }
}

pub struct BarModel {
    pub islands: [Vec<Box<dyn Widget>>; SIDES],
    layouts: [Option<SideLayout>; SIDES],
    body_h: f32,
    positions: HashMap<String, f32>,
    bounds: HashMap<String, (f32, f32)>,
    ripple: RippleField,
    triggers: HashMap<String, TriggerState>,
    last_system_updated_ms: i64,
}

impl BarModel {
    pub fn build(registry: &WidgetRegistry, cfg: &OsdConfig) -> Self {
        let islands = [
            registry.build_names(&cfg.bar.left, cfg),
            registry.build_names(&cfg.bar.center, cfg),
            registry.build_names(&cfg.bar.right, cfg),
        ];
        for w in islands.iter().flatten() {
            let _ = w;
        }
        Self {
            islands,
            layouts: [None, None, None],
            body_h: 0.0,
            positions: HashMap::new(),
            bounds: HashMap::new(),
            ripple: RippleField::new(),
            triggers: HashMap::new(),
            last_system_updated_ms: i64::MIN,
        }
    }

    pub fn body_height(&self) -> f32 {
        self.body_h
    }

    pub fn layout(&self, side: usize) -> Option<&SideLayout> {
        self.layouts.get(side).and_then(|l| l.as_ref())
    }

    pub fn has_any_island(&self) -> bool {
        self.layouts.iter().any(|l| l.is_some())
    }

    pub fn animation_interval_ms(&self) -> Option<u32> {
        self.islands
            .iter()
            .flatten()
            .filter_map(|w| w.animation_interval_ms())
            .min()
    }

    pub fn tick_widgets(&mut self, now_ms: i64) -> bool {
        let mut changed = false;
        for w in self.islands.iter_mut().flatten() {
            if w.tick(now_ms) {
                changed = true;
            }
        }
        changed
    }

    pub fn clear_ripples(&mut self) {
        self.ripple.clear();
    }

    /// Manually emit a ripple for a configured bar widget (used by the ripple socket / CLI).
    pub fn trigger_ripple(
        &mut self,
        cfg: &OsdConfig,
        name: &str,
        now_ms: i64,
        amplitude: f32,
    ) -> bool {
        let lower = name.trim().to_ascii_lowercase();
        let name: &str = match lower.as_str() {
            "temp" => "temperature",
            "mem" | "ram" => "memory",
            "bat" => "battery",
            "net" | "wifi" => "network",
            "vol" => "volume",
            other => other,
        };
        if !matches!(
            name,
            "cpu" | "memory" | "temperature" | "battery" | "network" | "volume"
        ) {
            return false;
        }
        let Some(&x) = self.positions.get(name) else {
            return false;
        };
        let wcfg = widget_config(cfg, name).cloned().unwrap_or(Value::Null);
        let rcfg = wcfg.get("ripple").cloned().unwrap_or(Value::Null);
        let bounds = self.bounds.get(name).copied();
        let Some(src) = make_source(cfg, &rcfg, name, x, now_ms, amplitude, bounds) else {
            return false;
        };
        self.ripple.push(src);
        true
    }

    pub fn ripple_count(&self) -> usize {
        self.ripple.len()
    }

    pub fn active_ripples(&mut self, now_ms: i64, cfg: &OsdConfig) -> bool {
        if !cfg.bar.ripple.enabled {
            self.ripple.clear();
            return false;
        }
        self.ripple.prune(now_ms);
        !self.ripple.is_empty()
    }

    pub fn prepare_layout(
        &mut self,
        cfg: &OsdConfig,
        state: &RuntimeState,
        text: &mut TextEngine,
        now_ms: i64,
        output_w: f32,
    ) {
        let pad_x = cfg.px(cfg.bar.padding_x);
        let pad_y = cfg.px(cfg.bar.padding_y);
        let gap = cfg.px(cfg.bar.gap);
        let mut measured: [Vec<Option<(String, Size)>>; SIDES] = [Vec::new(), Vec::new(), Vec::new()];
        let mut max_h = 0.0f32;
        {
            let mut menv = MeasureEnv {
                cfg,
                state,
                text,
                now_ms,
            };
            for side in 0..SIDES {
                let mut list = Vec::new();
                for w in self.islands[side].iter_mut() {
                    let sz = w.measure(&mut menv);
                    if let Some(sz) = sz {
                        if sz.w > 0.0 && sz.h > 0.0 {
                            max_h = max_h.max(sz.h);
                            list.push(Some((w.name().to_string(), sz)));
                            continue;
                        }
                    }
                    list.push(None);
                }
                measured[side] = list;
            }
        }
        let body_h = if max_h > 0.0 {
            (max_h + 2.0 * pad_y).ceil()
        } else {
            0.0
        };
        self.body_h = body_h;
        self.positions.clear();
        self.bounds.clear();
        let anchor_x = match cfg.bar.anchor_x {
            BarAnchorX::Center => output_w / 2.0,
            BarAnchorX::Left => 0.0,
            BarAnchorX::Right => output_w,
            BarAnchorX::Px(x) => x,
        };
        let margin_left = cfg.bar.left_offset;
        let margin_right = cfg.bar.right_offset;
        for side in 0..SIDES {
            let mut entries: Vec<(String, Size)> = Vec::new();
            for item in measured[side].drain(..) {
                if let Some(v) = item {
                    entries.push(v);
                }
            }
            if entries.is_empty() || body_h <= 0.0 {
                self.layouts[side] = None;
                continue;
            }
            let mut content_w = 0.0f32;
            for (i, (_, sz)) in entries.iter().enumerate() {
                content_w += sz.w;
                if i > 0 {
                    content_w += gap;
                }
            }
            let body_w = (content_w + 2.0 * pad_x).ceil();
            let mut rects: Vec<(String, Rect)> = Vec::new();
            let mut x = pad_x;
            for (name, sz) in &entries {
                rects.push((
                    name.clone(),
                    Rect::new(x, pad_y + (max_h - sz.h) / 2.0, sz.w, sz.h),
                ));
                x += sz.w + gap;
            }
            // Global x of the body's left edge on screen.
            let global_body_x = match side {
                SIDE_LEFT => margin_left,
                SIDE_CENTER => anchor_x - body_w / 2.0,
                _ => output_w - margin_right - body_w,
            };
            for (name, rect) in &rects {
                self.positions
                    .entry(name.clone())
                    .or_insert(global_body_x + rect.x + rect.w / 2.0);
                self.bounds
                    .entry(name.clone())
                    .or_insert((global_body_x, global_body_x + body_w));
            }
            self.layouts[side] = Some(SideLayout {
                widgets: rects,
                content_w,
                content_h: max_h,
                body_w,
                body_h,
            });
        }
    }

    /// Trigger ripple sources when the backend system snapshot changes.
    pub fn detect_triggers(&mut self, cfg: &OsdConfig, state: &RuntimeState, now_ms: i64) {
        let sys = &state.system;
        if !sys.is_fresh(now_ms) || sys.updated_ms == self.last_system_updated_ms {
            return;
        }
        self.last_system_updated_ms = sys.updated_ms;
        if !cfg.bar.ripple.enabled {
            return;
        }
        // Collect (widget name, trigger style config) for known bar widgets.
        let names: Vec<String> = self
            .islands
            .iter()
            .flatten()
            .map(|w| w.name().split(':').next().unwrap_or("").to_string())
            .collect();
        for name in names {
            let kind = match name.as_str() {
                "cpu" | "memory" | "temperature" | "battery" | "network" | "volume" => name.as_str(),
                _ => continue,
            };
            let Some(&x) = self.positions.get(&name) else {
                continue;
            };
            let wcfg = widget_config(cfg, &name).cloned().unwrap_or(Value::Null);
            let rcfg = wcfg.get("ripple").cloned().unwrap_or(Value::Null);
            let rc = Some(&rcfg);
            let enabled = val_bool(rc, "enabled", true);
            if !enabled {
                continue;
            }
            let st = self.triggers.entry(name.clone()).or_default();
            if now_ms < st.cooldown_until {
                // Keep baselines updated even during cooldown.
                update_baseline(st, kind, sys);
                continue;
            }
            let mut amplitude: Option<f32> = None;
            let mut cooldown_ms = val_i64(rc, "cooldown_ms", default_cooldown(kind)).clamp(100, 60000);
            match kind {
                "cpu" | "memory" | "temperature" => {
                    let (available, value) = match kind {
                        "cpu" => (sys.cpu_available, sys.cpu_percent),
                        "memory" => (sys.memory_available, sys.memory_percent),
                        _ => (sys.temperature_available, sys.temperature_c),
                    };
                    if available {
                        let delta = val_f32(rc, "delta", default_delta(kind)).max(0.1);
                        let high_th = val_f32(rc, "high", default_high(kind));
                        if !st.initialized {
                            st.baseline = Some(value);
                            st.last_scalar = Some(value);
                            st.initialized = true;
                        } else {
                            let base = st.baseline.unwrap_or(value);
                            let jump = value - base;
                            let crossed_high = value >= high_th
                                && st.last_scalar.map(|l| l < high_th).unwrap_or(false);
                            if jump >= delta || crossed_high {
                                let ratio = (jump / delta).clamp(0.0, 2.0).max(if crossed_high { 1.0 } else { 0.0 });
                                amplitude = Some((0.55 + 0.25 * ratio).clamp(0.45, 1.0));
                            }
                            st.baseline = Some(base * 0.85 + value * 0.15);
                            st.last_scalar = Some(value);
                        }
                    }
                }
                "battery" => {
                    if sys.battery_available {
                        let status = sys.battery_status.to_ascii_lowercase();
                        let charging = status.contains("charging") || status.contains("full");
                        let low_th = val_f32(rc, "low", 15.0);
                        if !st.initialized {
                            st.last_bool = Some(charging);
                            st.last_scalar = Some(sys.battery_percent);
                            st.initialized = true;
                        } else {
                            let changed = st.last_bool.map(|b| b != charging).unwrap_or(false);
                            let crossed_low = sys.battery_percent <= low_th
                                && st.last_scalar.map(|p| p > low_th).unwrap_or(false);
                            if changed || crossed_low {
                                amplitude = Some(0.8);
                                cooldown_ms = cooldown_ms.max(1500);
                            }
                            st.last_bool = Some(charging);
                            st.last_scalar = Some(sys.battery_percent);
                        }
                    }
                }
                "network" => {
                    if sys.network_available {
                        let connected = sys.network_connected;
                        let kind_str = format!("{}:{}", sys.network_kind, sys.network_interface);
                        if !st.initialized {
                            st.last_bool = Some(connected);
                            st.last_kind = Some(kind_str);
                            st.initialized = true;
                        } else {
                            let changed = st.last_bool.map(|b| b != connected).unwrap_or(false)
                                || st.last_kind.as_deref() != Some(kind_str.as_str());
                            let rate_th = val_f32(rc, "rate_threshold", 0.0);
                            let rate_hit = rate_th > 0.0
                                && (sys.network_rx_bps + sys.network_tx_bps) >= rate_th as f64;
                            if changed || rate_hit {
                                amplitude = Some(0.75);
                            }
                            st.last_bool = Some(connected);
                            st.last_kind = Some(kind_str);
                        }
                    }
                }
                "volume" => {
                    if sys.volume_available {
                        let pct = sys.volume_percent + if sys.volume_muted { 1000.0 } else { 0.0 };
                        if !st.initialized {
                            st.last_scalar = Some(pct);
                            st.initialized = true;
                        } else {
                            let prev = st.last_scalar.unwrap_or(pct);
                            if (pct - prev).abs() >= 2.0 {
                                let d = ((pct - prev).abs() / 12.0).clamp(0.45, 1.0);
                                amplitude = Some(d);
                                cooldown_ms = cooldown_ms.min(350);
                                st.last_scalar = Some(pct);
                            }
                        }
                    }
                }
                _ => {}
            }
            if let Some(amp) = amplitude {
                let bounds = self.bounds.get(&name).copied();
                if let Some(src) = make_source(cfg, &rcfg, kind, x, now_ms, amp, bounds) {
                    self.ripple.push(src);
                }
                st.cooldown_until = now_ms + cooldown_ms;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_island(
        &mut self,
        side: usize,
        canvas: &mut Canvas,
        cfg: &OsdConfig,
        state: &RuntimeState,
        icons: &mut IconStore,
        text: &mut TextEngine,
        now_ms: i64,
        global_body_x: f32,
        body_x: f32,
        body_y: f32,
    ) {
        canvas.clear();
        let Some(layout) = self.layouts[side].clone() else {
            return;
        };
        let spad = cfg.px(cfg.bar.shadow_pad);
        let bx = body_x;
        let by = body_y;
        let bw = layout.body_w;
        let bh = layout.body_h;
        let radius = cfg.px(cfg.bar.radius).min(bw / 2.0).min(bh / 2.0);
        draw_island_base(canvas, cfg, bx, by, bw, bh, radius);
        if !self.ripple.is_empty() {
            self.ripple.draw_island(
                canvas,
                &cfg.bar.ripple,
                bx,
                by,
                bw,
                bh,
                radius,
                global_body_x,
                now_ms,
                cfg.bar.opacity,
                cfg.px(cfg.bar.edge_feather),
                cfg.bar.edge_min_alpha,
            );
        }
        let _ = spad;
        let border_w = cfg.px(cfg.bar.border_width);
        if border_w > 0.0 {
            canvas.stroke_round_rect(
                bx + border_w / 2.0,
                by + border_w / 2.0,
                (bw - border_w).max(1.0),
                (bh - border_w).max(1.0),
                (radius - border_w / 2.0).max(0.0),
                cfg.bar.border.with_alpha(cfg.bar.border.a * cfg.bar.opacity),
                border_w,
            );
        }
        {
            let mut denv = DrawEnv {
                cfg,
                state,
                icons,
                text,
                now_ms,
            };
            for (idx, (_, rect)) in layout.widgets.iter().enumerate() {
                if let Some(w) = self.islands[side].get_mut(idx) {
                    w.draw(
                        &mut denv,
                        canvas,
                        Rect::new(bx + rect.x, by + rect.y, rect.w, rect.h),
                    );
                }
            }
        }
    }
}

fn sd_round_rect(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;
    let hx = w * 0.5;
    let hy = h * 0.5;
    let r = r.clamp(0.0, hx.min(hy));
    let qx = (px - cx).abs() - (hx - r);
    let qy = (py - cy).abs() - (hy - r);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - r
}

fn smoothstep01(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Pixel-level island base: soft shadow + edge-feathered translucent background
/// + optional top-edge meniscus ("notch" / surface-tension attachment) that only
/// affects the island's edge mask; widget content is drawn separately on top.
fn draw_island_base(
    canvas: &mut Canvas,
    cfg: &OsdConfig,
    bx: f32,
    by: f32,
    bw: f32,
    bh: f32,
    radius: f32,
) {
    let scale = canvas.scale;
    let pw = canvas.pixmap.width() as i32;
    let ph = canvas.pixmap.height() as i32;
    if pw <= 0 || ph <= 0 {
        return;
    }
    let bg = cfg.bar.background;
    let bg_alpha = (bg.a * cfg.bar.opacity).clamp(0.0, 1.0);
    let shadow_alpha = if cfg.bar.shadow {
        cfg.bar.shadow_opacity.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let spad = cfg.px(cfg.bar.shadow_pad).max(0.5);
    let feather = cfg.px(cfg.bar.edge_feather).max(0.001);
    let min_alpha = cfg.bar.edge_min_alpha.clamp(0.0, 1.0);
    let men_on = cfg.bar.meniscus_enabled;
    let men_h = cfg.px(cfg.bar.meniscus_height).max(0.0);
    let men_s = cfg.px(cfg.bar.meniscus_strength).max(0.0);
    let aa = 0.75 / scale;
    let data = canvas.pixmap.data_mut();
    for py in 0..ph {
        let ly = (py as f32 + 0.5) / scale;
        // Top-edge meniscus: only when the island crosses the top screen edge
        // (local y=0). Symmetric left/right flare, no gravity droop.
        let extra = if men_on && by < 0.0 && men_h > 0.0 && ly >= 0.0 && ly < men_h {
            let t = 1.0 - ly / men_h;
            men_s * t * t
        } else {
            0.0
        };
        for px in 0..pw {
            let lx = (px as f32 + 0.5) / scale;
            let sd = sd_round_rect(lx, ly, bx, by, bw, bh, radius) - extra;
            let sd_shadow = sd_round_rect(lx, ly - 2.0, bx, by, bw, bh, radius) - extra;
            let shadow = if shadow_alpha > 0.0 {
                shadow_alpha * (1.0 - smoothstep01((sd_shadow / spad).clamp(0.0, 1.0)))
            } else {
                0.0
            };
            let inside = 1.0 - smoothstep01(((sd + aa) / (2.0 * aa)).clamp(0.0, 1.0));
            let edge_mask = smoothstep01((-sd / feather).clamp(0.0, 1.0));
            let a_bg = bg_alpha * inside * (min_alpha + (1.0 - min_alpha) * edge_mask);
            let out_a = a_bg + shadow * (1.0 - a_bg);
            if out_a <= 0.0005 {
                continue;
            }
            let idx = ((py as u32 * pw as u32) + px as u32) as usize * 4;
            // Premultiplied RGBA. Shadow is black, background is bg color.
            let r = bg.r * a_bg;
            let g = bg.g * a_bg;
            let b = bg.b * a_bg;
            data[idx] = (r * 255.0).round().clamp(0.0, 255.0) as u8;
            data[idx + 1] = (g * 255.0).round().clamp(0.0, 255.0) as u8;
            data[idx + 2] = (b * 255.0).round().clamp(0.0, 255.0) as u8;
            data[idx + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
}

fn update_baseline(st: &mut TriggerState, kind: &str, sys: &osd_core::SystemInfo) {
    match kind {
        "cpu" if sys.cpu_available => {
            let v = sys.cpu_percent;
            st.baseline = Some(st.baseline.map(|b| b * 0.85 + v * 0.15).unwrap_or(v));
            st.last_scalar = Some(v);
            st.initialized = true;
        }
        "memory" if sys.memory_available => {
            let v = sys.memory_percent;
            st.baseline = Some(st.baseline.map(|b| b * 0.85 + v * 0.15).unwrap_or(v));
            st.last_scalar = Some(v);
            st.initialized = true;
        }
        "temperature" if sys.temperature_available => {
            let v = sys.temperature_c;
            st.baseline = Some(st.baseline.map(|b| b * 0.85 + v * 0.15).unwrap_or(v));
            st.last_scalar = Some(v);
            st.initialized = true;
        }
        "battery" if sys.battery_available => {
            let status = sys.battery_status.to_ascii_lowercase();
            st.last_bool = Some(status.contains("charging") || status.contains("full"));
            st.last_scalar = Some(sys.battery_percent);
            st.initialized = true;
        }
        "network" if sys.network_available => {
            st.last_bool = Some(sys.network_connected);
            st.last_kind = Some(format!("{}:{}", sys.network_kind, sys.network_interface));
            st.initialized = true;
        }
        "volume" if sys.volume_available => {
            st.last_scalar = Some(sys.volume_percent + if sys.volume_muted { 1000.0 } else { 0.0 });
            st.initialized = true;
        }
        _ => {}
    }
}

fn make_source(
    cfg: &OsdConfig,
    rcfg: &Value,
    kind: &str,
    x: f32,
    now_ms: i64,
    amplitude: f32,
    bounds: Option<(f32, f32)>,
) -> Option<RippleSource> {
    let rc = Some(rcfg);
    if !val_bool(rc, "enabled", true) {
        return None;
    }
    let (def_low, def_high) = default_colors(kind);
    let low = rcfg
        .get("color_low")
        .or_else(|| rcfg.get("color"))
        .and_then(|v| v.as_str())
        .and_then(parse_color)
        .unwrap_or(def_low);
    let high = rcfg
        .get("color_high")
        .and_then(|v| v.as_str())
        .and_then(parse_color)
        .unwrap_or(def_high);
    let mut src = RippleSource::new(
        x,
        now_ms,
        low,
        high,
        amplitude.clamp(0.05, 2.0),
        &cfg.bar.ripple,
    );
    let speed_scale = val_f32(rc, "speed_scale", 1.0).clamp(0.2, 4.0);
    let wavelength_scale = val_f32(rc, "wavelength_scale", 1.0).clamp(0.2, 4.0);
    let decay_scale = val_f32(rc, "decay_scale", 1.0).clamp(0.2, 4.0);
    src.speed = val_f32(rc, "speed", src.speed).clamp(1.0, 4096.0) * speed_scale;
    src.wavelength = val_f32(
        rc,
        "wavelength",
        val_f32(rc, "initial_wavelength", src.wavelength),
    )
    .clamp(2.0, 512.0)
        * wavelength_scale;
    src.frequency = val_f32(rc, "frequency", src.frequency).clamp(0.05, 60.0);
    src.decay_ms = val_f32(rc, "decay_ms", src.decay_ms).clamp(50.0, 30000.0) * decay_scale;
    src.space_decay = val_f32(rc, "space_decay", src.space_decay).clamp(8.0, 4096.0);
    src.duration_ms = val_f32(rc, "duration_ms", src.duration_ms).clamp(100.0, 60000.0);
    src.stop_fade_ms =
        val_f32(rc, "stop_fade_ms", src.stop_fade_ms).clamp(20.0, 15000.0);
    src.wavelength_time_growth =
        val_f32(rc, "wavelength_time_growth", src.wavelength_time_growth).clamp(0.0, 16.0);
    src.wavelength_space_growth =
        val_f32(rc, "wavelength_space_growth", src.wavelength_space_growth).clamp(0.0, 1.0);
    let wmin = val_f32(
        rc,
        "wavelength_min_nm",
        val_f32(rc, "spectrum_min_nm", src.spectrum_min_nm),
    );
    let wmax = val_f32(
        rc,
        "wavelength_max_nm",
        val_f32(rc, "spectrum_max_nm", src.spectrum_max_nm),
    );
    let wmin = wmin.clamp(380.0, 750.0);
    let wmax = wmax.clamp(380.0, 780.0);
    if wmax >= wmin + 20.0 {
        src.spectrum_min_nm = wmin;
        src.spectrum_max_nm = wmax;
    }
    src.propagate = val_bool(rc, "cross_islands", src.propagate);
    if let Some((minx, maxx)) = bounds {
        src.origin_min_x = minx;
        src.origin_max_x = maxx;
    }
    Some(src)
}

fn default_colors(kind: &str) -> (Rgba, Rgba) {
    let pair = match kind {
        "network" => ("#3f8cff", "#a9dcff"),
        "volume" => ("#a56bff", "#ead2ff"),
        "battery" => ("#39b86a", "#b9f7c4"),
        "temperature" => ("#ff7a3d", "#ffd39a"),
        "cpu" => ("#24b6d8", "#b8f3ff"),
        "memory" => ("#8a6cff", "#e2d5ff"),
        _ => ("#7fa7d9", "#d8e8ff"),
    };
    (
        parse_color(pair.0).unwrap_or(Rgba::new(0.5, 0.7, 1.0, 1.0)),
        parse_color(pair.1).unwrap_or(Rgba::new(1.0, 1.0, 1.0, 1.0)),
    )
}

fn default_delta(kind: &str) -> f32 {
    match kind {
        "cpu" => 22.0,
        "memory" => 6.0,
        "temperature" => 6.0,
        _ => 10.0,
    }
}

fn default_high(kind: &str) -> f32 {
    match kind {
        "cpu" => 78.0,
        "memory" => 88.0,
        "temperature" => 82.0,
        _ => 90.0,
    }
}

fn default_cooldown(kind: &str) -> i64 {
    match kind {
        "cpu" => 4500,
        "memory" => 7000,
        "temperature" => 6000,
        "battery" => 2500,
        "network" => 2000,
        "volume" => 450,
        _ => 3000,
    }
}
