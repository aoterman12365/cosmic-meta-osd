use osd_core::config::{load_config, BarAnchorX, OsdAnchor};
use osd_core::render::{Canvas, Rect as DrawRect, RENDER_SCALE};
use osd_core::{
    monotonic_ms, read_file_limited, DrawEnv, IconStore, MeasureEnv, OsdConfig, RuntimePaths,
    RuntimeState, TextEngine, Widget, WidgetAction, WidgetRegistry, STATE_STALE_MS,
};
use std::collections::BTreeSet;
use std::ffi::CString;
use std::fs;
use std::io::{Read, Write};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, RawFd};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::Duration;
use tiny_skia::{IntSize, Pixmap};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_output, wl_pointer, wl_region, wl_registry, wl_seat, wl_shm,
    wl_shm_pool, wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, Proxy, QueueHandle, WEnum};
use wayland_protocols::xdg::xdg_output::zv1::client::{
    zxdg_output_manager_v1, zxdg_output_v1,
};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

const OSD_NAMESPACE: &str = "cosmic-meta-osd";

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut verbose = false;
    let mut print_state = false;
    let mut preview: Option<String> = None;
    let mut trigger_ripple: Option<String> = None;
    let mut ripple_amplitude: f32 = 1.0;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "-v" | "--verbose" => {
                verbose = true;
                i += 1;
            }
            "--print-state" => {
                print_state = true;
                i += 1;
            }
            "--preview" if i + 1 < args.len() => {
                preview = Some(args[i + 1].clone());
                i += 2;
            }
            "--trigger-ripple" if i + 1 < args.len() => {
                trigger_ripple = Some(args[i + 1].clone());
                i += 2;
            }
            "--ripple-amplitude" if i + 1 < args.len() => {
                ripple_amplitude = args[i + 1].parse::<f32>().unwrap_or(1.0).clamp(0.05, 2.0);
                i += 2;
            }
            other => {
                eprintln!("usage: cosmic-meta-osd [-v] [--print-state] [--preview OUTPUT.png] [--trigger-ripple WIDGET [--ripple-amplitude N]]");
                eprintln!("unknown argument: {other}");
                std::process::exit(2);
            }
        }
    }
    let paths = RuntimePaths::from_env();
    if print_state {
        match read_file_limited(&paths.state_path, 8 * 1024 * 1024) {
            Some(text) => {
                print!("{text}");
                if !text.ends_with('\n') {
                    println!();
                }
            }
            None => std::process::exit(1),
        }
        return;
    }
    if let Some(widget) = trigger_ripple {
        match send_ripple_trigger(&paths, &widget, ripple_amplitude) {
            Ok(reply) => {
                print!("{reply}");
                if !reply.ends_with('\n') {
                    println!();
                }
            }
            Err(e) => {
                eprintln!("cosmic-meta-osd: trigger ripple failed: {e}");
                std::process::exit(1);
            }
        }
        return;
    }
    if let Some(out) = preview {
        if let Err(e) = run_preview(&paths, &out, verbose) {
            eprintln!("cosmic-meta-osd: preview failed: {e}");
            std::process::exit(1);
        }
        return;
    }
    if let Err(e) = run_daemon(&paths, verbose) {
        eprintln!("cosmic-meta-osd: {e}");
        std::process::exit(1);
    }
}

fn send_ripple_trigger(paths: &RuntimePaths, widget: &str, amplitude: f32) -> Result<String, String> {
    let path = paths.runtime_dir.join("ripple.sock");
    let mut stream = UnixStream::connect(&path)
        .map_err(|e| format!("connect {}: {e} (is cosmic-meta-osd running?)", path.display()))?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
    let line = format!(
        "{}\n",
        serde_json::json!({ "widget": widget, "amplitude": amplitude })
    );
    stream
        .write_all(line.as_bytes())
        .map_err(|e| format!("write request: {e}"))?;
    let mut reply = String::new();
    let _ = stream.read_to_string(&mut reply);
    if reply.trim().is_empty() {
        return Err("no reply from cosmic-meta-osd".into());
    }
    if reply.starts_with("ok") {
        Ok(reply)
    } else {
        Err(reply.trim().to_string())
    }
}

fn parse_ripple_request(line: &str) -> (String, f32) {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
        let widget = v
            .get("widget")
            .or_else(|| v.get("name"))
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let amp = v
            .get("amplitude")
            .or_else(|| v.get("intensity"))
            .and_then(|x| x.as_f64())
            .map(|x| x as f32)
            .unwrap_or(1.0);
        (widget, amp.clamp(0.05, 2.0))
    } else {
        (line.trim().to_ascii_lowercase(), 1.0)
    }
}

struct PreviewState {
    cfg: OsdConfig,
    state: RuntimeState,
    widgets: Vec<Box<dyn Widget>>,
    icons: IconStore,
    text: TextEngine,
}

fn build_preview(paths: &RuntimePaths, verbose: bool) -> PreviewState {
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

fn run_preview(paths: &RuntimePaths, out: &str, verbose: bool) -> Result<(), String> {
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

fn compute_interests(cfg: &OsdConfig) -> Vec<String> {
    let mut set = BTreeSet::new();
    for entry in &cfg.layout {
        if entry.split(':').next().unwrap_or(entry) == "system" {
            for m in ["battery", "temperature", "cpu", "memory"] {
                set.insert(m.to_string());
            }
        }
    }
    if cfg.bar.enabled {
        for entry in cfg
            .bar
            .left
            .iter()
            .chain(cfg.bar.center.iter())
            .chain(cfg.bar.right.iter())
        {
            let base = entry.split(':').next().unwrap_or(entry);
            if matches!(
                base,
                "battery" | "temperature" | "cpu" | "memory" | "network" | "volume"
            ) {
                set.insert(base.to_string());
            }
        }
    }
    set.into_iter().collect()
}

fn build_registry() -> WidgetRegistry {
    let mut reg = WidgetRegistry::new();
    reg.register("workspaces", || Box::new(widget_workspaces::WorkspacesWidget::new()));
    reg.register("separator", || Box::new(widget_separator::SeparatorWidget::new()));
    reg.register("media", || Box::new(widget_media::MediaWidget::new()));
    reg.register("system", || Box::new(widget_system::SystemWidget::new()));
    reg.register("clock", || Box::new(widget_clock::ClockWidget::new()));
    reg.register("network", || Box::new(widget_network::NetworkWidget::new()));
    reg.register("volume", || Box::new(widget_volume::VolumeWidget::new()));
    reg.register("battery", widget_metrics::battery);
    reg.register("temperature", widget_metrics::temperature);
    reg.register("cpu", widget_metrics::cpu);
    reg.register("memory", widget_metrics::memory);
    reg.register("bar-workspaces", || Box::new(widget_bar_workspaces::BarWorkspacesWidget::new()));
    reg
}

struct WidgetPlacement {
    index: usize,
    rect: DrawRect,
}

struct Layout {
    total_w: f32,
    total_h: f32,
    placements: Vec<WidgetPlacement>,
}

fn compute_layout(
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

fn draw_osd_base(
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

fn draw_osd_overlay(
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

#[derive(Clone, Copy, PartialEq, Eq)]
struct ConfigStat {
    ino: u64,
    size: u64,
    mtime: i64,
    mtime_ns: i64,
}

fn config_stat(path: &Path) -> Option<ConfigStat> {
    let md = fs::metadata(path).ok()?;
    Some(ConfigStat {
        ino: md.ino(),
        size: md.size(),
        mtime: md.mtime(),
        mtime_ns: md.mtime_nsec(),
    })
}

struct ShmBuffer {
    buffer: wl_buffer::WlBuffer,
    ptr: *mut u8,
    len: usize,
    pw: u32,
    ph: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PointerTarget {
    None,
    Osd,
    Hot,
    BarHot,
    BarOther,
}

#[derive(Default)]
struct BarIslandSurface {
    surface: Option<wl_surface::WlSurface>,
    layer_surface: Option<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1>,
    configured: bool,
    closed: bool,
    req_w: u32,
    req_h: u32,
    margin_left: i32,
}

struct BarHotspot {
    surface: wl_surface::WlSurface,
    layer_surface: zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
    configured: bool,
    closed: bool,
    req_d: u32,
    margin_left: i32,
    margin_top: i32,
    buffer: Option<ShmBuffer>,
}

struct App {
    paths: RuntimePaths,
    verbose: bool,
    cfg: OsdConfig,
    registry: WidgetRegistry,
    widgets: Vec<Box<dyn Widget>>,
    text: TextEngine,
    icons: IconStore,
    state: RuntimeState,
    state_loaded: bool,
    last_config_stat: Option<ConfigStat>,
    config_check_at: i64,
    visible: bool,
    next_anim_ms: i64,
    // Wayland
    conn: Connection,
    compositor: wl_compositor::WlCompositor,
    shm: wl_shm::WlShm,
    layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1,
    surface: Option<wl_surface::WlSurface>,
    layer_surface: Option<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1>,
    req_w: u32,
    req_h: u32,
    configured: bool,
    closed: bool,
    buffers: Vec<ShmBuffer>,
    redraw_pending: bool,
    base_pixmap: Option<Pixmap>,
    frame_canvas: Option<Canvas>,
    argb_buf: Vec<u8>,
    base_dirty: bool,
    last_revisions: Vec<u64>,
    // interactivity / dock mode
    meta_visible: bool,
    meta_hide_at: Option<i64>,
    hot_shown: bool,
    hide_at: Option<i64>,
    pointer_inside_osd: bool,
    pointer_on_hot: bool,
    pointer_target: PointerTarget,
    pointer_pos: (f32, f32),
    pointer: Option<wl_pointer::WlPointer>,
    _seat: Option<wl_seat::WlSeat>,
    _output: Option<wl_output::WlOutput>,
    _xdg_output_manager: Option<zxdg_output_manager_v1::ZxdgOutputManagerV1>,
    _xdg_output: Option<zxdg_output_v1::ZxdgOutputV1>,
    output_logical: bool,
    hot_surface: Option<wl_surface::WlSurface>,
    hot_layer_surface: Option<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1>,
    hot_buffer: Option<ShmBuffer>,
    hot_configured: bool,
    hot_closed: bool,
    hot_signature: String,
    // floating bar
    bar_model: Option<osd_bar::BarModel>,
    bar_islands: [BarIslandSurface; osd_bar::SIDES],
    bar_hotspot: Option<BarHotspot>,
    bar_visible: bool,
    bar_dirty: bool,
    bar_ripple_active: bool,
    bar_next_frame_at: i64,
    bar_next_tick_at: i64,
    fullscreen_check_at: i64,
    output_w: f32,
    output_mode_w: f32,
    output_scale: f32,
    pointer_on_bar_hot: bool,
    last_interests: Option<Vec<String>>,
    bar_content: bar_content::BarContent,
    external_bar_items: Vec<osd_core::BarItem>,
    ripple_listener: Option<UnixListener>,
    // inotify
    inotify_fd: RawFd,
    watch_wd: i32,
}

impl App {
    fn log(&self, msg: &str) {
        if self.verbose {
            eprintln!("cosmic-meta-osd: {msg}");
        }
    }

    fn destroy_surface(&mut self) {
        if let Some(ls) = self.layer_surface.take() {
            ls.destroy();
        }
        if let Some(s) = self.surface.take() {
            s.destroy();
        }
        self.configured = false;
        self.closed = false;
        if self.pointer_target == PointerTarget::Osd {
            self.pointer_target = if self.pointer_on_hot {
                PointerTarget::Hot
            } else if self.pointer_on_bar_hot {
                PointerTarget::BarHot
            } else {
                PointerTarget::None
            };
        }
        self.pointer_inside_osd = false;
        self.pointer_pos = (0.0, 0.0);
        self.clear_pointer_hover();
    }

    fn bar_anchor_screen_x(&self) -> f32 {
        match self.cfg.bar.anchor_x {
            BarAnchorX::Center => self.output_w / 2.0,
            BarAnchorX::Left => 0.0,
            BarAnchorX::Right => self.output_w,
            BarAnchorX::Px(x) => x,
        }
    }

    fn osd_placement(
        &self,
        w: u32,
    ) -> (
        zwlr_layer_surface_v1::Anchor,
        i32,
        i32,
        i32,
        i32,
    ) {
        let top = zwlr_layer_surface_v1::Anchor::Top;
        let left = zwlr_layer_surface_v1::Anchor::Left;
        let right = zwlr_layer_surface_v1::Anchor::Right;
        match &self.cfg.osd_anchor {
            OsdAnchor::Legacy => {
                let pos = self.cfg.position.as_str();
                let mut anchor = if pos.contains("bottom") {
                    zwlr_layer_surface_v1::Anchor::Bottom
                } else {
                    top
                };
                if pos.contains("left") {
                    anchor |= left;
                } else if pos.contains("right") {
                    anchor |= right;
                }
                (
                    anchor,
                    self.cfg.margin_top,
                    self.cfg.margin_right,
                    self.cfg.margin_bottom,
                    self.cfg.margin_left,
                )
            }
            OsdAnchor::Absolute { x, y } => {
                let my = y.round() as i32;
                match x {
                    BarAnchorX::Center => (top, my, 0, 0, 0),
                    BarAnchorX::Left => (top | left, my, 0, 0, 0),
                    BarAnchorX::Right => (top | right, my, 0, 0, 0),
                    BarAnchorX::Px(px) => {
                        let ml = (px - w as f32 / 2.0).round() as i32;
                        (top | left, my, 0, 0, ml)
                    }
                }
            }
            OsdAnchor::Bar { dx, dy } => {
                let px = self.bar_anchor_screen_x() + dx;
                let py = self.cfg.bar.anchor_y + dy;
                let ml = (px - w as f32 / 2.0).round() as i32;
                (top | left, py.round() as i32, 0, 0, ml)
            }
        }
    }

    fn create_surface(&mut self, qh: &QueueHandle<Self>, w: u32, h: u32) {
        self.destroy_surface();
        self.req_w = w.max(8);
        self.req_h = h.max(8);
        let surface = self.compositor.create_surface(qh, ());
        surface.set_buffer_scale(RENDER_SCALE as i32);
        let ls = self.layer_shell.get_layer_surface(
            &surface,
            None,
            zwlr_layer_shell_v1::Layer::Overlay,
            OSD_NAMESPACE.into(),
            qh,
            (),
        );
        let (anchor, mt, mr, mb, ml) = self.osd_placement(self.req_w);
        ls.set_anchor(anchor);
        ls.set_margin(mt, mr, mb, ml);
        ls.set_exclusive_zone(0);
        ls.set_keyboard_interactivity(
            zwlr_layer_surface_v1::KeyboardInteractivity::None,
        );
        ls.set_size(self.req_w, self.req_h);
        let region = self.compositor.create_region(qh, ());
        region.add(0, 0, self.req_w as i32, self.req_h as i32);
        surface.set_input_region(Some(&region));
        region.destroy();
        surface.commit();
        self.surface = Some(surface);
        self.layer_surface = Some(ls);
        let _ = self.conn.flush();
    }

    fn make_shm_buffer(
        &self,
        qh: &QueueHandle<Self>,
        pw: u32,
        ph: u32,
        pixels: &[u8],
    ) -> Option<ShmBuffer> {
        let stride = pw * 4;
        let size = (stride * ph) as usize;
        if pixels.len() != size {
            return None;
        }
        let fd = unsafe {
            libc::memfd_create(
                b"cosmic-meta-osd\0".as_ptr() as *const libc::c_char,
                libc::MFD_CLOEXEC,
            )
        };
        if fd < 0 {
            return None;
        }
        if unsafe { libc::ftruncate(fd, size as libc::off_t) } < 0 {
            unsafe { libc::close(fd) };
            return None;
        }
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                size,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd,
                0,
            )
        };
        if ptr == libc::MAP_FAILED {
            unsafe { libc::close(fd) };
            return None;
        }
        unsafe {
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), ptr as *mut u8, size);
        }
        let file = unsafe { std::fs::File::from_raw_fd(fd) };
        let pool = self.shm.create_pool(file.as_fd(), size as i32, qh, ());
        let buffer = pool.create_buffer(
            0,
            pw as i32,
            ph as i32,
            stride as i32,
            wl_shm::Format::Argb8888,
            qh,
            (),
        );
        pool.destroy();
        drop(file);
        Some(ShmBuffer {
            buffer,
            ptr: ptr as *mut u8,
            len: size,
            pw,
            ph,
        })
    }

    fn render_buffer(&mut self, qh: &QueueHandle<Self>, layout: &Layout, now_ms: i64) {
        let revisions: Vec<u64> = self
            .widgets
            .iter_mut()
            .map(|w| w.base_revision())
            .collect();
        if revisions != self.last_revisions {
            self.base_dirty = true;
            self.last_revisions = revisions;
        }
        let pw = (layout.total_w * RENDER_SCALE as f32).ceil().max(8.0) as u32;
        let ph = (layout.total_h * RENDER_SCALE as f32).ceil().max(8.0) as u32;
        let size_ok = self
            .base_pixmap
            .as_ref()
            .map(|p| p.width() == pw && p.height() == ph)
            .unwrap_or(false);
        if self.base_dirty || !size_ok {
            let Some(mut base) = Canvas::new(layout.total_w, layout.total_h) else {
                return;
            };
            draw_osd_base(
                &mut self.cfg,
                &self.state,
                &mut self.widgets,
                &mut self.icons,
                &mut self.text,
                &mut base,
                layout,
                now_ms,
            );
            self.base_pixmap = Some(base.pixmap);
            self.base_dirty = false;
        }
        let base = match self.base_pixmap.as_ref() {
            Some(b) => b,
            None => return,
        };
        let mut canvas = match self.frame_canvas.take() {
            Some(mut c) if c.pixmap.width() == pw && c.pixmap.height() == ph => {
                c.pixmap.data_mut().copy_from_slice(base.data());
                c
            }
            _ => {
                let Some(base_size) = IntSize::from_wh(pw, ph) else {
                    return;
                };
                let Some(pixmap) = Pixmap::from_vec(base.data().to_vec(), base_size) else {
                    return;
                };
                Canvas {
                    pixmap,
                    scale: RENDER_SCALE as f32,
                }
            }
        };
        draw_osd_overlay(
            &mut self.cfg,
            &self.state,
            &mut self.widgets,
            &mut self.icons,
            &mut self.text,
            &mut canvas,
            layout,
            now_ms,
        );
        let pw = canvas.pixmap.width();
        let ph = canvas.pixmap.height();
        let stride = pw * 4;
        let size = (stride * ph) as usize;
        canvas.to_argb8888(&mut self.argb_buf);
        self.frame_canvas = Some(canvas);
        let pixels = &self.argb_buf;
        if pixels.len() != size {
            return;
        }
        let Some(shm_buf) = self.make_shm_buffer(qh, pw, ph, &self.argb_buf) else {
            return;
        };
        let buffer = shm_buf.buffer.clone();
        self.buffers.push(shm_buf);
        if let Some(surface) = &self.surface {
            surface.attach(Some(&buffer), 0, 0);
            surface.damage_buffer(0, 0, pw as i32, ph as i32);
            surface.commit();
            let _ = self.conn.flush();
        }
        let _ = (self.req_w, self.req_h, self.configured);
    }

    fn reload_state_file(&mut self) -> bool {
        let text = match read_file_limited(&self.paths.state_path, 8 * 1024 * 1024) {
            Some(t) => t,
            None => {
                if self.state_loaded {
                    self.state_loaded = false;
                    let system = self.state.system.clone();
                    self.state = RuntimeState::default();
                    self.state.system = system;
                    return true;
                }
                return false;
            }
        };
        let Some(mut new_state) = osd_core::parse_state(&text) else {
            return false;
        };
        // state.json and system.json are separate files; preserve the current
        // system snapshot when refreshing workspace/meta state.
        new_state.system = self.state.system.clone();
        let changed = !self.state_loaded
            || self.state.meta_held != new_state.meta_held
            || self.state.fullscreen != new_state.fullscreen
            || self.state.workspaces != new_state.workspaces;
        self.state = new_state;
        self.state_loaded = true;
        if changed {
            self.base_dirty = true;
            self.bar_dirty = true;
        }
        changed
    }

    fn reload_system_file(&mut self) -> bool {
        let Some(text) = read_file_limited(&self.paths.system_path, 8 * 1024 * 1024) else {
            if self.state.system.parsed {
                self.state.system = osd_core::SystemInfo::default();
                self.base_dirty = true;
                self.bar_dirty = true;
                return true;
            }
            return false;
        };
        let Some(info) = osd_core::parse_system(&text) else {
            return false;
        };
        if self.state.system != info {
            self.state.system = info;
            self.base_dirty = true;
            self.bar_dirty = true;
            return true;
        }
        false
    }

    fn reload_icons_file(&mut self) -> bool {
        let Some(text) = read_file_limited(&self.paths.icons_path, 8 * 1024 * 1024) else {
            self.icons.clear();
            self.base_dirty = true;
            return true;
        };
        let changed = self.icons.apply_icons_json(&text);
        if changed {
            self.base_dirty = true;
        }
        changed
    }

    fn reload_bar_items_file(&mut self) -> bool {
        let path = self.paths.runtime_dir.join("bar-items.json");
        let items: Vec<osd_core::BarItem> = match read_file_limited(&path, 4 * 1024 * 1024) {
            Some(text) => {
                let root: serde_json::Value = match serde_json::from_str(&text) {
                    Ok(v) => v,
                    Err(_) => return false,
                };
                let arr = if let Some(a) = root.as_array() {
                    a.clone()
                } else if let Some(a) = root.get("items").and_then(|v| v.as_array()) {
                    a.clone()
                } else {
                    Vec::new()
                };
                arr.into_iter()
                    .filter_map(|v| serde_json::from_value::<osd_core::BarItem>(v).ok())
                    .collect()
            }
            None => Vec::new(),
        };
        let changed = !bars_items_equal(&self.external_bar_items, &items);
        if changed {
            self.external_bar_items = items;
            self.bar_dirty = true;
        }
        changed
    }

    fn check_config(&mut self, force: bool) -> bool {
        let st = config_stat(&self.paths.config_path);
        if !force && st == self.last_config_stat {
            return false;
        }
        self.last_config_stat = st;
        let new_cfg = load_config(&self.paths.config_path);
        let layout_changed = new_cfg.layout != self.cfg.layout;
        self.cfg = new_cfg;
        if layout_changed {
            self.widgets = self.registry.build(&self.cfg);
            let visible = self.visible;
            for w in self.widgets.iter_mut() {
                w.set_visible(visible);
            }
        } else {
            self.registry.reconfigure(&mut self.widgets, &self.cfg);
        }
        self.bar_model = Some(osd_bar::BarModel::build(&self.registry, &self.cfg));
        self.destroy_bar_surfaces();
        self.bar_dirty = true;
        self.bar_ripple_active = false;
        self.bar_next_tick_at = 0;
        self.sync_interests();
        self.log(&format!(
            "config reloaded: layout={:?} scale={:.2} bar={}",
            self.cfg.layout, self.cfg.ui_scale, self.cfg.bar.enabled
        ));
        self.redraw_pending = true;
        self.base_dirty = true;
        true
    }

    fn send_control(&self, payload: serde_json::Value) {
        let path = self.paths.runtime_dir.join("control.sock");
        if let Ok(mut stream) = UnixStream::connect(path) {
            let _ = stream.set_write_timeout(Some(Duration::from_millis(100)));
            let mut line = payload.to_string();
            line.push('\n');
            let _ = stream.write_all(line.as_bytes());
        }
    }

    fn update_pointer_hover(&mut self) {
        let (x, y) = self.pointer_pos;
        let mut changed = false;
        for w in self.widgets.iter_mut() {
            if w.pointer_move(x, y) {
                changed = true;
            }
        }
        if changed {
            self.base_dirty = true;
            self.redraw_pending = true;
        }
    }

    fn clear_pointer_hover(&mut self) {
        let mut changed = false;
        for w in self.widgets.iter_mut() {
            if w.pointer_leave() {
                changed = true;
            }
        }
        if changed {
            self.base_dirty = true;
            self.redraw_pending = true;
        }
    }

    fn handle_osd_click(&mut self) {
        let (x, y) = self.pointer_pos;
        let mut action = None;
        for w in self.widgets.iter_mut() {
            if let Some(a) = w.click(x, y) {
                action = Some(a);
                break;
            }
        }
        match action {
            Some(WidgetAction::ActivateWorkspace { id, name }) => {
                self.send_control(serde_json::json!({
                    "action": "activate_workspace",
                    "id": id,
                    "name": name,
                }));
                self.log(&format!("click: activate workspace id={id} name={name}"));
            }
            Some(WidgetAction::FocusWindow { id }) => {
                self.send_control(serde_json::json!({
                    "action": "focus_window",
                    "id": id,
                }));
                self.log(&format!("click: focus window id={id}"));
            }
            None => {}
        }
    }

    fn on_osd_enter(&mut self, x: f32, y: f32) {
        self.pointer_target = PointerTarget::Osd;
        self.pointer_inside_osd = true;
        self.pointer_pos = (x, y);
        self.hide_at = None;
        self.update_pointer_hover();
    }

    fn on_osd_leave(&mut self) {
        self.pointer_inside_osd = false;
        if self.pointer_target == PointerTarget::Osd {
            self.pointer_target = if self.pointer_on_hot {
                PointerTarget::Hot
            } else if self.pointer_on_bar_hot {
                PointerTarget::BarHot
            } else {
                PointerTarget::None
            };
        }
        self.clear_pointer_hover();
        if !self.meta_visible && self.hot_shown && self.hide_at.is_none() {
            let delay = self.cfg.hot_edge.hide_delay_ms.max(100);
            self.hide_at = Some(monotonic_ms() + delay);
        }
    }

    fn on_hot_enter(&mut self) {
        self.pointer_target = PointerTarget::Hot;
        self.pointer_on_hot = true;
        self.hot_shown = true;
        self.hide_at = None;
        self.send_control(serde_json::json!({ "action": "refresh" }));
        self.redraw_pending = true;
    }

    fn on_hot_leave(&mut self) {
        self.pointer_on_hot = false;
        if self.pointer_target == PointerTarget::Hot {
            self.pointer_target = if self.pointer_inside_osd {
                PointerTarget::Osd
            } else {
                PointerTarget::None
            };
        }
        if !self.meta_visible && self.hot_shown && !self.pointer_inside_osd && self.hide_at.is_none() {
            let delay = self.cfg.hot_edge.hide_delay_ms.max(100);
            self.hide_at = Some(monotonic_ms() + delay);
        }
    }

    fn on_bar_hot_enter(&mut self, qh: &QueueHandle<Self>) {
        self.pointer_target = PointerTarget::BarHot;
        self.pointer_on_bar_hot = true;
        self.hide_at = None;
        self.refresh_bar_hotspot(qh);
        self.log("pointer enter bar hotspot");
    }

    fn on_bar_hot_leave(&mut self, qh: &QueueHandle<Self>) {
        self.pointer_on_bar_hot = false;
        if self.pointer_target == PointerTarget::BarHot {
            self.pointer_target = if self.pointer_inside_osd {
                PointerTarget::Osd
            } else if self.pointer_on_hot {
                PointerTarget::Hot
            } else {
                PointerTarget::None
            };
        }
        self.refresh_bar_hotspot(qh);
        if !self.meta_visible
            && self.hot_shown
            && !self.pointer_inside_osd
            && !self.pointer_on_hot
            && self.hide_at.is_none()
        {
            let delay = self.cfg.hot_edge.hide_delay_ms.max(100);
            self.hide_at = Some(monotonic_ms() + delay);
        }
    }

    fn refresh_bar_hotspot(&mut self, qh: &QueueHandle<Self>) {
        let Some(hs) = self.bar_hotspot.as_ref() else {
            return;
        };
        let d = hs.req_d;
        let hovered = self.pointer_on_bar_hot;
        let alpha = if hovered { 0.95 } else { self.cfg.bar.dot_opacity };
        let mut pixels = Vec::new();
        if let Some(mut canvas) = Canvas::new(d as f32, d as f32) {
            canvas.clear();
            let c = d as f32 * 0.5;
            if alpha > 0.0 {
                if hovered {
                    canvas.fill_circle(c, c, 4.2, osd_core::Rgba::new(1.0, 1.0, 1.0, 0.16));
                    canvas.stroke_circle(c, c, 3.4, osd_core::Rgba::new(1.0, 1.0, 1.0, 0.28), 1.0);
                }
                canvas.fill_circle(
                    c,
                    c,
                    if hovered { 2.4 } else { 1.6 },
                    osd_core::Rgba::new(1.0, 1.0, 1.0, alpha),
                );
            }
            canvas.to_argb8888(&mut pixels);
        }
        let pw = (d * RENDER_SCALE).max(1);
        let ph = (d * RENDER_SCALE).max(1);
        let buffer = if pixels.len() == (pw * ph * 4) as usize {
            self.make_shm_buffer(qh, pw, ph, &pixels)
        } else {
            None
        };
        if let Some(hs) = self.bar_hotspot.as_mut() {
            if let Some(old) = hs.buffer.take() {
                old.buffer.destroy();
                unsafe {
                    libc::munmap(old.ptr as *mut libc::c_void, old.len);
                }
            }
            if let Some(buf) = &buffer {
                hs.surface.attach(Some(&buf.buffer), 0, 0);
                hs.surface.damage_buffer(0, 0, buf.pw as i32, buf.ph as i32);
                hs.surface.commit();
            }
            hs.buffer = buffer;
        }
        let _ = self.conn.flush();
    }

    fn on_bar_hot_click(&mut self) {
        self.hot_shown = true;
        self.hide_at = None;
        self.send_control(serde_json::json!({ "action": "refresh" }));
        self.redraw_pending = true;
        self.log("click: bar hotspot show OSD");
    }

    fn destroy_bar_island(&mut self, side: usize) {
        if let Some(ls) = self.bar_islands[side].layer_surface.take() {
            ls.destroy();
        }
        if let Some(s) = self.bar_islands[side].surface.take() {
            s.destroy();
        }
        self.bar_islands[side].configured = false;
        self.bar_islands[side].closed = false;
        self.bar_islands[side].req_w = 0;
        self.bar_islands[side].req_h = 0;
    }

    fn destroy_bar_hotspot(&mut self) {
        if let Some(hs) = self.bar_hotspot.take() {
            hs.layer_surface.destroy();
            hs.surface.destroy();
            if let Some(buf) = hs.buffer {
                buf.buffer.destroy();
                unsafe {
                    libc::munmap(buf.ptr as *mut libc::c_void, buf.len);
                }
            }
        }
        self.pointer_on_bar_hot = false;
        if self.pointer_target == PointerTarget::BarHot {
            self.pointer_target = PointerTarget::None;
        }
    }

    fn destroy_bar_surfaces(&mut self) {
        for side in 0..osd_bar::SIDES {
            self.destroy_bar_island(side);
        }
        self.destroy_bar_hotspot();
        if self.pointer_target == PointerTarget::BarOther {
            self.pointer_target = PointerTarget::None;
        }
        self.bar_visible = false;
    }

    fn create_bar_island_surface(
        &mut self,
        qh: &QueueHandle<Self>,
        side: usize,
        w: u32,
        h: u32,
        margin_left: i32,
    ) {
        self.destroy_bar_island(side);
        let surface = self.compositor.create_surface(qh, ());
        surface.set_buffer_scale(RENDER_SCALE as i32);
        let ls = self.layer_shell.get_layer_surface(
            &surface,
            None,
            zwlr_layer_shell_v1::Layer::Overlay,
            "cosmic-meta-osd-bar".into(),
            qh,
            (),
        );
        let mut anchor = zwlr_layer_surface_v1::Anchor::Top;
        match side {
            osd_bar::SIDE_LEFT => anchor |= zwlr_layer_surface_v1::Anchor::Left,
            osd_bar::SIDE_RIGHT => anchor |= zwlr_layer_surface_v1::Anchor::Right,
            _ => {
                anchor |= zwlr_layer_surface_v1::Anchor::Left;
            }
        }
        ls.set_anchor(anchor);
        let ml = if side == osd_bar::SIDE_CENTER { margin_left } else { 0 };
        ls.set_margin(0, 0, 0, ml);
        ls.set_exclusive_zone(0);
        ls.set_keyboard_interactivity(zwlr_layer_surface_v1::KeyboardInteractivity::None);
        ls.set_size(w, h);
        let region = self.compositor.create_region(qh, ());
        surface.set_input_region(Some(&region));
        region.destroy();
        surface.commit();
        self.bar_islands[side].surface = Some(surface);
        self.bar_islands[side].layer_surface = Some(ls);
        self.bar_islands[side].configured = false;
        self.bar_islands[side].closed = false;
        self.bar_islands[side].req_w = w;
        self.bar_islands[side].req_h = h;
        self.bar_islands[side].margin_left = ml;
        let _ = self.conn.flush();
    }

    fn create_bar_hotspot(
        &mut self,
        qh: &QueueHandle<Self>,
        d: u32,
        margin_left: i32,
        margin_top: i32,
    ) {
        self.destroy_bar_hotspot();
        let surface = self.compositor.create_surface(qh, ());
        surface.set_buffer_scale(RENDER_SCALE as i32);
        let ls = self.layer_shell.get_layer_surface(
            &surface,
            None,
            zwlr_layer_shell_v1::Layer::Overlay,
            "cosmic-meta-osd-bar-hotspot".into(),
            qh,
            (),
        );
        ls.set_anchor(
            zwlr_layer_surface_v1::Anchor::Top | zwlr_layer_surface_v1::Anchor::Left,
        );
        ls.set_margin(margin_top, 0, 0, margin_left);
        ls.set_exclusive_zone(0);
        ls.set_keyboard_interactivity(zwlr_layer_surface_v1::KeyboardInteractivity::None);
        ls.set_size(d, d);
        let region = self.compositor.create_region(qh, ());
        region.add(0, 0, d as i32, d as i32);
        surface.set_input_region(Some(&region));
        region.destroy();

        let mut pixels = Vec::new();
        if let Some(mut canvas) = Canvas::new(d as f32, d as f32) {
            canvas.clear();
            let alpha = self.cfg.bar.dot_opacity;
            if alpha > 0.0 {
                canvas.fill_circle(
                    d as f32 / 2.0,
                    d as f32 / 2.0,
                    1.6,
                    osd_core::Rgba::new(1.0, 1.0, 1.0, alpha),
                );
            }
            canvas.to_argb8888(&mut pixels);
        }
        let pw = (d * RENDER_SCALE).max(1);
        let ph = (d * RENDER_SCALE).max(1);
        let buffer = if pixels.len() == (pw * ph * 4) as usize {
            self.make_shm_buffer(qh, pw, ph, &pixels)
        } else {
            None
        };
        surface.commit();
        self.bar_hotspot = Some(BarHotspot {
            surface,
            layer_surface: ls,
            configured: false,
            closed: false,
            req_d: d,
            margin_left,
            margin_top,
            buffer,
        });
        let _ = self.conn.flush();
    }

    fn bar_curve_extent(&self, side: usize, body_y: f32) -> f32 {
        if body_y >= 0.0 {
            return 0.0;
        }
        let curve = match side {
            osd_bar::SIDE_LEFT => &self.cfg.bar.capsule_curves.left,
            osd_bar::SIDE_CENTER => &self.cfg.bar.capsule_curves.center,
            _ => &self.cfg.bar.capsule_curves.right,
        };
        if !curve.enabled {
            return 0.0;
        }
        (self.cfg.px(curve.curve_x) - self.cfg.px(curve.origin_x)).max(0.0)
    }

    fn sync_bar_surfaces(&mut self, qh: &QueueHandle<Self>, now_ms: i64) {
        let should_show = self.cfg.bar.enabled
            && !(self.cfg.bar.hide_on_fullscreen && self.state.fullscreen);
        if !should_show {
            if self.bar_visible
                || self.bar_hotspot.is_some()
                || self.bar_islands.iter().any(|i| i.surface.is_some())
            {
                self.destroy_bar_surfaces();
            }
            return;
        }
        let Some(mut model) = self.bar_model.take() else {
            return;
        };
        let items = self.bar_content.collect(
            &self.cfg,
            &self.state,
            now_ms,
            &self.external_bar_items,
        );
        model.update_items(
            &items,
            &self.cfg,
            &self.state,
            &mut self.text,
            now_ms,
            self.output_w,
        );
        let body_h = model.body_height();
        let center_span = model.center_span_w();
        let center_extra = model.center_extra_h();
        let layouts: Vec<Option<osd_bar::SideLayout>> =
            (0..osd_bar::SIDES).map(|i| model.layout(i).cloned()).collect();
        self.bar_model = Some(model);
        if body_h <= 0.0 {
            self.destroy_bar_surfaces();
            return;
        }
        self.bar_visible = true;
        let spad = self.cfg.px(self.cfg.bar.shadow_pad);
        let ay = self.cfg.bar.anchor_y;
        let body_y = ay - body_h / 2.0;
        let center_body_y = ay - (body_h + center_extra) / 2.0;
        let ax = self.bar_anchor_screen_x();
        let left_offset = self.cfg.bar.left_offset;
        let right_offset = self.cfg.bar.right_offset;
        for side in 0..osd_bar::SIDES {
            match &layouts[side] {
                Some(layout) => {
                    let body_w = layout.body_w;
                    let (sw, sh, ml) = match side {
                        osd_bar::SIDE_LEFT => {
                            let ext = self.bar_curve_extent(side, body_y);
                            (
                                left_offset + body_w + ext + spad,
                                body_y + layout.body_h + spad,
                                0i32,
                            )
                        }
                        osd_bar::SIDE_RIGHT => {
                            let ext = self.bar_curve_extent(side, body_y);
                            (
                                spad + body_w + right_offset + ext,
                                body_y + layout.body_h + spad,
                                0i32,
                            )
                        }
                        _ => {
                            let span = center_span.max(body_w);
                            let gx = ax - span / 2.0;
                            let ml = (gx - spad).round().max(0.0) as i32;
                            (
                                span + 2.0 * spad,
                                center_body_y + body_h + center_extra + spad,
                                ml,
                            )
                        }
                    };
                    let sw = sw.ceil().max(8.0) as u32;
                    let sh = sh.ceil().max(8.0) as u32;
                    let cur = &self.bar_islands[side];
                    let need = cur.surface.is_none()
                        || cur.closed
                        || cur.req_w != sw
                        || cur.req_h != sh
                        || cur.margin_left != ml;
                    if need {
                        self.create_bar_island_surface(qh, side, sw, sh, ml);
                    }
                }
                None => {
                    if self.bar_islands[side].surface.is_some()
                        || self.bar_islands[side].layer_surface.is_some()
                    {
                        self.destroy_bar_island(side);
                    }
                }
            }
        }
        let click_r = self.cfg.px(self.cfg.bar.click_radius).max(4.0);
        let d = (click_r * 2.0).ceil().max(8.0) as u32;
        let ml = (ax - click_r).round().max(0.0) as i32;
        let mt = (ay - click_r).round().max(0.0) as i32;
        let need_hot = match &self.bar_hotspot {
            Some(h) => {
                h.closed
                    || h.req_d != d
                    || h.margin_left != ml
                    || h.margin_top != mt
            }
            None => true,
        };
        if need_hot {
            self.create_bar_hotspot(qh, d, ml, mt);
        }
    }


    fn render_bar_island(&mut self, qh: &QueueHandle<Self>, side: usize, now_ms: i64) {
        if !self.bar_visible {
            return;
        }
        if self.bar_islands[side].surface.is_none()
            || !self.bar_islands[side].configured
            || self.bar_islands[side].closed
        {
            return;
        }
        let spad = self.cfg.px(self.cfg.bar.shadow_pad);
        let ay = self.cfg.bar.anchor_y;
        let left_offset = self.cfg.bar.left_offset;
        let right_offset = self.cfg.bar.right_offset;
        let (surf_w, surf_h, body_x, body_y) = {
            let Some(model) = self.bar_model.as_ref() else {
                return;
            };
            let Some(layout) = model.layout(side) else {
                return;
            };
            let body_w = layout.body_w;
            let body_y = ay - layout.body_h / 2.0;
            let center_span = model.center_span_w();
            let center_extra = model.center_extra_h();
            let (sw, sh, bx, by) = match side {
                osd_bar::SIDE_LEFT => {
                    let ext = self.bar_curve_extent(side, body_y);
                    (
                        left_offset + body_w + ext + spad,
                        body_y + layout.body_h + spad,
                        left_offset,
                        body_y,
                    )
                }
                osd_bar::SIDE_RIGHT => {
                    let ext = self.bar_curve_extent(side, body_y);
                    (
                        spad + body_w + right_offset + ext,
                        body_y + layout.body_h + spad,
                        spad + ext,
                        body_y,
                    )
                }
                _ => {
                    let span = center_span.max(body_w);
                    let body_y = ay - (layout.body_h + center_extra) / 2.0;
                    let gx = self.bar_anchor_screen_x() - span / 2.0;
                    let ml = self.bar_islands[side].margin_left as f32;
                    (
                        span + 2.0 * spad,
                        body_y + layout.body_h + center_extra + spad,
                        gx - ml,
                        body_y,
                    )
                }
            };
            (
                sw.ceil().max(8.0) as u32,
                sh.ceil().max(8.0) as u32,
                bx,
                by,
            )
        };
        let Some(mut canvas) = Canvas::new(surf_w as f32, surf_h as f32) else {
            return;
        };
        {
            let Some(model) = self.bar_model.as_mut() else {
                return;
            };
            model.render_island(
                side,
                &mut canvas,
                &self.cfg,
                &self.state,
                &mut self.icons,
                &mut self.text,
                now_ms,
                body_x,
                body_y,
            );
        }
        let pw = canvas.pixmap.width();
        let ph = canvas.pixmap.height();
        let mut argb = Vec::new();
        canvas.to_argb8888(&mut argb);
        let Some(shm_buf) = self.make_shm_buffer(qh, pw, ph, &argb) else {
            return;
        };
        let buffer = shm_buf.buffer.clone();
        self.buffers.push(shm_buf);
        if let Some(surface) = &self.bar_islands[side].surface {
            surface.attach(Some(&buffer), 0, 0);
            surface.damage_buffer(0, 0, pw as i32, ph as i32);
            surface.commit();
            let _ = self.conn.flush();
        }
    }

    fn render_bar(&mut self, qh: &QueueHandle<Self>, now_ms: i64, force: bool) {
        if !self.bar_visible || !force {
            return;
        }
        for side in 0..osd_bar::SIDES {
            let has = self
                .bar_model
                .as_ref()
                .and_then(|m| m.layout(side))
                .is_some();
            if has {
                self.render_bar_island(qh, side, now_ms);
            }
        }
    }

    fn sync_interests(&mut self) {
        let metrics = compute_interests(&self.cfg);
        if self.last_interests.as_deref() == Some(metrics.as_slice()) {
            return;
        }
        self.last_interests = Some(metrics.clone());
        self.send_control(serde_json::json!({
            "action": "set_interests",
            "metrics": metrics,
        }));
    }

    fn destroy_hot_surface(&mut self) {
        if let Some(ls) = self.hot_layer_surface.take() {
            ls.destroy();
        }
        if let Some(s) = self.hot_surface.take() {
            s.destroy();
        }
        if let Some(buf) = self.hot_buffer.take() {
            buf.buffer.destroy();
            unsafe {
                libc::munmap(buf.ptr as *mut libc::c_void, buf.len);
            }
        }
        self.hot_configured = false;
        self.hot_closed = false;
        if self.pointer_target == PointerTarget::Hot {
            self.pointer_target = PointerTarget::None;
        }
        self.pointer_on_hot = false;
    }

    fn sync_hot_edge(&mut self, qh: &QueueHandle<Self>) {
        let he = &self.cfg.hot_edge;
        let sig = format!(
            "{}|{}|{:.2}|{:.2}",
            he.enabled, he.edge, he.size, he.length
        );
        if sig == self.hot_signature && !self.hot_closed {
            return;
        }
        self.hot_signature = sig;
        self.destroy_hot_surface();
        if self.cfg.hot_edge.enabled {
            self.create_hot_surface(qh);
        } else {
            self.hot_shown = false;
            self.hide_at = None;
            self.pointer_on_hot = false;
        }
    }

    fn create_hot_surface(&mut self, qh: &QueueHandle<Self>) {
        let he = self.cfg.hot_edge.clone();
        let length = he.length.max(32.0).round() as u32;
        let thick = he.size.max(1.0).round() as u32;
        let (w, h) = match he.edge.as_str() {
            "left" | "right" => (thick, length),
            _ => (length, thick),
        };
        if w == 0 || h == 0 {
            return;
        }
        let surface = self.compositor.create_surface(qh, ());
        surface.set_buffer_scale(RENDER_SCALE as i32);
        let ls = self.layer_shell.get_layer_surface(
            &surface,
            None,
            zwlr_layer_shell_v1::Layer::Overlay,
            "cosmic-meta-osd-hotedge".into(),
            qh,
            (),
        );
        let mut anchor = zwlr_layer_surface_v1::Anchor::empty();
        match he.edge.as_str() {
            "bottom" => anchor |= zwlr_layer_surface_v1::Anchor::Bottom,
            "left" => anchor |= zwlr_layer_surface_v1::Anchor::Left,
            "right" => anchor |= zwlr_layer_surface_v1::Anchor::Right,
            _ => anchor |= zwlr_layer_surface_v1::Anchor::Top,
        }
        ls.set_anchor(anchor);
        ls.set_margin(0, 0, 0, 0);
        ls.set_exclusive_zone(0);
        ls.set_keyboard_interactivity(zwlr_layer_surface_v1::KeyboardInteractivity::None);
        ls.set_size(w, h);
        let region = self.compositor.create_region(qh, ());
        region.add(0, 0, w as i32, h as i32);
        surface.set_input_region(Some(&region));
        region.destroy();
        let pw = (w * RENDER_SCALE).max(1);
        let ph = (h * RENDER_SCALE).max(1);
        let pixels = vec![0u8; (pw * ph * 4) as usize];
        self.hot_buffer = self.make_shm_buffer(qh, pw, ph, &pixels);
        surface.commit();
        self.hot_surface = Some(surface);
        self.hot_layer_surface = Some(ls);
        self.hot_configured = false;
        self.hot_closed = false;
        self.log("hot edge surface created");
        let _ = self.conn.flush();
    }

    fn process_ripple_socket(&mut self, now_ms: i64) -> bool {
        let mut requests: Vec<String> = Vec::new();
        if let Some(listener) = &self.ripple_listener {
            loop {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
                        let _ = stream.set_write_timeout(Some(Duration::from_millis(200)));
                        let mut buf = Vec::new();
                        let mut tmp = [0u8; 1024];
                        loop {
                            match stream.read(&mut tmp) {
                                Ok(0) => break,
                                Ok(n) => {
                                    buf.extend_from_slice(&tmp[..n]);
                                    if buf.len() >= 4096 || buf.contains(&b'\n') {
                                        break;
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                        let text = String::from_utf8_lossy(&buf);
                        let line = text.lines().next().unwrap_or("").trim().to_string();
                        let (widget, amp) = parse_ripple_request(&line);
                        let ok = if widget.is_empty() {
                            false
                        } else {
                            let _ = amp;
                            let cfg = &self.cfg;
                            self.bar_model
                                .as_mut()
                                .map(|m| m.trigger_alert_name(cfg, &widget, now_ms))
                                .unwrap_or(false)
                        };
                        if ok {
                            let _ = stream.write_all(b"ok\n");
                            requests.push(widget);
                        } else {
                            let msg = if widget.is_empty() {
                                "error empty widget\n".to_string()
                            } else {
                                format!("error unknown or inactive widget: {widget}\n")
                            };
                            let _ = stream.write_all(msg.as_bytes());
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(_) => break,
                }
            }
        }
        if !requests.is_empty() {
            self.bar_dirty = true;
            for w in requests {
                self.log(&format!("manual center alert={w}"));
            }
            true
        } else {
            false
        }
    }

    fn state_is_fresh(&self, now_ms: i64) -> bool {
        self.state_loaded && self.state.is_fresh(now_ms)
    }

    fn update_visibility(&mut self, now_ms: i64) -> bool {
        let meta = self.state_is_fresh(now_ms);
        if meta {
            self.meta_hide_at = None;
        } else if self.meta_visible && self.visible && self.meta_hide_at.is_none() {
            let delay = self.cfg.meta_hide_delay_ms.max(0);
            if delay > 0 {
                self.meta_hide_at = Some(now_ms + delay);
            }
        }
        self.meta_visible = meta;
        let mut want = meta;
        if !meta {
            if let Some(t) = self.meta_hide_at {
                if now_ms < t {
                    want = true;
                } else {
                    self.meta_hide_at = None;
                }
            }
        }
        if !want && self.hot_shown {
            if self.pointer_inside_osd || self.pointer_on_hot || self.pointer_on_bar_hot {
                self.hide_at = None;
                want = true;
            } else if let Some(t) = self.hide_at {
                if now_ms < t {
                    want = true;
                } else {
                    self.hot_shown = false;
                    self.hide_at = None;
                }
            } else {
                let delay = self.cfg.hot_edge.hide_delay_ms.max(100);
                self.hide_at = Some(now_ms + delay);
                want = true;
            }
        }
        if want == self.visible {
            return false;
        }
        self.visible = want;
        for w in self.widgets.iter_mut() {
            w.set_visible(want);
        }
        if !want {
            self.destroy_surface();
            let _ = self.conn.flush();
        } else {
            self.next_anim_ms = 0;
            for w in self.widgets.iter_mut() {
                w.tick(now_ms);
            }
            self.redraw_pending = true;
            self.base_dirty = true;
        }
        true
    }

    fn render_if_visible(&mut self, qh: &QueueHandle<Self>, now_ms: i64) {
        if !self.visible {
            return;
        }
        let Some(layout) =
            compute_layout(&mut self.cfg, &self.state, &mut self.widgets, &mut self.text, now_ms)
        else {
            self.destroy_surface();
            return;
        };
        let w = layout.total_w.max(8.0).ceil() as u32;
        let h = layout.total_h.max(8.0).ceil() as u32;
        if self.closed {
            self.destroy_surface();
        }
        if self.surface.is_none() || self.req_w != w || self.req_h != h {
            self.create_surface(qh, w, h);
            return;
        }
        if !self.configured {
            return;
        }
        self.render_buffer(qh, &layout, now_ms);
    }

    fn setup_watch(&mut self) {
        if self.watch_wd >= 0 {
            return;
        }
        let md = match fs::metadata(&self.paths.runtime_dir) {
            Ok(m) if m.is_dir() => m,
            _ => return,
        };
        let _ = md;
        if let Ok(cpath) = CString::new(self.paths.runtime_dir.as_os_str().as_encoded_bytes()) {
            let mask = libc::IN_MOVED_TO
                | libc::IN_CLOSE_WRITE
                | libc::IN_CREATE
                | libc::IN_DELETE
                | libc::IN_DELETE_SELF
                | libc::IN_MOVE_SELF;
            let wd = unsafe { libc::inotify_add_watch(self.inotify_fd, cpath.as_ptr(), mask) };
            if wd >= 0 {
                self.watch_wd = wd;
                self.reload_state_file();
                self.reload_icons_file();
                self.reload_system_file();
                self.reload_bar_items_file();
            }
        }
    }

    fn process_inotify(&mut self) -> bool {
        if self.inotify_fd < 0 {
            return false;
        }
        let mut changed = false;
        let mut buf = [0u8; 8192];
        loop {
            let n = unsafe {
                libc::read(
                    self.inotify_fd,
                    buf.as_mut_ptr() as *mut libc::c_void,
                    buf.len(),
                )
            };
            if n <= 0 {
                break;
            }
            let n = n as usize;
            let mut off = 0usize;
            while off + std::mem::size_of::<libc::inotify_event>() <= n {
                let ev = unsafe {
                    std::ptr::read_unaligned(buf.as_ptr().add(off) as *const libc::inotify_event)
                };
                let rec_len = std::mem::size_of::<libc::inotify_event>() + ev.len as usize;
                off += rec_len;
                if ev.mask & libc::IN_Q_OVERFLOW != 0 {
                    changed |= self.reload_state_file();
                    changed |= self.reload_icons_file();
                    changed |= self.reload_system_file();
                    changed |= self.reload_bar_items_file();
                    continue;
                }
                if ev.mask & (libc::IN_DELETE_SELF | libc::IN_MOVE_SELF | libc::IN_IGNORED) != 0 {
                    if ev.wd == self.watch_wd {
                        self.watch_wd = -1;
                    }
                    changed |= self.reload_state_file();
                    continue;
                }
                if ev.len == 0 {
                    continue;
                }
                let name_ptr = unsafe { buf.as_ptr().add(off - ev.len as usize) };
                let name_bytes = unsafe { std::slice::from_raw_parts(name_ptr, ev.len as usize) };
                let name_bytes = &name_bytes[..name_bytes.iter().position(|b| *b == 0).unwrap_or(name_bytes.len())];
                let name = String::from_utf8_lossy(name_bytes);
                if name == "state.json" {
                    changed |= self.reload_state_file();
                } else if name == "icons.json" {
                    changed |= self.reload_icons_file();
                } else if name == "system.json" {
                    changed |= self.reload_system_file();
                } else if name == "bar-items.json" {
                    changed |= self.reload_bar_items_file();
                }
            }
        }
        changed
    }

}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for App {
    fn event(
        _state: &mut Self,
        _registry: &wl_registry::WlRegistry,
        _event: wl_registry::Event,
        _data: &GlobalListContents,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_buffer::WlBuffer, ()> for App {
    fn event(
        state: &mut Self,
        proxy: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            if let Some(idx) = state
                .buffers
                .iter()
                .position(|b| b.buffer.id() == proxy.id())
            {
                let b = state.buffers.remove(idx);
                unsafe {
                    libc::munmap(b.ptr as *mut libc::c_void, b.len);
                }
                b.buffer.destroy();
            }
        }
    }
}

impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, ()> for App {
    fn event(
        state: &mut Self,
        proxy: &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let is_osd = state
            .layer_surface
            .as_ref()
            .map(|l| l.id() == proxy.id())
            .unwrap_or(false);
        let is_hot = state
            .hot_layer_surface
            .as_ref()
            .map(|l| l.id() == proxy.id())
            .unwrap_or(false);
        let bar_idx = state
            .bar_islands
            .iter()
            .position(|i| i.layer_surface.as_ref().map(|l| l.id() == proxy.id()).unwrap_or(false));
        let is_bar_hot = state
            .bar_hotspot
            .as_ref()
            .map(|h| h.layer_surface.id() == proxy.id())
            .unwrap_or(false);
        match event {
            zwlr_layer_surface_v1::Event::Configure {
                serial,
                width,
                height,
            } => {
                proxy.ack_configure(serial);
                let _ = (width, height);
                if is_osd {
                    state.configured = true;
                    state.redraw_pending = true;
                    state.next_anim_ms = 0;
                } else if is_hot {
                    state.hot_configured = true;
                    state.log("hot edge configured");
                    if let (Some(surface), Some(buf)) =
                        (state.hot_surface.as_ref(), state.hot_buffer.as_ref())
                    {
                        surface.attach(Some(&buf.buffer), 0, 0);
                        surface.damage_buffer(0, 0, buf.pw as i32, buf.ph as i32);
                        surface.commit();
                        let _ = state.conn.flush();
                    }
                } else if let Some(idx) = bar_idx {
                    state.bar_islands[idx].configured = true;
                    state.bar_dirty = true;
                } else if is_bar_hot {
                    if let Some(hs) = state.bar_hotspot.as_mut() {
                        hs.configured = true;
                        if let Some(buf) = hs.buffer.as_ref() {
                            hs.surface.attach(Some(&buf.buffer), 0, 0);
                            hs.surface.damage_buffer(0, 0, buf.pw as i32, buf.ph as i32);
                            hs.surface.commit();
                        }
                    }
                    let _ = state.conn.flush();
                }
            }
            zwlr_layer_surface_v1::Event::Closed => {
                if is_osd {
                    state.closed = true;
                    state.redraw_pending = true;
                } else if is_hot {
                    state.hot_closed = true;
                } else if let Some(idx) = bar_idx {
                    state.bar_islands[idx].closed = true;
                    state.bar_dirty = true;
                } else if is_bar_hot {
                    if let Some(hs) = state.bar_hotspot.as_mut() {
                        hs.closed = true;
                    }
                    state.bar_dirty = true;
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for App {
    fn event(
        state: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _data: &(),
        _conn: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities { capabilities } = event {
            let has_pointer = match capabilities {
                WEnum::Value(caps) => caps.contains(wl_seat::Capability::Pointer),
                _ => false,
            };
            if has_pointer {
                if state.pointer.is_none() {
                    state.log("seat pointer created");
                    state.pointer = Some(seat.get_pointer(qh, ()));
                }
            } else if let Some(p) = state.pointer.take() {
                p.release();
            }
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for App {
    fn event(
        state: &mut Self,
        _pointer: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _data: &(),
        _conn: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter {
                surface,
                surface_x,
                surface_y,
                ..
            } => {
                if state
                    .surface
                    .as_ref()
                    .map(|s| s.id() == surface.id())
                    .unwrap_or(false)
                {
                    state.log(&format!("pointer enter osd x={surface_x} y={surface_y}"));
                    state.on_osd_enter(surface_x as f32, surface_y as f32);
                } else if state
                    .hot_surface
                    .as_ref()
                    .map(|s| s.id() == surface.id())
                    .unwrap_or(false)
                {
                    state.log("pointer enter hot");
                    state.on_hot_enter();
                } else if state
                    .bar_hotspot
                    .as_ref()
                    .map(|h| h.surface.id() == surface.id())
                    .unwrap_or(false)
                {
                    state.on_bar_hot_enter(qh);
                } else if state
                    .bar_islands
                    .iter()
                    .any(|i| i.surface.as_ref().map(|s| s.id() == surface.id()).unwrap_or(false))
                {
                    state.pointer_target = PointerTarget::BarOther;
                    state.log("pointer enter bar island");
                } else {
                    state.log("pointer enter other surface");
                }
            }
            wl_pointer::Event::Leave { surface, .. } => {
                if state
                    .surface
                    .as_ref()
                    .map(|s| s.id() == surface.id())
                    .unwrap_or(false)
                {
                    state.log("pointer leave osd");
                    state.on_osd_leave();
                } else if state
                    .hot_surface
                    .as_ref()
                    .map(|s| s.id() == surface.id())
                    .unwrap_or(false)
                {
                    state.log("pointer leave hot");
                    state.on_hot_leave();
                } else if state
                    .bar_hotspot
                    .as_ref()
                    .map(|h| h.surface.id() == surface.id())
                    .unwrap_or(false)
                {
                    state.on_bar_hot_leave(qh);
                } else if state.pointer_target == PointerTarget::BarOther {
                    state.pointer_target = PointerTarget::None;
                }
            }
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => {
                if state.pointer_target == PointerTarget::Osd {
                    state.pointer_pos = (surface_x as f32, surface_y as f32);
                    state.update_pointer_hover();
                }
            }
            wl_pointer::Event::Button {
                button,
                state: button_state,
                ..
            } => {
                if button == 0x110 {
                    if let WEnum::Value(wl_pointer::ButtonState::Pressed) = button_state {
                        if state.pointer_target == PointerTarget::Osd {
                            state.handle_osd_click();
                        } else if state.pointer_target == PointerTarget::BarHot {
                            state.on_bar_hot_click();
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_output::WlOutput, ()> for App {
    fn event(
        state: &mut Self,
        _output: &wl_output::WlOutput,
        event: wl_output::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_output::Event::Mode {
                flags,
                width,
                height,
                ..
            } => {
                if matches!(flags, WEnum::Value(f) if f.contains(wl_output::Mode::Current)) {
                    let _ = height;
                    state.output_mode_w = width as f32;
                    if !state.output_logical {
                        state.output_w = (width as f32 / state.output_scale.max(1.0)).max(1.0);
                    }
                    state.bar_dirty = true;
                }
            }
            wl_output::Event::Scale { factor } => {
                state.output_scale = (factor.max(1)) as f32;
                if !state.output_logical {
                    state.output_w = (state.output_mode_w / state.output_scale).max(1.0);
                }
                state.bar_dirty = true;
            }
            _ => {}
        }
    }
}

impl Dispatch<zxdg_output_manager_v1::ZxdgOutputManagerV1, ()> for App {
    fn event(
        _state: &mut Self,
        _proxy: &zxdg_output_manager_v1::ZxdgOutputManagerV1,
        _event: zxdg_output_manager_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<zxdg_output_v1::ZxdgOutputV1, ()> for App {
    fn event(
        state: &mut Self,
        _proxy: &zxdg_output_v1::ZxdgOutputV1,
        event: zxdg_output_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let zxdg_output_v1::Event::LogicalSize { width, height } = event {
            let _ = height;
            if width > 0 {
                state.output_w = width as f32;
                state.output_logical = true;
                state.bar_dirty = true;
            }
        }
    }
}

delegate_noop!(App: ignore wl_compositor::WlCompositor);
delegate_noop!(App: ignore wl_shm::WlShm);
delegate_noop!(App: ignore wl_shm_pool::WlShmPool);
delegate_noop!(App: ignore wl_surface::WlSurface);
delegate_noop!(App: ignore wl_region::WlRegion);
delegate_noop!(App: ignore zwlr_layer_shell_v1::ZwlrLayerShellV1);

fn bars_items_equal(a: &[osd_core::BarItem], b: &[osd_core::BarItem]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b.iter()).all(|(x, y)| {
        x.id == y.id
            && x.text == y.text
            && x.font == y.font
            && x.font_size == y.font_size
            && x.weight == y.weight
            && x.color == y.color
            && x.island == y.island
            && x.order == y.order
            && x.slots == y.slots
            && x.align == y.align
            && x.anchor_center == y.anchor_center
            && x.beat == y.beat
            && x.visible == y.visible
    })
}

fn run_daemon(paths: &RuntimePaths, verbose: bool) -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|e| format!("connect wayland: {e}"))?;
    let (globals, mut queue) =
        registry_queue_init::<App>(&conn).map_err(|e| format!("registry init: {e}"))?;
    let qh = queue.handle();
    let compositor = globals
        .bind::<wl_compositor::WlCompositor, _, _>(&qh, 1..=4, ())
        .map_err(|e| format!("bind wl_compositor: {e}"))?;
    let shm = globals
        .bind::<wl_shm::WlShm, _, _>(&qh, 1..=1, ())
        .map_err(|e| format!("bind wl_shm: {e}"))?;
    let layer_shell = globals
        .bind::<zwlr_layer_shell_v1::ZwlrLayerShellV1, _, _>(&qh, 1..=4, ())
        .map_err(|e| format!("bind wlr-layer-shell: {e}"))?;
    let seat = globals.bind::<wl_seat::WlSeat, _, _>(&qh, 1..=1, ()).ok();
    let output = globals.bind::<wl_output::WlOutput, _, _>(&qh, 1..=4, ()).ok();
    let xdg_output_manager = globals
        .bind::<zxdg_output_manager_v1::ZxdgOutputManagerV1, _, _>(&qh, 1..=3, ())
        .ok();
    let xdg_output = match (&xdg_output_manager, &output) {
        (Some(manager), Some(out)) => Some(manager.get_xdg_output(out, &qh, ())),
        _ => None,
    };

    let cfg = load_config(&paths.config_path);
    let registry = build_registry();
    let widgets = registry.build(&cfg);
    let inotify_fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
    let ripple_sock = paths.runtime_dir.join("ripple.sock");
    let _ = fs::remove_file(&ripple_sock);
    let ripple_listener = UnixListener::bind(&ripple_sock).ok().map(|l| {
        let _ = fs::set_permissions(&ripple_sock, fs::Permissions::from_mode(0o600));
        let _ = l.set_nonblocking(true);
        l
    });
    let mut app = App {
        paths: paths.clone(),
        verbose,
        cfg,
        registry,
        widgets,
        text: TextEngine::new(),
        icons: IconStore::new(),
        state: RuntimeState::default(),
        state_loaded: false,
        last_config_stat: None,
        config_check_at: 0,
        visible: false,
        next_anim_ms: 0,
        conn,
        compositor,
        shm,
        layer_shell,
        surface: None,
        layer_surface: None,
        req_w: 0,
        req_h: 0,
        configured: false,
        closed: false,
        buffers: Vec::new(),
        redraw_pending: true,
        base_pixmap: None,
        frame_canvas: None,
        argb_buf: Vec::new(),
        base_dirty: true,
        last_revisions: Vec::new(),
        meta_visible: false,
        meta_hide_at: None,
        hot_shown: false,
        hide_at: None,
        pointer_inside_osd: false,
        pointer_on_hot: false,
        pointer_target: PointerTarget::None,
        pointer_pos: (0.0, 0.0),
        pointer: None,
        _seat: seat,
        _output: output,
        _xdg_output_manager: xdg_output_manager,
        _xdg_output: xdg_output,
        output_logical: false,
        hot_surface: None,
        hot_layer_surface: None,
        hot_buffer: None,
        hot_configured: false,
        hot_closed: false,
        hot_signature: String::new(),
        bar_model: None,
        bar_islands: [
            BarIslandSurface::default(),
            BarIslandSurface::default(),
            BarIslandSurface::default(),
        ],
        bar_hotspot: None,
        bar_visible: false,
        bar_dirty: true,
        bar_ripple_active: false,
        bar_next_frame_at: 0,
        bar_next_tick_at: 0,
        fullscreen_check_at: 0,
        output_w: 1920.0,
        output_mode_w: 1920.0,
        output_scale: 1.0,
        pointer_on_bar_hot: false,
        last_interests: None,
        bar_content: bar_content::BarContent::new(),
        external_bar_items: Vec::new(),
        ripple_listener,
        inotify_fd,
        watch_wd: -1,
    };
    app.check_config(true);
    app.setup_watch();
    app.sync_hot_edge(&qh);
    app.log(&format!(
        "runtime={} config={}",
        paths.runtime_dir.display(),
        paths.config_path.display()
    ));

    app.config_check_at = monotonic_ms() + 1000;
    loop {
        let now = monotonic_ms();
        if app.watch_wd < 0 {
            app.setup_watch();
        }
        if now >= app.config_check_at {
            if app.check_config(false) {
                if app.visible {
                    app.destroy_surface();
                }
                app.sync_hot_edge(&qh);
            }
            app.config_check_at = now + 1000;
        }
        if app.hot_closed {
            app.sync_hot_edge(&qh);
        }
        if app.cfg.bar.enabled {
            if app.bar_islands.iter().any(|i| i.closed)
                || app.bar_hotspot.as_ref().map(|h| h.closed).unwrap_or(false)
            {
                app.bar_dirty = true;
            }
            if now >= app.bar_next_tick_at {
                let mut changed = false;
                if let Some(model) = app.bar_model.as_mut() {
                    changed = model.tick_widgets(now);
                }
                if changed {
                    app.bar_dirty = true;
                }
                let interval = app
                    .bar_model
                    .as_ref()
                    .and_then(|m| m.animation_interval_ms())
                    .unwrap_or(1000)
                    .max(100) as i64;
                app.bar_next_tick_at = now + interval;
            }
            if app.cfg.bar.hide_on_fullscreen && now >= app.fullscreen_check_at {
                app.send_control(serde_json::json!({ "action": "refresh" }));
                app.fullscreen_check_at = now + 1000;
            }
        }
        app.update_visibility(now);
        if app.visible {
            let interval = app
                .widgets
                .iter()
                .filter_map(|w| w.animation_interval_ms())
                .min()
                .unwrap_or(250)
                .max(20) as i64;
            if now >= app.next_anim_ms {
                let mut changed = false;
                for w in app.widgets.iter_mut() {
                    if w.tick(now) {
                        changed = true;
                    }
                }
                if changed {
                    // A media/clock change may alter content; redraw.
                    app.next_anim_ms = now + interval;
                    app.render_if_visible(&qh, now);
                } else {
                    app.next_anim_ms = now + interval;
                }
            }
        }

        if app.bar_dirty {
            app.sync_bar_surfaces(&qh, now);
            if app.bar_visible {
                app.render_bar(&qh, now, true);
            }
            app.bar_dirty = false;
            let active = if app.bar_visible {
                app.bar_model
                    .as_mut()
                    .map(|m| m.center_alert_active(now, &app.cfg))
                    .unwrap_or(false)
            } else {
                false
            };
            app.bar_ripple_active = active;
            if active {
                app.bar_next_frame_at = now + 16;
            }
        } else if app.bar_visible && app.cfg.bar.enabled {
            let active = app
                .bar_model
                .as_mut()
                .map(|m| m.center_alert_active(now, &app.cfg))
                .unwrap_or(false);
            if active {
                if now >= app.bar_next_frame_at {
                    app.render_bar_island(&qh, osd_bar::SIDE_CENTER, now);
                    app.bar_next_frame_at = now + 16;
                }
                app.bar_ripple_active = true;
            } else if app.bar_ripple_active {
                app.render_bar_island(&qh, osd_bar::SIDE_CENTER, now);
                app.bar_ripple_active = false;
            }
        } else if !app.cfg.bar.enabled && !app.bar_dirty {
            app.bar_ripple_active = false;
        }

        let mut timeout = if app.meta_visible {
            let stale_at = app.state.updated_ms + STATE_STALE_MS + 50;
            (stale_at - now).clamp(20, 250)
        } else if app.visible {
            let mut next_hide: Option<i64> = None;
            for t in [app.hide_at, app.meta_hide_at].into_iter().flatten() {
                next_hide = Some(next_hide.map(|v| v.min(t)).unwrap_or(t));
            }
            if let Some(t) = next_hide {
                (t - now).clamp(20, 250)
            } else {
                250
            }
        } else if app.watch_wd < 0 {
            500
        } else {
            1000
        };
        if app.visible {
            let anim_in = app.next_anim_ms - now;
            timeout = timeout.min(anim_in.clamp(20, 250));
        }
        let cfg_in = app.config_check_at - now;
        timeout = timeout.min(cfg_in.clamp(0, 1000));
        if app.cfg.bar.enabled && app.bar_visible {
            let tick_in = app.bar_next_tick_at - now;
            timeout = timeout.min(tick_in.clamp(20, 1000));
            if app.bar_ripple_active {
                let frame_in = app.bar_next_frame_at - now;
                timeout = timeout.min(frame_in.clamp(8, 100));
            }
        }
        if app.cfg.bar.enabled && app.cfg.bar.hide_on_fullscreen {
            let fs_in = app.fullscreen_check_at - now;
            timeout = timeout.min(fs_in.clamp(20, 1000));
        }

        // Poll Wayland + inotify.
        let mut pfds: Vec<libc::pollfd> = Vec::new();
        let read_guard = queue.prepare_read();
        let wl_idx = if let Some(guard) = &read_guard {
            let fd = guard.connection_fd().as_raw_fd();
            pfds.push(libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            });
            Some(pfds.len() - 1)
        } else {
            None
        };
        let ino_idx = if app.inotify_fd >= 0 {
            pfds.push(libc::pollfd {
                fd: app.inotify_fd,
                events: libc::POLLIN,
                revents: 0,
            });
            Some(pfds.len() - 1)
        } else {
            None
        };
        let ripple_idx = if let Some(listener) = &app.ripple_listener {
            pfds.push(libc::pollfd {
                fd: listener.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            });
            Some(pfds.len() - 1)
        } else {
            None
        };
        let ret = unsafe {
            libc::poll(
                pfds.as_mut_ptr(),
                pfds.len() as libc::nfds_t,
                timeout.max(0) as i32,
            )
        };
        if ret < 0 {
            let err = std::io::Error::last_os_error();
            drop(read_guard);
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(format!("poll failed: {err}"));
        }
        let wl_ready = wl_idx
            .map(|idx| pfds[idx].revents & libc::POLLIN != 0)
            .unwrap_or(false);
        if let Some(guard) = read_guard {
            if wl_ready {
                match guard.read() {
                    Ok(_) => {}
                    Err(wayland_client::backend::WaylandError::Io(e))
                        if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(format!("wayland read: {e}")),
                }
            }
            // Drop cancels read if we didn't read.
        }
        if let Err(e) = queue.dispatch_pending(&mut app) {
            return Err(format!("wayland dispatch: {e}"));
        }
        if let Some(idx) = ino_idx {
            if pfds[idx].revents & libc::POLLIN != 0 {
                if app.process_inotify() {
                    app.redraw_pending = true;
                }
            }
        }
        if let Some(idx) = ripple_idx {
            if pfds[idx].revents & libc::POLLIN != 0 {
                app.process_ripple_socket(monotonic_ms());
            }
        }
        app.update_visibility(monotonic_ms());
        if app.redraw_pending {
            app.redraw_pending = false;
            app.render_if_visible(&qh, monotonic_ms());
        }
        // Flush pending Wayland requests.
        let _ = app.conn.flush();
    }
}

