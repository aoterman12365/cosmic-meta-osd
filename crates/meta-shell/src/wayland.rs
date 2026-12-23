use super::App;
use libc;
use wayland_client::globals::GlobalListContents;
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_output, wl_pointer, wl_region, wl_registry, wl_seat, wl_shm,
    wl_shm_pool, wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, Proxy, QueueHandle, WEnum};
use wayland_protocols::xdg::xdg_output::zv1::client::{
    zxdg_output_manager_v1, zxdg_output_v1,
};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

pub(crate) struct ShmBuffer {
    pub(crate) buffer: wl_buffer::WlBuffer,
    pub(crate) ptr: *mut u8,
    pub(crate) len: usize,
    pub(crate) pw: u32,
    pub(crate) ph: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PointerTarget {
    None,
    Osd,
    Hot,
    BarHot,
    BarOther,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HostedSpec {
    pub(crate) namespace: String,
    pub(crate) anchor: (bool, bool, bool, bool),
    pub(crate) margin: (i32, i32, i32, i32),
    pub(crate) exclusive_zone: i32,
    pub(crate) layer: u8,
    pub(crate) input_full: bool,
}

#[derive(Default)]
pub(crate) struct HostedSurface {
    pub(crate) surface: Option<wl_surface::WlSurface>,
    pub(crate) layer_surface: Option<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1>,
    pub(crate) configured: bool,
    pub(crate) closed: bool,
    pub(crate) req_w: u32,
    pub(crate) req_h: u32,
    pub(crate) spec: Option<HostedSpec>,
}

#[derive(Default)]
pub(crate) struct BarIslandSurface {
    pub(crate) surface: Option<wl_surface::WlSurface>,
    pub(crate) layer_surface: Option<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1>,
    pub(crate) configured: bool,
    pub(crate) closed: bool,
    pub(crate) req_w: u32,
    pub(crate) req_h: u32,
    pub(crate) margin_left: i32,
}

pub(crate) struct BarHotspot {
    pub(crate) surface: wl_surface::WlSurface,
    pub(crate) layer_surface: zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
    pub(crate) configured: bool,
    pub(crate) closed: bool,
    pub(crate) req_d: u32,
    pub(crate) margin_left: i32,
    pub(crate) margin_top: i32,
    pub(crate) buffer: Option<ShmBuffer>,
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
        let hosted_name = state
            .hosted_surfaces
            .iter()
            .find(|(_, hs)| {
                hs.layer_surface
                    .as_ref()
                    .map(|l| l.id() == proxy.id())
                    .unwrap_or(false)
            })
            .map(|(name, _)| name.clone());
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
                    state.osd_tick_at = 0;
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
                } else if let Some(name) = hosted_name.as_deref() {
                    if let Some(hs) = state.hosted_surfaces.get_mut(name) {
                        hs.configured = true;
                    }
                    state.hosted_dirty = true;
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
                } else if let Some(name) = hosted_name.as_deref() {
                    if let Some(hs) = state.hosted_surfaces.get_mut(name) {
                        hs.closed = true;
                    }
                    state.hosted_dirty = true;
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
