use osd_core::config::load_config;
use osd_core::render::{Canvas, Rect as DrawRect};
use osd_core::{
    monotonic_ms, read_file_limited, DrawEnv, IconStore, MeasureEnv, OsdConfig, RuntimePaths,
    RuntimeState, TextEngine, Widget, WidgetRegistry,
};
use std::collections::BTreeSet;

pub(crate) struct PreviewState {
    cfg: OsdConfig,
    state: RuntimeState,
    widgets: Vec<Box<dyn Widget>>,
    icons: IconStore,
    text: TextEngine,
}

pub(crate) fn build_preview(paths: &RuntimePaths, verbose: bool) -> PreviewState {
    let cfg = load_config(&paths.config_path);
    if verbose {
        eprintln!(
            "cosmic-meta-osd: config={} layout={:?}",
            paths.config_path.display(),
            cfg.layout
        );
    }
    let mut state = read_file_limited(&paths.state_path, 8 * 1024 * 1024)
        .and_then(|t| osd_core::parse_state(&t))
        .unwrap_or_default();
    if let Some(t) = read_file_limited(&paths.system_path, 8 * 1024 * 1024) {
        if let Some(sys) = osd_core::parse_system(&t) {
            state.system = sys;
        }
    }
    if let Some(t) = read_file_limited(&paths.runtime_dir.join("tray.json"), 4 * 1024 * 1024) {
        if let Some(tray) = osd_core::parse_tray(&t) {
            state.tray = tray;
        }
    }
    let mut icons = IconStore::new();
    if let Some(t) = read_file_limited(&paths.icons_path, 8 * 1024 * 1024) {
        icons.apply_icons_json(&t);
    }
    let registry = build_registry();
    let mut widgets = registry.build(&cfg);
    for w in widgets.iter_mut() {
        w.set_visible(true);
    }
    PreviewState {
        cfg,
        state,
        widgets,
        icons,
        text: TextEngine::new(),
    }
}

pub(crate) fn run_preview(paths: &RuntimePaths, out: &str, verbose: bool) -> Result<(), String> {
    let mut pv = build_preview(paths, verbose);
    let now = monotonic_ms();
    for w in pv.widgets.iter_mut() {
        w.tick(now);
    }
    let layout = compute_layout(&mut pv.cfg, &pv.state, &mut pv.widgets, &mut pv.text, now)
        .ok_or_else(|| "no visible widgets".to_string())?;
    let mut canvas = Canvas::new(layout.total_w, layout.total_h)
        .ok_or_else(|| "cannot allocate canvas".to_string())?;
    draw_osd_base(&mut pv.cfg, &pv.state, &mut pv.widgets, &mut pv.icons, &mut pv.text, &mut canvas, &layout, now);
    draw_osd_overlay(&mut pv.cfg, &pv.state, &mut pv.widgets, &mut pv.icons, &mut pv.text, &mut canvas, &layout, now);
    let w = canvas.pixmap.width();
    let h = canvas.pixmap.height();
    let raw = canvas.pixmap.take_demultiplied();
    let img = image::RgbaImage::from_raw(w, h, raw)
        .ok_or_else(|| "image buffer failed".to_string())?;
    img.save(out).map_err(|e| format!("save {out}: {e}"))?;
    Ok(())
}

pub(crate) fn compute_interests(cfg: &OsdConfig) -> Vec<String> {
    let mut set = BTreeSet::new();
    for entry in &cfg.layout {
        if entry.split(':').next().unwrap_or(entry) == "system" {
            for m in ["battery", "temperature", "cpu", "memory"] {
                set.insert(m.to_string());
            }
        }
    }
    set.into_iter().collect()
}

pub(crate) fn build_registry() -> WidgetRegistry {
    let mut reg = WidgetRegistry::new();
    reg.register("workspaces", || Box::new(widget_workspaces::WorkspacesWidget::new()));
    reg.register("separator", || Box::new(widget_separator::SeparatorWidget::new()));
    reg.register("media", || Box::new(widget_media::MediaWidget::new()));
    reg.register("system", || Box::new(widget_system::SystemWidget::new()));
    reg.register("tray", || Box::new(widget_tray::TrayWidget::new()));
    reg
}

#[derive(Clone)]
pub(crate) struct WidgetPlacement {
    pub(crate) index: usize,
    pub(crate) rect: DrawRect,
}

#[derive(Clone)]
pub(crate) struct Layout {
    pub(crate) total_w: f32,
    pub(crate) total_h: f32,
    pub(crate) placements: Vec<WidgetPlacement>,
}

pub(crate) fn compute_layout(
    cfg: &mut OsdConfig,
    state: &RuntimeState,
    widgets: &mut [Box<dyn Widget>],
    text: &mut TextEngine,
    now_ms: i64,
) -> Option<Layout> {
    let mut sizes: Vec<Option<osd_core::Size>> = Vec::with_capacity(widgets.len());
    {
        let mut menv = MeasureEnv {
            cfg,
            state,
            text,
            now_ms,
        };
        for w in widgets.iter_mut() {
            sizes.push(w.measure(&mut menv));
        }
    }
    let is_sep: Vec<bool> = widgets.iter().map(|w| w.is_separator()).collect();
    let visible_non_sep: Vec<usize> = sizes
        .iter()
        .enumerate()
        .filter(|(i, s)| s.is_some() && !is_sep[*i])
        .map(|(i, _)| i)
        .collect();
    if visible_non_sep.is_empty() {
        return None;
    }
    let first = *visible_non_sep.first().unwrap();
    let last = *visible_non_sep.last().unwrap();
    let mut allowed_sep = vec![false; sizes.len()];
    for i in first..=last {
        if sizes[i].is_some() && is_sep[i] {
            allowed_sep[i] = true;
        }
    }
    let mut prev_sep = false;
    for i in 0..sizes.len() {
        if is_sep[i] {
            if !allowed_sep[i] || prev_sep {
                sizes[i] = None;
            } else {
                prev_sep = sizes[i].is_some();
            }
        } else if sizes[i].is_some() {
            prev_sep = false;
        }
    }

    let pad_x = cfg.px(cfg.padding_x);
    let pad_y = cfg.px(cfg.padding_y);
    let gap = cfg.px(cfg.pill_gap);
    let mut content_w = 0.0f32;
    let mut content_h = 0.0f32;
    let mut count = 0usize;
    for s in sizes.iter().flatten() {
        content_w += s.w;
        content_h = content_h.max(s.h);
        count += 1;
    }
    if count == 0 {
        return None;
    }
    content_w += gap * count.saturating_sub(1) as f32;
    content_h = content_h.max(1.0);
    let total_w = (2.0 * pad_x + content_w).ceil();
    let total_h = (2.0 * pad_y + content_h).ceil();
    let mut placements = Vec::new();
    let mut x = pad_x;
    for (i, s) in sizes.iter().enumerate() {
        if let Some(sz) = s {
            placements.push(WidgetPlacement {
                index: i,
                rect: DrawRect::new(x, pad_y, sz.w, content_h),
            });
            x += sz.w + gap;
        }
    }
    Some(Layout {
        total_w,
        total_h,
        placements,
    })
}

pub(crate) fn draw_osd_base(
    cfg: &mut OsdConfig,
    state: &RuntimeState,
    widgets: &mut [Box<dyn Widget>],
    icons: &mut IconStore,
    text: &mut TextEngine,
    canvas: &mut Canvas,
    layout: &Layout,
    now_ms: i64,
) {
    canvas.clear();
    let w = layout.total_w;
    let h = layout.total_h;
    let radius = cfg.px(cfg.osd_radius);
    let border = cfg.px(cfg.border_width);
    canvas.fill_round_rect(
        0.5,
        0.5,
        (w - 1.0).max(1.0),
        (h - 1.0).max(1.0),
        radius,
        cfg.colors.background,
    );
    if border > 0.0 {
        canvas.stroke_round_rect(
            0.5,
            0.5,
            (w - 1.0).max(1.0),
            (h - 1.0).max(1.0),
            radius,
            cfg.colors.border,
            border,
        );
    }
    let mut denv = DrawEnv {
        cfg,
        state,
        icons,
        text,
        now_ms,
    };
    for p in &layout.placements {
        if let Some(widget) = widgets.get_mut(p.index) {
            widget.draw(&mut denv, canvas, p.rect);
        }
    }
}

pub(crate) fn draw_osd_overlay(
    cfg: &mut OsdConfig,
    state: &RuntimeState,
    widgets: &mut [Box<dyn Widget>],
    icons: &mut IconStore,
    text: &mut TextEngine,
    canvas: &mut Canvas,
    layout: &Layout,
    now_ms: i64,
) {
    let mut denv = DrawEnv {
        cfg,
        state,
        icons,
        text,
        now_ms,
    };
    for p in &layout.placements {
        if let Some(widget) = widgets.get_mut(p.index) {
            widget.draw_overlay(&mut denv, canvas, p.rect);
        }
    }
}

