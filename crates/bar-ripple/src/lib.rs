use osd_core::config::{BarRippleConfig, Rgba};
use osd_core::render::Canvas;

#[derive(Clone, Debug)]
pub struct RippleSource {
    pub x0: f32,
    pub t0_ms: i64,
    pub color_low: Rgba,
    pub color_high: Rgba,
    pub amplitude: f32,
    pub wavelength_scale: f32,
    pub speed_scale: f32,
    pub decay_scale: f32,
}

impl RippleSource {
    pub fn new(x0: f32, t0_ms: i64, color_low: Rgba, color_high: Rgba, amplitude: f32) -> Self {
        Self {
            x0,
            t0_ms,
            color_low,
            color_high,
            amplitude: amplitude.clamp(0.05, 2.0),
            wavelength_scale: 1.0,
            speed_scale: 1.0,
            decay_scale: 1.0,
        }
    }

    /// Return the normalized wave height (0..1) at global x and time.
    fn height(&self, x: f32, now_ms: i64, cfg: &BarRippleConfig) -> f32 {
        let tau_ms = now_ms - self.t0_ms;
        if tau_ms <= 0 || tau_ms as f32 > cfg.duration_ms {
            return 0.0;
        }
        let tau = tau_ms as f32 / 1000.0;
        let r = (x - self.x0).abs();
        let front = cfg.speed * self.speed_scale * tau;
        if r > front {
            return 0.0;
        }
        let l0 = (cfg.initial_wavelength * self.wavelength_scale).max(0.5);
        let kt = cfg.wavelength_time_growth;
        let ks = cfg.wavelength_space_growth;
        let phase = if ks > 1e-6 {
            let denom = (1.0 + kt * tau).max(0.001);
            let ratio = (denom + ks * r) / denom;
            (std::f32::consts::TAU / (l0 * ks)) * ratio.ln()
        } else {
            std::f32::consts::TAU * r / (l0 * (1.0 + kt * tau).max(0.001))
        };
        let lambda = l0 * (1.0 + kt * tau + ks * r);
        let edge = ((front - r) / (lambda * 0.45).max(1.0)).clamp(0.0, 1.0);
        let fade_in = (tau_ms as f32 / 35.0).clamp(0.0, 1.0);
        let end_fade = ((cfg.duration_ms - tau_ms as f32) / 240.0).clamp(0.0, 1.0);
        let amp = self.amplitude
            * (-tau / (cfg.decay_ms / 1000.0 * self.decay_scale).max(0.01)).exp()
            * (-r / cfg.space_decay.max(1.0)).exp()
            * edge
            * fade_in
            * end_fade;
        if amp <= 0.0015 {
            return 0.0;
        }
        let s = 0.5 + 0.5 * phase.sin();
        (amp * s).clamp(0.0, 1.0)
    }
}

#[derive(Default)]
pub struct RippleField {
    sources: Vec<RippleSource>,
}

impl RippleField {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, source: RippleSource) {
        if self.sources.len() >= 24 {
            self.sources.remove(0);
        }
        self.sources.push(source);
    }

    pub fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }

    pub fn len(&self) -> usize {
        self.sources.len()
    }

    pub fn clear(&mut self) {
        self.sources.clear();
    }

    pub fn prune(&mut self, now_ms: i64, cfg: &BarRippleConfig) {
        self.sources
            .retain(|s| now_ms - s.t0_ms <= cfg.duration_ms as i64 + 20);
    }

    /// Draw the ripple field clipped to one rounded island body.
    /// Coordinates are in the island surface's logical space. `global_body_x`
    /// is the island body's global screen x so waves propagate across islands.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_island(
        &self,
        canvas: &mut Canvas,
        cfg: &BarRippleConfig,
        body_x: f32,
        body_y: f32,
        body_w: f32,
        body_h: f32,
        radius: f32,
        global_body_x: f32,
        now_ms: i64,
        opacity_mul: f32,
    ) {
        if !cfg.enabled || self.sources.is_empty() || body_w <= 1.0 || body_h <= 1.0 {
            return;
        }
        let scale = canvas.scale;
        let pw = canvas.pixmap.width() as i32;
        let ph = canvas.pixmap.height() as i32;
        let x0 = (body_x * scale).round() as i32;
        let y0 = (body_y * scale).round() as i32;
        let w_px = (body_w * scale).round() as i32;
        let h_px = (body_h * scale).round() as i32;
        if w_px <= 0 || h_px <= 0 {
            return;
        }
        let r_px = radius * scale;
        let max_h_logical = cfg.max_height;
        if max_h_logical <= 0.2 {
            return;
        }
        let max_band_px = ((max_h_logical * scale).ceil() as i32 + 1).min(h_px);
        let bottom_px = y0 + h_px;
        let src_scale = (cfg.opacity * opacity_mul).clamp(0.0, 1.0);
        if src_scale <= 0.0 {
            return;
        }
        let data = canvas.pixmap.data_mut();
        for s in &self.sources {
            let tau_ms = now_ms - s.t0_ms;
            if tau_ms <= 0 || tau_ms as f32 > cfg.duration_ms {
                continue;
            }
            // Quick reject horizontally based on maximum reach.
            let tau = tau_ms as f32 / 1000.0;
            let front = cfg.speed * s.speed_scale * tau;
            let gx_min = global_body_x;
            let gx_max = global_body_x + body_w;
            if s.x0 + front < gx_min || s.x0 - front > gx_max {
                continue;
            }
            for px in x0.max(0)..(x0 + w_px).min(pw) {
                let lx = (px as f32 + 0.5) / scale;
                let gx = global_body_x + (lx - body_x);
                let h_norm = s.height(gx, now_ms, cfg);
                if h_norm <= 0.0 {
                    continue;
                }
                let height_px = h_norm * max_h_logical * scale;
                if height_px < 0.25 {
                    continue;
                }
                let py_top = (bottom_px as f32 - height_px).floor() as i32;
                let py_start = py_top.max((bottom_px - max_band_px).max(y0));
                let py_end = bottom_px.min(y0 + h_px).min(ph);
                for py in py_start.max(0)..py_end {
                    let yc = py as f32 + 0.5;
                    let dist_bottom_px = bottom_px as f32 - yc;
                    if dist_bottom_px <= 0.0 {
                        continue;
                    }
                    let top_cov = (height_px - dist_bottom_px + 1.0).clamp(0.0, 1.0);
                    if top_cov <= 0.0 {
                        continue;
                    }
                    let clip = rounded_rect_coverage(
                        px as f32 + 0.5,
                        py as f32 + 0.5,
                        x0 as f32,
                        y0 as f32,
                        w_px as f32,
                        h_px as f32,
                        r_px,
                    );
                    let cov = top_cov * clip;
                    if cov <= 0.0 {
                        continue;
                    }
                    let d_logical = dist_bottom_px / scale;
                    let v = (d_logical / max_h_logical).clamp(0.0, 1.0);
                    let mix = (h_norm * 0.78 + v * 0.32).clamp(0.0, 1.0);
                    let cr = s.color_low.r + (s.color_high.r - s.color_low.r) * mix;
                    let cg = s.color_low.g + (s.color_high.g - s.color_low.g) * mix;
                    let cb = s.color_low.b + (s.color_high.b - s.color_low.b) * mix;
                    let alpha = src_scale
                        * (0.28 + 0.72 * h_norm)
                        * (0.40 + 0.60 * v)
                        * cov;
                    if alpha <= 0.0005 {
                        continue;
                    }
                    let idx = ((py as u32 * pw as u32) + px as u32) as usize * 4;
                    if idx + 3 >= data.len() {
                        continue;
                    }
                    let da = data[idx + 3] as f32 / 255.0;
                    let dr = data[idx] as f32 / 255.0;
                    let dg = data[idx + 1] as f32 / 255.0;
                    let db = data[idx + 2] as f32 / 255.0;
                    let na = (da + alpha * (1.0 - da * 0.35)).clamp(0.0, 1.0);
                    let nr = (dr + cr * alpha).min(na);
                    let ng = (dg + cg * alpha).min(na);
                    let nb = (db + cb * alpha).min(na);
                    data[idx] = (nr * 255.0).round().clamp(0.0, 255.0) as u8;
                    data[idx + 1] = (ng * 255.0).round().clamp(0.0, 255.0) as u8;
                    data[idx + 2] = (nb * 255.0).round().clamp(0.0, 255.0) as u8;
                    data[idx + 3] = (na * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
}

fn rounded_rect_coverage(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;
    let hx = w * 0.5;
    let hy = h * 0.5;
    let r = r.clamp(0.0, hx.min(hy));
    let qx = (px - cx).abs() - (hx - r);
    let qy = (py - cy).abs() - (hy - r);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let dist = outside + qx.max(qy).min(0.0) - r;
    (0.5 - dist).clamp(0.0, 1.0)
}
