use super::*;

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

impl App {
    pub(crate) fn send_control_to(&self, socket: &str, payload: &serde_json::Value) {
        let path = self.paths.runtime_dir.join(socket);
        if let Ok(mut stream) = UnixStream::connect(path) {
            let _ = stream.set_write_timeout(Some(Duration::from_millis(100)));
            let mut line = payload.to_string();
            line.push('\n');
            let _ = stream.write_all(line.as_bytes());
        }
    }

    pub(crate) fn send_control(&self, payload: serde_json::Value) {
        self.send_control_to("workspaces.sock", &payload);
    }

    pub(crate) fn handle_osd_click(&mut self) {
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

    pub(crate) fn on_osd_enter(&mut self, x: f32, y: f32) {
        self.pointer_target = PointerTarget::Osd;
        self.pointer_inside_osd = true;
        self.pointer_pos = (x, y);
        self.hide_at = None;
    }

    pub(crate) fn on_osd_leave(&mut self) {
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

    pub(crate) fn on_hot_enter(&mut self) {
        self.suppress_meta = false;
        self.pointer_target = PointerTarget::Hot;
        self.pointer_on_hot = true;
        self.hot_shown = true;
        self.hide_at = None;
        self.send_control(serde_json::json!({ "action": "refresh" }));
        self.redraw_pending = true;
    }

    pub(crate) fn on_hot_leave(&mut self) {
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

    pub(crate) fn on_bar_hot_enter(&mut self, qh: &QueueHandle<Self>) {
        self.pointer_target = PointerTarget::BarHot;
        self.pointer_on_bar_hot = true;
        self.hide_at = None;
        self.refresh_bar_hotspot(qh);
        self.log("pointer enter bar hotspot");
    }

    pub(crate) fn on_bar_hot_leave(&mut self, qh: &QueueHandle<Self>) {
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

    pub(crate) fn refresh_bar_hotspot(&mut self, qh: &QueueHandle<Self>) {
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
                    canvas.fill_circle(c, c, 4.2, meta_gfx::Rgba::new(1.0, 1.0, 1.0, 0.16));
                    canvas.stroke_circle(c, c, 3.4, meta_gfx::Rgba::new(1.0, 1.0, 1.0, 0.28), 1.0);
                }
                canvas.fill_circle(
                    c,
                    c,
                    if hovered { 2.4 } else { 1.6 },
                    meta_gfx::Rgba::new(1.0, 1.0, 1.0, alpha),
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

    pub(crate) fn on_bar_hot_click(&mut self) {
        self.suppress_meta = false;
        self.hot_shown = true;
        self.hide_at = None;
        self.send_control(serde_json::json!({ "action": "refresh" }));
        self.redraw_pending = true;
        self.log("click: bar hotspot show OSD");
    }

}
