use crate::assets::AssetStore;
use crate::layout::{compute_layout, LayoutNode, LayoutTree};
use crate::spec::{Fit, NodeKind, TextAlign, TextVAlign, UiSpec};
use crate::theme::Theme;
use osd_core::{Canvas, Rect, Rgba, Size, TextEngine};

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
    let value = node.value.unwrap_or(0.0).clamp(0.0, 1.0);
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
