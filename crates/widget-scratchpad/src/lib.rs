use osd_core::config::{val_bool, val_f32, val_i64, val_str};
use osd_core::render::{Canvas, Rect, Size, RENDER_SCALE};
use osd_core::{
    DrawEnv, MeasureEnv, Widget, WEIGHT_NORMAL, WEIGHT_SEMIBOLD,
};
use serde_json::Value;

pub struct ScratchpadWidget {
    label: String,
    show_titles: bool,
    max_items: usize,
    title_max_width: f32,
    label_font_size: f32,
    title_font_size: f32,
}

impl ScratchpadWidget {
    pub fn new() -> Self {
        Self {
            label: "Scratch".into(),
            show_titles: true,
            max_items: 3,
            title_max_width: 100.0,
            label_font_size: 11.0,
            title_font_size: 12.0,
        }
    }
}

impl Default for ScratchpadWidget {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone)]
struct ScratchItem {
    app_id: String,
    title: String,
}

fn collect_items(state: &osd_core::RuntimeState, max_items: usize) -> (Vec<ScratchItem>, usize) {
    let mut items: Vec<ScratchItem> = Vec::new();
    for win in &state.scratchpad {
        let app_id = if win.app_id.is_empty() {
            "unknown".to_string()
        } else {
            win.app_id.clone()
        };
        let title = if win.title.is_empty() {
            app_id.clone()
        } else {
            win.title.clone()
        };
        if let Some(existing) = items.iter_mut().find(|x| x.app_id == app_id) {
            if existing.title == existing.app_id && title != app_id {
                existing.title = title;
            }
        } else {
            items.push(ScratchItem {
                app_id,
                title,
            });
        }
    }
    let total = items.len();
    if total > max_items {
        items.truncate(max_items);
    }
    let overflow = total.saturating_sub(items.len());
    (items, overflow)
}

impl Widget for ScratchpadWidget {
    fn name(&self) -> &'static str {
        "scratchpad"
    }

    fn configure(&mut self, cfg: &Value, _osd: &osd_core::OsdConfig) {
        self.label = val_str(Some(cfg), "label", "Scratch");
        self.show_titles = val_bool(Some(cfg), "show_titles", true);
        self.max_items = val_i64(Some(cfg), "max_items", 3).clamp(1, 16) as usize;
        self.title_max_width = val_f32(Some(cfg), "title_max_width", 100.0).clamp(16.0, 600.0);
        self.label_font_size = val_f32(Some(cfg), "label_font_size", 11.0).clamp(6.0, 48.0);
        self.title_font_size = val_f32(Some(cfg), "title_font_size", 12.0).clamp(6.0, 48.0);
    }

    fn measure(&mut self, env: &mut MeasureEnv) -> Option<Size> {
        let (items, overflow) = collect_items(env.state, self.max_items);
        if items.is_empty() && overflow == 0 {
            return None;
        }
        let cfg = env.cfg;
        let pad_x = cfg.px(cfg.pill_padding_x);
        let pad_y = cfg.px(cfg.pill_padding_y);
        let gap = cfg.px(cfg.item_gap);
        let icon_l = cfg.icon_px();
        let label_px = cfg.px(self.label_font_size);
        let title_px = cfg.px(self.title_font_size);
        let title_w = cfg.px(self.title_max_width);
        let mut content_w = 0.0f32;
        let mut content_h = 0.0f32;
        if !self.label.is_empty() {
            let (lw, lh) = env.text.measure(
                &self.label,
                label_px,
                WEIGHT_SEMIBOLD,
                &cfg.font_family,
                None,
            );
            content_w += lw;
            content_h = content_h.max(lh);
        }
        for item in &items {
            if content_w > 0.0 {
                content_w += gap;
            }
            content_w += icon_l;
            content_h = content_h.max(icon_l);
            if self.show_titles {
                let (tw, th) = env.text.measure(
                    &item.title,
                    title_px,
                    WEIGHT_NORMAL,
                    &cfg.font_family,
                    Some(title_w),
                );
                content_w += gap * 0.6 + tw.min(title_w);
                content_h = content_h.max(th);
            }
        }
        if overflow > 0 {
            let ns = format!("+{overflow}");
            let (ow, oh) = env
                .text
                .measure(&ns, cfg.px(cfg.more_font_size), WEIGHT_NORMAL, &cfg.font_family, None);
            content_w += gap + ow;
            content_h = content_h.max(oh);
        }
        Some(Size::new(
            (content_w + 2.0 * pad_x).ceil(),
            (content_h + 2.0 * pad_y).ceil(),
        ))
    }

    fn draw(&mut self, env: &mut DrawEnv, canvas: &mut Canvas, rect: Rect) {
        let (items, overflow) = collect_items(env.state, self.max_items);
        if items.is_empty() && overflow == 0 {
            return;
        }
        let cfg = env.cfg;
        let pad_x = cfg.px(cfg.pill_padding_x);
        let pad_y = cfg.px(cfg.pill_padding_y);
        let gap = cfg.px(cfg.item_gap);
        let icon_l = cfg.icon_px();
        let label_px = cfg.px(self.label_font_size);
        let title_px = cfg.px(self.title_font_size);
        let title_w = cfg.px(self.title_max_width);
        let pill_r = cfg.px(cfg.pill_radius);
        let border_w = cfg.px(cfg.border_width);

        canvas.fill_round_rect(rect.x, rect.y, rect.w, rect.h, pill_r, cfg.colors.pill);
        if border_w > 0.0 {
            canvas.stroke_round_rect(
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                pill_r,
                cfg.colors.border,
                border_w,
            );
        }
        let mut cursor = rect.x + pad_x;
        let mut max_content_h = icon_l;
        if self.show_titles {
            max_content_h = max_content_h.max(title_px * 1.3);
        }
        if !self.label.is_empty() {
            let (lw, lh) = env.text.measure(
                &self.label,
                label_px,
                WEIGHT_SEMIBOLD,
                &cfg.font_family,
                None,
            );
            max_content_h = max_content_h.max(lh);
            env.text.draw(
                canvas,
                &self.label,
                cursor,
                rect.y + (rect.h - lh) / 2.0,
                label_px,
                WEIGHT_SEMIBOLD,
                &cfg.font_family,
                osd_core::config::Rgba {
                    a: cfg.colors.text.a * 0.78,
                    ..cfg.colors.text
                },
                None,
            );
            cursor += lw;
        }
        let px = (icon_l * RENDER_SCALE as f32).round().max(1.0) as u32;
        for item in &items {
            if cursor > rect.x + pad_x {
                cursor += gap;
            }
            let iy = rect.y + (rect.h - icon_l) / 2.0;
            let mut drew = false;
            if let Some(pix) = env.icons.get_scaled(&item.app_id, px) {
                canvas.draw_pixmap_px(
                    (cursor * RENDER_SCALE as f32).round() as i32,
                    (iy * RENDER_SCALE as f32).round() as i32,
                    pix,
                    1.0,
                );
                drew = true;
            }
            if !drew {
                let fc = osd_core::config::Rgba {
                    a: 0.22,
                    ..cfg.colors.text
                };
                canvas.fill_round_rect(cursor, iy, icon_l, icon_l, cfg.px(5.0), fc);
            }
            cursor += icon_l;
            if self.show_titles {
                let avail = title_w.max(1.0);
                let w_measure = env
                    .text
                    .measure(
                        &item.title,
                        title_px,
                        WEIGHT_NORMAL,
                        &cfg.font_family,
                        Some(avail),
                    )
                    .0
                    .min(avail);
                let line_h = title_px * 1.30;
                cursor += gap * 0.6;
                env.text.draw(
                    canvas,
                    &item.title,
                    cursor,
                    rect.y + (rect.h - line_h) / 2.0,
                    title_px,
                    WEIGHT_NORMAL,
                    &cfg.font_family,
                    cfg.colors.text,
                    Some(avail),
                );
                cursor += w_measure;
            }
        }
        if overflow > 0 {
            cursor += gap;
            let ns = format!("+{overflow}");
            let more_px = cfg.px(cfg.more_font_size);
            let (_, oh) = env
                .text
                .measure(&ns, more_px, WEIGHT_NORMAL, &cfg.font_family, None);
            env.text.draw(
                canvas,
                &ns,
                cursor,
                rect.y + (rect.h - oh) / 2.0,
                more_px,
                WEIGHT_NORMAL,
                &cfg.font_family,
                cfg.colors.text,
                None,
            );
        }
        let _ = max_content_h;
        let _ = pad_y;
    }
}
