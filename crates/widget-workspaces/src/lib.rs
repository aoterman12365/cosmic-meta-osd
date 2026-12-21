use osd_core::config::{parse_color, val_bool, val_f32, val_str, OsdConfig, Rgba};
use osd_core::icons::IconStore;
use osd_core::render::{Canvas, Rect, Size, RENDER_SCALE};
use osd_core::runtime::RuntimeState;
use osd_core::text::{TextEngine, WEIGHT_BOLD, WEIGHT_NORMAL};
use osd_core::{DrawEnv, MeasureEnv, Widget, WidgetAction};
use serde_json::Value;
use workspace_empty::EmptyWorkspaceComponent;

struct HitWindow {
    rect: Rect,
    window_id: String,
}

struct HitEmpty {
    rect: Rect,
    id: i64,
    name: String,
}

fn default_focus_bg() -> Rgba {
    Rgba::new(0xa1 as f32 / 255.0, 0xc0 as f32 / 255.0, 0xeb as f32 / 255.0, 0.24)
}

fn default_focus_border() -> Rgba {
    Rgba::new(0xa1 as f32 / 255.0, 0xc0 as f32 / 255.0, 0xeb as f32 / 255.0, 1.0)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LabelMode {
    Index,
    Name,
    Both,
}

pub struct WorkspacesWidget {
    icon_scale: f32,
    number_gap: f32,
    show_divider: bool,
    divider_width: f32,
    divider_alpha: f32,
    divider_color: Option<Rgba>,
    divider_offset: f32,
    number_offset: f32,
    focus_bg: Option<Rgba>,
    focus_border: Option<Rgba>,
    label_mode: LabelMode,
    label_separator: String,
    empty_workspace: EmptyWorkspaceComponent,
    hit_windows: Vec<HitWindow>,
    hit_empty: Vec<HitEmpty>,
    hovered_window: Option<String>,
    hovered_empty: Option<i64>,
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
            divider_offset: 0.0,
            number_offset: 0.0,
            focus_bg: Some(default_focus_bg()),
            focus_border: Some(default_focus_border()),
            label_mode: LabelMode::Name,
            label_separator: " ".into(),
            empty_workspace: EmptyWorkspaceComponent::new(),
            hit_windows: Vec::new(),
            hit_empty: Vec::new(),
            hovered_window: None,
            hovered_empty: None,
        }
    }
}

impl Default for WorkspacesWidget {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Debug)]
struct WindowIcon {
    id: String,
    app_id: String,
    minimized: bool,
    focused: bool,
}

struct Pill {
    id: i64,
    name: String,
    label: String,
    urgent: bool,
    windows: Vec<WindowIcon>,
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

fn resolve_label(mode: LabelMode, sep: &str, index: i64, name: &str) -> String {
    let idx = index.to_string();
    let name = name.trim();
    match mode {
        LabelMode::Index => idx,
        LabelMode::Name => {
            if name.is_empty() {
                idx
            } else {
                name.to_string()
            }
        }
        LabelMode::Both => {
            if name.is_empty() || name == idx {
                idx
            } else {
                format!("{idx}{sep}{name}")
            }
        }
    }
}

fn build_pills(
    state: &RuntimeState,
    cfg: &OsdConfig,
    label_mode: LabelMode,
    label_separator: &str,
) -> Vec<Pill> {
    let mut pills = Vec::new();
    let mut ordered: Vec<(usize, &osd_core::WorkspaceInfo)> = state
        .workspaces
        .iter()
        .enumerate()
        .filter(|(_, w)| !w.hidden)
        .collect();
    ordered.sort_by_key(|(i, w)| (if w.index > 0 { w.index } else { *i as i64 + 1 }, *i));
    for (i, ws) in ordered {
        let index = if ws.index > 0 { ws.index } else { i as i64 + 1 };
        let name = ws.name.clone();
        let label = resolve_label(label_mode, label_separator, index, &name);
        let mut windows: Vec<WindowIcon> = Vec::new();
        for win in &ws.windows {
            let app = if win.app_id.is_empty() {
                "unknown".to_string()
            } else {
                win.app_id.clone()
            };
            windows.push(WindowIcon {
                id: win.id.clone(),
                app_id: app,
                minimized: win.minimized,
                focused: win.activated,
            });
        }
        let total = windows.len();
        if total > cfg.max_icons {
            // Keep the focused window visible even if it is beyond the cap.
            if let Some(pos) = windows.iter().position(|w| w.focused) {
                if pos >= cfg.max_icons {
                    windows.swap(pos, cfg.max_icons - 1);
                }
            }
            windows.truncate(cfg.max_icons);
        }
        let overflow = total.saturating_sub(windows.len());
        pills.push(Pill {
            id: ws.id,
            name,
            label,
            urgent: ws.urgent,
            windows,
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
    label_mode: LabelMode,
    label_separator: &str,
) -> Layout {
    let pills = build_pills(state, cfg, label_mode, label_separator);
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
            &pill.label,
            num_px,
            WEIGHT_BOLD,
            &cfg.font_family,
            None,
        );
        let mut row_w = 0.0f32;
        let row_h = icon_l;
        if !pill.windows.is_empty() {
            row_w += pill.windows.len() as f32 * icon_l
                + pill.windows.len().saturating_sub(1) as f32 * item_gap;
        }
        if pill.overflow > 0 {
            let ns = format!("+{}", pill.overflow);
            let (ow, _) = text.measure(&ns, more_px, WEIGHT_NORMAL, &cfg.font_family, None);
            if !pill.windows.is_empty() {
                row_w += item_gap;
            }
            row_w += ow;
        }
        let content_w = name_w.max(row_w);
        let width = (content_w + 2.0 * pad_x).ceil();
        let divider_block = if show_divider {
            number_gap + divider_width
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
        self.divider_offset = val_f32(Some(cfg), "divider_offset", 0.0).clamp(-64.0, 64.0);
        self.number_offset = val_f32(Some(cfg), "number_offset", 0.0).clamp(-64.0, 64.0);
        self.focus_bg = Some(
            opt_color(cfg, &["focus_bg_color", "focused_bg_color", "focus_bg"])
                .unwrap_or_else(default_focus_bg),
        );
        self.focus_border = Some(
            opt_color(
                cfg,
                &["focus_border_color", "focused_border_color", "focus_border"],
            )
            .unwrap_or_else(default_focus_border),
        );
        self.label_mode = match val_str(Some(cfg), "label_mode", "name")
            .to_ascii_lowercase()
            .as_str()
        {
            "index" | "number" => LabelMode::Index,
            "both" => LabelMode::Both,
            _ => LabelMode::Name,
        };
        self.label_separator = val_str(Some(cfg), "label_separator", " ");
        self.empty_workspace.configure(cfg);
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
            self.label_mode,
            &self.label_separator,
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
            self.divider_offset,
            self.number_offset,
            self.focus_bg,
            self.focus_border,
            self.label_mode,
            &self.label_separator,
            &self.empty_workspace,
            &mut self.hit_windows,
            &mut self.hit_empty,
            self.hovered_window.as_deref(),
            self.hovered_empty,
        );
    }

    fn pointer_move(&mut self, x: f32, y: f32) -> bool {
        let win = self
            .hit_windows
            .iter()
            .find(|w| point_in(w.rect, x, y))
            .map(|w| w.window_id.clone());
        let empty = if win.is_none() {
            self.hit_empty
                .iter()
                .find(|e| point_in(e.rect, x, y))
                .map(|e| e.id)
        } else {
            None
        };
        let changed = win != self.hovered_window || empty != self.hovered_empty;
        if changed {
            self.hovered_window = win;
            self.hovered_empty = empty;
        }
        changed
    }

    fn pointer_leave(&mut self) -> bool {
        let changed = self.hovered_window.take().is_some() || self.hovered_empty.take().is_some();
        changed
    }

    fn click(&mut self, x: f32, y: f32) -> Option<WidgetAction> {
        if let Some(w) = self.hit_windows.iter().find(|w| point_in(w.rect, x, y)) {
            return Some(WidgetAction::FocusWindow {
                id: w.window_id.clone(),
            });
        }
        self.hit_empty
            .iter()
            .find(|e| point_in(e.rect, x, y))
            .map(|e| WidgetAction::ActivateWorkspace {
                id: e.id,
                name: e.name.clone(),
            })
    }
}

fn point_in(r: Rect, x: f32, y: f32) -> bool {
    x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h
}

fn opt_color(cfg: &Value, keys: &[&str]) -> Option<Rgba> {
    for key in keys {
        if let Some(s) = cfg.get(*key).and_then(|v| v.as_str()) {
            if !s.trim().is_empty() {
                if let Some(c) = parse_color(s) {
                    return Some(c);
                }
            }
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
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
    divider_offset: f32,
    number_offset: f32,
    focus_bg: Option<Rgba>,
    focus_border: Option<Rgba>,
    label_mode: LabelMode,
    label_separator: &str,
    empty: &EmptyWorkspaceComponent,
    hit_windows: &mut Vec<HitWindow>,
    hit_empty: &mut Vec<HitEmpty>,
    hovered_window: Option<&str>,
    hovered_empty: Option<i64>,
) {
    hit_windows.clear();
    hit_empty.clear();
    let pill_pad_x = cfg.px(cfg.pill_padding_x);
    let pill_pad_y = cfg.px(cfg.pill_padding_y);
    let pill_gap = cfg.px(cfg.pill_gap);
    let item_gap = cfg.px(cfg.item_gap);
    let num_px = cfg.px(cfg.number_font_size);
    let more_px = cfg.px(cfg.more_font_size);
    let icon_l = cfg.icon_px() * icon_scale;
    let num_gap = cfg.px(number_gap);
    let divider_w = if show_divider { cfg.px(divider_width) } else { 0.0 };
    let divider_dy = cfg.px(divider_offset);
    let number_dy = cfg.px(number_offset);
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
        label_mode,
        label_separator,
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

    let pill_h = rect.h.max(layout.height);
    let number_top = rect.y + pill_pad_y;
    let icons_bottom = rect.y + pill_h - pill_pad_y;
    let icon_px = (icon_l * RENDER_SCALE as f32).round().max(1.0) as u32;
    let highlight_pad = cfg.px(2.5).max(1.0);
    let mut x = rect.x;

    for (pill, m) in layout.pills.iter().zip(layout.metrics.iter()) {
        let pw = m.width;
        canvas.fill_round_rect(x, rect.y, pw, pill_h, pill_r, cfg.colors.pill);
        if border_w > 0.0 {
            let border = if pill.urgent {
                cfg.colors.urgent
            } else {
                cfg.colors.pill_border
            };
            canvas.stroke_round_rect(x, rect.y, pw, pill_h, pill_r, border, border_w);
        }
        let text_color = cfg.colors.text;

        // Workspace label near the top, centered.
        let num_x = x + (pw - m.name_w) / 2.0;
        text.draw(
            canvas,
            &pill.label,
            num_x,
            number_top + number_dy,
            num_px,
            WEIGHT_BOLD,
            &cfg.font_family,
            text_color,
            None,
        );

        // Thin divider between the number and the icon row.
        let row_area_top = if show_divider {
            let divider_y = number_top + m.name_h + num_gap * 0.5 + divider_dy;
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
            divider_y.max(number_top + m.name_h) + divider_w + num_gap * 0.5
        } else {
            number_top + m.name_h + num_gap
        };

        // Windows row below the divider, centered in the remaining area.
        let mut cx = x + (pw - m.row_w) / 2.0;
        let row_area_h = (icons_bottom - row_area_top).max(m.row_h);
        let row_y = row_area_top + (row_area_h - m.row_h) / 2.0;
        if pill.windows.is_empty() && pill.overflow == 0 {
            let inner_w = (pw - 2.0 * pill_pad_x).max(1.0);
            if empty.enabled() {
                let is_hovered = hovered_empty == Some(pill.id);
                let ring_h = m.row_h + 2.0 * highlight_pad;
                let capsule_w = inner_w
                    .min(icon_l * 0.5)
                    .max(cfg.px(3.0))
                    .min(inner_w.max(cfg.px(3.0)));
                let slot = Rect::new(
                    x + (pw - capsule_w) / 2.0,
                    row_y - highlight_pad,
                    capsule_w,
                    ring_h,
                );
                // The whole slim empty pill is the clickable empty-window target.
                hit_empty.push(HitEmpty {
                    rect: Rect::new(x, rect.y, pw, pill_h),
                    id: pill.id,
                    name: pill.name.clone(),
                });
                empty.draw(
                    canvas,
                    slot,
                    is_hovered,
                    cfg,
                    focus_bg.unwrap_or_else(default_focus_bg),
                    focus_border.unwrap_or_else(default_focus_border),
                );
            }
        }
        for (k, win) in pill.windows.iter().enumerate() {
            if k > 0 {
                cx += item_gap;
            }
            let is_hovered = hovered_window == Some(win.id.as_str());
            let draw_x = (cx * RENDER_SCALE as f32).round() as i32;
            let draw_y = (row_y * RENDER_SCALE as f32).round() as i32;
            let opacity = if win.minimized {
                cfg.minimized_opacity
            } else {
                1.0
            };
            let mut drew = false;
            if !win.id.is_empty() {
                hit_windows.push(HitWindow {
                    rect: Rect::new(
                        cx - highlight_pad,
                        row_y - highlight_pad,
                        icon_l + 2.0 * highlight_pad,
                        icon_l + 2.0 * highlight_pad,
                    ),
                    window_id: win.id.clone(),
                });
            }
            if win.focused || is_hovered {
                let fill = if win.focused {
                    focus_bg.unwrap_or(Rgba { a: 0.20, ..text_color })
                } else {
                    Rgba { a: 0.10, ..text_color }
                };
                canvas.fill_round_rect(
                    cx - highlight_pad,
                    row_y - highlight_pad,
                    icon_l + 2.0 * highlight_pad,
                    icon_l + 2.0 * highlight_pad,
                    cfg.px(8.0),
                    fill,
                );
                if win.focused {
                    canvas.stroke_round_rect(
                        cx - highlight_pad,
                        row_y - highlight_pad,
                        icon_l + 2.0 * highlight_pad,
                        icon_l + 2.0 * highlight_pad,
                        cfg.px(8.0),
                        focus_border.unwrap_or(Rgba {
                            a: 0.85 * text_color.a,
                            ..text_color
                        }),
                        cfg.px(1.2).max(1.0),
                    );
                }
            }
            if let Some(pix) = icons.get_scaled(&win.app_id, icon_px) {
                canvas.draw_pixmap_px(draw_x, draw_y, pix, opacity);
                drew = true;
            }
            if !drew {
                let fc = Rgba {
                    a: if win.minimized { 0.12 } else { 0.22 },
                    ..cfg.colors.text
                };
                canvas.fill_round_rect(cx, row_y, icon_l, icon_l, cfg.px(5.0), fc);
            }
            cx += icon_l;
        }
        if pill.overflow > 0 {
            if !pill.windows.is_empty() {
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
