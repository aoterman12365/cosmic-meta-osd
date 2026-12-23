use crate::assets::AssetStore;
use crate::layout::{compute_layout, LayoutNode, LayoutTree};
use crate::spec::{Fit, NodeKind, TextAlign, TextVAlign, UiSpec};
use crate::theme::Theme;
use meta_gfx::{Canvas, Rect, Rgba, Size, TextEngine};

pub struct UiRuntime {
    pub theme: Theme,
    assets: AssetStore,
    text: TextEngine,
}

impl UiRuntime {
    pub fn new(theme: Theme) -> Self {
        Self {
            theme,
            assets: AssetStore::new(),
            text: TextEngine::new(),
        }
    }

    pub fn layout(&mut self, spec: &UiSpec, available: Size) -> LayoutTree {
        compute_layout(
            &self.theme,
            &mut self.assets,
            &mut self.text,
            spec,
            available,
        )
    }

    pub fn render(
        &mut self,
        spec: &UiSpec,
        canvas: &mut Canvas,
        origin: (f32, f32),
    ) -> LayoutTree {
        let tree = self.layout(spec, Size::default());
        self.render_layout(&tree, canvas, origin, 1.0);
        tree
    }

    pub fn render_layout(
        &mut self,
        tree: &LayoutTree,
        canvas: &mut Canvas,
        origin: (f32, f32),
        opacity: f32,
    ) {
        let UiRuntime {
            theme,
            assets,
            text,
        } = self;
        draw_node(&tree.root, theme, assets, text, canvas, origin, opacity);
    }
}

fn content_rect(node: &LayoutNode, theme: &Theme) -> Rect {
    let mut ins = node
        .props
        .skin
        .as_deref()
        .and_then(|name| theme.resolve_skin(name, node.state.as_deref()))
        .map(|s| s.skin.content_insets)
        .unwrap_or_default();
    let px = node.props.padding_x.unwrap_or(0.0).max(0.0);
    let py = node.props.padding_y.unwrap_or(0.0).max(0.0);
    ins.left += px;
    ins.right += px;
    ins.top += py;
    ins.bottom += py;
    Rect::new(
        node.rect.x + ins.left,
        node.rect.y + ins.top,
        (node.rect.w - ins.x()).max(0.0),
        (node.rect.h - ins.y()).max(0.0),
    )
}

fn resolve_with_alpha(theme: &Theme, value: Option<&str>, fallback: &str, alpha: f32) -> Rgba {
    let mut c = value
        .and_then(|v| theme.resolve_color(v))
        .unwrap_or_else(|| theme.theme_color("text", fallback));
    c.a = (c.a * alpha).clamp(0.0, 1.0);
    c
}

fn draw_node(
    node: &LayoutNode,
    theme: &Theme,
    assets: &mut AssetStore,
    text: &mut TextEngine,
    canvas: &mut Canvas,
    origin: (f32, f32),
    parent_alpha: f32,
) {
    if !node.visible {
        return;
    }
    let alpha = (parent_alpha * node.props.opacity.unwrap_or(1.0).clamp(0.0, 1.0)).clamp(0.0, 1.0);
    if alpha <= 0.0 {
        return;
    }
    draw_background(node, theme, assets, canvas, origin, alpha);

    match node.kind {
        NodeKind::Text => draw_text(node, theme, text, canvas, origin, alpha),
        NodeKind::Image => draw_image(node, theme, assets, canvas, origin, alpha),
        NodeKind::Bar => draw_bar(node, theme, canvas, origin, alpha),
        NodeKind::Dots => draw_dots(node, theme, canvas, origin, alpha),
        NodeKind::Clock => draw_clock(node, theme, canvas, origin, alpha),
        NodeKind::Levels => draw_levels(node, theme, canvas, origin, alpha),
        NodeKind::Spacer | NodeKind::Rectangle => {}
        kind if kind.is_container() => {}
        _ => {}
    }

    for child in &node.children {
        draw_node(child, theme, assets, text, canvas, origin, alpha);
    }
}

fn draw_background(
    node: &LayoutNode,
    theme: &Theme,
    assets: &mut AssetStore,
    canvas: &mut Canvas,
    origin: (f32, f32),
    alpha: f32,
) {
    if let Some(skin_name) = node.props.skin.as_deref() {
        if let Some(resolved) = theme.resolve_skin(skin_name, node.state.as_deref()) {
            if assets.draw_skin(canvas, theme, node.rect, resolved, alpha, origin) {
                return;
            }
        }
    }

    let radius = node.props.radius.unwrap_or(0.0).max(0.0);
    if let Some(bg) = node.props.background.as_deref() {
        if let Some(mut color) = theme.resolve_color(bg) {
            color.a = (color.a * alpha).clamp(0.0, 1.0);
            canvas.fill_round_rect(
                origin.0 + node.rect.x,
                origin.1 + node.rect.y,
                node.rect.w,
                node.rect.h,
                radius,
                color,
            );
        }
    }
    if let Some(grad) = &node.props.background_gradient {
        if let (Some(mut c0), Some(mut c1)) = (
            theme.resolve_color(&grad.start),
            theme.resolve_color(&grad.end),
        ) {
            c0.a = (c0.a * alpha).clamp(0.0, 1.0);
            c1.a = (c1.a * alpha).clamp(0.0, 1.0);
            let angle = grad.angle.to_radians();
            let dx = angle.cos();
            let dy = angle.sin();
            let cx = origin.0 + node.rect.x + node.rect.w * 0.5;
            let cy = origin.1 + node.rect.y + node.rect.h * 0.5;
            let half = (dx.abs() * node.rect.w * 0.5 + dy.abs() * node.rect.h * 0.5).max(1.0);
            canvas.fill_round_rect_gradient(
                origin.0 + node.rect.x,
                origin.1 + node.rect.y,
                node.rect.w,
                node.rect.h,
                radius,
                (cx - dx * half, cy - dy * half),
                (cx + dx * half, cy + dy * half),
                &[(0.0, c0), (1.0, c1)],
                grad.opacity.clamp(0.0, 1.0),
            );
        }
    }
    if let Some(bw) = node.props.border_width {
        if bw > 0.0 {
            let mut color = node
                .props
                .border_color
                .as_deref()
                .and_then(|v| theme.resolve_color(v))
                .unwrap_or_else(|| theme.theme_color("border", "#ffffff"));
            color.a = (color.a * alpha).clamp(0.0, 1.0);
            canvas.stroke_round_rect(
                origin.0 + node.rect.x + bw * 0.5,
                origin.1 + node.rect.y + bw * 0.5,
                (node.rect.w - bw).max(1.0),
                (node.rect.h - bw).max(1.0),
                (radius - bw * 0.5).max(0.0),
                color,
                bw,
            );
        }
    }
}

fn draw_text(
    node: &LayoutNode,
    theme: &Theme,
    text: &mut TextEngine,
    canvas: &mut Canvas,
    origin: (f32, f32),
    alpha: f32,
) {
    let Some(content) = node.text.as_deref() else {
        return;
    };
    if content.is_empty() {
        return;
    }
    let content_rect = content_rect(node, theme);
    let size = node.props.font_size.unwrap_or(13.0);
    let weight = node.props.font_weight.unwrap_or(400);
    let family = node.props.font_family.as_deref().unwrap_or("Sans");
    let max_width = node
        .props
        .width
        .and_then(|d| d.px())
        .map(|_| content_rect.w.max(0.0));
    let (tw, th) = text.measure(content, size, weight, family, max_width);
    let x = match node.props.text_align.unwrap_or_default() {
        TextAlign::Left => content_rect.x,
        TextAlign::Center => content_rect.x + (content_rect.w - tw).max(0.0) * 0.5,
        TextAlign::Right => content_rect.x + (content_rect.w - tw).max(0.0),
    };
    let y = match node.props.text_valign.unwrap_or_default() {
        TextVAlign::Line => content_rect.y + (content_rect.h - th) * 0.5,
        TextVAlign::Visual => {
            if let Some((_vw, vh, _vx, vy)) = text.visual_bounds(content, size, weight, family) {
                content_rect.y + (content_rect.h - vh) * 0.5 - vy
            } else {
                content_rect.y + (content_rect.h - th) * 0.5
            }
        }
    };
    let color = resolve_with_alpha(theme, node.props.color.as_deref(), "#ffffff", alpha);
    text.draw(
        canvas,
        content,
        origin.0 + x,
        origin.1 + y,
        size,
        weight,
        family,
        color,
        max_width,
    );
}

fn draw_image(
    node: &LayoutNode,
    theme: &Theme,
    assets: &mut AssetStore,
    canvas: &mut Canvas,
    origin: (f32, f32),
    alpha: f32,
) {
    let Some(src) = node.src.as_deref() else {
        return;
    };
    let rect = content_rect(node, theme);
    assets.draw_image(
        canvas,
        theme,
        src,
        rect,
        origin,
        node.fit.unwrap_or(Fit::Contain),
        alpha,
        node.props.radius.unwrap_or(0.0).max(0.0),
    );
}

fn draw_bar(
    node: &LayoutNode,
    theme: &Theme,
    canvas: &mut Canvas,
    origin: (f32, f32),
    alpha: f32,
) {
    let rect = content_rect(node, theme);
    let radius = node
        .props
        .radius
        .unwrap_or(rect.h * 0.5)
        .max(0.0)
        .min(rect.h * 0.5);
    let track = resolve_with_alpha(
        theme,
        node.props.track_color.as_deref(),
        "#ffffff",
        alpha * 0.18,
    );
    canvas.fill_round_rect(
        origin.0 + rect.x,
        origin.1 + rect.y,
        rect.w,
        rect.h,
        radius,
        track,
    );
    let raw = node.value.unwrap_or(0.0);
    let min = node.props.min.unwrap_or(0.0);
    let max = node.props.max.unwrap_or(1.0);
    let value = if max > min {
        ((raw - min) / (max - min)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    if value <= 0.0 {
        return;
    }
    let fill_w = rect.w * value;
    let fill_radius = radius.min(fill_w * 0.5);
    let fill = resolve_with_alpha(theme, node.props.color.as_deref(), "#ffffff", alpha);
    canvas.fill_round_rect(
        origin.0 + rect.x,
        origin.1 + rect.y,
        fill_w,
        rect.h,
        fill_radius,
        fill,
    );
}

fn draw_dots(
    node: &LayoutNode,
    theme: &Theme,
    canvas: &mut Canvas,
    origin: (f32, f32),
    alpha: f32,
) {
    let rect = content_rect(node, theme);
    let rows = node.props.rows.unwrap_or(3).max(1);
    let cols = node.props.columns.unwrap_or(1).max(1);
    let radius = node.props.dot_radius.unwrap_or(2.0).max(0.0);
    let gap = node.props.dot_gap.unwrap_or(2.0).max(0.0);
    let d = radius * 2.0;
    let grid_w = cols as f32 * d + (cols - 1) as f32 * gap;
    let grid_h = rows as f32 * d + (rows - 1) as f32 * gap;
    let start_x = rect.x + (rect.w - grid_w).max(0.0) * 0.5;
    let start_y = rect.y + (rect.h - grid_h).max(0.0) * 0.5;
    let mask = node.mask.unwrap_or(0);
    let color = resolve_with_alpha(theme, node.props.color.as_deref(), "#ffffff", alpha);
    for row in 0..rows {
        for col in 0..cols {
            let idx = (row * cols + col) as u64;
            if idx >= 64 || (mask & (1u64 << idx)) == 0 {
                continue;
            }
            let cx = origin.0 + start_x + col as f32 * (d + gap) + radius;
            let cy = origin.1 + start_y + row as f32 * (d + gap) + radius;
            canvas.fill_circle(cx, cy, radius, color);
        }
    }
}

fn draw_clock(
    node: &LayoutNode,
    theme: &Theme,
    canvas: &mut Canvas,
    origin: (f32, f32),
    alpha: f32,
) {
    let rect = content_rect(node, theme);
    let d = rect.w.min(rect.h);
    if d <= 2.0 {
        return;
    }
    let r = d * 0.5;
    let cx = origin.0 + rect.x + rect.w * 0.5;
    let cy = origin.1 + rect.y + rect.h * 0.5;

    let mut hand = node
        .props
        .color
        .as_deref()
        .and_then(|v| theme.resolve_color(v))
        .unwrap_or_else(|| Rgba::new(1.0, 1.0, 1.0, 0.96));
    hand.a = (hand.a * alpha).clamp(0.0, 1.0);
    let mut tick = node
        .props
        .track_color
        .as_deref()
        .and_then(|v| theme.resolve_color(v))
        .unwrap_or(Rgba {
            a: hand.a * 0.80,
            ..hand
        });
    tick.a = (tick.a * alpha).clamp(0.0, 1.0);
    let mut second = node
        .props
        .accent_color
        .as_deref()
        .and_then(|v| theme.resolve_color(v))
        .or_else(|| theme.resolve_color("#a1c0eb"))
        .unwrap_or(Rgba::new(0.63, 0.75, 0.92, 1.0));
    second.a = (second.a * alpha).clamp(0.0, 1.0);

    if node.props.show_ticks.unwrap_or(true) {
        for i in 0..12 {
            let angle = i as f32 * std::f32::consts::PI / 6.0 - std::f32::consts::PI / 2.0;
            let major = i % 3 == 0;
            let r0 = r * if major { 0.74 } else { 0.81 };
            let r1 = r * 0.90;
            let x0 = cx + angle.cos() * r0;
            let y0 = cy + angle.sin() * r0;
            let x1 = cx + angle.cos() * r1;
            let y1 = cy + angle.sin() * r1;
            let width = (r * if major { 0.055 } else { 0.032 }).max(0.75);
            canvas.draw_line(x0, y0, x1, y1, tick, width);
        }
    }
    if !node.props.show_hands.unwrap_or(true) {
        return;
    }
    let (h, m, s) = local_time_parts();
    let hour_ang = ((h % 12.0) + m / 60.0 + s / 3600.0) / 12.0 * 2.0 * std::f32::consts::PI
        - std::f32::consts::PI / 2.0;
    let min_ang = (m + s / 60.0) / 60.0 * 2.0 * std::f32::consts::PI
        - std::f32::consts::PI / 2.0;
    let hour_len = r * 0.48;
    let hour_tail = r * 0.12;
    canvas.draw_line(
        cx - hour_ang.cos() * hour_tail,
        cy - hour_ang.sin() * hour_tail,
        cx + hour_ang.cos() * hour_len,
        cy + hour_ang.sin() * hour_len,
        hand,
        (r * 0.11).max(1.4),
    );
    let min_len = r * 0.72;
    let min_tail = r * 0.14;
    canvas.draw_line(
        cx - min_ang.cos() * min_tail,
        cy - min_ang.sin() * min_tail,
        cx + min_ang.cos() * min_len,
        cy + min_ang.sin() * min_len,
        hand,
        (r * 0.075).max(1.1),
    );
    if node.props.show_second_hand.unwrap_or(true) {
        let sec_ang = s / 60.0 * 2.0 * std::f32::consts::PI - std::f32::consts::PI / 2.0;
        let sec_len = r * 0.82;
        let sec_tail = r * 0.18;
        canvas.draw_line(
            cx - sec_ang.cos() * sec_tail,
            cy - sec_ang.sin() * sec_tail,
            cx + sec_ang.cos() * sec_len,
            cy + sec_ang.sin() * sec_len,
            second,
            (r * 0.032).max(0.8),
        );
    }
    canvas.fill_circle(cx, cy, (r * 0.07).max(1.2), hand);
    if node.props.show_second_hand.unwrap_or(true) {
        canvas.fill_circle(cx, cy, (r * 0.035).max(0.7), second);
    }
}

fn local_time_parts() -> (f32, f32, f32) {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as libc::time_t)
        .unwrap_or(0);
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let ok = unsafe { !libc::localtime_r(&secs, &mut tm).is_null() };
    if !ok {
        return (0.0, 0.0, 0.0);
    }
    (tm.tm_hour as f32, tm.tm_min as f32, tm.tm_sec as f32)
}

fn draw_levels(
    node: &LayoutNode,
    theme: &Theme,
    canvas: &mut Canvas,
    origin: (f32, f32),
    alpha: f32,
) {
    let rect = content_rect(node, theme);
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }
    let values = node.values.as_deref().unwrap_or(&[]);
    let columns = node
        .props
        .columns
        .map(|c| c.max(1) as usize)
        .unwrap_or_else(|| values.len().max(1));
    let gap = node.props.spacing.unwrap_or(0.0).max(0.0);
    let bar_w = ((rect.w - gap * columns.saturating_sub(1) as f32) / columns as f32).max(1.0);
    let min_fraction = node.props.min_fraction.unwrap_or(0.08).clamp(0.0, 1.0);
    let color = resolve_with_alpha(theme, node.props.color.as_deref(), "#ffffff", alpha);
    let radius = node
        .props
        .radius
        .unwrap_or(bar_w * 0.5)
        .clamp(0.0, bar_w * 0.5);
    for i in 0..columns {
        let val = values.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
        let frac = val.max(min_fraction);
        let bh = (rect.h * frac).max(1.0);
        let bx = rect.x + i as f32 * (bar_w + gap);
        let by = rect.y + rect.h - bh;
        canvas.fill_round_rect(
            origin.0 + bx,
            origin.1 + by,
            bar_w,
            bh,
            radius,
            color,
        );
    }
}
