use osd_core::config::{parse_color, val_bool, val_f32, val_str, OsdConfig, Rgba};
use osd_core::icons::IconStore;
use osd_core::render::{Canvas, Rect, Size, RENDER_SCALE};
use osd_core::runtime::RuntimeState;
use osd_core::text::{TextEngine, WEIGHT_BOLD, WEIGHT_NORMAL};
use osd_core::{DrawEnv, MeasureEnv, Widget, WidgetAction};
use serde_json::Value;

struct HitPill {
    rect: Rect,
    id: i64,
    name: String,
}

pub struct WorkspacesWidget {
    icon_scale: f32,
    number_gap: f32,
    show_divider: bool,
    divider_width: f32,
    divider_alpha: f32,
    divider_color: Option<Rgba>,
    hit_pills: Vec<HitPill>,
    hovered_id: Option<i64>,
}

impl WorkspacesWidget {
    pub fn new() -> Self {
        Self {
            icon_scale: 1.6,
            number_gap: 2.0,
            show_divider: true,
            divider_width: 0.5,
            divider_alpha: 0.24,
            divider_color: None,
            hit_pills: Vec::new(),
            hovered_id: None,
        }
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

struct Pill {
    id: i64,
    name: String,
    active: bool,
    urgent: bool,
    groups: Vec<AppGroup>,
    overflow: usize,
}

struct PillMetrics {
    name_w: f32,
    name_h: f32,
    row_w: f32,
    row_h: f32,
    width: f32,
}

struct Layout {
    pills: Vec<Pill>,
    metrics: Vec<PillMetrics>,
    total_w: f32,
    height: f32,
}

fn build_pills(state: &RuntimeState, cfg: &OsdConfig) -> Vec<Pill> {
    let mut pills = Vec::new();
    for ws in &state.workspaces {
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
        pills.push(Pill {
            id: ws.id,
            name,
            active: ws.active,
            urgent: ws.urgent,
            groups,
            overflow,
        });
    }
    pills
}

fn compute_layout(
    cfg: &OsdConfig,
    state: &RuntimeState,
    text: &mut TextEngine,
    icon_l: f32,
    number_gap: f32,
    show_divider: bool,
    divider_width: f32,
) -> Layout {
    let pills = build_pills(state, cfg);
    let num_px = cfg.px(cfg.number_font_size);
    let more_px = cfg.px(cfg.more_font_size);
    let pad_x = cfg.px(cfg.pill_padding_x);
    let pad_y = cfg.px(cfg.pill_padding_y);
    let item_gap = cfg.px(cfg.item_gap);
    let pill_gap = cfg.px(cfg.pill_gap);

    let mut metrics = Vec::with_capacity(pills.len());
    let mut total_w = 0.0f32;
    let mut max_content_h = 0.0f32;
    for (i, pill) in pills.iter().enumerate() {
        let (name_w, name_h) = text.measure(
            &pill.name,
            num_px,
            WEIGHT_BOLD,
            &cfg.font_family,
            None,
        );
        let mut row_w = 0.0f32;
        let row_h = icon_l;
        if !pill.groups.is_empty() {
            row_w += pill.groups.len() as f32 * icon_l
                + pill.groups.len().saturating_sub(1) as f32 * item_gap;
        }
        if pill.overflow > 0 {
            let ns = format!("+{}", pill.overflow);
            let (ow, _) = text.measure(&ns, more_px, WEIGHT_NORMAL, &cfg.font_family, None);
            if !pill.groups.is_empty() {
                row_w += item_gap;
            }
            row_w += ow;
        }
        let content_w = name_w.max(row_w).max(icon_l);
        let width = (content_w + 2.0 * pad_x).ceil();
        let divider_block = if show_divider {
            number_gap * 0.5 + divider_width + number_gap * 0.5
        } else {
            number_gap
        };
        let content_h = name_h + divider_block + row_h;
        max_content_h = max_content_h.max(content_h);
        total_w += width + if i > 0 { pill_gap } else { 0.0 };
        metrics.push(PillMetrics {
            name_w,
            name_h,
            row_w,
            row_h,
            width,
        });
    }
    let height = if pills.is_empty() {
        0.0
    } else {
        (max_content_h + 2.0 * pad_y).ceil()
    };
    Layout {
        pills,
        metrics,
        total_w,
        height,
    }
}

impl Widget for WorkspacesWidget {
    fn name(&self) -> &'static str {
        "workspaces"
    }

    fn configure(&mut self, cfg: &Value, _osd: &OsdConfig) {
        self.icon_scale = val_f32(Some(cfg), "icon_scale", 1.6).clamp(0.5, 4.0);
        self.number_gap = val_f32(Some(cfg), "number_gap", 2.0).clamp(0.0, 32.0);
        self.show_divider = val_bool(Some(cfg), "show_divider", true);
        self.divider_width = val_f32(Some(cfg), "divider_width", 0.5).clamp(0.0, 8.0);
        self.divider_alpha = val_f32(Some(cfg), "divider_alpha", 0.24).clamp(0.0, 1.0);
        let color = val_str(Some(cfg), "divider_color", "");
        self.divider_color = if color.is_empty() {
            None
        } else {
            parse_color(&color)
        };
    }

    fn measure(&mut self, env: &mut MeasureEnv) -> Option<Size> {
        let cfg = env.cfg;
        let num_px = cfg.px(cfg.number_font_size);
        let pill_pad_x = cfg.px(cfg.pill_padding_x);
        let pill_pad_y = cfg.px(cfg.pill_padding_y);
        let icon_l = cfg.icon_px() * self.icon_scale;
        let number_gap = cfg.px(self.number_gap);
        let divider_width = if self.show_divider {
            cfg.px(self.divider_width)
        } else {
            0.0
        };
        let layout = compute_layout(
            cfg,
            env.state,
            env.text,
            icon_l,
            number_gap,
            self.show_divider,
            divider_width,
        );
        if layout.pills.is_empty() {
            let (tw, th) = env
                .text
                .measure("…", num_px, WEIGHT_BOLD, &cfg.font_family, None);
            return Some(Size::new(
                (tw + 2.0 * pill_pad_x).ceil(),
                (th + 2.0 * pill_pad_y).ceil(),
            ));
        }
        Some(Size::new(layout.total_w.ceil(), layout.height.ceil()))
    }

    fn draw(&mut self, env: &mut DrawEnv, canvas: &mut Canvas, rect: Rect) {
        let cfg = env.cfg;
        draw_workspaces(
            cfg,
            env.state,
            env.icons,
            env.text,
            canvas,
            rect,
            self.icon_scale,
            self.number_gap,
            self.show_divider,
            self.divider_width,
            self.divider_alpha,
            self.divider_color,
            &mut self.hit_pills,
            self.hovered_id,
        );
    }

    fn pointer_move(&mut self, x: f32, y: f32) -> bool {
        let found = self
            .hit_pills
            .iter()
            .find(|p| point_in(p.rect, x, y))
            .map(|p| p.id);
        if found != self.hovered_id {
            self.hovered_id = found;
            true
        } else {
            false
        }
    }

    fn pointer_leave(&mut self) -> bool {
        if self.hovered_id.take().is_some() {
            true
        } else {
            false
        }
    }

    fn click(&mut self, x: f32, y: f32) -> Option<WidgetAction> {
        self.hit_pills
            .iter()
            .find(|p| point_in(p.rect, x, y))
            .map(|p| WidgetAction::ActivateWorkspace {
                id: p.id,
                name: p.name.clone(),
            })
    }
}

fn point_in(r: Rect, x: f32, y: f32) -> bool {
    x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h
}

fn draw_workspaces(
    cfg: &OsdConfig,
    state: &RuntimeState,
    icons: &mut IconStore,
    text: &mut TextEngine,
    canvas: &mut Canvas,
    rect: Rect,
    icon_scale: f32,
    number_gap: f32,
    show_divider: bool,
    divider_width: f32,
    divider_alpha: f32,
    divider_color: Option<Rgba>,
    hit_pills: &mut Vec<HitPill>,
    hovered_id: Option<i64>,
) {
    hit_pills.clear();
    let pill_pad_x = cfg.px(cfg.pill_padding_x);
    let pill_pad_y = cfg.px(cfg.pill_padding_y);
    let pill_gap = cfg.px(cfg.pill_gap);
    let item_gap = cfg.px(cfg.item_gap);
    let num_px = cfg.px(cfg.number_font_size);
    let more_px = cfg.px(cfg.more_font_size);
    let icon_l = cfg.icon_px() * icon_scale;
    let num_gap = cfg.px(number_gap);
    let divider_w = if show_divider { cfg.px(divider_width) } else { 0.0 };
    let pill_r = cfg.px(cfg.pill_radius);
    let border_w = cfg.px(cfg.border_width);

    let layout = compute_layout(
        cfg,
        state,
        text,
        icon_l,
        num_gap,
        show_divider,
        divider_w,
    );
    if layout.pills.is_empty() {
        let (tw, th) = text.measure("…", num_px, WEIGHT_BOLD, &cfg.font_family, None);
        let w = (tw + 2.0 * pill_pad_x).ceil().min(rect.w.max(1.0));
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
        text.draw(
            canvas,
            "…",
            rect.x + (w - tw) / 2.0,
            rect.y + (h - th) / 2.0,
            num_px,
            WEIGHT_BOLD,
            &cfg.font_family,
            cfg.colors.text,
            None,
        );
        return;
    }

    // Fill the height provided by the OSD layout so workspace pills match the
    // media capsule height when both are present. The number sits near the top;
    // the larger icon row gets the remaining vertical space.
    let pill_h = rect.h.max(layout.height);
    let number_top = rect.y + pill_pad_y;
    let icons_bottom = rect.y + pill_h - pill_pad_y;
    let icon_px = (icon_l * RENDER_SCALE as f32).round().max(1.0) as u32;
    let mut x = rect.x;

    for (pill, m) in layout.pills.iter().zip(layout.metrics.iter()) {
        let pw = m.width;
        let hovered = hovered_id == Some(pill.id);
        hit_pills.push(HitPill {
            rect: Rect::new(x, rect.y, pw, pill_h),
            id: pill.id,
            name: pill.name.clone(),
        });
        let bg = if pill.active {
            cfg.colors.pill_active
        } else if hovered {
            Rgba::new(1.0, 1.0, 1.0, 0.15)
        } else {
            cfg.colors.pill
        };
        canvas.fill_round_rect(x, rect.y, pw, pill_h, pill_r, bg);
        if border_w > 0.0 {
            let border = if pill.urgent {
                cfg.colors.urgent
            } else if pill.active {
                cfg.colors.pill_active_border
            } else if hovered {
                cfg.colors.pill_active_border.with_alpha(0.20)
            } else {
                cfg.colors.pill_border
            };
            canvas.stroke_round_rect(x, rect.y, pw, pill_h, pill_r, border, border_w);
        }
        let text_color = if pill.active {
            cfg.colors.text_active
        } else {
            cfg.colors.text
        };

        // Workspace name near the top, centered.
        let num_x = x + (pw - m.name_w) / 2.0;
        text.draw(
            canvas,
            &pill.name,
            num_x,
            number_top,
            num_px,
            WEIGHT_BOLD,
            &cfg.font_family,
            text_color,
            None,
        );

        // Thin divider between the number and the icon row.
        let row_area_top = if show_divider {
            let divider_y = number_top + m.name_h + num_gap * 0.5;
            let line_color = divider_color.unwrap_or(Rgba {
                a: divider_alpha * text_color.a,
                ..text_color
            });
            if divider_w > 0.0 && divider_alpha > 0.0 {
                canvas.fill_rect(
                    x + pill_pad_x,
                    divider_y,
                    (pw - 2.0 * pill_pad_x).max(1.0),
                    divider_w,
                    line_color,
                );
            }
            divider_y + divider_w + num_gap * 0.5
        } else {
            number_top + m.name_h + num_gap
        };

        // Icons row below the divider, centered in the remaining vertical area.
        let mut cx = x + (pw - m.row_w) / 2.0;
        let row_area_h = (icons_bottom - row_area_top).max(m.row_h);
        let row_y = row_area_top + (row_area_h - m.row_h) / 2.0;
        for (k, group) in pill.groups.iter().enumerate() {
            if k > 0 {
                cx += item_gap;
            }
            let draw_x = (cx * RENDER_SCALE as f32).round() as i32;
            let draw_y = (row_y * RENDER_SCALE as f32).round() as i32;
            let opacity = if group.all_minimized {
                cfg.minimized_opacity
            } else {
                1.0
            };
            let mut drew = false;
            if let Some(pix) = icons.get_scaled(&group.app_id, icon_px) {
                canvas.draw_pixmap_px(draw_x, draw_y, pix, opacity);
                drew = true;
            }
            if !drew {
                let fc = Rgba {
                    a: if group.all_minimized { 0.12 } else { 0.22 },
                    ..cfg.colors.text
                };
                canvas.fill_round_rect(cx, row_y, icon_l, icon_l, cfg.px(5.0), fc);
            }
            cx += icon_l;
        }
        if pill.overflow > 0 {
            if !pill.groups.is_empty() {
                cx += item_gap;
            }
            let ns = format!("+{}", pill.overflow);
            let (_, oh) = text.measure(&ns, more_px, WEIGHT_NORMAL, &cfg.font_family, None);
            text.draw(
                canvas,
                &ns,
                cx,
                row_y + (m.row_h - oh) / 2.0,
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
