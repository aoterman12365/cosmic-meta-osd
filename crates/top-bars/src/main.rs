use libc;
use osd_core::config::{parse_color, Rgba};
use osd_core::render::{Canvas, RENDER_SCALE};
use osd_core::RuntimePaths;
use serde::Deserialize;
use std::fs;
use std::os::fd::{AsFd, AsRawFd, FromRawFd};
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_region, wl_registry, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

const NAMESPACE: &str = "meta-shell-top-bars";

const DEFAULT_CONFIG: &str = r##"{
  "gap": 4,
  "margin_top": 0,
  "track_opacity": 0.22,
  "dot_radius": 3,
  "dot_colors": ["#7aa2f7", "#b48eff", "#8ce99a", "#ffb86c", "#ff5f6d"],
  "items": [
    { "metric": "cpu", "length": 120, "width": 4, "color": "#7aa2f7", "low": 50, "high": 100 },
    { "metric": "memory", "length": 120, "width": 4, "color": "#b48eff", "low": 50, "high": 100 },
    { "metric": "battery", "length": 120, "width": 4, "color": "#8ce99a", "low": 0, "high": 100 },
    { "metric": "temperature", "length": 120, "width": 4, "color": "#ffb86c", "low": 50, "high": 90 }
  ]
}"##;

#[derive(Deserialize, Clone)]
struct RawConfig {
    #[serde(default = "default_gap")]
    gap: f32,
    #[serde(default = "default_margin_top")]
    margin_top: f32,
    #[serde(default = "default_track_opacity")]
    track_opacity: f32,
    #[serde(default = "default_dot_radius")]
    dot_radius: f32,
    #[serde(default)]
    dot_colors: Vec<String>,
    #[serde(default)]
    items: Vec<RawItem>,
}

fn default_gap() -> f32 { 4.0 }
fn default_margin_top() -> f32 { 0.0 }
fn default_track_opacity() -> f32 { 0.22 }
fn default_dot_radius() -> f32 { 3.0 }

#[derive(Deserialize, Clone)]
struct RawItem {
    metric: String,
    #[serde(default = "default_enabled")]
    enabled: bool,
    length: f32,
    width: f32,
    #[serde(default = "default_color")]
    color: String,
    low: Option<f32>,
    high: Option<f32>,
}

fn default_enabled() -> bool { true }
fn default_color() -> String { "#ffffff".into() }

struct BarItem {
    length: f32,
    width: f32,
    color: Rgba,
    progress: f32,
}

struct Bars {
    gap: f32,
    margin_top: f32,
    track_opacity: f32,
    dot_radius: f32,
    dot_colors: Vec<Rgba>,
    items: Vec<BarItem>,
}

fn normalize_metric(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "cpu" => "cpu",
        "memory" | "mem" | "ram" => "memory",
        "battery" | "bat" => "battery",
        "temperature" | "temp" => "temperature",
        _ => "unknown",
    }
}

fn metric_value(data: &serde_json::Value, metric: &str) -> Option<f32> {
    let m = data.get("metrics")?.get(metric)?;
    if !m.get("available").and_then(|v| v.as_bool()).unwrap_or(false) {
        return None;
    }
    m.get("value").and_then(|v| v.as_f64()).map(|v| v as f32)
}

fn remap_progress(value: f32, low: f32, high: f32) -> f32 {
    if high <= low {
        return if value >= high { 1.0 } else { 0.0 };
    }
    ((value - low) / (high - low)).clamp(0.0, 1.0)
}

impl Bars {
    fn parse(config_text: &str, data_text: Option<&str>) -> Option<Self> {
        let raw: RawConfig = serde_json::from_str(config_text).ok()?;
        let data: serde_json::Value = data_text
            .and_then(|t| serde_json::from_str(t).ok())
            .unwrap_or(serde_json::Value::Null);
        let items: Vec<BarItem> = raw
            .items
            .into_iter()
            .filter(|it| it.enabled && it.length > 0.0 && it.width > 0.0)
            .map(|it| {
                let metric = normalize_metric(&it.metric);
                let default_low = if matches!(metric, "cpu" | "memory" | "temperature") { 50.0 } else { 0.0 };
                let default_high = if metric == "temperature" { 90.0 } else { 100.0 };
                let progress = metric_value(&data, metric)
                    .map(|value| {
                        remap_progress(
                            value,
                            it.low.unwrap_or(default_low),
                            it.high.unwrap_or(default_high),
                        )
                    })
                    .unwrap_or(0.0);
                let color = parse_color(&it.color).unwrap_or(Rgba::new(1.0, 1.0, 1.0, 1.0));
                BarItem {
                    length: it.length.max(1.0),
                    width: it.width.max(1.0),
                    color,
                    progress,
                }
            })
            .collect();
        if items.is_empty() {
            return None;
        }
        let mut dot_colors: Vec<Rgba> = raw
            .dot_colors
            .iter()
            .filter_map(|s| parse_color(s))
            .collect();
        let n = items.len();
        let mut derived = Vec::new();
        if n > 0 {
            derived.push(items[0].color);
            for it in items.iter().skip(1) {
                derived.push(it.color);
            }
            derived.push(items[n - 1].color);
        }
        for i in dot_colors.len()..derived.len() {
            dot_colors.push(derived[i]);
        }
        dot_colors.truncate(n + 1);
        Some(Self {
            gap: raw.gap.max(0.0),
            margin_top: raw.margin_top.max(0.0),
            track_opacity: raw.track_opacity.clamp(0.0, 1.0),
            dot_radius: raw.dot_radius.max(0.0),
            dot_colors,
            items,
        })
    }

    fn dimensions(&self) -> (f32, f32) {
        let n = self.items.len();
        let pad = self.dot_radius;
        let total_w: f32 = self.items.iter().map(|i| i.length).sum::<f32>()
            + self.gap * n.saturating_sub(1) as f32
            + 2.0 * pad;
        let max_w = self.items.iter().map(|i| i.width).fold(0.0f32, f32::max);
        let max_h = max_w.max(2.0 * pad);
        (total_w.ceil().max(1.0), max_h.ceil().max(1.0))
    }
}

struct ShmBuffer {
    buffer: wl_buffer::WlBuffer,
    ptr: *mut u8,
    len: usize,
}

struct App {
    conn: Connection,
    compositor: wl_compositor::WlCompositor,
    shm: wl_shm::WlShm,
    layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1,
    surface: Option<wl_surface::WlSurface>,
    layer_surface: Option<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1>,
    configured: bool,
    closed: bool,
    req_w: u32,
    req_h: u32,
    margin_top: i32,
    buffers: Vec<ShmBuffer>,
    bars: Option<Bars>,
    config_path: PathBuf,
    data_path: PathBuf,
    config_stat: Option<(u64, i64, i64, i64)>,
    data_stat: Option<(u64, i64, i64, i64)>,
    redraw_pending: bool,
}

impl App {
    fn destroy_surface(&mut self) {
        if let Some(ls) = self.layer_surface.take() {
            ls.destroy();
        }
        if let Some(s) = self.surface.take() {
            s.destroy();
        }
        self.configured = false;
        self.closed = false;
        self.req_w = 0;
        self.req_h = 0;
    }

    fn stamp(path: &PathBuf) -> Option<(u64, i64, i64, i64)> {
        let md = fs::metadata(path).ok()?;
        Some((md.ino(), md.size() as i64, md.mtime(), md.mtime_nsec()))
    }

    fn reload_file(&mut self) -> bool {
        let config_stamp = Self::stamp(&self.config_path);
        let data_stamp = Self::stamp(&self.data_path);
        if config_stamp == self.config_stat && data_stamp == self.data_stat {
            return false;
        }
        self.config_stat = config_stamp;
        self.data_stat = data_stamp;
        let config_text = fs::read_to_string(&self.config_path)
            .ok()
            .unwrap_or_else(|| DEFAULT_CONFIG.to_string());
        let data_text = fs::read_to_string(&self.data_path).ok();
        let bars = Bars::parse(&config_text, data_text.as_deref());
        if bars.is_some() {
            self.bars = bars;
            // Keep the existing layer surface when geometry is unchanged.
            // Only the buffer content changes on data-system updates.
            self.redraw_pending = true;
        } else {
            self.bars = None;
            self.destroy_surface();
            self.redraw_pending = false;
        }
        true
    }

    fn ensure_surface(&mut self, qh: &QueueHandle<Self>, w: u32, h: u32, margin_top: i32) {
        if self.surface.is_some()
            && !self.closed
            && self.req_w == w
            && self.req_h == h
            && self.margin_top == margin_top
        {
            return;
        }
        self.destroy_surface();
        let surface = self.compositor.create_surface(qh, ());
        surface.set_buffer_scale(RENDER_SCALE as i32);
        let ls = self.layer_shell.get_layer_surface(
            &surface,
            None,
            zwlr_layer_shell_v1::Layer::Overlay,
            NAMESPACE.into(),
            qh,
            (),
        );
        ls.set_anchor(zwlr_layer_surface_v1::Anchor::Top);
        ls.set_margin(margin_top, 0, 0, 0);
        ls.set_exclusive_zone(0);
        ls.set_keyboard_interactivity(zwlr_layer_surface_v1::KeyboardInteractivity::None);
        ls.set_size(w, h);
        let region = self.compositor.create_region(qh, ());
        surface.set_input_region(Some(&region));
        region.destroy();
        surface.commit();
        self.surface = Some(surface);
        self.layer_surface = Some(ls);
        self.configured = false;
        self.closed = false;
        self.req_w = w;
        self.req_h = h;
        self.margin_top = margin_top;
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
            libc::memfd_create(b"meta-shell-top-bars\0".as_ptr() as *const libc::c_char, libc::MFD_CLOEXEC)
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
        let file = unsafe { fs::File::from_raw_fd(fd) };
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
        })
    }

    fn render(&mut self, qh: &QueueHandle<Self>) {
        let Some(bars) = self.bars.as_ref() else {
            return;
        };
        let (w, h) = bars.dimensions();
        let w = w.ceil().max(1.0) as u32;
        let h = h.ceil().max(1.0) as u32;
        let margin_top = bars.margin_top.round().max(0.0) as i32;
        self.ensure_surface(qh, w, h, margin_top);
        if !self.configured || self.closed {
            return;
        }
        let Some(mut canvas) = Canvas::new(w as f32, h as f32) else {
            return;
        };
        canvas.clear();
        let Some(bars) = self.bars.as_ref() else {
            return;
        };
        let left = bars.dot_radius;
        let mut x = left;
        for item in &bars.items {
            let y = ((h as f32) - item.width) * 0.5;
            let radius = item.width * 0.5;
            let track = item.color.with_alpha(item.color.a * bars.track_opacity);
            canvas.fill_round_rect(x, y, item.length, item.width, radius, track);
            let fw = item.length * item.progress;
            if fw > 0.01 {
                let fr = radius.min(fw * 0.5);
                canvas.fill_round_rect(x, y, fw.max(1.0), item.width, fr, item.color);
            }
            x += item.length + bars.gap;
        }
        if bars.dot_radius > 0.0 {
            let cy = h as f32 * 0.5;
            let r = bars.dot_radius.min(h as f32 * 0.5);
            if let Some(first) = bars.dot_colors.first() {
                canvas.fill_circle(bars.dot_radius, cy, r, *first);
            }
            for i in 1..bars.items.len() {
                let cx = bars.dot_radius
                    + bars.items[..i].iter().map(|it| it.length).sum::<f32>()
                    + bars.gap * (i as f32 - 0.5);
                if let Some(color) = bars.dot_colors.get(i) {
                    canvas.fill_circle(cx, cy, r, *color);
                }
            }
            if let Some(last) = bars.dot_colors.get(bars.items.len()) {
                let cx = bars.dot_radius
                    + bars.items.iter().map(|it| it.length).sum::<f32>()
                    + bars.gap * bars.items.len().saturating_sub(1) as f32;
                canvas.fill_circle(cx, cy, r, *last);
            }
        }
        let pw = canvas.pixmap.width();
        let ph = canvas.pixmap.height();
        let mut pixels = Vec::new();
        canvas.to_argb8888(&mut pixels);
        let Some(buf) = self.make_shm_buffer(qh, pw, ph, &pixels) else {
            return;
        };
        let Some(surface) = self.surface.as_ref() else {
            return;
        };
        surface.attach(Some(&buf.buffer), 0, 0);
        surface.damage_buffer(0, 0, pw as i32, ph as i32);
        surface.commit();
        let buffer = buf.buffer.clone();
        self.buffers.push(buf);
        let _ = buffer;
        let _ = self.conn.flush();
    }

    fn log(&self, msg: &str) {
        if std::env::var("META_SHELL_TOP_BARS_VERBOSE").is_ok() {
            eprintln!("meta-shell-top-bars: {msg}");
        }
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
            if let Some(idx) = state.buffers.iter().position(|b| b.buffer.id() == proxy.id()) {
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
        if state.layer_surface.as_ref().map(|l| l.id() == proxy.id()).unwrap_or(false) {
            match event {
                zwlr_layer_surface_v1::Event::Configure { serial, .. } => {
                    proxy.ack_configure(serial);
                    state.configured = true;
                    state.redraw_pending = true;
                }
                zwlr_layer_surface_v1::Event::Closed => {
                    state.closed = true;
                    state.redraw_pending = true;
                }
                _ => {}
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

fn main() {
    let paths = RuntimePaths::from_env();
    let config_path = std::env::var("META_SHELL_TOP_BARS_CONFIG")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            paths
                .config_path
                .parent()
                .map(|p| p.join("top-bars.json"))
                .unwrap_or_else(|| PathBuf::from("top-bars.json"))
        });
    let data_path = std::env::var("META_SHELL_TOP_BARS_DATA")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| paths.runtime_dir.join("data-system.json"));
    let conn = match Connection::connect_to_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("meta-shell-top-bars: connect wayland: {e}");
            std::process::exit(1);
        }
    };
    let (globals, mut queue) = match registry_queue_init::<App>(&conn) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("meta-shell-top-bars: registry init: {e}");
            std::process::exit(1);
        }
    };
    let qh = queue.handle();
    let compositor = match globals.bind::<wl_compositor::WlCompositor, _, _>(&qh, 1..=4, ()) {
        Ok(v) => v,
        Err(e) => { eprintln!("meta-shell-top-bars: bind wl_compositor: {e}"); std::process::exit(1); }
    };
    let shm = match globals.bind::<wl_shm::WlShm, _, _>(&qh, 1..=1, ()) {
        Ok(v) => v,
        Err(e) => { eprintln!("meta-shell-top-bars: bind wl_shm: {e}"); std::process::exit(1); }
    };
    let layer_shell = match globals.bind::<zwlr_layer_shell_v1::ZwlrLayerShellV1, _, _>(&qh, 1..=4, ()) {
        Ok(v) => v,
        Err(e) => { eprintln!("meta-shell-top-bars: bind wlr-layer-shell: {e}"); std::process::exit(1); }
    };
    let mut app = App {
        conn,
        compositor,
        shm,
        layer_shell,
        surface: None,
        layer_surface: None,
        configured: false,
        closed: false,
        req_w: 0,
        req_h: 0,
        margin_top: 0,
        buffers: Vec::new(),
        bars: None,
        config_path,
        data_path,
        config_stat: None,
        data_stat: None,
        redraw_pending: true,
    };
    app.reload_file();
    app.log(&format!(
        "config={} data={}",
        app.config_path.display(),
        app.data_path.display()
    ));
    loop {
        if app.closed {
            app.destroy_surface();
            app.redraw_pending = true;
        }
        if app.redraw_pending {
            app.redraw_pending = false;
            app.render(&qh);
        }
        let mut pfds: Vec<libc::pollfd> = Vec::new();
        let read_guard = queue.prepare_read();
        let wl_idx = if let Some(guard) = &read_guard {
            pfds.push(libc::pollfd {
                fd: guard.connection_fd().as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            });
            Some(pfds.len() - 1)
        } else {
            None
        };
        let ret = unsafe { libc::poll(pfds.as_mut_ptr(), pfds.len() as libc::nfds_t, 300) };
        if ret < 0 {
            let err = std::io::Error::last_os_error();
            drop(read_guard);
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            break;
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
                    Err(e) => {
                        eprintln!("meta-shell-top-bars: wayland read: {e}");
                        break;
                    }
                }
            }
        }
        if let Err(e) = queue.dispatch_pending(&mut app) {
            eprintln!("meta-shell-top-bars: wayland dispatch: {e}");
            break;
        }
        if app.reload_file() {
            app.log("file reloaded");
        }
        let _ = app.conn.flush();
    }
}
