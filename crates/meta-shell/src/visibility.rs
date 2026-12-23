use super::*;

impl App {
    pub(crate) fn state_is_fresh(&self, now_ms: i64) -> bool {
        self.state_loaded && self.state.is_fresh(now_ms)
    }

    pub(crate) fn update_visibility(&mut self, now_ms: i64) -> bool {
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

    pub(crate) fn force_hide_osd(&mut self, now_ms: i64) {
        self.suppress_meta = true;
        self.meta_visible = false;
        self.meta_hide_at = None;
        self.hot_shown = false;
        self.hide_at = None;
        self.update_visibility(now_ms);
    }

    pub(crate) fn render_if_visible(&mut self, qh: &QueueHandle<Self>, _now_ms: i64) {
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

}
