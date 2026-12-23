use meta_ui::{Action, DataStore, LayoutTree, Size as UiSize, Template, Theme, UiRuntime, UiSpec};
use crate::config::{load_config, BarAnchorX, OsdAnchor, ShellConfig};
use crate::state::{
    monotonic_ms, read_file_limited, RuntimePaths, RuntimeState, STATE_STALE_MS,
};
use meta_gfx::{Canvas, RENDER_SCALE};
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

mod actions;
mod host;
mod runtime;
mod visibility;
mod config;
mod state;
mod wayland;
use runtime::ConfigStat;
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



struct App {
    paths: RuntimePaths,
    verbose: bool,
    cfg: ShellConfig,
    state: RuntimeState,
    state_loaded: bool,
    last_config_stat: Option<ConfigStat>,
    config_check_at: i64,
    visible: bool,
    osd_layout: Option<LayoutTree>,
    osd_canvas: Option<(u32, u32, Canvas)>,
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
        osd_canvas: None,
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
                let _ = app.process_inotify();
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
