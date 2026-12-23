use super::*;

impl App {
    pub(crate) fn bar_anchor_screen_x(&self) -> f32 {
        match self.cfg.bar.anchor_x {
            BarAnchorX::Center => self.output_w / 2.0,
            BarAnchorX::Left => 0.0,
            BarAnchorX::Right => self.output_w,
            BarAnchorX::Px(x) => x,
        }
    }

    pub(crate) fn osd_placement(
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

    pub(crate) fn destroy_surface(&mut self) {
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

    pub(crate) fn create_surface(&mut self, qh: &QueueHandle<Self>, w: u32, h: u32) {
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

    pub(crate) fn make_shm_buffer(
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

    pub(crate) fn render_osd(&mut self, qh: &QueueHandle<Self>) {
        let Some(tree) = self.osd_layout.clone() else {
            return;
        };
        let w = self.req_w.max(8) as f32;
        let h = self.req_h.max(8) as f32;
        let expected_pw = (w * RENDER_SCALE as f32).ceil().max(8.0) as u32;
        let expected_ph = (h * RENDER_SCALE as f32).ceil().max(8.0) as u32;
        let mut canvas = match self.osd_canvas.take() {
            Some((cw, ch, mut canvas)) if cw == expected_pw && ch == expected_ph => {
                canvas.clear();
                canvas
            }
            _ => match Canvas::new(w, h) {
                Some(canvas) => canvas,
                None => return,
            },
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
        self.osd_canvas = Some((pw, ph, canvas));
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

    pub(crate) fn destroy_hosted_surface(&mut self, name: &str) {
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

    pub(crate) fn create_hosted_surface(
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

    pub(crate) fn render_hosted_surface(&mut self, qh: &QueueHandle<Self>, name: &str) {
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

    pub(crate) fn sync_hosted_surfaces(&mut self, qh: &QueueHandle<Self>) {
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

    pub(crate) fn destroy_bar_island(&mut self, side: usize) {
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

    pub(crate) fn destroy_bar_hotspot(&mut self) {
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

    pub(crate) fn destroy_bar_surfaces(&mut self) {
        for side in 0..BAR_SIDES {
            self.destroy_bar_island(side);
        }
        self.destroy_bar_hotspot();
        if self.pointer_target == PointerTarget::BarOther {
            self.pointer_target = PointerTarget::None;
        }
        self.bar_visible = false;
    }

    pub(crate) fn create_bar_island_surface(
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

    pub(crate) fn create_bar_hotspot(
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

    pub(crate) fn sync_bar_surfaces(&mut self, qh: &QueueHandle<Self>, _now_ms: i64) {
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

    pub(crate) fn render_bar_island(&mut self, qh: &QueueHandle<Self>, side: usize) {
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

    pub(crate) fn render_bar(&mut self, qh: &QueueHandle<Self>, _now_ms: i64, force: bool) {
        if !self.bar_visible || !force {
            return;
        }
        for side in 0..BAR_SIDES {
            if self.bar_layouts[side].is_some() {
                self.render_bar_island(qh, side);
            }
        }
    }

    pub(crate) fn destroy_hot_surface(&mut self) {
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

    pub(crate) fn sync_hot_edge(&mut self, qh: &QueueHandle<Self>) {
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

    pub(crate) fn create_hot_surface(&mut self, qh: &QueueHandle<Self>) {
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

}
