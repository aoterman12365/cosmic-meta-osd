use meta_ui::{Action, DataStore, LayoutTree, Size as UiSize, Template, Theme, UiRuntime, UiSpec};
use osd_core::config::{load_config, BarAnchorX, OsdAnchor};
use osd_core::render::{Canvas, RENDER_SCALE};
use osd_core::{
    monotonic_ms, read_file_limited, OsdConfig, RuntimePaths, RuntimeState, STATE_STALE_MS,
};
use std::collections::HashMap;
use std::ffi::CString;
use std::fs;
use std::io::{Read, Write};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, RawFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::{
    wl_compositor, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface,
};
use wayland_client::{Connection, QueueHandle};
use wayland_protocols::xdg::xdg_output::zv1::client::{
    zxdg_output_manager_v1, zxdg_output_v1,
};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

const OSD_NAMESPACE: &str = "meta-shell";
const BAR_SIDES: usize = 3;
const BAR_SIDE_LEFT: usize = 0;
const BAR_SIDE_RIGHT: usize = 2;

mod wayland;
use wayland::{BarHotspot, BarIslandSurface, HostedSpec, HostedSurface, PointerTarget, ShmBuffer};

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
                eprintln!("usage: meta-shell [-v] [--print-state] [--preview OUTPUT.png] [--trigger-ripple WIDGET [--ripple-amplitude N]]");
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
                eprintln!("meta-shell: trigger ripple failed: {e}");
                std::process::exit(1);
            }
        }
        return;
    }
    if let Some(out) = preview {
        if let Err(e) = run_preview(&paths, &out, verbose) {
            eprintln!("meta-shell: preview failed: {e}");
            std::process::exit(1);
        }
        return;
    }
    if let Err(e) = run_daemon(&paths, verbose) {
        eprintln!("meta-shell: {e}");
        std::process::exit(1);
    }
}

fn send_ripple_trigger(paths: &RuntimePaths, widget: &str, _amplitude: f32) -> Result<String, String> {
    let path = paths.runtime_dir.join("bar.sock");
    let mut stream = UnixStream::connect(&path)
        .map_err(|e| format!("connect {}: {e} (is meta-shell-bar running?)", path.display()))?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
    let line = format!(
        "{}\n",
        serde_json::json!({ "action": "trigger_alert", "widget": widget })
    );
    stream
        .write_all(line.as_bytes())
        .map_err(|e| format!("write request: {e}"))?;
    let mut reply = String::new();
    let _ = stream.read_to_string(&mut reply);
    if reply.trim().is_empty() {
        return Err("no reply from daemon".into());
    }
    if reply.starts_with("ok") {
        Ok(reply)
    } else {
        Err(reply.trim().to_string())
    }
}



fn send_action_socket(
    runtime_dir: &Path,
    socket: &str,
    message: Option<&str>,
    payload: Option<&serde_json::Value>,
) -> Result<(), String> {
    let expanded = if let Ok(rt) = std::env::var("XDG_RUNTIME_DIR") {
        socket.replace("$XDG_RUNTIME_DIR", &rt)
    } else {
        socket.to_string()
    };
    let path = if let Some(rest) = expanded.strip_prefix("~/") {
        std::env::var("HOME")
            .map(|h| Path::new(&h).join(rest))
            .unwrap_or_else(|_| Path::new(&expanded).to_path_buf())
    } else if expanded.starts_with('/') {
        Path::new(&expanded).to_path_buf()
    } else {
        runtime_dir.join(&expanded)
    };
    let mut stream = UnixStream::connect(&path)
        .map_err(|e| format!("connect {}: {e}", path.display()))?;
    let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));
    if let Some(p) = payload {
        let mut line = p.to_string();
        line.push('\n');
        stream
            .write_all(line.as_bytes())
            .map_err(|e| format!("write {}: {e}", path.display()))?;
    } else if let Some(msg) = message {
        if !msg.is_empty() {
            stream
                .write_all(msg.as_bytes())
                .map_err(|e| format!("write {}: {e}", path.display()))?;
        }
    }
    Ok(())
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


struct App {
    paths: RuntimePaths,
    verbose: bool,
    cfg: OsdConfig,
    state: RuntimeState,
    state_loaded: bool,
    last_config_stat: Option<ConfigStat>,
    config_check_at: i64,
    visible: bool,
    osd_layout: Option<LayoutTree>,
    osd_tick_at: i64,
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
    argb_buf: Vec<u8>,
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
    // declarative meta-ui shared by bar and OSD
    ui_runtime: UiRuntime,
    ui_template: Option<Template>,
    template_path: PathBuf,
    template_stat: Option<ConfigStat>,
    data: DataStore,
    local_hm: String,
    bar_layouts: [Option<LayoutTree>; BAR_SIDES],
    theme_path: PathBuf,
    theme_stat: Option<ConfigStat>,
    bar_islands: [BarIslandSurface; BAR_SIDES],
    bar_hotspot: Option<BarHotspot>,
    bar_visible: bool,
    bar_dirty: bool,
    hosted_surfaces: HashMap<String, HostedSurface>,
    hosted_layouts: HashMap<String, LayoutTree>,
    hosted_dirty: bool,
    fullscreen_check_at: i64,
    output_w: f32,
    output_mode_w: f32,
    output_scale: f32,
    pointer_on_bar_hot: bool,
    suppress_meta: bool,
    // inotify
    inotify_fd: RawFd,
    watch_wd: i32,
}

impl App {
    fn log(&self, msg: &str) {
        if self.verbose {
            eprintln!("meta-shell: {msg}");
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
                b"meta-shell\0".as_ptr() as *const libc::c_char,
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

    fn render_osd(&mut self, qh: &QueueHandle<Self>) {
        let Some(tree) = self.osd_layout.clone() else {
            return;
        };
        let w = self.req_w.max(8) as f32;
        let h = self.req_h.max(8) as f32;
        let Some(mut canvas) = Canvas::new(w, h) else {
            return;
        };
        let vb = tree.visual_bounds;
        let origin = (-vb.x, -vb.y);
        self.ui_runtime
            .render_layout(&tree, &mut canvas, origin, 1.0);
        let pw = canvas.pixmap.width();
        let ph = canvas.pixmap.height();
        let stride = pw * 4;
        let size = (stride * ph) as usize;
        canvas.to_argb8888(&mut self.argb_buf);
        if self.argb_buf.len() != size {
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
    }

    fn destroy_hosted_surface(&mut self, name: &str) {
        if let Some(hs) = self.hosted_surfaces.get_mut(name) {
            if let Some(ls) = hs.layer_surface.take() {
                ls.destroy();
            }
            if let Some(surface) = hs.surface.take() {
                surface.destroy();
            }
            hs.configured = false;
            hs.closed = false;
            hs.req_w = 0;
            hs.req_h = 0;
        }
    }

    fn create_hosted_surface(
        &mut self,
        qh: &QueueHandle<Self>,
        name: &str,
        w: u32,
        h: u32,
        spec: HostedSpec,
    ) {
        self.destroy_hosted_surface(name);
        let surface = self.compositor.create_surface(qh, ());
        surface.set_buffer_scale(RENDER_SCALE as i32);
        let layer = match spec.layer {
            0 => zwlr_layer_shell_v1::Layer::Background,
            1 => zwlr_layer_shell_v1::Layer::Bottom,
            2 => zwlr_layer_shell_v1::Layer::Top,
            _ => zwlr_layer_shell_v1::Layer::Overlay,
        };
        let ls = self.layer_shell.get_layer_surface(
            &surface,
            None,
            layer,
            spec.namespace.clone().into(),
            qh,
            (),
        );
        let mut anchor = zwlr_layer_surface_v1::Anchor::empty();
        if spec.anchor.0 {
            anchor |= zwlr_layer_surface_v1::Anchor::Top;
        }
        if spec.anchor.1 {
            anchor |= zwlr_layer_surface_v1::Anchor::Bottom;
        }
        if spec.anchor.2 {
            anchor |= zwlr_layer_surface_v1::Anchor::Left;
        }
        if spec.anchor.3 {
            anchor |= zwlr_layer_surface_v1::Anchor::Right;
        }
        ls.set_anchor(anchor);
        ls.set_margin(
            spec.margin.0,
            spec.margin.1,
            spec.margin.2,
            spec.margin.3,
        );
        ls.set_exclusive_zone(spec.exclusive_zone);
        ls.set_keyboard_interactivity(
            zwlr_layer_surface_v1::KeyboardInteractivity::None,
        );
        ls.set_size(w, h);
        let region = self.compositor.create_region(qh, ());
        if spec.input_full {
            region.add(0, 0, w as i32, h as i32);
        }
        surface.set_input_region(Some(&region));
        region.destroy();
        surface.commit();
        let entry = self.hosted_surfaces.entry(name.to_string()).or_default();
        entry.surface = Some(surface);
        entry.layer_surface = Some(ls);
        entry.req_w = w;
        entry.req_h = h;
        entry.configured = false;
        entry.closed = false;
        entry.spec = Some(spec);
        let _ = self.conn.flush();
    }

    fn render_hosted_surface(&mut self, qh: &QueueHandle<Self>, name: &str) {
        let Some(tree) = self.hosted_layouts.get(name).cloned() else {
            return;
        };
        let Some(hs) = self.hosted_surfaces.get(name) else {
            return;
        };
        if hs.surface.is_none() || !hs.configured || hs.closed {
            return;
        }
        let w = hs.req_w.max(8) as f32;
        let h = hs.req_h.max(8) as f32;
        let Some(mut canvas) = Canvas::new(w, h) else {
            return;
        };
        let vb = tree.visual_bounds;
        let origin = (-vb.x, -vb.y);
        self.ui_runtime
            .render_layout(&tree, &mut canvas, origin, 1.0);
        let pw = canvas.pixmap.width();
        let ph = canvas.pixmap.height();
        let mut pixels = Vec::new();
        canvas.to_argb8888(&mut pixels);
        let Some(buf) = self.make_shm_buffer(qh, pw, ph, &pixels) else {
            return;
        };
        let buffer = buf.buffer.clone();
        self.buffers.push(buf);
        if let Some(surface) = self
            .hosted_surfaces
            .get(name)
            .and_then(|hs| hs.surface.as_ref())
        {
            surface.attach(Some(&buffer), 0, 0);
            surface.damage_buffer(0, 0, pw as i32, ph as i32);
            surface.commit();
            let _ = self.conn.flush();
        }
    }

    fn sync_hosted_surfaces(&mut self, qh: &QueueHandle<Self>) {
        let Some(template) = self.ui_template.as_ref() else {
            let names: Vec<String> = self.hosted_surfaces.keys().cloned().collect();
            for name in names {
                self.destroy_hosted_surface(&name);
            }
            self.hosted_surfaces.clear();
            self.hosted_layouts.clear();
            return;
        };
        let names = template.hosted_surface_names();
        let stale: Vec<String> = self
            .hosted_surfaces
            .keys()
            .filter(|name| !names.iter().any(|n| n == *name))
            .cloned()
            .collect();
        for name in stale {
            self.destroy_hosted_surface(&name);
            self.hosted_surfaces.remove(&name);
            self.hosted_layouts.remove(&name);
        }

        for name in names {
            if self
                .hosted_surfaces
                .get(&name)
                .map(|hs| hs.closed)
                .unwrap_or(false)
            {
                self.destroy_hosted_surface(&name);
            }
            let Some(decl) = self
                .ui_template
                .as_ref()
                .and_then(|t| t.surface_decl(&name))
            else {
                continue;
            };
            let spec = HostedSpec {
                namespace: decl.namespace.clone().unwrap_or_else(|| name.clone()),
                anchor: (
                    decl.anchor_top,
                    decl.anchor_bottom,
                    decl.anchor_left,
                    decl.anchor_right,
                ),
                margin: (
                    decl.margin_top.round() as i32,
                    decl.margin_right.round() as i32,
                    decl.margin_bottom.round() as i32,
                    decl.margin_left.round() as i32,
                ),
                exclusive_zone: decl.exclusive_zone,
                layer: match decl.layer.as_str() {
                    "background" => 0,
                    "bottom" => 1,
                    "top" => 2,
                    _ => 3,
                },
                input_full: decl.input == "full",
            };
            let Some(surface_spec) = self.surface_spec(&name) else {
                self.hosted_layouts.remove(&name);
                self.destroy_hosted_surface(&name);
                continue;
            };
            let tree = self.ui_runtime.layout(&surface_spec, UiSize::default());
            let vb = tree.visual_bounds;
            if tree.root.rect.w <= 0.0
                || tree.root.rect.h <= 0.0
                || vb.w <= 0.0
                || vb.h <= 0.0
            {
                self.hosted_layouts.remove(&name);
                self.destroy_hosted_surface(&name);
                continue;
            }
            let w = vb.w.ceil().max(8.0) as u32;
            let h = vb.h.ceil().max(8.0) as u32;
            self.hosted_layouts.insert(name.clone(), tree);
            let need_create = self
                .hosted_surfaces
                .get(&name)
                .map(|hs| {
                    hs.surface.is_none()
                        || hs.closed
                        || hs.req_w != w
                        || hs.req_h != h
                        || hs.spec.as_ref() != Some(&spec)
                })
                .unwrap_or(true);
            if need_create {
                self.create_hosted_surface(qh, &name, w, h, spec);
                continue;
            }
            if self
                .hosted_surfaces
                .get(&name)
                .map(|hs| hs.configured)
                .unwrap_or(false)
            {
                self.render_hosted_surface(qh, &name);
            }
        }
    }

    fn reload_state_file(&mut self) -> bool {
        let text = match read_file_limited(&self.paths.state_path, 8 * 1024 * 1024) {
            Some(t) => t,
            None => {
                if self.state_loaded {
                    self.state_loaded = false;
                    self.state = RuntimeState::default();
                    return true;
                }
                return false;
            }
        };
        let Some(new_state) = osd_core::parse_state(&text) else {
            return false;
        };
        let changed = !self.state_loaded
            || self.state.meta_held != new_state.meta_held
            || self.state.fullscreen != new_state.fullscreen
            || self.state.workspaces != new_state.workspaces;
        self.state = new_state;
        self.state_loaded = true;
        if changed {
            self.bar_dirty = true;
        }
        changed
    }

    fn reload_template_if_changed(&mut self, force: bool) -> bool {
        let st = config_stat(&self.template_path);
        if !force && st == self.template_stat {
            return false;
        }
        self.template_stat = st;
        let parsed = if let Some(st_text) = read_file_limited(&self.template_path, 4 * 1024 * 1024) {
            match Template::parse(&st_text) {
                Ok(t) => Some(t),
                Err(e) => {
                    self.log(&format!("ui-template.json: {e}"));
                    None
                }
            }
        } else {
            Template::parse(include_str!("../../../examples/ui-template.json")).ok()
        };
        if let Some(t) = parsed {
            self.ui_template = Some(t);
            self.bar_dirty = true;
            self.hosted_dirty = true;
            self.redraw_pending = true;
            self.log(&format!("template loaded: {}", self.template_path.display()));
            return true;
        }
        false
    }

    fn reload_data_namespace(&mut self, file_name: &str) -> bool {
        if !file_name.starts_with("data-") || !file_name.ends_with(".json") {
            return false;
        }
        let ns = &file_name[5..file_name.len() - 5];
        if ns.is_empty() {
            return false;
        }
        let path = self.paths.runtime_dir.join(file_name);
        match read_file_limited(&path, 8 * 1024 * 1024)
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        {
            Some(value) => self.data.insert(ns.to_string(), value),
            None => self.data.remove(ns),
        }
        self.bar_dirty = true;
        self.hosted_dirty = true;
        self.redraw_pending = true;
        true
    }

    fn reload_all_data(&mut self) {
        if let Ok(rd) = fs::read_dir(&self.paths.runtime_dir) {
            for ent in rd.flatten() {
                let name = ent.file_name().to_string_lossy().into_owned();
                if name.starts_with("data-") && name.ends_with(".json") {
                    self.reload_data_namespace(&name);
                }
            }
        }
    }

    fn update_local_data(&mut self) -> bool {
        let hm = format_local_hm();
        if hm == self.local_hm {
            return false;
        }
        self.local_hm = hm.clone();
        self.data
            .insert("local", serde_json::json!({ "hm": hm }));
        self.bar_dirty = true;
        self.hosted_dirty = true;
        true
    }

    fn surface_spec(&self, name: &str) -> Option<UiSpec> {
        let template = self.ui_template.as_ref()?;
        match template.surface_spec(name, &self.data) {
            Ok(spec) => spec,
            Err(e) => {
                if self.verbose {
                    eprintln!("meta-shell: template surface {name}: {e}");
                }
                None
            }
        }
    }

    fn reload_theme_if_changed(&mut self, force: bool) -> bool {
        let st = config_stat(&self.theme_path);
        if !force && st == self.theme_stat {
            return false;
        }
        self.theme_stat = st;
        match Theme::load(&self.theme_path) {
            Ok(theme) => {
                self.ui_runtime = UiRuntime::new(theme);
                self.bar_dirty = true;
                self.hosted_dirty = true;
                self.osd_layout = None;
                self.redraw_pending = true;
                self.log(&format!("theme loaded: {}", self.theme_path.display()));
                true
            }
            Err(e) => {
                if st.is_some() {
                    self.log(&format!("theme load failed: {e}"));
                }
                false
            }
        }
    }

    fn check_config(&mut self, force: bool) -> bool {
        let st = config_stat(&self.paths.config_path);
        if !force && st == self.last_config_stat {
            return false;
        }
        self.last_config_stat = st;
        self.cfg = load_config(&self.paths.config_path);
        self.destroy_bar_surfaces();
        self.bar_dirty = true;
        self.log(&format!(
            "config reloaded: scale={:.2} bar={}",
            self.cfg.ui_scale, self.cfg.bar.enabled
        ));
        self.redraw_pending = true;
        true
    }

    fn send_control_to(&self, socket: &str, payload: &serde_json::Value) {
        let path = self.paths.runtime_dir.join(socket);
        if let Ok(mut stream) = UnixStream::connect(path) {
            let _ = stream.set_write_timeout(Some(Duration::from_millis(100)));
            let mut line = payload.to_string();
            line.push('\n');
            let _ = stream.write_all(line.as_bytes());
        }
    }

    fn send_control(&self, payload: serde_json::Value) {
        self.send_control_to("workspaces.sock", &payload);
    }

    fn handle_osd_click(&mut self) {
        let (x, y) = self.pointer_pos;
        let hit = self.osd_layout.as_ref().and_then(|tree| {
            let vb = tree.visual_bounds;
            tree.hit_test(x + vb.x, y + vb.y)
                .map(|h| (h.id, h.action))
        });
        let Some((id, action)) = hit else {
            return;
        };
        match action {
            Action::Id(action) => {
                self.log(&format!("click: id={:?} action={action}", id));
            }
            Action::Ipc(ipc) => {
                self.log(&format!(
                    "click: id={:?} hide_osd={} socket={:?}",
                    id, ipc.hide_osd, ipc.socket
                ));
                if ipc.hide_osd {
                    self.force_hide_osd(monotonic_ms());
                }
                if let Some(sock) = ipc.socket.as_deref() {
                    if let Err(e) = send_action_socket(
                        &self.paths.runtime_dir,
                        sock,
                        ipc.message.as_deref(),
                        ipc.payload.as_ref(),
                    ) {
                        self.log(&format!("click: socket {sock} failed: {e}"));
                    }
                }
            }
        }
    }

    fn force_hide_osd(&mut self, now_ms: i64) {
        self.suppress_meta = true;
        self.meta_visible = false;
        self.meta_hide_at = None;
        self.hot_shown = false;
        self.hide_at = None;
        self.update_visibility(now_ms);
    }

    fn on_osd_enter(&mut self, x: f32, y: f32) {
        self.pointer_target = PointerTarget::Osd;
        self.pointer_inside_osd = true;
        self.pointer_pos = (x, y);
        self.hide_at = None;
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
        if !self.meta_visible && self.hot_shown && self.hide_at.is_none() {
            let delay = self.cfg.hot_edge.hide_delay_ms.max(100);
            self.hide_at = Some(monotonic_ms() + delay);
        }
    }

    fn on_hot_enter(&mut self) {
        self.suppress_meta = false;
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
        self.suppress_meta = false;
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
        for side in 0..BAR_SIDES {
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
            "meta-shell-bar".into(),
            qh,
            (),
        );
        ls.set_anchor(zwlr_layer_surface_v1::Anchor::Top | zwlr_layer_surface_v1::Anchor::Left);
        ls.set_margin(0, 0, 0, margin_left);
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
        self.bar_islands[side].margin_left = margin_left;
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
            "meta-shell-bar-hotspot".into(),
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


    fn sync_bar_surfaces(&mut self, qh: &QueueHandle<Self>, _now_ms: i64) {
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

        let specs = [
            self.surface_spec("bar.left"),
            self.surface_spec("bar.center"),
            self.surface_spec("bar.right"),
        ];
        for side in 0..BAR_SIDES {
            self.bar_layouts[side] = specs[side]
                .as_ref()
                .map(|spec| self.ui_runtime.layout(spec, UiSize::default()));
        }
        let has_any = self.bar_layouts.iter().any(|l| {
            l.as_ref()
                .map(|t| t.root.rect.w > 0.0 && t.root.rect.h > 0.0)
                .unwrap_or(false)
        });
        if !has_any {
            self.destroy_bar_surfaces();
            return;
        }

        self.bar_visible = true;
        let ay = self.cfg.bar.anchor_y;
        let ax = self.bar_anchor_screen_x();
        for side in 0..BAR_SIDES {
            if self.bar_layouts[side].is_none() {
                if self.bar_islands[side].surface.is_some()
                    || self.bar_islands[side].layer_surface.is_some()
                {
                    self.destroy_bar_island(side);
                }
                continue;
            }
            let (vb, root_w, root_h) = {
                let tree = self.bar_layouts[side].as_ref().unwrap();
                (tree.visual_bounds, tree.root.rect.w, tree.root.rect.h)
            };
            if vb.w <= 0.0 || vb.h <= 0.0 || root_w <= 0.0 || root_h <= 0.0 {
                self.destroy_bar_island(side);
                continue;
            }
            let desired_left = match side {
                BAR_SIDE_LEFT => self.cfg.bar.left_offset,
                BAR_SIDE_RIGHT => self.output_w - self.cfg.bar.right_offset - root_w,
                _ => ax - root_w * 0.5,
            };
            let ml = (desired_left + vb.x).round().max(0.0) as i32;
            let origin_y = ay - root_h * 0.5;
            let bottom = origin_y + vb.y + vb.h;
            let sw = vb.w.ceil().max(8.0) as u32;
            let sh = bottom.ceil().max(8.0) as u32;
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

    fn render_bar_island(&mut self, qh: &QueueHandle<Self>, side: usize) {
        if !self.bar_visible {
            return;
        }
        if self.bar_islands[side].surface.is_none()
            || !self.bar_islands[side].configured
            || self.bar_islands[side].closed
        {
            return;
        }
        let Some(tree) = self.bar_layouts[side].clone() else {
            return;
        };
        let surf_w = self.bar_islands[side].req_w;
        let surf_h = self.bar_islands[side].req_h;
        let vb = tree.visual_bounds;
        let root_h = tree.root.rect.h;
        let origin = (-vb.x, self.cfg.bar.anchor_y - root_h * 0.5);
        let Some(mut canvas) = Canvas::new(surf_w as f32, surf_h as f32) else {
            return;
        };
        self.ui_runtime
            .render_layout(&tree, &mut canvas, origin, 1.0);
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

    fn render_bar(&mut self, qh: &QueueHandle<Self>, _now_ms: i64, force: bool) {
        if !self.bar_visible || !force {
            return;
        }
        for side in 0..BAR_SIDES {
            if self.bar_layouts[side].is_some() {
                self.render_bar_island(qh, side);
            }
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
            "meta-shell-hotedge".into(),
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
        let raw_meta = self.state_is_fresh(now_ms);
        if !raw_meta {
            self.suppress_meta = false;
        }
        let meta = raw_meta && !self.suppress_meta;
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
        if !want {
            self.destroy_surface();
            let _ = self.conn.flush();
        } else {
            self.osd_tick_at = 0;
            self.redraw_pending = true;
        }
        true
    }

    fn render_if_visible(&mut self, qh: &QueueHandle<Self>, _now_ms: i64) {
        if !self.visible {
            return;
        }
        let Some(spec) = self.surface_spec("osd") else {
            self.osd_layout = None;
            self.destroy_surface();
            return;
        };
        let tree = self.ui_runtime.layout(&spec, UiSize::default());
        let vb = tree.visual_bounds;
        if tree.root.rect.w <= 0.0 || tree.root.rect.h <= 0.0 || vb.w <= 0.0 || vb.h <= 0.0 {
            self.osd_layout = None;
            self.destroy_surface();
            return;
        }
        let w = vb.w.ceil().max(8.0) as u32;
        let h = vb.h.ceil().max(8.0) as u32;
        self.osd_layout = Some(tree);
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
        self.render_osd(qh);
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
                self.reload_all_data();
                self.update_local_data();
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
                    let _ = self.reload_state_file();
                    self.reload_all_data();
                    changed = true;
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
                } else if self.reload_data_namespace(&name) {
                    changed = true;
                }
            }
        }
        changed
    }

}


fn run_preview(paths: &RuntimePaths, out: &str, verbose: bool) -> Result<(), String> {
    let template_path = paths
        .config_path
        .parent()
        .map(|p| p.join("ui-template.json"))
        .unwrap_or_else(|| PathBuf::from("ui-template.json"));
    let template = if let Some(text) = read_file_limited(&template_path, 4 * 1024 * 1024) {
        Template::parse(&text).map_err(|e| format!("parse {}: {e}", template_path.display()))?
    } else {
        Template::parse(include_str!("../../../examples/ui-template.json"))
            .map_err(|e| format!("builtin ui template: {e}"))?
    };
    let mut data = DataStore::new();
    if let Ok(rd) = fs::read_dir(&paths.runtime_dir) {
        for ent in rd.flatten() {
            let name = ent.file_name().to_string_lossy().into_owned();
            if name.starts_with("data-") && name.ends_with(".json") {
                if let Some(text) = read_file_limited(&ent.path(), 8 * 1024 * 1024) {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                        let ns = &name[5..name.len() - 5];
                        data.insert(ns.to_string(), v);
                    }
                }
            }
        }
    }
    data.insert("local", serde_json::json!({ "hm": format_local_hm() }));
    let spec = template
        .surface_spec("osd", &data)
        .map_err(|e| format!("instantiate osd: {e}"))?
        .ok_or_else(|| "template has no osd surface".to_string())?;
    let config_dir = paths
        .config_path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_default();
    let theme_path = config_dir.join("theme.json");
    let theme = Theme::load(&theme_path).unwrap_or_else(|_| {
        let base = theme_path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_default();
        Theme::parse("{}", base).unwrap_or_default()
    });
    let mut runtime = UiRuntime::new(theme);
    let tree = runtime.layout(&spec, UiSize::default());
    let vb = tree.visual_bounds;
    let w = vb.w.max(8.0);
    let h = vb.h.max(8.0);
    let mut canvas = Canvas::new(w, h).ok_or_else(|| "cannot allocate canvas".to_string())?;
    runtime.render_layout(&tree, &mut canvas, (-vb.x, -vb.y), 1.0);
    let pw = canvas.pixmap.width();
    let ph = canvas.pixmap.height();
    let raw = canvas.pixmap.take_demultiplied();
    let img = image::RgbaImage::from_raw(pw, ph, raw)
        .ok_or_else(|| "image buffer failed".to_string())?;
    img.save(out).map_err(|e| format!("save {out}: {e}"))?;
    if verbose {
        eprintln!("meta-shell: preview written to {out}");
    }
    Ok(())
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
    let inotify_fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
    let config_dir = paths
        .config_path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_default();
    let theme_path = config_dir.join("theme.json");
    let template_path = config_dir.join("ui-template.json");
    let theme = Theme::load(&theme_path).unwrap_or_else(|_| {
        let base = theme_path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_default();
        Theme::parse("{}", base).unwrap_or_default()
    });
    let ui_runtime = UiRuntime::new(theme);
    let mut app = App {
        paths: paths.clone(),
        verbose,
        cfg,
        state: RuntimeState::default(),
        state_loaded: false,
        last_config_stat: None,
        config_check_at: 0,
        visible: false,
        osd_layout: None,
        osd_tick_at: 0,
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
        argb_buf: Vec::new(),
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
        ui_runtime,
        ui_template: None,
        template_path,
        template_stat: None,
        data: DataStore::new(),
        local_hm: String::new(),
        bar_layouts: [None, None, None],
        theme_path,
        theme_stat: None,
        bar_islands: [
            BarIslandSurface::default(),
            BarIslandSurface::default(),
            BarIslandSurface::default(),
        ],
        bar_hotspot: None,
        bar_visible: false,
        bar_dirty: true,
        hosted_surfaces: HashMap::new(),
        hosted_layouts: HashMap::new(),
        hosted_dirty: true,
        fullscreen_check_at: 0,
        output_w: 1920.0,
        output_mode_w: 1920.0,
        output_scale: 1.0,
        pointer_on_bar_hot: false,
        suppress_meta: false,
        inotify_fd,
        watch_wd: -1,
    };
    app.reload_theme_if_changed(true);
    app.reload_template_if_changed(true);
    app.update_local_data();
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
            app.reload_theme_if_changed(false);
            if app.reload_template_if_changed(false) {
                app.redraw_pending = true;
            }
            if app.check_config(false) {
                if app.visible {
                    app.destroy_surface();
                }
                app.sync_hot_edge(&qh);
            }
            app.config_check_at = now + 1000;
        }
        app.update_local_data();
        if app.hot_closed {
            app.sync_hot_edge(&qh);
        }
        if app.cfg.bar.enabled {
            if app.bar_islands.iter().any(|i| i.closed)
                || app.bar_hotspot.as_ref().map(|h| h.closed).unwrap_or(false)
            {
                app.bar_dirty = true;
            }
            if app.cfg.bar.hide_on_fullscreen && now >= app.fullscreen_check_at {
                app.send_control(serde_json::json!({ "action": "refresh" }));
                app.fullscreen_check_at = now + 1000;
            }
        }
        app.update_visibility(now);
        if app.visible && now >= app.osd_tick_at {
            app.render_if_visible(&qh, now);
            app.osd_tick_at = now + 1000;
        }

        if app.bar_dirty {
            app.sync_bar_surfaces(&qh, now);
            if app.bar_visible {
                app.render_bar(&qh, now, true);
            }
            app.bar_dirty = false;
        }
        if app.hosted_dirty {
            app.sync_hosted_surfaces(&qh);
            app.hosted_dirty = false;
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
            let tick_in = app.osd_tick_at - now;
            timeout = timeout.min(tick_in.clamp(20, 1000));
        }
        let cfg_in = app.config_check_at - now;
        timeout = timeout.min(cfg_in.clamp(0, 1000));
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


fn format_local_hm() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as libc::time_t)
        .unwrap_or(0);
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let ok = unsafe { !libc::localtime_r(&secs, &mut tm).is_null() };
    if !ok {
        return String::new();
    }
    let fmt = b"%H:%M\0";
    let mut buf = [0u8; 16];
    let n = unsafe {
        libc::strftime(
            buf.as_mut_ptr() as *mut libc::c_char,
            buf.len(),
            fmt.as_ptr() as *const libc::c_char,
            &tm,
        )
    };
    String::from_utf8_lossy(&buf[..n]).into_owned()
}
