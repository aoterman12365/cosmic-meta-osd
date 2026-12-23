use crate::assets::AssetStore;
use crate::spec::{Action, Align, Dim, Justify, LayoutMode, Node, NodeKind, StyleProps, UiSpec};
use crate::theme::{Insets, Theme};
use meta_gfx::{Rect, Size, TextEngine};

#[derive(Clone, Debug)]
pub struct Hit {
    pub id: Option<String>,
    pub action: Action,
}

#[derive(Clone, Debug)]
pub struct LayoutNode {
    pub kind: NodeKind,
    pub id: Option<String>,
    pub action: Option<Action>,
    pub state: Option<String>,
    pub rect: Rect,
    pub props: StyleProps,
    pub layout_mode: LayoutMode,
    pub visible: bool,
    pub text: Option<String>,
    pub src: Option<String>,
    pub fit: Option<crate::spec::Fit>,
    pub value: Option<f32>,
    pub mask: Option<u64>,
    pub values: Option<Vec<f32>>,
    pub children: Vec<LayoutNode>,
}

#[derive(Clone, Debug)]
pub struct LayoutTree {
    pub root: LayoutNode,
    pub width: f32,
    pub height: f32,
    pub visual_bounds: Rect,
}

impl LayoutTree {
    pub fn hit_test(&self, x: f32, y: f32) -> Option<Hit> {
        hit_node(&self.root, x, y)
    }
}

pub fn compute_layout(
    theme: &Theme,
    assets: &mut AssetStore,
    text: &mut TextEngine,
    spec: &UiSpec,
    _available: Size,
) -> LayoutTree {
    let size = measure_node(&spec.root, theme, assets, text);
    let root = layout_node(&spec.root, 0.0, 0.0, size, theme, assets, text);
    let visual_bounds = node_visual_bounds(&root, theme).unwrap_or(root.rect);
    LayoutTree {
        width: root.rect.w,
        height: root.rect.h,
        visual_bounds,
        root,
    }
}

fn explicit(dim: Option<Dim>) -> Option<f32> {
    dim.and_then(|d| d.px()).map(|v| v.max(0.0))
}

fn content_padding(node: &Node, props: &StyleProps, theme: &Theme) -> Insets {
    let mut ins = props
        .skin
        .as_deref()
        .and_then(|name| theme.resolve_skin(name, node.state.as_deref()))
        .map(|s| s.skin.content_insets)
        .unwrap_or_default();
    let px = props.padding_x.unwrap_or(0.0).max(0.0);
    let py = props.padding_y.unwrap_or(0.0).max(0.0);
    ins.left += px;
    ins.right += px;
    ins.top += py;
    ins.bottom += py;
    ins
}

fn is_visible(node: &Node, theme: &Theme) -> bool {
    node.resolved_props(theme).visible.unwrap_or(true)
}

fn measure_node(
    node: &Node,
    theme: &Theme,
    assets: &mut AssetStore,
    text: &mut TextEngine,
) -> Size {
    let props = node.resolved_props(theme);
    let pad = content_padding(node, &props, theme);
    let ew = explicit(props.width);
    let eh = explicit(props.height);
    let inner_w = ew.map(|w| (w - pad.x()).max(0.0));

    let natural = match node.kind {
        NodeKind::Text => {
            let content = node.text.as_deref().unwrap_or("");
            let size = props.font_size.unwrap_or(13.0);
            let weight = props.font_weight.unwrap_or(400);
            let family = props.font_family.as_deref().unwrap_or("Sans");
            let (tw, th) = text.measure(content, size, weight, family, inner_w);
            let mut w = tw;
            if let Some(slots) = props.slots.filter(|n| *n > 0) {
                let (zero_w, _) = text.measure("0", size, weight, family, None);
                w = w.max(zero_w * slots as f32);
            }
            Size::new(w + pad.x(), th + pad.y())
        }
        NodeKind::Image => {
            let src = node.src.as_deref().unwrap_or("");
            let (iw, ih) = assets.image_size(theme, src).unwrap_or((0.0, 0.0));
            Size::new(iw + pad.x(), ih + pad.y())
        }
        NodeKind::Rectangle | NodeKind::Spacer => Size::new(pad.x(), pad.y()),
        NodeKind::Clock => Size::new(32.0 + pad.x(), 32.0 + pad.y()),
        NodeKind::Levels => Size::new(pad.x(), pad.y()),
        NodeKind::Bar => Size::new(pad.x(), 6.0 + pad.y()),
        NodeKind::Dots => {
            let rows = props.rows.unwrap_or(3).max(1);
            let cols = props.columns.unwrap_or(1).max(1);
            let d = props.dot_radius.unwrap_or(2.0).max(0.0) * 2.0;
            let gap = props.dot_gap.unwrap_or(2.0).max(0.0);
            Size::new(
                cols as f32 * d + (cols - 1) as f32 * gap + pad.x(),
                rows as f32 * d + (rows - 1) as f32 * gap + pad.y(),
            )
        }
        NodeKind::Grid => {
            let mut count = 0usize;
            let mut max_w = 0.0f32;
            let mut max_h = 0.0f32;
            for child in &node.children {
                if !is_visible(child, theme) {
                    continue;
                }
                let s = measure_node(child, theme, assets, text);
                max_w = max_w.max(s.w);
                max_h = max_h.max(s.h);
                count += 1;
            }
            let rows = props.rows.unwrap_or(4).max(1) as usize;
            let cols = if count == 0 { 0 } else { count.div_ceil(rows) };
            let used_rows = count.min(rows);
            let spacing = props.spacing.unwrap_or(0.0).max(0.0);
            let cw = cols as f32 * max_w + cols.saturating_sub(1) as f32 * spacing;
            let ch = used_rows as f32 * max_h + used_rows.saturating_sub(1) as f32 * spacing;
            Size::new(cw + pad.x(), ch + pad.y())
        }
        kind if kind.is_container() => {
            let mut sum_w = 0.0f32;
            let mut sum_h = 0.0f32;
            let mut max_w = 0.0f32;
            let mut max_h = 0.0f32;
            let mut count = 0usize;
            for child in &node.children {
                if !is_visible(child, theme) {
                    continue;
                }
                let s = measure_node(child, theme, assets, text);
                sum_w += s.w;
                sum_h += s.h;
                max_w = max_w.max(s.w);
                max_h = max_h.max(s.h);
                count += 1;
            }
            let spacing = props.spacing.unwrap_or(0.0).max(0.0);
            let gaps = count.saturating_sub(1) as f32 * spacing;
            let (cw, ch) = match node.layout_mode() {
                LayoutMode::Row => {
                    if props.center_symmetric.unwrap_or(false) {
                        let anchor = node.children.iter().find(|c| {
                            let p = c.resolved_props(theme);
                            p.visible.unwrap_or(true) && p.anchor_center.unwrap_or(false)
                        });
                        if let Some(anchor) = anchor {
                            let mut left_extent = 0.0f32;
                            let mut right_extent = 0.0f32;
                            let mut before = true;
                            for child in &node.children {
                                if !is_visible(child, theme) {
                                    continue;
                                }
                                let s = measure_node(child, theme, assets, text);
                                if std::ptr::eq(child, anchor) {
                                    left_extent += s.w * 0.5;
                                    right_extent += s.w * 0.5;
                                    before = false;
                                } else if before {
                                    left_extent += s.w + spacing;
                                } else {
                                    right_extent += s.w + spacing;
                                }
                            }
                            let half = left_extent.max(right_extent);
                            (half * 2.0, max_h)
                        } else {
                            (sum_w + gaps, max_h)
                        }
                    } else {
                        (sum_w + gaps, max_h)
                    }
                }
                LayoutMode::Column => (max_w, sum_h + gaps),
                LayoutMode::Stack => (max_w, max_h),
            };
            Size::new(cw + pad.x(), ch + pad.y())
        }
        _ => Size::new(0.0, 0.0),
    };

    Size::new(
        ew.unwrap_or(natural.w).max(0.0),
        eh.unwrap_or(natural.h).max(0.0),
    )
}

fn layout_node(
    node: &Node,
    x: f32,
    y: f32,
    size: Size,
    theme: &Theme,
    assets: &mut AssetStore,
    text: &mut TextEngine,
) -> LayoutNode {
    let props = node.resolved_props(theme);
    let visible = props.visible.unwrap_or(true);
    let layout_mode = node.layout_mode();
    let pad = content_padding(node, &props, theme);

    let content = Rect::new(
        x + pad.left,
        y + pad.top,
        (size.w - pad.x()).max(0.0),
        (size.h - pad.y()).max(0.0),
    );

    let mut children = Vec::new();
    if node.kind == NodeKind::Grid && visible {
        let spacing = props.spacing.unwrap_or(0.0).max(0.0);
        let mut entries: Vec<(&Node, Size)> = Vec::new();
        for child in &node.children {
            let cprops = child.resolved_props(theme);
            if !cprops.visible.unwrap_or(true) {
                continue;
            }
            entries.push((child, measure_node(child, theme, assets, text)));
        }
        let rows = props.rows.unwrap_or(4).max(1) as usize;
        let cell_w = entries.iter().map(|(_, s)| s.w).fold(0.0f32, f32::max);
        let cell_h = entries.iter().map(|(_, s)| s.h).fold(0.0f32, f32::max);
        for (idx, (child, sz)) in entries.iter().enumerate() {
            let col = idx / rows;
            let row = idx % rows;
            let cx = content.x + col as f32 * (cell_w + spacing);
            let cy = content.y + row as f32 * (cell_h + spacing);
            children.push(layout_node(child, cx, cy, *sz, theme, assets, text));
        }
    } else if node.kind.is_container() && visible {
        let spacing = props.spacing.unwrap_or(0.0).max(0.0);
        let mut entries: Vec<(&Node, Size, StyleProps)> = Vec::new();
        for child in &node.children {
            let cprops = child.resolved_props(theme);
            if !cprops.visible.unwrap_or(true) {
                continue;
            }
            let s = measure_node(child, theme, assets, text);
            entries.push((child, s, cprops));
        }
        match layout_mode {
            LayoutMode::Row => {
                layout_row(
                    &mut children,
                    &entries,
                    content,
                    spacing,
                    props.align.unwrap_or_default(),
                    props.justify.unwrap_or_default(),
                    props.center_symmetric.unwrap_or(false),
                    theme,
                    assets,
                    text,
                );
            }
            LayoutMode::Column => {
                layout_column(
                    &mut children,
                    &entries,
                    content,
                    spacing,
                    props.align.unwrap_or_default(),
                    props.justify.unwrap_or_default(),
                    theme,
                    assets,
                    text,
                );
            }
            LayoutMode::Stack => {
                for (child, child_size, cprops) in &entries {
                    let mut sz = *child_size;
                    let a = cprops.align_self.unwrap_or_else(|| props.align.unwrap_or_default());
                    if matches!(a, Align::Stretch) {
                        sz.w = content.w;
                    }
                    if let Some(hf) = cprops.height_fraction {
                        sz.h = (content.h * hf.clamp(0.0, 1.0)).max(0.0);
                    }
                    let cx = match a {
                        Align::Start | Align::Stretch => content.x,
                        Align::Center => content.x + (content.w - sz.w).max(0.0) * 0.5,
                        Align::End => content.x + (content.w - sz.w).max(0.0),
                    };
                    let cy = match props.justify.unwrap_or_default() {
                        Justify::Start | Justify::SpaceBetween => content.y,
                        Justify::Center => content.y + (content.h - sz.h).max(0.0) * 0.5,
                        Justify::End => content.y + (content.h - sz.h).max(0.0),
                    };
                    children.push(layout_node(child, cx, cy, sz, theme, assets, text));
                }
            }
        }
    }

    LayoutNode {
        kind: node.kind,
        id: node.id.clone(),
        action: node.action.clone(),
        state: node.state.clone(),
        rect: Rect::new(x, y, size.w, size.h),
        props,
        layout_mode,
        visible,
        text: node.text.clone(),
        src: node.src.clone(),
        fit: node.fit,
        value: node.value,
        mask: node.mask,
        values: node.values.clone(),
        children,
    }
}

#[allow(clippy::too_many_arguments)]
fn layout_row(
    out: &mut Vec<LayoutNode>,
    entries: &[(&Node, Size, StyleProps)],
    content: Rect,
    spacing: f32,
    align: Align,
    justify: Justify,
    center_symmetric: bool,
    theme: &Theme,
    assets: &mut AssetStore,
    text: &mut TextEngine,
) {
    if entries.is_empty() {
        return;
    }
    let mut sizes: Vec<Size> = entries.iter().map(|(_, s, _)| *s).collect();
    if center_symmetric {
        if let Some(ai) = entries
            .iter()
            .position(|(_, _, p)| p.anchor_center.unwrap_or(false))
        {
            let n = entries.len();
            let mut positions: Vec<(f32, f32)> = vec![(0.0, 0.0); n];
            let anchor_w = sizes[ai].w;
            let ax = content.x + (content.w - anchor_w) * 0.5;
            positions[ai].0 = ax;
            let mut right = ax - spacing;
            for i in (0..ai).rev() {
                let x = right - sizes[i].w;
                positions[i].0 = x;
                right = x - spacing;
            }
            let mut left = ax + anchor_w + spacing;
            for i in (ai + 1)..n {
                positions[i].0 = left;
                left += sizes[i].w + spacing;
            }
            for i in 0..n {
                let sz = sizes[i];
                let cy = match align {
                    Align::Start | Align::Stretch => content.y,
                    Align::Center => content.y + (content.h - sz.h).max(0.0) * 0.5,
                    Align::End => content.y + (content.h - sz.h).max(0.0),
                };
                positions[i].1 = cy;
            }
            for (i, (child, _, _)) in entries.iter().enumerate() {
                let (x, y) = positions[i];
                out.push(layout_node(child, x, y, sizes[i], theme, assets, text));
            }
            return;
        }
    }
    let gaps = spacing * entries.len().saturating_sub(1) as f32;
    let total_w = sizes.iter().map(|s| s.w).sum::<f32>() + gaps;
    let mut free = (content.w - total_w).max(0.0);
    let grow_total: f32 = entries
        .iter()
        .map(|(_, _, p)| p.grow.unwrap_or(0.0).max(0.0))
        .sum();
    if grow_total > 0.0 && free > 0.0 {
        for (i, (_, _, p)) in entries.iter().enumerate() {
            let g = p.grow.unwrap_or(0.0).max(0.0);
            if g > 0.0 {
                sizes[i].w += free * g / grow_total;
            }
        }
        free = (content.w
            - (sizes.iter().map(|s| s.w).sum::<f32>() + gaps))
            .max(0.0);
    }

    let (mut cursor, extra_gap) = match justify {
        Justify::Start => (content.x, 0.0),
        Justify::Center => (content.x + free * 0.5, 0.0),
        Justify::End => (content.x + free, 0.0),
        Justify::SpaceBetween => {
            let extra = if entries.len() > 1 {
                free / entries.len().saturating_sub(1) as f32
            } else {
                0.0
            };
            (content.x, extra)
        }
    };
    for (i, (child, _, cprops)) in entries.iter().enumerate() {
        let mut sz = sizes[i];
        let a = cprops.align_self.unwrap_or(align);
        if let Some(hf) = cprops.height_fraction {
            sz.h = (content.h * hf.clamp(0.0, 1.0)).max(0.0);
        }
        if matches!(a, Align::Stretch) {
            sz.h = content.h;
        }
        let cy = match a {
            Align::Start | Align::Stretch => content.y,
            Align::Center => content.y + (content.h - sz.h).max(0.0) * 0.5,
            Align::End => content.y + (content.h - sz.h).max(0.0),
        };
        out.push(layout_node(child, cursor, cy, sz, theme, assets, text));
        cursor += sz.w + spacing + extra_gap;
    }
}

#[allow(clippy::too_many_arguments)]
fn layout_column(
    out: &mut Vec<LayoutNode>,
    entries: &[(&Node, Size, StyleProps)],
    content: Rect,
    spacing: f32,
    align: Align,
    justify: Justify,
    theme: &Theme,
    assets: &mut AssetStore,
    text: &mut TextEngine,
) {
    if entries.is_empty() {
        return;
    }
    let mut sizes: Vec<Size> = entries.iter().map(|(_, s, _)| *s).collect();
    let gaps = spacing * entries.len().saturating_sub(1) as f32;
    let total_h = sizes.iter().map(|s| s.h).sum::<f32>() + gaps;
    let mut free = (content.h - total_h).max(0.0);
    let grow_total: f32 = entries
        .iter()
        .map(|(_, _, p)| p.grow.unwrap_or(0.0).max(0.0))
        .sum();
    if grow_total > 0.0 && free > 0.0 {
        for (i, (_, _, p)) in entries.iter().enumerate() {
            let g = p.grow.unwrap_or(0.0).max(0.0);
            if g > 0.0 {
                sizes[i].h += free * g / grow_total;
            }
        }
        free = (content.h
            - (sizes.iter().map(|s| s.h).sum::<f32>() + gaps))
            .max(0.0);
    }

    let (mut cursor, extra_gap) = match justify {
        Justify::Start => (content.y, 0.0),
        Justify::Center => (content.y + free * 0.5, 0.0),
        Justify::End => (content.y + free, 0.0),
        Justify::SpaceBetween => {
            let extra = if entries.len() > 1 {
                free / entries.len().saturating_sub(1) as f32
            } else {
                0.0
            };
            (content.y, extra)
        }
    };
    for (i, (child, _, cprops)) in entries.iter().enumerate() {
        let mut sz = sizes[i];
        let a = cprops.align_self.unwrap_or(align);
        if matches!(a, Align::Stretch) {
            sz.w = content.w;
        }
        let cx = match a {
            Align::Start | Align::Stretch => content.x,
            Align::Center => content.x + (content.w - sz.w).max(0.0) * 0.5,
            Align::End => content.x + (content.w - sz.w).max(0.0),
        };
        out.push(layout_node(child, cx, cursor, sz, theme, assets, text));
        cursor += sz.h + spacing + extra_gap;
    }
}

fn expand_rect(rect: Rect, ins: Insets) -> Rect {
    Rect::new(
        rect.x - ins.left,
        rect.y - ins.top,
        rect.w + ins.left + ins.right,
        rect.h + ins.top + ins.bottom,
    )
}

fn union(a: Rect, b: Rect) -> Rect {
    let x0 = a.x.min(b.x);
    let y0 = a.y.min(b.y);
    let x1 = (a.x + a.w).max(b.x + b.w);
    let y1 = (a.y + a.h).max(b.y + b.h);
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

fn node_visual_bounds(node: &LayoutNode, theme: &Theme) -> Option<Rect> {
    if !node.visible {
        return None;
    }
    let mut rect = node.rect;
    if let Some(skin_name) = node.props.skin.as_deref() {
        if let Some(skin) = theme.resolve_skin(skin_name, node.state.as_deref()) {
            rect = expand_rect(rect, skin.skin.outsets);
        }
    }
    for child in &node.children {
        if let Some(cb) = node_visual_bounds(child, theme) {
            rect = union(rect, cb);
        }
    }
    Some(rect)
}

fn contains(rect: Rect, x: f32, y: f32) -> bool {
    x >= rect.x && y >= rect.y && x < rect.x + rect.w && y < rect.y + rect.h
}

fn hit_node(node: &LayoutNode, x: f32, y: f32) -> Option<Hit> {
    if !node.visible {
        return None;
    }
    for child in node.children.iter().rev() {
        if let Some(hit) = hit_node(child, x, y) {
            return Some(hit);
        }
    }
    if let Some(action) = node.action.as_ref() {
        if contains(node.rect, x, y) {
            return Some(Hit {
                id: node.id.clone(),
                action: action.clone(),
            });
        }
    }
    None
}
