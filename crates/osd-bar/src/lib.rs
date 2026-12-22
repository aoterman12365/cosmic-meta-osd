use osd_core::config::{parse_color, OsdConfig, Rgba};
use osd_core::render::{Canvas, Rect, Size};
use osd_core::runtime::RuntimeState;
use osd_core::{BarItem, TextEngine, WidgetRegistry, WEIGHT_SEMIBOLD};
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
    pub pill_left_offset: f32,
}

#[derive(Clone)]
struct ResolvedItem {
    id: String,
    text: String,
    font: String,
    font_size: f32,
    weight: u16,
    color: Rgba,
    align: String,
    slots: u32,
    anchor_center: bool,
    beat: u64,
    island: usize,
    order: i64,
    x_rank: i64,
}

#[derive(Clone)]
struct AlertEntry {
    id: String,
    text: String,
    font: String,
    font_size: f32,
    weight: u16,
    color: Rgba,
    event_ms: i64,
    x_rank: i64,
}

struct CenterAlertGroup {
    entries: Vec<AlertEntry>,
    start_ms: i64,
    last_event_ms: i64,
    collapse_since: Option<i64>,
}

pub struct BarModel {
    items: [Vec<ResolvedItem>; SIDES],
    layouts: [Option<SideLayout>; SIDES],
    body_h: f32,
    center_span_w: f32,
    center_extra_h: f32,
    last_beats: HashMap<String, u64>,
    alert: Option<CenterAlertGroup>,
    last_tick_sec: i64,
}

impl BarModel {
    pub fn build(_registry: &WidgetRegistry, _cfg: &OsdConfig) -> Self {
        Self {
            items: [Vec::new(), Vec::new(), Vec::new()],
            layouts: [None, None, None],
            body_h: 0.0,
            center_span_w: 0.0,
            center_extra_h: 0.0,
            last_beats: HashMap::new(),
            alert: None,
            last_tick_sec: -1,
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
        Some(1000)
    }

    /// Generic periodic tick: refreshes time-dependent content once per second.
    pub fn tick_widgets(&mut self, now_ms: i64) -> bool {
        let sec = now_ms / 1000;
        if sec != self.last_tick_sec {
            self.last_tick_sec = sec;
            true
        } else {
            false
        }
    }

    pub fn center_alert_active(&mut self, now_ms: i64, cfg: &OsdConfig) -> bool {
        if !cfg.center_alert.enabled {
            self.alert = None;
            return false;
        }
        let ca = &cfg.center_alert;
        if let Some(group) = self.alert.as_mut() {
            if group.collapse_since.is_none() && now_ms >= group.last_event_ms + ca.hold_ms {
                group.collapse_since = Some(now_ms);
            }
            if let Some(t) = group.collapse_since {
                if now_ms - t >= ca.collapse_ms.max(1) {
                    self.alert = None;
                    return false;
                }
            }
        }
        self.alert.is_some()
    }

    pub fn trigger_alert_name(&mut self, cfg: &OsdConfig, name: &str, now_ms: i64) -> bool {
        if !cfg.center_alert.enabled {
            return false;
        }
        let lower = name.trim().to_ascii_lowercase();
        let name: &str = match lower.as_str() {
            "temp" => "temperature",
            "mem" | "ram" => "memory",
            "bat" => "battery",
            "net" | "wifi" => "network",
            "vol" => "volume",
            other => other,
        };
        let mut found: Option<ResolvedItem> = None;
        let mut rank = 0i64;
        for side in 0..SIDES {
            for it in &self.items[side] {
                if it.id == name {
                    found = Some(it.clone());
                    break;
                }
                rank += 1;
            }
            if found.is_some() { break; }
        }
        let Some(it) = found else { return false; };
        let entry = AlertEntry {
            id: it.id.clone(),
            text: it.text.clone(),
            font: it.font.clone(),
            font_size: it.font_size,
            weight: it.weight,
            color: it.color,
            event_ms: now_ms,
            x_rank: rank,
        };
        if self.alert.is_none() {
            self.alert = Some(CenterAlertGroup {
                entries: Vec::new(),
                start_ms: now_ms,
                last_event_ms: now_ms,
                collapse_since: None,
            });
        }
        if let Some(g) = self.alert.as_mut() {
            g.entries.push(entry);
            g.entries.sort_by_key(|e| (e.event_ms, e.x_rank));
            g.last_event_ms = now_ms;
            g.collapse_since = None;
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_items(
        &mut self,
        items: &[BarItem],
        cfg: &OsdConfig,
        _state: &RuntimeState,
        text: &mut TextEngine,
        now_ms: i64,
        _output_w: f32,
    ) {
        let mut resolved: Vec<ResolvedItem> = Vec::new();
        for item in items {
            if !item.visible || item.text.trim().is_empty() {
                continue;
            }
            let font = item.font.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| cfg.font_family.clone());
            let fs_cfg = item.font_size.unwrap_or(cfg.bar.font_size);
            let font_size = cfg.px(fs_cfg);
            let weight = item.weight.unwrap_or(WEIGHT_SEMIBOLD);
            let color = item
                .color
                .as_deref()
                .and_then(parse_color)
                .unwrap_or(cfg.bar.text_color);
            let align = item.align.clone().unwrap_or_else(|| "left".into());
            let island = match item.island.as_deref().unwrap_or("right") {
                "left" => SIDE_LEFT,
                "center" => SIDE_CENTER,
                _ => SIDE_RIGHT,
            };
            resolved.push(ResolvedItem {
                id: item.id.clone(),
                text: item.text.clone(),
                font,
                font_size,
                weight,
                color,
                align,
                slots: item.slots.unwrap_or(0),
                anchor_center: item.anchor_center,
                beat: item.beat,
                island,
                order: item.order.unwrap_or(0),
                x_rank: item.x_rank,
            });
        }
        resolved.sort_by_key(|i| (i.island, i.order, i.x_rank, i.id.clone()));
        for side in 0..SIDES {
            self.items[side] = resolved
                .iter()
                .filter(|i| i.island == side)
                .cloned()
                .collect();
        }

        let pad_x = cfg.px(cfg.bar.padding_x);
        let pad_y = cfg.px(cfg.bar.padding_y);
        let gap = cfg.px(cfg.bar.gap);

        // Measure all items.
        let mut measured: [Vec<(String, Size)>; SIDES] = [Vec::new(), Vec::new(), Vec::new()];
        let mut max_h = 0.0f32;
        for side in 0..SIDES {
            for it in &self.items[side] {
                let (tw, th) = text.measure(&it.text, it.font_size, it.weight, &it.font, None);
                let slot_w = if it.slots > 0 {
                    let template = "0".repeat(it.slots as usize);
                    let (sw, _) = text.measure(&template, it.font_size, it.weight, &it.font, None);
                    sw
                } else {
                    0.0
                };
                let w = tw.max(slot_w);
                max_h = max_h.max(th);
                measured[side].push((it.id.clone(), Size::new(w, th)));
            }
        }
        let body_h = if max_h > 0.0 {
            (max_h + 2.0 * pad_y).ceil()
        } else {
            0.0
        };
        self.body_h = body_h;

        // Build layouts.
        for side in 0..SIDES {
            let entries = &measured[side];
            if entries.is_empty() || body_h <= 0.0 {
                self.layouts[side] = None;
                continue;
            }
            let content_w: f32 = entries.iter().map(|(_, s)| s.w).sum::<f32>()
                + gap * entries.len().saturating_sub(1) as f32;
            let normal_w = (content_w + 2.0 * pad_x).ceil();
            let mut rects: Vec<(String, Rect)> = Vec::new();
            let mut pill_left_offset = if side == SIDE_CENTER { -normal_w * 0.5 } else { 0.0 };
            let anchor_idx = if side == SIDE_CENTER {
                self.items[side].iter().position(|i| i.anchor_center)
            } else {
                None
            };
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
                for (i, (id, sz)) in entries.iter().enumerate() {
                    rects.push((
                        id.clone(),
                        Rect::new(
                            xpos[i] - pill_left,
                            pad_y + (max_h - sz.h) / 2.0,
                            sz.w,
                            sz.h,
                        ),
                    ));
                }
                pill_left_offset = pill_left;
                self.layouts[side] = Some(SideLayout {
                    widgets: rects,
                    content_w,
                    content_h: max_h,
                    body_w: (pill_right - pill_left).ceil(),
                    body_h,
                    pill_left_offset,
                });
                continue;
            }
            let mut x = pad_x;
            for (id, sz) in entries.iter() {
                rects.push((
                    id.clone(),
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
                body_w: normal_w,
                body_h,
                pill_left_offset,
            });
        }

        // Compute center span / extra height for the alert expansion.
        let ca = &cfg.center_alert;
        let (left_ext, right_ext) = self.layouts[SIDE_CENTER]
            .as_ref()
            .map(|l| (l.pill_left_offset, l.pill_left_offset + l.body_w))
            .unwrap_or((0.0, 0.0));
        let center_by = cfg.bar.anchor_y - body_h * 0.5;
        let center_cx = if center_by < 0.0 {
            let cv = &cfg.bar.capsule_curves.center;
            if cv.enabled {
                (cfg.px(cv.curve_x) - cfg.px(cv.origin_x)).max(0.0)
            } else { 0.0 }
        } else { 0.0 };
        if ca.enabled {
            let max_half = (cfg.px(ca.max_width) * 0.5 + center_cx)
                .max(left_ext.abs() + center_cx)
                .max(right_ext.abs() + center_cx);
            self.center_span_w = (max_half * 2.0).ceil();
            let expanded_h = (body_h * ca.scale + cfg.px(ca.height_extra)).max(body_h);
            self.center_extra_h = (expanded_h - body_h).max(0.0);
        } else {
            self.center_span_w = ((left_ext.abs().max(right_ext.abs()) + center_cx) * 2.0).ceil();
            self.center_extra_h = 0.0;
        }

        // Detect beat changes -> center alert group, sorted by (event time, position).
        let mut rank = 0i64;
        let mut item_rank: HashMap<String, i64> = HashMap::new();
        for side in 0..SIDES {
            if let Some(layout) = &self.layouts[side] {
                for (id, _) in &layout.widgets {
                    item_rank.insert(id.clone(), rank);
                    rank += 1;
                }
            }
        }
        let mut new_events: Vec<AlertEntry> = Vec::new();
        let mut seen_ids: HashMap<String, u64> = HashMap::new();
        for side in 0..SIDES {
            for it in &self.items[side] {
                seen_ids.insert(it.id.clone(), it.beat);
                if it.beat == 0 {
                    continue;
                }
                if let Some(prev) = self.last_beats.get(&it.id) {
                    if it.beat > *prev {
                        new_events.push(AlertEntry {
                            id: it.id.clone(),
                            text: it.text.clone(),
                            font: it.font.clone(),
                            font_size: it.font_size,
                            weight: it.weight,
                            color: it.color,
                            event_ms: now_ms,
                            x_rank: *item_rank.get(&it.id).unwrap_or(&i64::MAX),
                        });
                    }
                }
            }
        }
        // Preserve counters for items temporarily absent? Keep only currently seen for simplicity.
        self.last_beats = seen_ids;
        if !new_events.is_empty() && ca.enabled {
            new_events.sort_by_key(|e| (e.event_ms, e.x_rank));
            if self.alert.is_none() {
                self.alert = Some(CenterAlertGroup {
                    entries: Vec::new(),
                    start_ms: now_ms,
                    last_event_ms: now_ms,
                    collapse_since: None,
                });
            }
            if let Some(group) = self.alert.as_mut() {
                // Default alert font for network glyph etc uses its own font.
                group.entries.extend(new_events);
                group.entries.sort_by_key(|e| (e.event_ms, e.x_rank));
                group.last_event_ms = now_ms;
                group.collapse_since = None;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_island(
        &mut self,
        side: usize,
        canvas: &mut Canvas,
        cfg: &OsdConfig,
        _state: &RuntimeState,
        _icons: &mut osd_core::IconStore,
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
            self.render_center(canvas, cfg, text, now_ms, body_x, body_y, &layout, radius);
            return;
        }
        let bw = layout.body_w;
        let bh = layout.body_h;
        let radius = radius.min(bw / 2.0).min(bh / 2.0);
        draw_island_base(canvas, cfg, side, body_x, body_y, bw, bh, radius);
        let border_w = cfg.px(cfg.bar.border_width);
        if border_w > 0.0 {
            canvas.stroke_round_rect(
                body_x + border_w / 2.0,
                body_y + border_w / 2.0,
                (bw - border_w).max(1.0),
                (bh - border_w).max(1.0),
                (radius - border_w / 2.0).max(0.0),
                cfg.bar.border.with_alpha(cfg.bar.border.a * cfg.bar.opacity),
                border_w,
            );
        }
        for (idx, it) in self.items[side].iter().enumerate() {
            if let Some((_, rect)) = layout.widgets.get(idx) {
                draw_item(
                    text,
                    canvas,
                    it,
                    Rect::new(body_x + rect.x, body_y + rect.y, rect.w, rect.h),
                    it.font_size,
                    1.0,
                );
            }
        }
        if cfg.bar.text_edge_fade {
            apply_content_edge_fade(canvas, cfg, side, body_x, body_y, bw, bh, radius);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_center(
        &mut self,
        canvas: &mut Canvas,
        cfg: &OsdConfig,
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
        let normal_left = layout.pill_left_offset;
        let normal_right = normal_left + normal_w;

        let mut open = 0.0f32;
        let mut entries: Vec<AlertEntry> = Vec::new();
        if let Some(group) = &self.alert {
            let exp_t = if ca.expand_ms > 0 {
                ((now_ms - group.start_ms).max(0) as f32 / ca.expand_ms as f32).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let col_t = group
                .collapse_since
                .map(|t| ((now_ms - t).max(0) as f32 / ca.collapse_ms.max(1) as f32).clamp(0.0, 1.0))
                .unwrap_or(0.0);
            let expand = cubic_bezier(exp_t, ca.expand_curve).clamp(0.0, 1.0);
            let collapse = cubic_bezier(col_t, ca.collapse_curve).clamp(0.0, 1.0);
            open = (expand * (1.0 - collapse)).clamp(0.0, 1.0);
            if open > 0.001 {
                entries = group.entries.clone();
            }
        }

        // Compute alert content width at final scaled font.
        let gap = cfg.px(cfg.bar.font_size) * 1.15;
        let mut content_w = 0.0f32;
        for (i, e) in entries.iter().enumerate() {
            let size = e.font_size * ca.scale;
            let (tw, _) = text.measure(&e.text, size, e.weight, &e.font, None);
            content_w += tw;
            if i > 0 {
                content_w += gap;
            }
        }
        let target_w = ((content_w + 2.0 * cfg.px(ca.padding_x)).max(normal_w + cfg.px(16.0)))
            .min(cfg.px(ca.max_width).max(normal_w + cfg.px(16.0)))
            .max(normal_w);
        let target_h = (body_h * ca.scale + cfg.px(ca.height_extra)).max(body_h);

        let (pill_left, pill_w, pill_h) = if !entries.is_empty() {
            let target_left = -target_w * 0.5;
            let target_right = target_w * 0.5;
            let left = normal_left + (target_left - normal_left) * open;
            let right = normal_right + (target_right - normal_right) * open;
            (
                left,
                (right - left).max(1.0),
                target_h - (target_h - body_h) * (1.0 - open),
            )
        } else {
            (normal_left, normal_w, body_h)
        };
        let pill_x = center_x + pill_left;
        let pill_y = center_y - pill_h * 0.5;
        let r = radius.min(pill_w / 2.0).min(pill_h / 2.0);
        draw_island_base(canvas, cfg, SIDE_CENTER, pill_x, pill_y, pill_w, pill_h, r);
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
        if !entries.is_empty() {
            let mut sizes: Vec<(f32, f32, f32)> = Vec::new(); // size, width, height
            let mut total_w = 0.0f32;
            for (i, e) in entries.iter().enumerate() {
                let size = e.font_size * (1.0 + (ca.scale - 1.0) * open);
                let (tw, th) = text.measure(&e.text, size, e.weight, &e.font, None);
                total_w += tw;
                if i > 0 {
                    total_w += gap;
                }
                sizes.push((size, tw, th));
            }
            let start_x = center_x - total_w * 0.5;
            let mut x = start_x;
            for (e, (size, tw, th)) in entries.iter().zip(sizes.iter()) {
                let _ = tw;
                let mut color = e.color;
                color.a *= open;
                text.draw(
                    canvas,
                    &e.text,
                    x,
                    center_y - th * 0.5,
                    *size,
                    e.weight,
                    &e.font,
                    color,
                    None,
                );
                x += tw + gap;
            }
            if cfg.bar.text_edge_fade {
                apply_content_edge_fade(canvas, cfg, SIDE_CENTER, pill_x, pill_y, pill_w, pill_h, r);
            }
            return;
        }
        let origin_x = center_x + normal_left;
        let origin_y = center_y - body_h * 0.5;
        for (idx, it) in self.items[SIDE_CENTER].iter().enumerate() {
            if let Some((_, rect)) = layout.widgets.get(idx) {
                draw_item(
                    text,
                    canvas,
                    it,
                    Rect::new(origin_x + rect.x, origin_y + rect.y, rect.w, rect.h),
                    it.font_size,
                    1.0,
                );
            }
        }
        if cfg.bar.text_edge_fade {
            apply_content_edge_fade(canvas, cfg, SIDE_CENTER, pill_x, pill_y, pill_w, pill_h, r);
        }
    }
}

fn draw_item(
    text: &mut TextEngine,
    canvas: &mut Canvas,
    it: &ResolvedItem,
    rect: Rect,
    size: f32,
    alpha: f32,
) {
    let (tw, th) = text.measure(&it.text, size, it.weight, &it.font, None);
    let x = match it.align.as_str() {
        "right" => rect.x + (rect.w - tw).max(0.0),
        "center" => rect.x + (rect.w - tw).max(0.0) * 0.5,
        _ => rect.x,
    };
    let y = rect.y + (rect.h - th) / 2.0;
    let mut color = it.color;
    color.a *= alpha;
    text.draw(canvas, &it.text, x, y, size, it.weight, &it.font, color, None);
}

fn cubic_bezier(x: f32, p: [f32; 4]) -> f32 {
    let x = x.clamp(0.0, 1.0);
    let (x1, y1, x2, y2) = (p[0].clamp(0.0, 1.0), p[1], p[2].clamp(0.0, 1.0), p[3]);
    if x <= 0.0 { return 0.0; }
    if x >= 1.0 { return 1.0; }
    let bx = |s: f32| 3.0 * (1.0 - s) * (1.0 - s) * s * x1 + 3.0 * (1.0 - s) * s * s * x2 + s * s * s;
    let dbx = |s: f32| 3.0 * (1.0 - s) * (1.0 - s) * x1 + 6.0 * (1.0 - s) * s * (x2 - x1) + 3.0 * s * s * (1.0 - x2);
    let mut lo = 0.0f32;
    let mut hi = 1.0f32;
    let mut s = x;
    for _ in 0..10 {
        let f = bx(s) - x;
        if f.abs() < 1e-4 { break; }
        if f > 0.0 { hi = s; } else { lo = s; }
        let d = dbx(s);
        let next = if d.abs() > 1e-5 { s - f / d } else { (lo + hi) * 0.5 };
        s = if next > lo && next < hi { next } else { (lo + hi) * 0.5 };
    }
    let by = 3.0 * (1.0 - s) * (1.0 - s) * s * y1 + 3.0 * (1.0 - s) * s * s * y2 + s * s * s;
    by.clamp(0.0, 1.0)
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

struct IslandRegion {
    xl: f32,
    xr: f32,
    bx0: f32,
    bx1: f32,
    y0: f32,
    h: f32,
    dx: f32,
    control: [f32; 4],
    c2: bool,
}

fn curve_for(cfg: &OsdConfig, side: usize) -> &osd_core::config::CapsuleCurve {
    match side {
        SIDE_LEFT => &cfg.bar.capsule_curves.left,
        SIDE_CENTER => &cfg.bar.capsule_curves.center,
        _ => &cfg.bar.capsule_curves.right,
    }
}

fn curve_extent(cfg: &OsdConfig, side: usize, by: f32) -> f32 {
    if by >= 0.0 {
        return 0.0;
    }
    let c = curve_for(cfg, side);
    if !c.enabled {
        return 0.0;
    }
    (cfg.px(c.curve_x) - cfg.px(c.origin_x)).max(0.0)
}

fn island_region(cfg: &OsdConfig, side: usize, bx: f32, by: f32, bw: f32, bh: f32) -> Option<IslandRegion> {
    if by >= 0.0 {
        return None;
    }
    let curve = curve_for(cfg, side);
    if !curve.enabled {
        return None;
    }
    let dx = cfg.px(curve.curve_x) - cfg.px(curve.origin_x);
    if dx <= 0.01 {
        return None;
    }
    let h = by + bh;
    if h <= 0.0 {
        return None;
    }
    let y0 = cfg.px(curve.origin_y);
    Some(IslandRegion {
        xl: bx - dx,
        xr: bx + bw + dx,
        bx0: bx,
        bx1: bx + bw,
        y0,
        h,
        dx,
        control: curve.control,
        c2: curve.c2,
    })
}

/// Corner curve local y at distance x_local from its top origin (0..dx).
fn smootherstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn corner_curve_y(r: &IslandRegion, x_local: f32) -> f32 {
    let x_local = x_local.clamp(0.0, r.dx);
    let dy = r.h - r.y0;
    if r.c2 {
        // Quintic C2 (smootherstep) transition: zero slope AND zero curvature
        // where the curve meets both the screen edge and the bottom straight line.
        return r.y0 + dy * smootherstep(x_local / r.dx.max(0.001));
    }
    let p1x = r.control[0] * r.dx;
    let p2x = r.control[2] * r.dx;
    let p3x = r.dx;
    let mut lo = 0.0f32;
    let mut hi = 1.0f32;
    for _ in 0..16 {
        let s = 0.5 * (lo + hi);
        let os = 1.0 - s;
        let x = 3.0 * os * os * s * p1x
            + 3.0 * os * s * s * p2x
            + s * s * s * p3x;
        if x < x_local {
            lo = s;
        } else {
            hi = s;
        }
    }
    let s = 0.5 * (lo + hi);
    let os = 1.0 - s;
    let y = r.y0
        + 3.0 * os * os * s * (r.control[1] * dy)
        + 3.0 * os * s * s * (r.control[3] * dy)
        + s * s * s * dy;
    y
}

fn region_boundary_y(r: &IslandRegion, x: f32) -> Option<f32> {
    if x < r.xl || x > r.xr {
        return None;
    }
    if x < r.bx0 {
        Some(corner_curve_y(r, x - r.xl))
    } else if x <= r.bx1 {
        Some(r.h)
    } else {
        Some(corner_curve_y(r, r.xr - x))
    }
}

fn region_sd(r: &IslandRegion, x: f32, y: f32) -> f32 {
    let dx = if x < r.xl {
        r.xl - x
    } else if x > r.xr {
        x - r.xr
    } else {
        0.0
    };
    if let Some(yb) = region_boundary_y(r, x) {
        let eps = 0.5;
        let slope = if x > r.xl + eps && x < r.xr - eps {
            let y1 = region_boundary_y(r, (x + eps).min(r.xr)).unwrap_or(yb);
            let y0 = region_boundary_y(r, (x - eps).max(r.xl)).unwrap_or(yb);
            (y1 - y0) / ((x + eps).min(r.xr) - (x - eps).max(r.xl)).max(0.001)
        } else {
            0.0
        };
        let dy = (y - yb) / (1.0 + slope * slope).sqrt();
        if dx <= 0.0 {
            return dy;
        }
        if dy > 0.0 {
            return (dx * dx + dy * dy).sqrt();
        }
        return dx;
    }
    let yb = corner_curve_y(r, 0.0);
    let dy = (y - yb).max(0.0);
    (dx * dx + dy * dy).sqrt()
}

fn island_sd(cfg: &OsdConfig, side: usize, region: Option<&IslandRegion>, lx: f32, ly: f32, bx: f32, by: f32, bw: f32, bh: f32, radius: f32) -> f32 {
    if let Some(r) = region {
        region_sd(r, lx, ly)
    } else {
        let _ = (cfg, side);
        sd_round_rect(lx, ly, bx, by, bw, bh, radius)
    }
}

fn draw_island_base(
    canvas: &mut Canvas,
    cfg: &OsdConfig,
    side: usize,
    bx: f32,
    by: f32,
    bw: f32,
    bh: f32,
    radius: f32,
) {
    let scale = canvas.scale;
    let pw = canvas.pixmap.width() as i32;
    let ph = canvas.pixmap.height() as i32;
    if pw <= 0 || ph <= 0 { return; }
    let bg = cfg.bar.background;
    let bg_alpha = (bg.a * cfg.bar.opacity).clamp(0.0, 1.0);
    let shadow_alpha = if cfg.bar.shadow { cfg.bar.shadow_opacity.clamp(0.0, 1.0) } else { 0.0 };
    let spad = cfg.px(cfg.bar.shadow_pad).max(0.5);
    let feather = cfg.px(cfg.bar.edge_feather).max(0.001);
    let min_alpha = cfg.bar.edge_min_alpha.clamp(0.0, 1.0);
    let region = island_region(cfg, side, bx, by, bw, bh);
    let aa = 0.75 / scale;
    let data = canvas.pixmap.data_mut();
    for py in 0..ph {
        let ly = (py as f32 + 0.5) / scale;
        for px in 0..pw {
            let lx = (px as f32 + 0.5) / scale;
            let sd = island_sd(cfg, side, region.as_ref(), lx, ly, bx, by, bw, bh, radius);
            let sd_shadow = island_sd(cfg, side, region.as_ref(), lx, ly - 2.0, bx, by, bw, bh, radius);
            let shadow = if shadow_alpha > 0.0 {
                shadow_alpha * (1.0 - smoothstep01((sd_shadow / spad).clamp(0.0, 1.0)))
            } else { 0.0 };
            let inside = 1.0 - smoothstep01(((sd + aa) / (2.0 * aa)).clamp(0.0, 1.0));
            let edge_mask = smoothstep01((-sd / feather).clamp(0.0, 1.0));
            let a_bg = bg_alpha * inside * (min_alpha + (1.0 - min_alpha) * edge_mask);
            let out_a = a_bg + shadow * (1.0 - a_bg);
            if out_a <= 0.0005 { continue; }
            let idx = ((py as u32 * pw as u32) + px as u32) as usize * 4;
            data[idx] = (bg.r * a_bg * 255.0).round().clamp(0.0, 255.0) as u8;
            data[idx + 1] = (bg.g * a_bg * 255.0).round().clamp(0.0, 255.0) as u8;
            data[idx + 2] = (bg.b * a_bg * 255.0).round().clamp(0.0, 255.0) as u8;
            data[idx + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
}

fn apply_content_edge_fade(
    canvas: &mut Canvas,
    cfg: &OsdConfig,
    side: usize,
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
    let region = island_region(cfg, side, bx, by, bw, bh);
    let data = canvas.pixmap.data_mut();
    for py in 0..ph {
        let ly = (py as f32 + 0.5) / scale;
        for px in 0..pw {
            let lx = (px as f32 + 0.5) / scale;
            let sd = island_sd(cfg, side, region.as_ref(), lx, ly, bx, by, bw, bh, radius);
            if sd >= 0.0 { continue; }
            let edge_mask = (min_alpha + (1.0 - min_alpha) * smoothstep01((-sd / feather).clamp(0.0, 1.0))).clamp(0.0, 1.0);
            if edge_mask >= 0.999 { continue; }
            let idx = ((py as u32 * pw as u32) + px as u32) as usize * 4;
            if idx + 3 >= data.len() { continue; }
            for k in 0..4 {
                data[idx + k] = (data[idx + k] as f32 * edge_mask).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}
