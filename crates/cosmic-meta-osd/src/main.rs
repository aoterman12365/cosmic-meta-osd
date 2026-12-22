use osd_core::config::load_config;
use osd_core::render::{Canvas, Rect as DrawRect, RENDER_SCALE};
use osd_core::{
    monotonic_ms, read_file_limited, DrawEnv, IconStore, MeasureEnv, OsdConfig, RuntimePaths,
    RuntimeState, TextEngine, Widget, WidgetAction, WidgetRegistry, STATE_STALE_MS,
};
use std::ffi::CString;
use std::fs;
use std::io::Write;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, RawFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;
use tiny_skia::{IntSize, Pixmap};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_pointer, wl_region, wl_registry, wl_seat, wl_shm, wl_shm_pool,
    wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, Proxy, QueueHandle, WEnum};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

const OSD_NAMESPACE: &str = "cosmic-meta-osd";

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut verbose = false;
    let mut print_state = false;
    let mut preview: Option<String> = None;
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
            other => {
                eprintln!("usage: cosmic-meta-osd [-v] [--print-state] [--preview OUTPUT.png]");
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

fn build_registry() -> WidgetRegistry {
    let mut reg = WidgetRegistry::new();
    reg.register("workspaces", || Box::new(widget_workspaces::WorkspacesWidget::new()));
    reg.register("separator", || Box::new(widget_separator::SeparatorWidget::new()));
    reg.register("media", || Box::new(widget_media::MediaWidget::new()));
    reg.register("system", || Box::new(widget_system::SystemWidget::new()));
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
    hot_surface: Option<wl_surface::WlSurface>,
    hot_layer_surface: Option<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1>,
    hot_buffer: Option<ShmBuffer>,
    hot_configured: bool,
    hot_closed: bool,
    hot_signature: String,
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
            } else {
                PointerTarget::None
            };
        }
        self.pointer_inside_osd = false;
        self.pointer_pos = (0.0, 0.0);
        self.clear_pointer_hover();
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
        let pos = self.cfg.position.as_str();
        let mut anchor = zwlr_layer_surface_v1::Anchor::empty();
        if pos.contains("bottom") {
            anchor |= zwlr_layer_surface_v1::Anchor::Bottom;
        } else {
            anchor |= zwlr_layer_surface_v1::Anchor::Top;
        }
        if pos.contains("left") {
            anchor |= zwlr_layer_surface_v1::Anchor::Left;
        } else if pos.contains("right") {
            anchor |= zwlr_layer_surface_v1::Anchor::Right;
        }
        ls.set_anchor(anchor);
        ls.set_margin(
            self.cfg.margin_top,
            self.cfg.margin_right,
            self.cfg.margin_bottom,
            self.cfg.margin_left,
        );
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
            || self.state.workspaces != new_state.workspaces;
        self.state = new_state;
        self.state_loaded = true;
        if changed {
            self.base_dirty = true;
        }
        changed
    }

    fn reload_system_file(&mut self) -> bool {
        let Some(text) = read_file_limited(&self.paths.system_path, 8 * 1024 * 1024) else {
            if self.state.system.parsed {
                self.state.system = osd_core::SystemInfo::default();
                self.base_dirty = true;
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
        self.log(&format!(
            "config reloaded: layout={:?} scale={:.2}",
            self.cfg.layout, self.cfg.ui_scale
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
            if self.pointer_inside_osd || self.pointer_on_hot {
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
                }
            }
            zwlr_layer_surface_v1::Event::Closed => {
                if is_osd {
                    state.closed = true;
                    state.redraw_pending = true;
                } else if is_hot {
                    state.hot_closed = true;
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
        _qh: &QueueHandle<Self>,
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
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

delegate_noop!(App: ignore wl_compositor::WlCompositor);
delegate_noop!(App: ignore wl_shm::WlShm);
delegate_noop!(App: ignore wl_shm_pool::WlShmPool);
delegate_noop!(App: ignore wl_surface::WlSurface);
delegate_noop!(App: ignore wl_region::WlRegion);
delegate_noop!(App: ignore zwlr_layer_shell_v1::ZwlrLayerShellV1);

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

    let cfg = load_config(&paths.config_path);
    let registry = build_registry();
    let widgets = registry.build(&cfg);
    let inotify_fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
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
        hot_surface: None,
        hot_layer_surface: None,
        hot_buffer: None,
        hot_configured: false,
        hot_closed: false,
        hot_signature: String::new(),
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
        app.update_visibility(monotonic_ms());
        if app.redraw_pending {
            app.redraw_pending = false;
            app.render_if_visible(&qh, monotonic_ms());
        }
        // Flush pending Wayland requests.
        let _ = app.conn.flush();
    }
}

