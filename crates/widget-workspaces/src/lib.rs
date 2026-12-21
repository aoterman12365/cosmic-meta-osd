use osd_core::config::Rgba;
use osd_core::render::{Canvas, Rect, Size, RENDER_SCALE};
use osd_core::{DrawEnv, MeasureEnv, Widget, WEIGHT_BOLD, WEIGHT_NORMAL};
use serde_json::Value;

pub struct WorkspacesWidget;

impl WorkspacesWidget {
    pub fn new() -> Self {
        Self
    }
}

impl Default for WorkspacesWidget {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Debug)]
struct AppGroup {
    app_id: String,
    all_minimized: bool,
}

struct PillLayout {
    name: String,
    active: bool,
    urgent: bool,
    groups: Vec<AppGroup>, // truncated to shown
    overflow: usize,
    width: f32,
}

struct Layout {
    pills: Vec<PillLayout>,
}

fn build_layout(env: &mut MeasureEnv) -> Layout {
    let cfg = env.cfg;
    let pill_pad_x = cfg.px(cfg.pill_padding_x);
    let pill_pad_y = cfg.px(cfg.pill_padding_y);
    let item_gap = cfg.px(cfg.item_gap);
    let num_px = cfg.px(cfg.number_font_size);
    let more_px = cfg.px(cfg.more_font_size);
    let icon_l = cfg.icon_px();
    let mut pills = Vec::new();
    for ws in &env.state.workspaces {
        if ws.hidden {
            continue;
        }
        let name = if ws.name.is_empty() {
            "?".to_string()
        } else {
            ws.name.clone()
        };
        let mut groups: Vec<AppGroup> = Vec::new();
        for win in &ws.windows {
            let app = if win.app_id.is_empty() {
                "unknown"
            } else {
                win.app_id.as_str()
            };
            if let Some(g) = groups.iter_mut().find(|g| g.app_id == app) {
                g.all_minimized = g.all_minimized && win.minimized;
            } else {
                groups.push(AppGroup {
                    app_id: app.to_string(),
                    all_minimized: win.minimized,
                });
            }
        }
        let shown = groups.len().min(cfg.max_icons);
        let overflow = groups.len() - shown;
        groups.truncate(shown);
        let (nw, nh) = env
            .text
            .measure(&name, num_px, WEIGHT_BOLD, &cfg.font_family, None);
        let mut content_w = nw;
        let mut content_h = nh;
        if !groups.is_empty() {
            content_w += item_gap
                + groups.len() as f32 * icon_l
                + pairs(groups.len()) as f32 * item_gap;
            content_h = content_h.max(icon_l);
        }
        if overflow > 0 {
            let ns = format!("+{overflow}");
            let (ow, oh) = env
                .text
                .measure(&ns, more_px, WEIGHT_NORMAL, &cfg.font_family, None);
            content_w += item_gap + ow;
            content_h = content_h.max(oh);
        }
        let w = (content_w + 2.0 * pill_pad_x).ceil();
        let h = (content_h + 2.0 * pill_pad_y).ceil();
        // Keep measured height consistent via separate field below.
        pills.push(PillLayout {
            name,
            active: ws.active,
            urgent: ws.urgent,
            groups,
            overflow,
            width: w.max(h * 0.0),
        });
        // Store max pill content height in closure-less way: recompute below.
        let _ = h;
    }
    Layout { pills }
}

fn pairs(n: usize) -> usize {
    n.saturating_sub(1)
}

fn pill_heights(env: &mut MeasureEnv) -> (Vec<f32>, Vec<f32>) {
    let cfg = env.cfg;
    let pill_pad_x = cfg.px(cfg.pill_padding_x);
    let pill_pad_y = cfg.px(cfg.pill_padding_y);
    let item_gap = cfg.px(cfg.item_gap);
    let num_px = cfg.px(cfg.number_font_size);
    let more_px = cfg.px(cfg.more_font_size);
    let icon_l = cfg.icon_px();
    let mut widths = Vec::new();
    let mut heights = Vec::new();
    for ws in &env.state.workspaces {
        if ws.hidden {
            continue;
        }
        let name = if ws.name.is_empty() { "?" } else { ws.name.as_str() };
        let mut ids: Vec<&str> = Vec::new();
        for win in &ws.windows {
            let app = if win.app_id.is_empty() { "unknown" } else { win.app_id.as_str() };
            if !ids.iter().any(|x| *x == app) {
                ids.push(app);
            }
        }
        let shown = ids.len().min(cfg.max_icons);
        let overflow = ids.len() - shown;
        let (nw, nh) = env.text.measure(name, num_px, WEIGHT_BOLD, &cfg.font_family, None);
        let mut content_w = nw;
        let mut content_h = nh;
        if shown > 0 {
            content_w += item_gap + shown as f32 * icon_l + pairs(shown) as f32 * item_gap;
            content_h = content_h.max(icon_l);
        }
        if overflow > 0 {
            let ns = format!("+{overflow}");
            let (ow, oh) = env.text.measure(&ns, more_px, WEIGHT_NORMAL, &cfg.font_family, None);
            content_w += item_gap + ow;
            content_h = content_h.max(oh);
        }
        widths.push((content_w + 2.0 * pill_pad_x).ceil());
        heights.push((content_h + 2.0 * pill_pad_y).ceil());
    }
    (widths, heights)
}

impl Widget for WorkspacesWidget {
    fn name(&self) -> &'static str {
        "workspaces"
    }

    fn configure(&mut self, _cfg: &Value, _osd: &osd_core::OsdConfig) {}

    fn measure(&mut self, env: &mut MeasureEnv) -> Option<Size> {
        let cfg = env.cfg;
        let pill_pad_x = cfg.px(cfg.pill_padding_x);
        let pill_pad_y = cfg.px(cfg.pill_padding_y);
        let pill_gap = cfg.px(cfg.pill_gap);
        let num_px = cfg.px(cfg.number_font_size);
        let (widths, heights) = pill_heights(env);
        if widths.is_empty() {
            let (tw, th) = env
                .text
                .measure("…", num_px, WEIGHT_BOLD, &cfg.font_family, None);
            return Some(Size::new(
                (tw + 2.0 * pill_pad_x).ceil(),
                (th + 2.0 * pill_pad_y).ceil(),
            ));
        }
        let total_w = widths.iter().sum::<f32>() + pill_gap * pairs(widths.len()) as f32;
        let max_h = heights.into_iter().fold(0.0f32, f32::max);
        Some(Size::new(total_w.ceil(), max_h.ceil()))
    }

    fn draw(&mut self, env: &mut DrawEnv, canvas: &mut Canvas, rect: Rect) {
        let cfg = env.cfg;
        let pill_pad_x = cfg.px(cfg.pill_padding_x);
        let pill_pad_y = cfg.px(cfg.pill_padding_y);
        let pill_gap = cfg.px(cfg.pill_gap);
        let item_gap = cfg.px(cfg.item_gap);
        let num_px = cfg.px(cfg.number_font_size);
        let more_px = cfg.px(cfg.more_font_size);
        let icon_l = cfg.icon_px();
        let pill_r = cfg.px(cfg.pill_radius);
        let border_w = cfg.px(cfg.border_width);

        let layout = build_layout(&mut MeasureEnv {
            cfg,
            state: env.state,
            text: env.text,
            now_ms: env.now_ms,
        });
        if layout.pills.is_empty() {
            let (tw, th) = env
                .text
                .measure("…", num_px, WEIGHT_BOLD, &cfg.font_family, None);
            let w = (tw + 2.0 * pill_pad_x).ceil().min(rect.w);
            let h = rect.h;
            canvas.fill_round_rect(rect.x, rect.y, w, h, pill_r, cfg.colors.pill);
            if border_w > 0.0 {
                canvas.stroke_round_rect(
                    rect.x,
                    rect.y,
                    w,
                    h,
                    pill_r,
                    cfg.colors.pill_border,
                    border_w,
                );
            }
            env.text.draw(
                canvas,
                "…",
                rect.x + pill_pad_x,
                rect.y + (h - th) / 2.0,
                num_px,
                WEIGHT_BOLD,
                &cfg.font_family,
                cfg.colors.text,
                None,
            );
            return;
        }

        // Rebuild exact pill heights using the same logic as measure.
        let mut heights: Vec<f32> = Vec::new();
        let mut widths: Vec<f32> = Vec::new();
        {
            // We can derive heights from the groups stored in `layout` and name metrics.
            for pill in &layout.pills {
                let (_, nh) = env
                    .text
                    .measure(&pill.name, num_px, WEIGHT_BOLD, &cfg.font_family, None);
                let mut content_h = nh;
                if !pill.groups.is_empty() {
                    content_h = content_h.max(icon_l);
                }
                if pill.overflow > 0 {
                    let ns = format!("+{}", pill.overflow);
                    let (_, oh) = env.text.measure(
                        &ns,
                        more_px,
                        WEIGHT_NORMAL,
                        &cfg.font_family,
                        None,
                    );
                    content_h = content_h.max(oh);
                }
                heights.push((content_h + 2.0 * pill_pad_y).ceil());
                widths.push(pill.width);
            }
        }
        let _ = &mut widths;
        // Use exact heights for pill geometry within the max content height.
        let max_h = heights.iter().fold(0.0f32, |a, b| a.max(*b)).ceil();
        let h = rect.h.max(max_h);
        let mut x = rect.x;
        for (i, pill) in layout.pills.iter().enumerate() {
            let pw = widths[i];
            canvas.fill_round_rect(
                x,
                rect.y + (h - max_h) / 2.0,
                pw,
                max_h,
                pill_r,
                if pill.active {
                    cfg.colors.pill_active
                } else {
                    cfg.colors.pill
                },
            );
            if border_w > 0.0 {
                let border = if pill.urgent {
                    cfg.colors.urgent
                } else if pill.active {
                    cfg.colors.pill_active_border
                } else {
                    cfg.colors.pill_border
                };
                canvas.stroke_round_rect(
                    x,
                    rect.y + (h - max_h) / 2.0,
                    pw,
                    max_h,
                    pill_r,
                    border,
                    border_w,
                );
            }
            let text_color = if pill.active {
                cfg.colors.text_active
            } else {
                cfg.colors.text
            };
            let (nw, nh) = env
                .text
                .measure(&pill.name, num_px, WEIGHT_BOLD, &cfg.font_family, None);
            let py = rect.y + (h - max_h) / 2.0;
            let mut cursor = x + pill_pad_x;
            env.text.draw(
                canvas,
                &pill.name,
                cursor,
                py + (max_h - nh) / 2.0,
                num_px,
                WEIGHT_BOLD,
                &cfg.font_family,
                text_color,
                None,
            );
            cursor += nw;
            if !pill.groups.is_empty() {
                cursor += item_gap;
            }
            for (k, group) in pill.groups.iter().enumerate() {
                if k > 0 {
                    cursor += item_gap;
                }
                let iy = py + (max_h - icon_l) / 2.0;
                let px = (icon_l * RENDER_SCALE as f32).round().max(1.0) as u32;
                let draw_x = (cursor * RENDER_SCALE as f32).round() as i32;
                let draw_y = (iy * RENDER_SCALE as f32).round() as i32;
                let opacity = if group.all_minimized {
                    cfg.minimized_opacity
                } else {
                    1.0
                };
                let mut drew = false;
                if let Some(pix) = env.icons.get_scaled(&group.app_id, px) {
                    canvas.draw_pixmap_px(draw_x, draw_y, pix, opacity);
                    drew = true;
                }
                if !drew {
                    let fc = Rgba {
                        a: if group.all_minimized { 0.12 } else { 0.22 },
                        ..cfg.colors.text
                    };
                    canvas.fill_round_rect(cursor, iy, icon_l, icon_l, cfg.px(5.0), fc);
                }
                cursor += icon_l;
            }
            if pill.overflow > 0 {
                cursor += item_gap;
                let ns = format!("+{}", pill.overflow);
                let (_, oh) = env
                    .text
                    .measure(&ns, more_px, WEIGHT_NORMAL, &cfg.font_family, None);
                env.text.draw(
                    canvas,
                    &ns,
                    cursor,
                    py + (max_h - oh) / 2.0,
                    more_px,
                    WEIGHT_NORMAL,
                    &cfg.font_family,
                    text_color,
                    None,
                );
            }
            x += pw + pill_gap;
        }
    }
}
