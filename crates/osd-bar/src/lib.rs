use osd_core::config::{val_f32, val_i64, widget_config, OsdConfig, Rgba};
use osd_core::render::{Canvas, Rect, Size};
use osd_core::runtime::RuntimeState;
use osd_core::{
    DrawEnv, IconStore, MeasureEnv, TextEngine, Widget, WidgetRegistry, WEIGHT_SEMIBOLD,
};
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
    /// Pill left edge relative to the island's anchor point (center island anchor = click dot / anchor widget).
    pub pill_left_offset: f32,
}

#[derive(Default)]
struct TriggerState {
    baseline: Option<f32>,
    last_scalar: Option<f32>,
    last_bool: Option<bool>,
    last_kind: Option<String>,
    cooldown_until: i64,
    initialized: bool,
}

struct CenterAlert {
    text: String,
    color: Rgba,
    start_ms: i64,
}

pub struct BarModel {
    pub islands: [Vec<Box<dyn Widget>>; SIDES],
    layouts: [Option<SideLayout>; SIDES],
    body_h: f32,
    center_span_w: f32,
    center_extra_h: f32,
    triggers: HashMap<String, TriggerState>,
    colors: HashMap<String, Option<Rgba>>,
    last_system_updated_ms: i64,
    alert: Option<CenterAlert>,
    alert_cooldown_until: i64,
}

impl BarModel {
    pub fn build(registry: &WidgetRegistry, cfg: &OsdConfig) -> Self {
        let islands = [
            registry.build_names(&cfg.bar.left, cfg),
            registry.build_names(&cfg.bar.center, cfg),
            registry.build_names(&cfg.bar.right, cfg),
        ];
        Self {
            islands,
            layouts: [None, None, None],
            body_h: 0.0,
            center_span_w: 0.0,
            center_extra_h: 0.0,
            triggers: HashMap::new(),
            colors: HashMap::new(),
            last_system_updated_ms: i64::MIN,
            alert: None,
            alert_cooldown_until: 0,
        }
    }

    pub fn body_height(&self) -> f32 {
        self.body_h
    }

    pub fn center_span_w(&self) -> f32 {
        self.center_span_w
    }

    pub fn center_extra_h(&self) -> f32 {
        self.center_extra_h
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

    pub fn center_alert_active(&mut self, now_ms: i64, cfg: &OsdConfig) -> bool {
        if !cfg.center_alert.enabled {
            self.alert = None;
            return false;
        }
        if let Some(a) = &self.alert {
            let total = cfg.center_alert.expand_ms
                + cfg.center_alert.hold_ms
                + cfg.center_alert.collapse_ms;
            if now_ms - a.start_ms >= total {
                self.alert = None;
            }
        }
        self.alert.is_some()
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
        let mut measured: [Vec<Option<(String, Size)>>; SIDES] =
            [Vec::new(), Vec::new(), Vec::new()];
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
        let _ = output_w;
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
            let mut rects = Vec::new();
            let mut pill_left_offset = -body_w * 0.5;
            if side == SIDE_CENTER {
                let anchor_idx = entries.iter().position(|(name, _)| {
                    widget_config(cfg, name)
                        .and_then(|v| v.get("anchor"))
                        .and_then(|v| v.as_str())
                        .map(|a| a.eq_ignore_ascii_case("center"))
                        .unwrap_or(false)
                });
                if let Some(ai) = anchor_idx {
                    let n = entries.len();
                    let mut xpos = vec![0.0f32; n];
                    let aw = entries[ai].1.w;
                    xpos[ai] = -aw * 0.5;
                    let mut cursor = -aw * 0.5 - gap;
                    for i in (0..ai).rev() {
                        let w = entries[i].1.w;
                        xpos[i] = cursor - w;
                        cursor -= w + gap;
                    }
                    cursor = aw * 0.5 + gap;
                    for i in (ai + 1)..n {
                        let w = entries[i].1.w;
                        xpos[i] = cursor;
                        cursor += w + gap;
                    }
                    let min_x = (0..n).map(|i| xpos[i]).fold(f32::INFINITY, f32::min);
                    let max_x = (0..n)
                        .map(|i| xpos[i] + entries[i].1.w)
                        .fold(f32::NEG_INFINITY, f32::max);
                    let pill_left = min_x - pad_x;
                    let pill_right = max_x + pad_x;
                    let aw_total = (pill_right - pill_left).ceil();
                    for (i, (name, sz)) in entries.iter().enumerate() {
                        rects.push((
                            name.clone(),
                            Rect::new(
                                xpos[i] - pill_left,
                                pad_y + (max_h - sz.h) / 2.0,
                                sz.w,
                                sz.h,
                            ),
                        ));
                    }
                    let mut sl = SideLayout {
                        widgets: rects,
                        content_w,
                        content_h: max_h,
                        body_w: aw_total,
                        body_h,
                        pill_left_offset: pill_left,
                    };
                    sl.pill_left_offset = pill_left;
                    self.layouts[side] = Some(sl);
                    continue;
                }
            }
            let mut x = pad_x;
            for (name, sz) in &entries {
                rects.push((
                    name.clone(),
                    Rect::new(x, pad_y + (max_h - sz.h) / 2.0, sz.w, sz.h),
                ));
                x += sz.w + gap;
            }
            if side != SIDE_CENTER {
                pill_left_offset = 0.0;
            }
            self.layouts[side] = Some(SideLayout {
                widgets: rects,
                content_w,
                content_h: max_h,
                body_w,
                body_h,
                pill_left_offset,
            });
        }
        let ca = &cfg.center_alert;
        let (left_ext, right_ext) = self.layouts[SIDE_CENTER]
            .as_ref()
            .map(|l| (l.pill_left_offset, l.pill_left_offset + l.body_w))
            .unwrap_or((0.0, 0.0));
        if ca.enabled {
            let max_half = (cfg.px(ca.max_width) * 0.5)
                .max(left_ext.abs())
                .max(right_ext.abs());
            self.center_span_w = (max_half * 2.0).ceil();
            let expanded_h = (body_h * ca.scale + cfg.px(ca.height_extra)).max(body_h);
            self.center_extra_h = (expanded_h - body_h).max(0.0);
        } else {
            let max_half = left_ext.abs().max(right_ext.abs());
            self.center_span_w = (max_half * 2.0).ceil();
            self.center_extra_h = 0.0;
        }
    }

    /// Content-generator semantics for built-in widgets:
    ///  - danger level -> red text color (continuous state)
    ///  - sudden rise / notable change -> trigger center alert (discrete event)
    pub fn detect_triggers(&mut self, cfg: &OsdConfig, state: &RuntimeState, now_ms: i64) {
        let sys = &state.system;
        if !sys.is_fresh(now_ms) || sys.updated_ms == self.last_system_updated_ms {
            return;
        }
        self.last_system_updated_ms = sys.updated_ms;
        let danger = cfg.center_alert.danger_color;
        let active_names: Vec<String> = self
            .islands
            .iter()
            .flatten()
            .map(|w| w.name().split(':').next().unwrap_or("").to_string())
            .collect();
        for name in active_names {
            let kind = name.as_str();
            if !matches!(kind, "cpu" | "memory" | "temperature" | "battery" | "network" | "volume") {
                continue;
            }
            let wcfg = widget_config(cfg, kind).cloned().unwrap_or(Value::Null);
            let acfg = wcfg.get("alert").cloned().unwrap_or(Value::Null);
            let ac = Some(&acfg);
            let st = self.triggers.entry(kind.to_string()).or_default();
            let mut is_danger = false;
            let mut emit = false;
            let mut cooldown_ms = val_i64(ac, "cooldown_ms", default_cooldown(kind)).clamp(100, 60000);
            match kind {
                "cpu" | "memory" | "temperature" => {
                    let (available, value) = match kind {
                        "cpu" => (sys.cpu_available, sys.cpu_percent),
                        "memory" => (sys.memory_available, sys.memory_percent),
                        _ => (sys.temperature_available, sys.temperature_c),
                    };
                    if available {
                        let high_th = val_f32(ac, "high", default_high(kind));
                        let delta = val_f32(ac, "delta", default_delta(kind)).max(0.1);
                        is_danger = value >= high_th;
                        if now_ms >= st.cooldown_until {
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
                                    emit = true;
                                }
                                st.baseline = Some(base * 0.85 + value * 0.15);
                                st.last_scalar = Some(value);
                            }
                        } else {
                            st.baseline = Some(
                                st.baseline
                                    .map(|b| b * 0.85 + value * 0.15)
                                    .unwrap_or(value),
                            );
                            st.last_scalar = Some(value);
                        }
                    }
                }
                "battery" => {
                    if sys.battery_available {
                        let status = sys.battery_status.to_ascii_lowercase();
                        let charging = status.contains("charging") || status.contains("full");
                        let low_th = val_f32(ac, "low", 15.0);
                        is_danger = sys.battery_percent <= low_th;
                        if now_ms >= st.cooldown_until {
                            if !st.initialized {
                                st.last_bool = Some(charging);
                                st.last_scalar = Some(sys.battery_percent);
                                st.initialized = true;
                            } else {
                                let changed = st.last_bool.map(|b| b != charging).unwrap_or(false);
                                let crossed_low = sys.battery_percent <= low_th
                                    && st.last_scalar.map(|p| p > low_th).unwrap_or(false);
                                if changed || crossed_low {
                                    emit = true;
                                    cooldown_ms = cooldown_ms.max(1500);
                                }
                                st.last_bool = Some(charging);
                                st.last_scalar = Some(sys.battery_percent);
                            }
                        }
                    }
                }
                "network" => {
                    if sys.network_available {
                        let connected = sys.network_connected;
                        let kind_str = format!("{}:{}", sys.network_kind, sys.network_interface);
                        is_danger = !connected;
                        if now_ms >= st.cooldown_until {
                            if !st.initialized {
                                st.last_bool = Some(connected);
                                st.last_kind = Some(kind_str);
                                st.initialized = true;
                            } else {
                                let changed = st.last_bool.map(|b| b != connected).unwrap_or(false)
                                    || st.last_kind.as_deref() != Some(kind_str.as_str());
                                if changed {
                                    emit = true;
                                }
                                st.last_bool = Some(connected);
                                st.last_kind = Some(kind_str);
                            }
                        }
                    }
                }
                "volume" => {
                    if sys.volume_available {
                        let pct = sys.volume_percent + if sys.volume_muted { 1000.0 } else { 0.0 };
                        if now_ms >= st.cooldown_until {
                            if !st.initialized {
                                st.last_scalar = Some(pct);
                                st.initialized = true;
                            } else {
                                let prev = st.last_scalar.unwrap_or(pct);
                                if (pct - prev).abs() >= 2.0 {
                                    emit = true;
                                    cooldown_ms = cooldown_ms.min(350);
                                    st.last_scalar = Some(pct);
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
            self.colors.insert(
                kind.to_string(),
                if is_danger { Some(danger) } else { None },
            );
            if emit {
                st.cooldown_until = now_ms + cooldown_ms;
                if let Some(text) = self.widget_text(kind) {
                    let alert_color = if is_danger {
                        danger
                    } else {
                        cfg.bar.text_color
                    };
                    self.trigger_alert(cfg, text, alert_color, now_ms);
                }
            }
        }
    }

    pub fn trigger_alert_name(
        &mut self,
        cfg: &OsdConfig,
        name: &str,
        now_ms: i64,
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
        let Some(text) = self.widget_text(name) else {
            return false;
        };
        let color = self
            .colors
            .get(name)
            .and_then(|c| *c)
            .unwrap_or(cfg.center_alert.danger_color);
        self.alert_cooldown_until = 0;
        self.trigger_alert(cfg, text, color, now_ms)
    }

    fn widget_text(&self, name: &str) -> Option<String> {
        for w in self.islands.iter().flatten() {
            let n = w.name().split(':').next().unwrap_or("");
            if n == name {
                if let Some(t) = w.display_text() {
                    if !t.trim().is_empty() {
                        return Some(t);
                    }
                }
            }
        }
        None
    }

    fn trigger_alert(&mut self, cfg: &OsdConfig, text: String, color: Rgba, now_ms: i64) -> bool {
        if !cfg.center_alert.enabled || text.trim().is_empty() {
            return false;
        }
        if now_ms < self.alert_cooldown_until {
            return false;
        }
        self.alert = Some(CenterAlert {
            text,
            color,
            start_ms: now_ms,
        });
        self.alert_cooldown_until = now_ms + cfg.center_alert.cooldown_ms.max(0);
        true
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
        body_x: f32,
        body_y: f32,
    ) {
        canvas.clear();
        let Some(layout) = self.layouts[side].clone() else {
            return;
        };
        let radius = cfg.px(cfg.bar.radius);
        if side == SIDE_CENTER {
            self.render_center(
                canvas, cfg, state, icons, text, now_ms, body_x, body_y, &layout, radius,
            );
            return;
        }
        let bw = layout.body_w;
        let bh = layout.body_h;
        let radius = radius.min(bw / 2.0).min(bh / 2.0);
        draw_island_base(canvas, cfg, body_x, body_y, bw, bh, radius);
        let border_w = cfg.px(cfg.bar.border_width);
        if border_w > 0.0 {
            canvas.stroke_round_rect(
                body_x + border_w / 2.0,
                body_y + border_w / 2.0,
                (bw - border_w).max(1.0),
                (bh - border_w).max(0.0).max(1.0),
                (radius - border_w / 2.0).max(0.0),
                cfg.bar.border.with_alpha(cfg.bar.border.a * cfg.bar.opacity),
                border_w,
            );
        }
        let mut denv = DrawEnv {
            cfg,
            state,
            icons,
            text,
            now_ms,
        };
        for (idx, (name, rect)) in layout.widgets.iter().enumerate() {
            if let Some(w) = self.islands[side].get_mut(idx) {
                let c = self.colors.get(name.split(':').next().unwrap_or(name)).copied().flatten();
                w.set_state_color(c);
                w.draw(
                    &mut denv,
                    canvas,
                    Rect::new(body_x + rect.x, body_y + rect.y, rect.w, rect.h),
                );
            }
        }
        drop(denv);
        if cfg.bar.text_edge_fade {
            apply_content_edge_fade(canvas, cfg, body_x, body_y, bw, bh, radius);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_center(
        &mut self,
        canvas: &mut Canvas,
        cfg: &OsdConfig,
        state: &RuntimeState,
        icons: &mut IconStore,
        text: &mut TextEngine,
        now_ms: i64,
        body_x: f32,
        body_y: f32,
        layout: &SideLayout,
        radius: f32,
    ) {
        let ca = &cfg.center_alert;
        let body_h = layout.body_h;
        let extra_h = self.center_extra_h;
        let center_x = body_x + self.center_span_w * 0.5;
        let center_y = body_y + (body_h + extra_h) * 0.5;
        let normal_w = layout.body_w;
        let mut target_text: Option<(String, Rgba, f32)> = None;
        if let Some(alert) = &self.alert {
            let elapsed = (now_ms - alert.start_ms).max(0);
            let exp = if ca.expand_ms > 0 {
                (elapsed as f32 / ca.expand_ms as f32).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let col = if elapsed > ca.expand_ms + ca.hold_ms && ca.collapse_ms > 0 {
                ((elapsed - ca.expand_ms - ca.hold_ms) as f32 / ca.collapse_ms as f32)
                    .clamp(0.0, 1.0)
            } else {
                0.0
            };
            let ease_out = cubic_bezier(exp, ca.expand_curve).clamp(0.0, 1.0);
            let ease_in = cubic_bezier(col, ca.collapse_curve).clamp(0.0, 1.0);
            let open = (ease_out * (1.0 - ease_in)).clamp(0.0, 1.0);
            if open > 0.001 {
                target_text = Some((alert.text.clone(), alert.color, open));
            }
        }
        let base_font = cfg.px(cfg.bar.font_size);
        let alert_font_final = base_font * ca.scale;
        let normal_left = layout.pill_left_offset;
        let normal_right = normal_left + normal_w;
        let (pill_left, pill_w, pill_h) = if let Some((t, _, o)) = &target_text {
            let (tw, _) = text.measure(t, alert_font_final, WEIGHT_SEMIBOLD, &cfg.font_family, None);
            let base_w = (tw + 2.0 * cfg.px(ca.padding_x)).max(normal_w + cfg.px(16.0));
            let target_w = (base_w * ca.scale)
                .min(cfg.px(ca.max_width).max(normal_w + cfg.px(16.0)))
                .max(normal_w);
            let target_h = (body_h * ca.scale + cfg.px(ca.height_extra)).max(body_h);
            let target_left = -target_w * 0.5;
            let target_right = target_w * 0.5;
            let left = normal_left + (target_left - normal_left) * o;
            let right = normal_right + (target_right - normal_right) * o;
            (
                left,
                (right - left).max(1.0),
                target_h - (target_h - body_h) * (1.0 - o),
            )
        } else {
            (normal_left, normal_w, body_h)
        };
        let pill_x = center_x + pill_left;
        let pill_y = center_y - pill_h * 0.5;
        let r = radius.min(pill_w / 2.0).min(pill_h / 2.0);
        draw_island_base(canvas, cfg, pill_x, pill_y, pill_w, pill_h, r);
        let border_w = cfg.px(cfg.bar.border_width);
        if border_w > 0.0 {
            canvas.stroke_round_rect(
                pill_x + border_w / 2.0,
                pill_y + border_w / 2.0,
                (pill_w - border_w).max(1.0),
                (pill_h - border_w).max(1.0),
                (r - border_w / 2.0).max(0.0),
                cfg.bar.border.with_alpha(cfg.bar.border.a * cfg.bar.opacity),
                border_w,
            );
        }
        if let Some((alert_text, alert_color, open)) = target_text {
            let size = base_font * (1.0 + (ca.scale - 1.0) * open);
            let (tw, th) = text.measure(&alert_text, size, WEIGHT_SEMIBOLD, &cfg.font_family, None);
            let mut color = alert_color;
            color.a *= open;
            text.draw(
                canvas,
                &alert_text,
                center_x - tw * 0.5,
                center_y - th * 0.5,
                size,
                WEIGHT_SEMIBOLD,
                &cfg.font_family,
                color,
                None,
            );
            if cfg.bar.text_edge_fade {
                apply_content_edge_fade(canvas, cfg, pill_x, pill_y, pill_w, pill_h, r);
            }
            return;
        }
        let origin_x = center_x + normal_left;
        let origin_y = center_y - body_h * 0.5;
        let mut denv = DrawEnv {
            cfg,
            state,
            icons,
            text,
            now_ms,
        };
        for (idx, (name, rect)) in layout.widgets.iter().enumerate() {
            if let Some(w) = self.islands[SIDE_CENTER].get_mut(idx) {
                let c = self.colors.get(name.split(':').next().unwrap_or(name)).copied().flatten();
                w.set_state_color(c);
                w.draw(
                    &mut denv,
                    canvas,
                    Rect::new(origin_x + rect.x, origin_y + rect.y, rect.w, rect.h),
                );
            }
        }
        drop(denv);
        if cfg.bar.text_edge_fade {
            apply_content_edge_fade(canvas, cfg, pill_x, pill_y, pill_w, pill_h, r);
        }
    }
}

fn cubic_bezier(x: f32, p: [f32; 4]) -> f32 {
    let x = x.clamp(0.0, 1.0);
    let (x1, y1, x2, y2) = (p[0].clamp(0.0, 1.0), p[1], p[2].clamp(0.0, 1.0), p[3]);
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let bx = |s: f32| 3.0 * (1.0 - s) * (1.0 - s) * s * x1
        + 3.0 * (1.0 - s) * s * s * x2
        + s * s * s;
    let dbx = |s: f32| {
        3.0 * (1.0 - s) * (1.0 - s) * x1
            + 6.0 * (1.0 - s) * s * (x2 - x1)
            + 3.0 * s * s * (1.0 - x2)
    };
    let mut lo = 0.0f32;
    let mut hi = 1.0f32;
    let mut s = x;
    for _ in 0..10 {
        let f = bx(s) - x;
        if f.abs() < 1e-4 {
            break;
        }
        if f > 0.0 {
            hi = s;
        } else {
            lo = s;
        }
        let d = dbx(s);
        let next = if d.abs() > 1e-5 { s - f / d } else { (lo + hi) * 0.5 };
        s = if next > lo && next < hi { next } else { (lo + hi) * 0.5 };
    }
    let by = 3.0 * (1.0 - s) * (1.0 - s) * s * y1
        + 3.0 * (1.0 - s) * s * s * y2
        + s * s * s;
    by.clamp(0.0, 1.0)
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

fn apply_content_edge_fade(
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
    let feather = cfg.px(cfg.bar.edge_feather).max(0.001);
    let min_alpha = cfg.bar.text_edge_min_alpha.clamp(0.0, 1.0);
    let men_on = cfg.bar.meniscus_enabled;
    let men_h = cfg.px(cfg.bar.meniscus_height).max(0.0);
    let men_s = cfg.px(cfg.bar.meniscus_strength).max(0.0);
    let data = canvas.pixmap.data_mut();
    for py in 0..ph {
        let ly = (py as f32 + 0.5) / scale;
        let extra = if men_on && by < 0.0 && men_h > 0.0 && ly >= 0.0 && ly < men_h {
            let t = 1.0 - ly / men_h;
            men_s * t * t
        } else {
            0.0
        };
        for px in 0..pw {
            let lx = (px as f32 + 0.5) / scale;
            let sd = sd_round_rect(lx, ly, bx, by, bw, bh, radius) - extra;
            if sd >= 0.0 {
                continue;
            }
            // Only fade content near the feathered edge (inside, 0..feather px).
            let edge_mask = (min_alpha + (1.0 - min_alpha) * smoothstep01((-sd / feather).clamp(0.0, 1.0))).clamp(0.0, 1.0);
            if edge_mask >= 0.999 {
                continue;
            }
            let idx = ((py as u32 * pw as u32) + px as u32) as usize * 4;
            if idx + 3 >= data.len() {
                continue;
            }
            for k in 0..4 {
                data[idx + k] = (data[idx + k] as f32 * edge_mask).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}
